//! Windows local library. Accept a known extracted build or a user-selected root ZIP.
use crate::{Launcher, Reply, config::GAME_EXE, first_run, pcsetup, reply};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, ipc::Channel};

static CANCEL: AtomicBool = AtomicBool::new(false);
const LIMIT: u64 = 512 << 30;

fn locate(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Choose an absolute game path");
    let dir = if path.is_file() {
        ensure!(
            path.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(GAME_EXE)),
            "Select {GAME_EXE}"
        );
        path.parent().context("Missing game folder")?
    } else {
        path
    };
    let check = pcsetup::check_game_files(dir);
    ensure!(
        matches!(check.status, pcsetup::Status::Ok),
        "{}",
        check.detail
    );
    ensure!(
        first_run::image_version(&dir.join(GAME_EXE)).is_some(),
        "Unrecognized game build. Library registration supports 1.0.2.1."
    );
    Ok(dir.to_owned())
}

#[tauri::command]
pub(crate) async fn library_locate(path: PathBuf) -> Reply<PathBuf> {
    tauri::async_runtime::spawn_blocking(move || reply(locate(&path)))
        .await
        .map_err(|e| e.to_string())?
}

fn safe_name(name: &str) -> bool {
    name.len() <= 210
        && name.trim_end_matches('/').split('/').all(|part| {
            let base = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            !part.is_empty()
                && !part.ends_with([' ', '.'])
                && !matches!(
                    base.as_str(),
                    "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !(base.len() == 4
                    && (base.starts_with("COM") || base.starts_with("LPT"))
                    && base.as_bytes()[3].is_ascii_digit())
                && part
                    .bytes()
                    .all(|c| c.is_ascii_graphic() && !br#"\:*?"<>|"#.contains(&c) || c == b' ')
        })
}

#[derive(serde::Serialize)]
pub(crate) struct Review {
    destination: PathBuf,
    bytes: u64,
    files: usize,
    free: u64,
}

fn package(
    path: &Path,
    parent: &Path,
    approve: Option<u64>,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<Review> {
    use std::os::windows::fs::OpenOptionsExt;
    ensure!(
        parent.is_absolute() && parent.is_dir() && path.is_absolute(),
        "Select a package and a local destination"
    );
    let dest = parent.join("StG Game");
    ensure!(
        !dest.try_exists()?,
        "StG Game already exists here. Locate it or choose another folder."
    );
    let input = if path.extension().is_some_and(|ext| ext == "verified") {
        crate::catalog::game_package(path)?
    } else {
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
            "Select a ZIP package"
        );
        File::options().read(true).share_mode(1).open(path)?
    };
    let mut zip = zip::ZipArchive::new(input).context("Choose a valid ZIP or ZIP64 package")?;
    ensure!((1..=100_000).contains(&zip.len()), "Invalid package size");
    let mut names = HashSet::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let e = zip.by_index(i)?;
        ensure!(
            safe_name(e.name()) && !e.is_symlink() && e.enclosed_name().is_some(),
            "Unsafe archive path"
        );
        ensure!(
            names.insert(e.name().trim_end_matches('/').to_ascii_lowercase()),
            "Duplicate path"
        );
        total = total.checked_add(e.size()).context("Package too large")?;
        ensure!(total <= LIMIT, "Package exceeds 512 GiB");
    }
    for required in [
        GAME_EXE,
        "appdata0.rpf",
        "data/ttdb/graphics/ttdb_graphics.ttpf",
    ] {
        ensure!(
            names.contains(required),
            "Missing {required} at ZIP root. Use your own trusted game package."
        );
    }
    let free = (crate::platform::checks::free_gb(parent).context("Cannot check free space")?
        * (1u64 << 30) as f64) as u64;
    ensure!(
        free >= total + (1 << 30),
        "Need {} GiB including staging margin",
        (total >> 30) + 2
    );
    let review = Review {
        destination: dest,
        bytes: total,
        files: zip.len(),
        free,
    };
    let Some(approved) = approve else {
        return Ok(review);
    };
    ensure!(approved == total, "Package size changed. Review again.");
    let stage = tempfile::Builder::new()
        .prefix(".stg-game-")
        .tempdir_in(parent)?;
    let mut bytes = 0u64;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut last = std::time::Instant::now();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let out = stage
            .path()
            .join(entry.enclosed_name().context("Unsafe archive entry")?);
        if entry.is_dir() {
            fs::create_dir_all(out)?;
            continue;
        }
        fs::create_dir_all(out.parent().context("Missing parent")?)?;
        let mut file = File::create_new(out)?;
        let mut remaining = entry.size();
        loop {
            ensure!(!CANCEL.load(Ordering::Relaxed), "Installation cancelled");
            let n = entry.read(&mut buf)?; // Read through EOF for ZIP CRC verification.
            if n == 0 {
                break;
            }
            remaining = remaining.checked_sub(n as u64).context("Oversized entry")?;
            file.write_all(&buf[..n])?;
            bytes += n as u64;
            if last.elapsed().as_millis() >= 250 {
                progress(bytes)?;
                last = std::time::Instant::now();
            }
        }
        ensure!(remaining == 0, "Incomplete package entry");
    }
    ensure!(bytes == total, "Incomplete package");
    progress(total)?;
    locate(stage.path())?;
    ensure!(!CANCEL.load(Ordering::Relaxed), "Installation cancelled");
    crate::mods::rename_new(stage.path(), &review.destination)?;
    let _ = stage.keep();
    Ok(review)
}

#[tauri::command]
pub(crate) fn library_cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub(crate) async fn library_package(
    app: tauri::AppHandle,
    path: PathBuf,
    parent: PathBuf,
    approve: Option<u64>,
    progress: Channel<u64>,
) -> Reply<Review> {
    tauri::async_runtime::spawn_blocking(move || {
        reply((|| {
            let _lock = crate::updater::begin_file_transaction()?;
            ensure!(
                !app.state::<Launcher>().runner.busy(),
                "Close the game first"
            );
            CANCEL.store(false, Ordering::Relaxed);
            package(&path, &parent, approve, |n| {
                progress.send(n).map_err(Into::into)
            })
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_names() {
        for name in [
            "../bad",
            "/bad",
            "a\\b",
            "a:b",
            "CON.txt",
            "nul",
            "x/COM1.bin",
            "dir/../x",
            "dir/abc.",
        ] {
            assert!(!safe_name(name), "{name}");
        }
        assert!(safe_name("data/ttdb/graphics/ttdb_graphics.ttpf"));
    }

    #[test]
    fn library_round_trip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = root.join("fixture.zip");
        let archive = File::create(&path)?;
        let mut w = zip::ZipWriter::new(archive);
        let mut header = [0u8; 256];
        header[..2].copy_from_slice(b"MZ");
        header[60] = 64;
        header[64..68].copy_from_slice(b"PE\0\0");
        header[72..76].copy_from_slice(&0x6AF783D4u32.to_le_bytes());
        header[144..148].copy_from_slice(&0xB06D000u32.to_le_bytes());
        for name in [
            GAME_EXE,
            "appdata0.rpf",
            "data/ttdb/graphics/ttdb_graphics.ttpf",
        ] {
            w.start_file(name, zip::write::SimpleFileOptions::default())?;
            w.write_all(&header)?;
        }
        drop(w.finish()?);
        assert!(locate(&path).is_err());
        let plan = package(&path, root, None, |_| Ok(()))?;
        assert!(!plan.destination.exists());
        assert!(package(&path, root, Some(0), |_| Ok(())).is_err());
        let install = || package(&path, root, Some(plan.bytes), |_| Ok(()));
        CANCEL.store(true, Ordering::Relaxed);
        assert!(install().is_err());
        CANCEL.store(false, Ordering::Relaxed);
        assert!(!plan.destination.exists());
        install()?;
        assert_eq!(locate(&plan.destination.join(GAME_EXE))?, plan.destination);
        assert!(install().is_err());
        fs::write(plan.destination.join(GAME_EXE), b"invalid")?;
        assert!(locate(&plan.destination).is_err());
        Ok(())
    }
}
