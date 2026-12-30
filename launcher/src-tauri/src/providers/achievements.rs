//! SumoNoir Achievements is a native mod. Keep user-owned or disabled copies intact.
use super::*;

pub(super) const REPO: &str = "Sumo1433/SumoNoir-Achievements";
const ID: &str = "achievements";
const VERSION: &str = "3.2.1";
const SIZE: u64 = 2662400;
const CURRENT: &str = "6C5E386FE6D20D7D93411F0E4E4FA3E1E5BE2BE3148BBF46F53E1A508E4DFD83";
const PREVIOUS: &str = "94C71B8AF22D12E646711D6F0393858861DB40CE66957F572EEABF21513E64D1";
const NAME: &str = "Achievements.dll";

pub(super) fn verified_version(file: &Path) -> Option<&'static str> {
    [(CURRENT, VERSION), (PREVIOUS, "3.2.0")].into_iter()
        .find_map(|(pin, version)| mods::matches_pin(file, pin).then_some(version))
}

fn installed(root: &Path) -> Result<Option<&'static str>> {
    let dir = root.join("mods");
    mods::check_dir(&dir)?;
    for folder in [&dir, &root.join("plugins")] {
        if folder != &dir {
            ensure!(mods::metadata(&folder.join(NAME))?.is_none(), "Resolve the duplicate in plugins first");
        }
        for suffix in [".disabled", ".off", ".stg-off"] {
            ensure!(mods::metadata(&folder.join(format!("{NAME}{suffix}")))?.is_none(),
                "The installed mod is parked or disabled. Its state was preserved.");
        }
    }
    let file = dir.join(NAME);
    if mods::metadata(&file)?.is_none() {
        return Ok(None);
    }
    if let Some(version) = verified_version(&file) { return Ok(Some(version)); }
    bail!("This copy has an unrecognized hash. Use the existing mod or review it before installing another.")
}

fn official(wanted: Option<&str>) -> Result<Version> {
    let api = format!("https://api.github.com/repos/{REPO}/releases");
    let bytes = get(&if wanted.is_some() { format!("{api}/tags/v{VERSION}") } else { format!("{api}?per_page=10") }, 4 << 20)?;
    let releases = if wanted.is_some() { vec![serde_json::from_slice(&bytes)?] } else { serde_json::from_slice(&bytes)? };
    let (version, release) = find_release(releases, REPO, wanted)?;
    if version.to_string() == VERSION {
        let asset = release.assets.iter().find(|a| a.name == NAME).context("Official DLL is missing")?;
        ensure!(asset.size == SIZE && asset.digest.as_ref()
            .is_some_and(|id| id.eq_ignore_ascii_case(&format!("sha256:{CURRENT}"))),
            "Official asset no longer matches the reviewed release");
    }
    Ok(version)
}

pub(super) fn inventory(root: &Path, online: bool) -> Row {
    let mut row = Row { id: ID.into(), project: format!("https://github.com/{REPO}"),
        channel: "stable".into(), ..Default::default() };
    match installed(root) {
        Ok(Some(value)) => {
            row.installed = value.into();
            row.status = "Verified installed DLL".into();
        }
        Ok(None) => row.status = "Available in Recommended setup".into(),
        Err(error) => row.status = error.to_string(),
    }
    if online {
        match official(None) {
            Ok(latest) => {
                row.latest = latest.to_string();
                row.notes = format!("https://github.com/{REPO}/releases/tag/v{latest}");
                if row.installed == "3.2.0" && row.latest == VERSION {
                    row.update_version = VERSION.into();
                    row.actions.push("update".into());
                }
            }
            Err(error) => row.status.push_str(&format!(". Release check failed: {error}")),
        }
    }
    row
}

pub(super) fn apply(root: &Path, state: &Launcher, action: &str, version: &str, progress: &Channel<String>) -> Result<String> {
    ensure!(version == VERSION && matches!(action, "update" | "auto_update"), "Unsupported SumoNoir action");
    ensure!(installed(root)? == Some("3.2.0") && !state.runner.busy(), "A reviewed 3.2.0 installation is required");
    official(Some(VERSION))?;
    let data = download(root, Package {
        url: &format!("https://github.com/{REPO}/releases/download/v{VERSION}/{NAME}"),
        size: SIZE, sha256: CURRENT,
    }, progress, state)?;
    cancelled()?;
    let _operation = crate::updater::begin_file_transaction()?;
    let _installation = crate::instance::lock_install(root)?;
    crate::change_mod(state, || {
        ensure!(installed(root)? == Some("3.2.0"), "Installed DLL changed during the download");
        let dir = root.join("mods");
        let active = dir.join(NAME);
        let mut backup = tempfile::Builder::new().prefix("Achievements-3.2.0-").suffix(".backup").tempfile_in(&dir)?;
        let mut old = File::open(&active)?;
        std::io::copy(&mut old, backup.as_file_mut())?;
        drop(old);
        backup.as_file().sync_all()?;
        ensure!(mods::matches_pin(backup.path(), PREVIOUS), "Could not verify the rollback copy");
        let (_, path) = backup.keep()?;
        let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
        stage.write_all(&data)?;
        stage.as_file().sync_all()?;
        ensure!(mods::matches_pin(stage.path(), CURRENT), "Staged DLL hash mismatch");
        cancelled()?;
        stage.persist(&active)?;
        Ok(format!("SumoNoir Achievements {VERSION} installed. Rollback DLL: {}", path.display()))
    }).map_err(anyhow::Error::msg)
}
