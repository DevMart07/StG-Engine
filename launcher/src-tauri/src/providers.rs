//! Read-only release discovery. Only explicitly audited archive digests may supply native code.
use crate::{Config, Launcher, Reply, mods};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{Manager, ipc::Channel};
mod managed;
pub(crate) mod vise;
const K: &str = "ACDevkit/Kerosene";
const V: &str = "letilav0/VISE";
const CURRENT: &str = "0.14.5-alpha";
const ARCHIVE: &str = "499CDBD3E5A0D3D32EBA5689A3531C4BDC996DBF641D42320F0DE3C4D23463EA";
const SIZE: u64 = 11870655;
static CANCEL: AtomicBool = AtomicBool::new(false);
static RUN: Mutex<()> = Mutex::new(());
#[derive(Serialize, Default)]
pub(crate) struct Row {
    manual: bool,
    id: String,
    installed: String,
    latest: String,
    channel: String,
    status: String,
    actions: Vec<String>,
    notes: String,
    project: String,
}
#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}
pub(crate) fn version(tag: &str) -> Option<Version> {
    let v = tag.strip_prefix('v').unwrap_or(tag);
    let n = v.split(['-', '+']).next()?;
    if n.matches('.').count() == 1 {
        return Version::parse(&format!("{n}.0{}", &v[n.len()..])).ok();
    }
    Version::parse(v).ok()
}
fn channel(v: &Version) -> &'static str {
    if v.pre.is_empty() {
        return "stable";
    }
    match v.pre.split('.').next() {
        Some("alpha") => "alpha",
        Some("beta") => "beta",
        Some("rc") => "rc",
        _ => "other",
    }
}
fn get(url: &str, size: u64, progress: Option<&Channel<String>>, launcher: Option<&Launcher>) -> Result<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("StG-Engine-component-check")
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(if progress.is_some() {
            90
        } else {
            16
        }))
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() < 5
                && a.url().scheme() == "https"
                && a.url().port_or_known_default() == Some(443)
                && matches!(
                    a.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                            | "api.github.com"
                    )
                )
            {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()?;
    let mut response = client.get(url).send().map_err(|e| e.without_url())?;
    ensure!(
        response.status().is_success(),
        "GitHub returned {}. Check network, access or rate limit before retrying.",
        response.status()
    );
    let mut bytes = Vec::new();
    let mut buf = [0u8; 65536];
    let mut prev = 0;
    loop {
        if progress.is_some() {
            ensure!(!launcher.is_some_and(|s| s.runner.busy()), "Transfer stopped for gameplay. Retry after closing the game.");
            cancelled()?
        }
        let n = response.read(&mut buf).context("Interrupted download")?;
        if n == 0 {
            break;
        }
        ensure!(
            bytes.len() + n <= size as usize,
            "Package exceeds size limit"
        );
        bytes.extend_from_slice(&buf[..n]);
        let percent = bytes.len() as u64 * 100 / size;
        if percent >= prev + 3 {
            prev = percent;
            if let Some(ch) = progress {
                let _ = ch.send(format!("Downloading {percent}%"));
            }
        }
    }
    Ok(bytes)
}
fn discover(repo: &str) -> Result<(Version, String)> {
    let releases: Vec<Release> = serde_json::from_slice(&get(
        &format!("https://api.github.com/repos/{repo}/releases?per_page=10"),
        4 << 20,
        None,
        None,
    )?)?;
    let (v, r) = releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| version(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, r)| match channel(v) {
            "stable" => !r.prerelease,
            "alpha" => repo == K,
            _ => false,
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0))
        .context("No supported GitHub release found")?;
    let name = if repo == K {
        format!("Kerosene-{v}-larp.zip")
    } else {
        format!("VISE-Runner-Bundle-{v}-windows-x64.zip")
    };
    let asset = r
        .assets
        .iter()
        .find(|a| a.name == name)
        .context("No matching official Windows runtime asset")?;
    let tag = v.to_string();
    let reviewed = if repo == K && tag == CURRENT {
        Some((SIZE, ARCHIVE))
    } else if repo == V && tag == vise::VERSION {
        Some((vise::SIZE, vise::ARCHIVE))
    } else {
        None
    };
    if let Some((size, archive)) = reviewed {
        ensure!(
            asset.size == size
                && asset
                    .digest
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&format!("sha256:{archive}"))),
            "Release asset changed. Verification blocked."
        );
    }
    Ok((
        v,
        format!("https://github.com/{repo}/releases/tag/{}", r.tag_name),
    ))
}
fn root() -> Result<PathBuf> {
    let root = std::env::current_exe()?
        .parent()
        .context("Missing application path")?
        .to_owned();
    ensure!(mods::check_dir(&root)?, "Invalid application path");
    Ok(root)
}
fn row(root: &Path, repo: &str, online: bool) -> Row {
    let k = repo == K;
    let mut r = Row {
        id: if k { "kerosene" } else { "vise" }.into(),
        project: format!("https://github.com/{repo}"),
        channel: if k { "stable + alpha" } else { "stable" }.into(),
        ..Default::default()
    };
    if online {
        match discover(repo) {
            Ok((v, notes)) => {
                r.latest = v.to_string();
                r.channel = channel(&v).into();
                r.notes = notes
            }
            Err(e) => r.status = format!("Check failed ({e}). "),
        }
    } else {
        r.status = "Online check required. ".into()
    }
    if !k {
        let core = root.join("vise_core.dll");
        r.installed = if mods::matches_pin(&core, vise::CORE)
            && mods::proxy(root).is_ok_and(|p| mods::matches_pin(&p, vise::PROXY)) {
            vise::VERSION
        } else if mods::matches_pin(&core, mods::CORE) {
            "0.7.1"
        } else if core.exists() {
            "Unknown"
        } else {
            "Missing"
        }
        .into();
        r.status.push_str(if r.installed == vise::VERSION {
            "The reviewed VISE 0.9.7 core and proxy are installed."
        } else if r.latest.is_empty() {
            "The installed VISE foundation is retained. Check official releases for package status."
        } else {
            "Update unavailable. This release has no verified compatible Windows foundation package in StG. See Release notes."
        });
        if r.latest == vise::VERSION && r.installed != vise::VERSION {
            match vise::ready(root) {
                Ok(()) => {
                    r.actions.push("update".into());
                    r.status = "Update VISE while keeping standalone ViceHook and existing mod settings.".into();
                }
                Err(e) => r.status = format!("Update blocked. {e}"),
            }
        }
        return r;
    }
    if let Err(e) = managed::inventory(root, &mut r) {
        r.actions.clear();
        r.status.push_str(&format!("Blocked. {e}"))
    }
    r
}
#[tauri::command]
pub(crate) async fn provider_check(online: bool) -> Reply<Vec<Row>> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply(root().map(|root| vec![row(&root, K, online), row(&root, V, online)]))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) fn provider_cancel() {
    CANCEL.store(true, Ordering::Release)
}
fn cancelled() -> Result<()> {
    ensure!(!CANCEL.load(Ordering::Acquire), "Download cancelled");
    Ok(())
}
fn space(gb: f64) -> Result<()> {
    ensure!(gb >= 0.15, "At least 154 MiB of free space required");
    Ok(())
}
fn package(bytes: Vec<u8>) -> Result<zip::ZipArchive<Cursor<Vec<u8>>>> {
    ensure!(
        bytes.len() as u64 == SIZE && format!("{:X}", Sha256::digest(&bytes)) == ARCHIVE,
        "Wrong archive size or SHA-256"
    );
    let z = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        z.len() == 267
            && z.file_names().all(|n| !n.contains([':', '\\'])
                && !n.starts_with('/')
                && !n.split('/').any(|p| p == ".." || p == ".")),
        "Unexpected archive layout"
    );
    Ok(z)
}
#[tauri::command]
pub(crate) async fn provider_apply(
    app: tauri::AppHandle,
    id: String,
    action: String,
    version: String,
    progress: Channel<String>,
) -> Reply<String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply(apply(&app, id, action, version, progress))
    })
    .await
    .map_err(|e| e.to_string())?
}
fn apply(
    app: &tauri::AppHandle,
    id: String,
    action: String,
    version: String,
    progress: Channel<String>,
) -> Result<String> {
    let _run = RUN
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another component operation is active"))?;
    CANCEL.store(false, Ordering::Release);
    let root = root()?;
    let state = app.state::<Launcher>();
    if id == "vise" {
        ensure!(action == "update" && version == vise::VERSION, "Refresh VISE release details");
        ensure!(!state.runner.busy(), "Stop gameplay before updating");
        vise::ready(&root)?;
        let local = root.join(format!("{}.zip", vise::NAME));
        let bytes = if let Some(meta) = mods::metadata(&local)? {
            ensure!(meta.is_file() && meta.len() == vise::SIZE, "Unexpected local VISE archive");
            fs::read(local)?
        } else {
            ensure!(discover(V)?.0.to_string() == vise::VERSION, "Release changed. Refresh first.");
            get(&format!("https://github.com/{V}/releases/download/v{version}/{}.zip", vise::NAME),
                vise::SIZE, Some(&progress), Some(&state))?
        };
        let entries = vise::package(bytes)?;
        cancelled()?;
        let _guard = crate::updater::begin_file_transaction()?;
        let _installation = crate::instance::lock_install(&root)?;
        return crate::change_mod(&state, || {
            let cfg = Config::read_saved(&state.base)?.context("Save your game settings first")?;
            ensure!(cfg.paths.larp_exe == root.join("stg-engine.exe"), "Select the paired local StG core first");
            vise::install(&root, entries)
        })
            .map_err(anyhow::Error::msg);
    }
    ensure!(id == "kerosene", "This component requires security review");
    // Keep network waits out of installation, gameplay and settings locks.
    // Recheck local ownership and dependencies inside the transaction.
    let mut download = if matches!(action.as_str(), "install" | "repair" | "update" | "auto_update") {
        ensure!(!state.runner.busy(), "Stop gameplay before updating");
        ensure!(version == CURRENT, "Refresh release details");
        let _ = progress.send("Checking official LARP release".into());
        ensure!(discover(K)?.0.to_string() == CURRENT, "Release changed. Refresh first.");
        cancelled()?;
        ensure!(!state.runner.busy(), "Retry after closing the game");
        let bytes = get(
            &format!("https://github.com/{K}/releases/download/v{CURRENT}/Kerosene-{CURRENT}-larp.zip"),
            SIZE, Some(&progress), Some(&state),
        )?;
        let _ = progress.send("Verifying archive and staging files".into());
        Some(package(bytes)?)
    } else { None };
    let _guard = crate::updater::begin_file_transaction()?;
    let _installation = crate::instance::lock_install(&root)?;
    crate::change_mod(&state, || {
        let cfg = Config::read_saved(&state.base)?.context("Save your game settings first")?;
        let mut r = Row {
            latest: version.clone(),
            ..Default::default()
        };
        managed::inventory(&root, &mut r)?;
        let action = if action == "auto_update" {
            ensure!(!r.manual && r.installed == "0.14.2-alpha", "Automatic update requires an enabled managed alpha installation");
            "update".to_string()
        } else { action };
        ensure!(
            r.actions.contains(&action),
            "Component changed or action blocked. Refresh Updates. {}",
            r.status
        );
        if action == "rollback" {
            managed::recover(&root)?;
            return Ok("Recovered interrupted operation".to_string());
        }
        if action == "disable" || action == "enable" {
            managed::toggle(&root, action == "enable")?;
            return Ok("Component state changed".into());
        }
        if action == "remove" {
            managed::remove(&root)?;
            return Ok("Removed managed installation and restored any previous files".into());
        }
        ensure!(version == CURRENT, "Refresh release details");
        ensure!(
            cfg.paths.larp_exe == root.join("stg-engine.exe"),
            "Select the paired local StG core first"
        );
        let list = mods::list(&cfg);
        ensure!(
            list.folders
                .iter()
                .all(|f| !f.exists || f.path == root.join("mods"))
                && !list.mods.iter().any(|m| m.conflict || m.shadowed),
            "Resolve custom mod paths or conflicts first"
        );
        space(
            crate::platform::checks::free_gb(&root).context("Cannot check available disk space")?,
        )?;
        let mut z = download.take().context("Unsupported action")?;
        managed::install(&root, &mut z, &action, Some(&progress), false)?;
        Ok("Verified Kerosene installation. Gameplay compatibility needs testing.".into())
    })
    .map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releases() {
        assert_eq!(version("v13.5").unwrap().to_string(), "13.5.0");
        assert!(version("0.13.5") < version("v0.14.2-alpha"));
        assert_eq!(channel(&version("v0.9.0-rc.3").unwrap()), "rc");
        assert_eq!(channel(&version("v0.9.5").unwrap()), "stable");
        assert!(space(0.01).is_err());
        assert!(package(vec![0; SIZE as usize]).is_err());
    }
    #[test]
    #[ignore = "Set STG_TEST_KEROSENE to the reviewed LARP ZIP"]
    fn real_package() -> Result<()> {
        let path = PathBuf::from(std::env::var_os("STG_TEST_KEROSENE").unwrap());
        let mut z = package(if std::env::var_os("STG_TEST_LIVE_KEROSENE").is_some() {
            ensure!(discover(K)?.0.to_string() == CURRENT, "New release");
            get(
                &format!(
                    "https://github.com/{K}/releases/download/v{CURRENT}/Kerosene-{CURRENT}-larp.zip"
                ),
                SIZE,
                None,
                None,
            )?
        } else {
            fs::read(&path)?
        })?;
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let cfg = root.join("mods/Kerosene/settings.ini");
        fs::create_dir_all(cfg.parent().unwrap())?;
        fs::write(&cfg, "keep")?;
        assert!(managed::guard(root).is_err());
        managed::install(root, &mut z, "install", None, false)?;
        managed::toggle(root, false)?;
        let asi = root.join("mods/Kerosene.asi");
        let off = asi.with_extension("asi.disabled");
        assert!(off.exists());
        mods::rename_new(&off, &asi)?;
        fs::remove_file(&asi)?;
        managed::install(root, &mut z, "repair", None, false)?;
        managed::remove(root)?;
        assert!(!asi.exists());
        assert_eq!(fs::read_to_string(&cfg)?, "keep");
        let historical = path.parent().unwrap().parent().unwrap().join("providers8d");
        let old = historical.join("Kerosene-0.13.5-alpha-larp.zip");
        let data = fs::read(old)?;
        ensure!(
            format!("{:X}", Sha256::digest(&data))
                == "4B45EC4AFCD5E666E7FAFE6F1897EC344801C5C8EBD1540F3AF5F7274AA3D30E",
            "old zip"
        );
        let mut old = zip::ZipArchive::new(Cursor::new(data))?;
        for n in [
            "mods/Kerosene.asi",
            "mods/ViceHook.dll",
            "mods/Kerosene/items.txt",
        ] {
            let mut b = vec![];
            old.by_name(n)?.read_to_end(&mut b)?;
            fs::write(root.join(n), b)?;
        }
        let prev = fs::read(&asi)?;
        managed::guard(root)?;
        assert!(managed::install(root, &mut z, "update", None, true).is_err());
        managed::recover(root)?;
        assert_eq!(prev, fs::read(&asi)?);
        managed::install(root, &mut z, "update", None, false)?;
        managed::toggle(root, false)?;
        managed::toggle(root, true)?;
        managed::remove(root)?;
        assert_eq!(prev, fs::read(&asi)?);
        // Recreate a dev.9 adoption with a parked manual original.
        let state = root.join(".stg-kerosene");
        mods::rename_new(&asi, &state.join("0.original"))?;
        let mut earlier = zip::ZipArchive::new(Cursor::new(fs::read(historical.join("Kerosene-0.14.2-alpha-larp.zip"))?))?;
        let mut intermediate = vec![];
        earlier.by_name("mods/Kerosene.asi")?.read_to_end(&mut intermediate)?;
        fs::write(&asi, &intermediate)?;
        fs::write(state.join("owned.json"), br#"{"owned":{"0":true}}"#)?;
        let inventory = || -> Result<Row> {
            let mut r = Row {latest: CURRENT.into(), ..Default::default()};
            managed::inventory(root, &mut r)?;
            Ok(r)
        };
        assert!(!inventory()?.manual && inventory()?.actions.contains(&"update".into()));
        managed::toggle(root, false)?;
        assert!(!inventory()?.actions.contains(&"update".into()));
        managed::toggle(root, true)?;
        assert!(managed::install(root, &mut z, "update", None, true).is_err());
        managed::recover(root)?;
        assert_eq!(intermediate, fs::read(&asi)?);
        managed::install(root, &mut z, "update", None, false)?;
        assert_eq!(inventory()?.installed, CURRENT);
        managed::remove(root)?;
        assert_eq!(prev, fs::read(&asi)?);
        assert_eq!(fs::read_to_string(&cfg)?, "keep");
        Ok(())
    }
}
