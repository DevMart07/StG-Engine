//! Only enumerate a fixed local directory. Return bounded raster data, never a caller-selected path.
use crate::{Launcher, Reply, mods, reply};
use anyhow::{Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn folder(base: &Path) -> PathBuf {
    #[cfg(windows)]
    if mods::diag_root(base) != base.join("diagnostics") {
        return base.ancestors().nth(2).unwrap().join("Artwork").join("Banners");
    }
    base.join("Artwork").join("Banners")
}

fn dimensions(b: &[u8], ext: &str) -> Option<(u32, u32)> {
    let be = |at| Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32);
    let le = |at| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32);
    match ext {
        "png" if b.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") => Some((
            u32::from_be_bytes(b.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(b.get(20..24)?.try_into().ok()?),
        )),
        "webp" if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" => match b.get(12..16)? {
            b"VP8 " if b.get(23..26)? == b"\x9d\x01\x2a" => {
                Some((le(26)? & 16383, le(28)? & 16383))
            }
            b"VP8L" if *b.get(20)? == 47 => {
                let v = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                Some((1 + (v & 16383), 1 + ((v >> 14) & 16383)))
            }
            b"VP8X" if *b.get(20)? & 2 == 0 => Some((
                1 + le(24)? + ((*b.get(26)? as u32) << 16),
                1 + le(27)? + ((*b.get(29)? as u32) << 16),
            )),
            _ => None,
        },
        "jpg" | "jpeg" if b.starts_with(&[255, 216]) => {
            let mut off = 2;
            while off < 256 * 1024 && *b.get(off)? == 255 {
                let code = *b.get(off + 1)?;
                let len = be(off + 2)? as usize;
                if len < 2 {
                    return None;
                }
                if matches!(code, 192..=194) && len >= 8 {
                    return Some((be(off + 7)?, be(off + 5)?));
                }
                if code == 218 {
                    return None;
                }
                off += len + 2;
            }
            None
        }
        _ => None,
    }
}

fn candidates(dir: &Path) -> Result<Vec<PathBuf>> {
    mods::create_dir(dir)?;
    let mut files: Vec<_> = fs::read_dir(dir)?
        .take(256)
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                )
            })
        })
        .collect();
    files.sort();
    files.truncate(12);
    Ok(files)
}

fn read_banner(dir: &Path, name: &str) -> Result<Vec<u8>> {
    let path = candidates(dir)?
        .into_iter()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some(name))
        .ok_or_else(|| anyhow::anyhow!("Refresh artwork"))?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    ensure!(
        mods::metadata(&path)?.is_some_and(|m| m.is_file() && m.len() <= LIMIT),
        "Invalid banner"
    );
    let mut b = Vec::new();
    fs::File::open(&path)?.take(LIMIT + 1).read_to_end(&mut b)?;
    ensure!(b.len() <= LIMIT as usize, "Image too large");
    let ext = path
        .extension()
        .unwrap()
        .to_string_lossy()
        .to_ascii_lowercase();
    ensure!(
        dimensions(&b, &ext).is_some_and(|(w, h)| w > 0
            && h > 0
            && w <= 8192
            && h <= 8192
            && w * h <= 8_000_000),
        "Invalid image dimensions"
    );
    Ok(b)
}

#[tauri::command]
pub(crate) async fn artwork_folder(
    state: tauri::State<'_, Launcher>,
    open: bool,
) -> Reply<Vec<String>> {
    let dir = folder(&state.base);
    tauri::async_runtime::spawn_blocking(move || {
        reply((|| {
            let files = candidates(&dir)?;
            if open {
                crate::open_directory(&dir)?;
                return Ok(vec![dir.display().to_string()]);
            }
            Ok(files
                .iter()
                .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
                .collect())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn artwork_read(
    state: tauri::State<'_, Launcher>,
    name: String,
) -> Reply<tauri::ipc::Response> {
    let dir = folder(&state.base);
    tauri::async_runtime::spawn_blocking(move || {
        reply(read_banner(&dir, &name).map(tauri::ipc::Response::new))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raster_bounds_and_paths() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x0a\0\0\0\x03\x20";
        assert_eq!(dimensions(data, "png"), Some((2560, 800)));
        assert_eq!(dimensions(data, "jpg"), None);
        assert_eq!(
            dimensions(b"RIFF0000WEBPVP8X0000\0\0\0\0\xff\x09\0\x1f\x03\0", "webp"),
            Some((2560, 800))
        );
        assert_eq!(
            dimensions(b"\xff\xd8\xff\xc0\0\x11\x08\x03\x20\x0a\0", "jpeg"),
            Some((2560, 800))
        );
        fs::write(root.join("bad.PNG"), &data[..20])?;
        assert!(read_banner(root, "bad.PNG").is_err());
        assert!(read_banner(root, "../bad.PNG").is_err());
        let mut huge = data.to_vec();
        huge[16] = 1;
        fs::write(root.join("bad.PNG"), huge)?;
        assert!(read_banner(root, "bad.PNG").is_err());
        Ok(())
    }
}
