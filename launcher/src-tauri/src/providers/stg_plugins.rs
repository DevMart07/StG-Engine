//! StG releases are reviewed by version and exact digest. GitHub metadata alone
//! cannot grant permission to replace a DLL, script or recorder component.
use super::*;

const RPC: &str = "rpc";
const PRIOR_RPC: &str = "B42758615C97BFAF7E3F3A76CA23CB4C73CBC0FEDE89AF8DAB19EA335961B460";
const PERF: &str = "recording";
const HELPER: &str = "diagnostics/Start-SessionCapture.ps1";
const PRIOR_HELPER: &str = "36E5580E14D571119AEFC9C58BA4DDEF3B84E27269B88ED7FECE3D10FF8C0227";
const REC: &str = "Vise_Performance_Diagnostics.asi";

struct Plugin {
    id: &'static str,
    repo: &'static str,
    version: &'static str,
    asset: &'static str,
    size: u64,
    sha: &'static str,
    files: &'static str,
}

const PRESENCE: Plugin = Plugin {
    id: RPC,
    repo: "DevMart07/STGZ-VISE-Rich-Presence",
    version: "0.4.1",
    asset: "STGZ-VISE-Rich-Presence-v0.4.1-windows-x64.zip",
    size: 55284,
    sha: "917623DCD1D898D07DFCBF73B0C503F741F791473678B0386C6BF90DA1D63BAC",
    files: include_str!("presence.sha256"),
};

const PERFORMANCE: Plugin = Plugin {
    id: PERF,
    repo: "DevMart07/VISE-Performance",
    version: "0.3.0",
    asset: "VISE-Performance-v0.3.0-windows-x64.zip",
    size: 808246,
    sha: "AE7FCBEAF158FF2CDFDCBACB0DCD342E500ED6E2A6911075253B5B67EAF80C97",
    files: include_str!("performance.sha256"),
};

fn members(plugin: &Plugin) -> impl Iterator<Item = (&'static str, &'static str)> {
    plugin
        .files
        .lines()
        .map(|line| line.split_once("  ").expect("compiled member pin"))
}

pub(super) fn verified_version(file: &Path, recorder: bool) -> Option<&'static str> {
    if !recorder && mods::matches_pin(file, PRIOR_RPC) {
        return Some("0.4.0");
    }
    let plugin = if recorder { &PERFORMANCE } else { &PRESENCE };
    members(plugin).find(|(_, name)| name.ends_with(".asi"))
        .filter(|(pin, _)| mods::matches_pin(file, pin))
        .map(|_| plugin.version)
}

fn release(plugin: &Plugin, releases: Vec<Release>) -> Result<Version> {
    let (version, release) = find_release(releases, plugin.repo, None)?;
    if version.to_string() != plugin.version {
        return Ok(version);
    }
    ensure!(
        release.tag_name == format!("v{}", plugin.version),
        "Unexpected release tag"
    );
    let mut matching = release
        .assets
        .iter()
        .filter(|asset| asset.name == plugin.asset);
    let asset = matching
        .next()
        .context("Missing reviewed Windows x64 archive")?;
    ensure!(
        matching.next().is_none()
            && asset.size == plugin.size
            && asset
                .digest
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&format!("sha256:{}", plugin.sha))),
        "Official archive size or SHA-256 differs from the reviewed build"
    );
    Ok(version)
}

fn official(plugin: &Plugin) -> Result<Version> {
    let data = get(
        &format!(
            "https://api.github.com/repos/{}/releases?per_page=10",
            plugin.repo
        ),
        4 << 20,
    )?;
    release(plugin, serde_json::from_slice(&data)?)
}

fn unpack(plugin: &Plugin, bytes: Vec<u8>) -> Result<Vec<(&'static str, Vec<u8>)>> {
    ensure!(
        bytes.len() as u64 == plugin.size && format!("{:X}", Sha256::digest(&bytes)) == plugin.sha,
        "Unverified component archive"
    );
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        zip.len() == members(plugin).count() + 1,
        "Unexpected archive member count"
    );
    let mut files = Vec::new();
    for (sha, name) in members(plugin) {
        let entry = zip.by_name(name)?;
        ensure!(
            entry.is_file() && entry.size() <= 32 << 20,
            "Invalid release member {name}"
        );
        let mut data = Vec::new();
        entry.take(32 << 20).read_to_end(&mut data)?;
        ensure!(
            format!("{:X}", Sha256::digest(&data)) == sha,
            "Changed release member {name}"
        );
        if name.starts_with("plugins/")
            || name.starts_with("diagnostics/")
            || name == "licenses/PresentMon.txt"
        {
            files.push((name, data));
        }
    }
    Ok(files)
}

#[derive(Debug, PartialEq)]
enum Installed {
    Missing,
    Current,
    Previous,
    Incomplete,
}

fn inspect(root: &Path, plugin: &Plugin) -> Result<Installed> {
    let folder = root.join("plugins");
    mods::check_dir(root)?;
    for dir in [
        &folder,
        &root.join("mods"),
        &root.join("diagnostics"),
        &root.join("diagnostics/tools"),
        &root.join("licenses"),
    ] {
        mods::check_dir(dir)?;
    }
    let file = if plugin.id == RPC {
        "Vise_RPC_V2.asi"
    } else {
        REC
    };
    for dir in [root.to_owned(), root.join("mods"), folder.clone()] {
        if dir != folder {
            ensure!(
                mods::metadata(&dir.join(file))?.is_none(),
                "Resolve the extra {file} before updating"
            );
        }
        for suffix in [".disabled", ".off", ".stg-off"] {
            if dir == folder && plugin.id == PERF && suffix == ".stg-off" {
                continue;
            }
            ensure!(
                mods::metadata(&dir.join(format!("{file}{suffix}")))?.is_none(),
                "Preserving a disabled or duplicate plugin"
            );
        }
        mods::check_dir(&dir.join(".disabled"))?;
        ensure!(
            mods::metadata(&dir.join(".disabled").join(file))?.is_none(),
            "Preserving disabled plugin"
        );
    }
    let active = folder.join(file);
    let parked = folder.join(format!("{file}.stg-off"));
    let enabled = mods::metadata(&active)?.is_some();
    let disabled = mods::metadata(&parked)?.is_some();
    ensure!(!(enabled && disabled), "Duplicate recorder");
    if plugin.id == RPC {
        if !enabled {
            return Ok(Installed::Missing);
        }
        if mods::matches_pin(&active, PRIOR_RPC) {
            return Ok(Installed::Previous);
        }
        ensure!(
            mods::matches_pin(
                &active,
                members(plugin)
                    .find(|(_, n)| n.ends_with(".asi"))
                    .unwrap()
                    .0
            ),
            "Unrecognized RPC binary. Your existing plugin was preserved."
        );
        return Ok(Installed::Current);
    }
    let expected = members(plugin)
        .find(|(_, name)| name.ends_with(REC))
        .unwrap()
        .0;
    if enabled || disabled {
        ensure!(
            mods::matches_pin(if enabled { &active } else { &parked }, expected),
            "Unrecognized installed recorder"
        );
    }
    let mut missing = !enabled && !disabled;
    let mut previous = false;
    let mut found = enabled || disabled;
    for (sha, name) in members(plugin) {
        if !name.starts_with("diagnostics/") && name != "licenses/PresentMon.txt" {
            continue;
        }
        let path = root.join(name);
        if mods::metadata(&path)?.is_none() {
            missing = true;
            continue;
        }
        found = true;
        if name == HELPER && mods::matches_pin(&path, PRIOR_HELPER) {
            previous = true;
            continue;
        }
        ensure!(
            mods::matches_pin(&path, sha),
            "Unrecognized recorder component {name}. Repair using a matching installer."
        );
    }
    if !found {
        return Ok(Installed::Missing);
    }
    if missing {
        return Ok(Installed::Incomplete);
    }
    Ok(if previous {
        Installed::Previous
    } else {
        Installed::Current
    })
}

fn foundation(root: &Path) -> Result<()> {
    ensure!(
        mods::vise_config(root)?.plugins == root.join("plugins"),
        "Use the managed VISE plugin folder"
    );
    ensure!(
        mods::proxy(root)? == root.join("xinput1_4.dll"),
        "Enable VISE first"
    );
    vise::recorder_foundation(root)?;
    const FOUNDATIONS: [(&str, &str); 2] = [
        (
            "EF2056659FEAB5996BB1C9841CC847735BAA4422E0E71F9A4D4E041B7D3DF818",
            "35D8B07A2C3988A7C90058E85D6E73F832BAA1CFC1848C6C02FDF75596CC400F",
        ),
        (
            "A6651556D28A47E885C646D39A0126F80BF26DF468030CBD034B14EC56A455A9",
            "F8A26120AE1C9B181015F38B3100DB9C3CAEF97576C24A3360761A4E44A3A9E6",
        ),
    ];
    ensure!(
        FOUNDATIONS.iter().any(|(core, proxy)| mods::matches_pin(&root.join("vise_core.dll"), core)
            && mods::matches_pin(&root.join("xinput1_4.dll"), proxy)),
        "This plugin package requires a reviewed VISE 1.2.1 or 1.2.2 core and proxy"
    );
    Ok(())
}

pub(super) fn inventory(root: &Path, online: bool, rpc: bool) -> Row {
    let plugin = if rpc { &PRESENCE } else { &PERFORMANCE };
    let mut row = Row {
        id: plugin.id.into(),
        project: format!("https://github.com/{}", plugin.repo),
        channel: "stable".into(),
        ..Default::default()
    };
    let installed = match inspect(root, plugin) {
        Ok(value) => value,
        Err(e) => {
            row.status = e.to_string();
            return row;
        }
    };
    row.installed = match installed {
        Installed::Current => plugin.version,
        Installed::Previous if rpc => "0.4.0",
        Installed::Previous => "0.3.0 (previous helper)",
        Installed::Incomplete => "Incomplete",
        Installed::Missing => "Missing",
    }
    .into();
    row.status = if rpc {
        "Discord application ID required for activity."
    } else if matches!(installed, Installed::Current | Installed::Previous) {
        if mods::metadata(&root.join("plugins").join(format!("{REC}.stg-off"))).is_ok_and(|entry| entry.is_some()) {
            "Installed · disabled. Enable Performance Recording in Tools."
        } else {
            "Installed · plugin active. Manage recording in Tools."
        }
    } else {
        "Recording is optional. Install or repair the plugin before enabling it in Tools."
    }
    .into();
    if !online {
        return row;
    }
    let latest = match official(plugin) {
        Ok(v) => v.to_string(),
        Err(e) => {
            row.status.push_str(&format!(" Release check failed. {e}"));
            return row;
        }
    };
    row.latest = latest.clone();
    row.notes = format!("https://github.com/{}/releases/tag/v{latest}", plugin.repo);
    if latest != plugin.version {
        row.status =
            "A different release is available. Use a matching reviewed StG installer.".into();
        return row;
    }
    if let Err(e) = foundation(root) {
        row.status = e.to_string();
        return row;
    }
    match installed {
        Installed::Missing => row.actions.push("install".into()),
        Installed::Incomplete => row.actions.push("repair".into()),
        Installed::Previous => {
            row.update_version = latest;
            row.actions.push("update".into());
        }
        Installed::Current => {}
    }
    row
}

fn install(root: &Path, plugin: &Plugin, entries: Vec<(&str, Vec<u8>)>) -> Result<String> {
    let installed = inspect(root, plugin)?;
    let (replace, prior_hash) = if plugin.id == RPC {
        ("plugins/Vise_RPC_V2.asi", PRIOR_RPC)
    } else {
        (HELPER, PRIOR_HELPER)
    };
    let mut changes = Vec::new();
    let mut files = entries;
    if plugin.id == PERF {
        let active = root.join("plugins").join(REC);
        let parked = root.join("plugins").join(format!("{REC}.stg-off"));
        let data = files
            .iter()
            .find(|(name, _)| name.ends_with(REC))
            .context("Missing recorder")?
            .1
            .clone();
        let hash = format!("{:X}", Sha256::digest(&data));
        if mods::metadata(&active)?.is_some() || mods::metadata(&parked)?.is_some() {
            ensure!(
                mods::matches_pin(if active.exists() { &active } else { &parked }, &hash),
                "Unknown recorder"
            );
        } else {
            files.push(("plugins/Vise_Performance_Diagnostics.asi.stg-off", data));
        }
    }
    for (name, data) in files {
        let path = root.join(name);
        if mods::metadata(&path)?.is_some() {
            if name.ends_with("RadioStations.txt") {
                continue;
            }
            if mods::matches_pin(&path, &format!("{:X}", Sha256::digest(&data))) {
                continue;
            }
            ensure!(
                installed == Installed::Previous && name == replace && mods::matches_pin(&path, prior_hash),
                "Refusing to overwrite {name}"
            );
        }
        changes.push((path, data));
    }
    ensure!(!changes.is_empty(), "No changes needed");
    // All executable and script inputs are fully checked before staging. Only the
    // reviewed predecessor can be replaced. Install missing files before that last swap.
    changes.sort_by_key(|(path, _)| path == &root.join(replace));
    let backup = tempfile::Builder::new()
        .prefix("stg-component-")
        .tempdir_in(root)?
        .keep();
    let mut staged = Vec::new();
    for (path, data) in changes {
        let parent = path.parent().context("Missing component directory")?;
        mods::create_dir(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        ensure!(
            mods::matches_pin(temp.path(), &format!("{:X}", Sha256::digest(&data))),
            "Staging verification failed"
        );
        let previous = if path.exists() {
            let item = backup.join(path.file_name().context("Missing component filename")?);
            fs::copy(&path, &item)?;
            ensure!(
                mods::matches_pin(&item, prior_hash),
                "Rollback verification failed"
            );
            Some(item)
        } else {
            None
        };
        staged.push((path, temp, previous));
    }
    let mut applied = Vec::new();
    let result = (|| -> Result<()> {
        for (path, temp, prior) in staged {
            cancelled()?;
            if prior.is_some() {
                ensure!(
                    mods::matches_pin(&path, prior_hash),
                    "Component changed before install"
                );
                temp.persist(&path)?;
            } else {
                temp.persist_noclobber(&path)?;
            }
            applied.push((path, prior));
        }
        ensure!(
            inspect(root, plugin)? == Installed::Current,
            "Installed component verification failed"
        );
        Ok(())
    })();
    if let Err(error) = result {
        for (i, (path, prior)) in applied.into_iter().rev().enumerate() {
            if let Some(old) = prior {
                let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
                std::io::copy(&mut File::open(old)?, temp.as_file_mut())?;
                temp.persist(&path)?;
                ensure!(
                    mods::matches_pin(&path, prior_hash),
                    "Rollback verification failed"
                );
            } else {
                fs::rename(&path, backup.join(format!("reverted-{i}")))?;
            }
        }
        return Err(error.context(format!(
            "Restored previous files. Backup: {}",
            backup.display()
        )));
    }
    Ok(format!(
        "{} {} verified. Backup: {}",
        plugin.id,
        plugin.version,
        backup.display()
    ))
}

pub(super) fn apply(
    root: &Path,
    state: &Launcher,
    id: &str,
    action: &str,
    version: &str,
    progress: &Channel<String>,
) -> Result<String> {
    let plugin = if id == RPC { &PRESENCE } else { &PERFORMANCE };
    ensure!(
        version == plugin.version && !state.runner.busy(),
        "Stop gameplay and select the reviewed release"
    );
    let expected = match action {
        "install" => Installed::Missing,
        "repair" => Installed::Incomplete,
        "update" | "auto_update" => Installed::Previous,
        _ => bail!("Unsupported action"),
    };
    foundation(root)?;
    ensure!(
        inspect(root, plugin)? == expected,
        "The component state changed"
    );
    ensure!(
        official(plugin)?.to_string() == version,
        "Release changed before download"
    );
    let url = format!(
        "https://github.com/{}/releases/download/v{}/{}",
        plugin.repo, version, plugin.asset
    );
    let bytes = download(
        root,
        Package {
            url: &url,
            size: plugin.size,
            sha256: plugin.sha,
        },
        progress,
        state,
    )?;
    let entries = unpack(plugin, bytes)?;
    cancelled()?;
    let _operation = crate::updater::begin_file_transaction()?;
    let _installation = crate::instance::lock_install(root)?;
    crate::change_mod(state, || {
        foundation(root)?;
        ensure!(
            inspect(root, plugin)? == expected,
            "The component changed during download"
        );
        if id == PERF {
            let pins = option_env!("STG_RECORDER_PINS").unwrap_or("");
            for (name, data) in &entries {
                if let Some(file) = name
                    .strip_prefix("diagnostics/")
                    .filter(|f| !f.starts_with("tools/"))
                {
                    let pin = format!("{:X} {file}", Sha256::digest(data));
                    ensure!(
                        pins.split('|').any(|entry| entry == pin),
                        "This launcher needs a matching recorder package"
                    );
                }
            }
        }
        install(root, plugin, entries)
    })
    .map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn archive(plugin: &Plugin) -> Vec<u8> {
        fs::read(Path::new(&std::env::var("STG_PLUGIN_FIXTURES").unwrap()).join(plugin.asset))
            .unwrap()
    }

    #[test]
    fn release_requires_exact_asset_and_digest() {
        for plugin in [&PRESENCE, &PERFORMANCE] {
            let metadata = serde_json::json!([{"draft":false,"prerelease":false,
                "tag_name":format!("v{}",plugin.version),
                "assets":[{"name":plugin.asset,"size":plugin.size,"digest":format!("sha256:{}",plugin.sha)}]}]);
            assert_eq!(
                release(plugin, serde_json::from_value(metadata.clone()).unwrap())
                    .unwrap()
                    .to_string(),
                plugin.version
            );
            let mut bad = metadata.clone();
            bad[0]["assets"][0]["digest"] = serde_json::json!("sha256:bad");
            assert!(release(plugin, serde_json::from_value(bad).unwrap()).is_err());
            let mut duplicate = metadata.clone();
            let entry = duplicate[0]["assets"][0].clone();
            duplicate[0]["assets"].as_array_mut().unwrap().push(entry);
            assert!(release(plugin, serde_json::from_value(duplicate).unwrap()).is_err());
        }
    }

    #[test]
    fn rpc_upgrade_retains_custom_radio_and_verified_rollback() -> Result<()> {
        let Some(dir) = std::env::var_os("STG_PLUGIN_FIXTURES") else { return Ok(()) };
        let root = tempfile::tempdir()?;
        let plugins = root.path().join("plugins");
        fs::create_dir(&plugins)?;
        let rpc = plugins.join("Vise_RPC_V2.asi");
        let radio = plugins.join("Vise_RPC_V2_RadioStations.txt");
        let mut old = zip::ZipArchive::new(File::open(Path::new(&dir).join("STGZ-VISE-Rich-Presence-v0.4.0-windows-x64.zip"))?)?;
        std::io::copy(&mut old.by_name("plugins/Vise_RPC_V2.asi")?, &mut File::create(&rpc)?)?;
        fs::write(&radio, b"custom mapping")?;
        assert_eq!(inspect(root.path(), &PRESENCE)?, Installed::Previous);
        install(root.path(), &PRESENCE, unpack(&PRESENCE, archive(&PRESENCE))?)?;
        assert_eq!(inspect(root.path(), &PRESENCE)?, Installed::Current);
        assert_eq!(fs::read(&radio)?, b"custom mapping");
        assert!(fs::read_dir(root.path())?.flatten().any(|entry| mods::matches_pin(&entry.path().join("Vise_RPC_V2.asi"), PRIOR_RPC)));
        Ok(())
    }

    #[test]
    fn verified_install_and_repair_preserve_data() -> Result<()> {
        if std::env::var_os("STG_PLUGIN_FIXTURES").is_none() {
            return Ok(());
        }
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for plugin in [&PRESENCE, &PERFORMANCE] {
            let bytes = archive(plugin);
            assert!(unpack(plugin, bytes[..bytes.len() - 1].to_vec()).is_err());
            let mut damaged = bytes.clone();
            damaged[0] ^= 1;
            assert!(unpack(plugin, damaged).is_err());
            assert_eq!(inspect(root, plugin)?, Installed::Missing);
            install(root, plugin, unpack(plugin, bytes)?)?;
            assert_eq!(inspect(root, plugin)?, Installed::Current);
        }
        let settings = root.join("plugins/Vise_RPC_V2_RadioStations.txt");
        fs::write(&settings, b"custom")?;
        let rpc = root.join("plugins/Vise_RPC_V2.asi");
        fs::rename(&rpc, root.join("rpc-saved"))?;
        install(root, &PRESENCE, unpack(&PRESENCE, archive(&PRESENCE))?)?;
        assert_eq!(fs::read(&settings)?, b"custom");
        let parked = root.join("plugins/Vise_Performance_Diagnostics.asi.stg-off");
        let active = root.join("plugins/Vise_Performance_Diagnostics.asi");
        assert!(parked.is_file() && !active.exists());
        fs::copy(&parked, &active)?;
        assert!(inspect(root, &PERFORMANCE).is_err());
        fs::rename(&active, root.join("duplicate"))?;
        let helper = root.join(HELPER);
        fs::rename(&helper, root.join("missing-helper"))?;
        assert_eq!(inspect(root, &PERFORMANCE)?, Installed::Incomplete);
        install(
            root,
            &PERFORMANCE,
            unpack(&PERFORMANCE, archive(&PERFORMANCE))?,
        )?;
        fs::write(&helper, b"user file")?;
        assert!(
            install(
                root,
                &PERFORMANCE,
                unpack(&PERFORMANCE, archive(&PERFORMANCE))?
            )
            .is_err()
        );
        assert_eq!(fs::read(helper)?, b"user file");
        Ok(())
    }

    #[test]
    fn upgrades_only_the_reviewed_helper() -> Result<()> {
        let Some(dir) = std::env::var_os("STG_PLUGIN_FIXTURES") else {
            return Ok(());
        };
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        install(
            root,
            &PERFORMANCE,
            unpack(&PERFORMANCE, archive(&PERFORMANCE))?,
        )?;
        let helper = root.join(HELPER);
        fs::copy(Path::new(&dir).join("previous-helper.ps1"), &helper)?;
        assert_eq!(inspect(root, &PERFORMANCE)?, Installed::Previous);
        install(
            root,
            &PERFORMANCE,
            unpack(&PERFORMANCE, archive(&PERFORMANCE))?,
        )?;
        assert_eq!(inspect(root, &PERFORMANCE)?, Installed::Current);
        let backup = fs::read_dir(root)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path().join("Start-SessionCapture.ps1"))
            .find(|path| mods::matches_pin(path, PRIOR_HELPER))
            .context("Rollback copy missing")?;
        assert!(mods::matches_pin(&backup, PRIOR_HELPER));
        fs::copy(backup, &helper)?;
        assert_eq!(inspect(root, &PERFORMANCE)?, Installed::Previous);
        Ok(())
    }
}
