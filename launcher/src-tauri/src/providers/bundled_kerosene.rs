//! Kerosene is distributed by VISE in the bundled-loader layout.
use super::*;

const ACTIVE: &str = "plugins/Kerosene.asi";
const PARKED: &str = "plugins/Kerosene.asi.disabled";
const PREVIOUS: &str = "B494E73BE65BECAD41958E3625811750ADDAA68816007E312DCA3C85BFA19B99";
const CURRENT: &str = "6DAA7D6BBDC27DEFFC791898D262D6F075C9F659A11D296479FCC9CB03754D95";
pub(super) const VERSIONS: [(&str, &str); 2] = [(PREVIOUS, "0.14.5-alpha"), (CURRENT, "0.15.0-alpha")];
const HOOK: &str = "269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54";
const TARGET: &str = "1.2.1";
pub(super) const VISE_122_RUNNER: &str = "06f92c6684e45f3eb51930889db33a2e8033fbecb0dd18bd5c2ab4086c249cdd";
pub(super) const VISE_122_HOOK: &str = "2A006C2FB1532A7D496FD7C6753493864BA6A39E03C024C3022D40CC6000497A";

fn verified_runner(release: &OfficialVise, runner: &[u8]) -> Result<()> {
    ensure!(
        runner.len() as u64 == release.size
            && format!("{:x}", Sha256::digest(runner)).eq_ignore_ascii_case(&release.digest),
        "VISE runner verification failed"
    );
    Ok(())
}

fn bundled_slot(root: &Path) -> Result<Option<&'static str>> {
    mods::check_dir(&root.join("plugins"))?;
    mods::check_dir(&root.join("plugins/.disabled"))?;
    let candidates = [ACTIVE, PARKED, "plugins/.disabled/Kerosene.asi", "plugins/Kerosene.asi.off"];
    let mut slot = None;
    for name in candidates {
        if let Some(meta) = mods::metadata(&root.join(name))? {
            ensure!(meta.is_file() && slot.is_none(), "Resolve duplicate bundled Kerosene files");
            slot = Some(name);
        }
    }
    if slot.is_some() {
        for name in ["mods/Kerosene.asi", "mods/Kerosene.asi.disabled", "mods/Kerosene.asi.off",
            "mods/ViceHook.dll", "mods/ViceHook.dll.disabled", "mods/ViceHook.dll.off"] {
            ensure!(mods::metadata(&root.join(name))?.is_none(), "Conflicting loader or plug-in: {name}");
        }
    }
    Ok(slot)
}

pub(super) fn available(root: &Path) -> Result<bool> {
    Ok(bundled_slot(root)?.is_some_and(|slot| mods::matches_pin(&root.join(slot), PREVIOUS))
        && vise::modern_ready(root)? == TARGET && mods::matches_pin(&root.join("ViceHook.dll"), HOOK))
}

pub(super) fn transition(root: &Path, release: &OfficialVise, runner: &[u8]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let Some(slot) = bundled_slot(root)? else { return Ok(Vec::new()); };
    let active = root.join(slot);
    let already_current = mods::matches_pin(&active, CURRENT);
    ensure!(already_current || mods::matches_pin(&active, PREVIOUS),
        "The installed Kerosene file is unmanaged or modified. Keep the current VISE foundation until this installation is reviewed.");
    let expected_hook = match release.version.as_str() {
        TARGET => HOOK,
        "1.2.2" if release.digest.eq_ignore_ascii_case(VISE_122_RUNNER) => VISE_122_HOOK,
        _ => bail!("VISE {} has no reviewed ViceHook bundle for the installed Kerosene. Keep the current VISE version until this combination is reviewed.", release.version),
    };
    verified_runner(release, runner)?;
    ensure!(mods::metadata(&root.join("ViceHook.dll"))?.is_some(),
        "Kerosene requires the bundled ViceHook bridge. Restore the managed bridge before updating VISE.");
    let mut zip = zip::ZipArchive::new(Cursor::new(runner))?;
    let hook = vise::package_member(&mut zip, &format!("{}/ViceHook.dll", release.stem), 16 << 20)?;
    ensure!(format!("{:X}", Sha256::digest(&hook)) == expected_hook,
        "VISE's bundled ViceHook differs from the reviewed Kerosene bridge");
    if already_current {
        return Ok(Vec::new());
    }
    let packed = vise::package_member(&mut zip, &format!("{}/optional/kerosene.zip", release.stem), 16 << 20)?;

    let mut archive = zip::ZipArchive::new(Cursor::new(packed))?;
    ensure!(archive.len() <= 300, "Unexpected Kerosene package size");
    let allowed: std::collections::BTreeMap<_, _> = include_str!("../../../../scripts/stg-setup-previous-vise.sha256")
        .lines().filter_map(|line| line.split_once(' '))
        .map(|(hash, path)| (path.replace('\\', "/"), hash)).collect();
    let mut entries = Vec::new();
    let mut unique = std::collections::HashSet::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        let name = file.name();
        ensure!(file.enclosed_name().is_some() && !name.contains(['\\', ':', '\0'])
            && file.unix_mode().is_none_or(|mode| mode & 0o170000 != 0o120000),
            "Unsafe bundled Kerosene member");
        if !file.is_file() { continue; }
        let path = if name == "mods/Kerosene.asi" {
            slot.into()
        } else if name == "licenses/Kerosene-LICENSE.txt" {
            "plugins/Kerosene/licenses/Kerosene-LICENSE.txt".into()
        } else if let Some(relative) = name.strip_prefix("mods/Kerosene/") {
            ensure!(relative.split('/').all(|part| !part.is_empty() && !part.starts_with('.')
                && !part.ends_with(['.', ' ']) && part != "updater")
                && relative.rsplit_once('.').is_some_and(|(_, ext)| ["ini","txt","png","json","md",
                    "ttf","otf","wav","webp","jpg","dds","cfg","xml"].contains(&ext)),
                "Unreviewed bundled Kerosene file: {name}");
            format!("plugins/Kerosene/{relative}")
        } else {
            bail!("Unreviewed bundled Kerosene file: {name}");
        };
        ensure!(unique.insert(path.to_ascii_lowercase()) && file.size() <= 16 << 20, "Invalid Kerosene entry: {name}");
        let size = file.size();
        let mut bytes = Vec::new();
        file.take((16 << 20) + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == size, "Incomplete Kerosene archive member");
        let digest = format!("{:X}", Sha256::digest(&bytes));
        let dest = root.join(&path);
        if path == slot {
            ensure!(digest == CURRENT, "Bundled Kerosene differs from the official reviewed binary");
        } else if mods::metadata(&dest)?.is_some() && !mods::matches_pin(&dest, &digest) {
            let previous = allowed.get(&path).context("Existing user file blocks Kerosene update")?;
            ensure!(mods::matches_pin(&dest, previous), "Changed Kerosene file was preserved: {path}");
        }
        entries.push((PathBuf::from(path), bytes));
    }
    ensure!(entries.iter().any(|(path, _)| path == Path::new(slot)), "Missing bundled Kerosene binary");
    Ok(entries)
}

pub(super) fn apply(root: &Path, release: &OfficialVise, bytes: &[u8]) -> Result<String> {
    ensure!(available(root)?, "Install the reviewed VISE 1.2.1 foundation before updating bundled Kerosene");
    let entries = transition(root, release, bytes)?;
    ensure!(!entries.is_empty(), "Bundled Kerosene is already current");
    let backup = crate::updater::replace_components(root, &entries, || {
        ensure!(bundled_slot(root)?.is_some_and(|slot| mods::matches_pin(&root.join(slot), CURRENT)),
            "Could not verify the installed Kerosene binary");
        Ok(())
    })?;
    Ok(format!("Bundled Kerosene 0.15.0-alpha installed. Rollback files: {}", backup.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    #[test]
    #[ignore = "Supply a reviewed prior installation and the official VISE 1.2.1 archive"]
    fn official_bundled_update_preserves_files_and_rejects_modified_members() -> Result<()> {
        let baseline = PathBuf::from(std::env::var_os("STG_BUNDLE_PRIOR").context("Missing prior fixture")?);
        let archive = PathBuf::from(std::env::var_os("STG_BUNDLE_TARGET").context("Missing target fixture")?);
        let bytes = fs::read(archive)?;
        let release = OfficialVise {
            version: "1.2.1".into(),
            stem: "VISE-Runner-Bundle-1.2.1-windows-x64".into(),
            size: 19389362,
            digest: "b874dc72a866b4664751e998f58dc87a9cf3fdd95afe233f6984e1f7f20348aa".into(),
        };
        let sandbox = tempfile::tempdir()?;
        let root = sandbox.path();
        fs::create_dir_all(root.join("plugins/Kerosene"))?;
        for file in [ACTIVE, "plugins/Kerosene/banner.png", "plugins/vise-mnk.asi", "plugins/vise-vfs.asi"] {
            fs::copy(baseline.join(file), root.join(file))?;
        }
        fs::create_dir(root.join("profiles"))?;
        for file in ["vise_core.dll", "xinput1_4.dll", "ViceHook.dll", "vise-bundle.json",
            ".stg-vise-managed.json", "profiles/1.0.2.1.json", "profiles/natives.1.0.2.1.json"]
        {
            fs::copy(baseline.join(file), root.join(file))?;
        }
        fs::write(root.join("plugins/user.keep"), b"custom")?;
        assert!(mods::matches_pin(&root.join(ACTIVE), PREVIOUS));
        let bad = root.join("plugins/Kerosene/banner.png");
        let previous = fs::read(&bad)?;
        fs::write(&bad, b"user change")?;
        assert!(vise::modern_plan(root, &release, bytes.clone(), vise::RunnerChange::Update).is_err());
        assert_eq!(fs::read(&bad)?, b"user change");
        assert!(mods::matches_pin(&root.join(ACTIVE), PREVIOUS));
        fs::write(&bad, previous)?;
        let (expected, plan) = vise::modern_plan(root, &release, bytes, vise::RunnerChange::Update)?;
        let result = vise::modern_install(root, &release, expected, plan, vise::RunnerChange::Update)?;
        assert!(result.contains("Kerosene updated together"), "{result}");
        assert_eq!(vise::modern_ready(root)?, "1.2.1");
        assert!(mods::matches_pin(&root.join(ACTIVE), CURRENT));
        assert!(mods::matches_pin(&root.join("ViceHook.dll"), HOOK));
        assert_eq!(fs::read(root.join("plugins/user.keep"))?, b"custom");
        Ok(())
    }

    #[test]
    #[ignore = "Supply a fresh 1.2.1 Recommended installation and the official 1.2.2 archive"]
    fn official_122_updates_bridge_without_replacing_current_kerosene() -> Result<()> {
        let baseline = PathBuf::from(std::env::var_os("STG_BUNDLE_PRIOR").context("Missing prior fixture")?);
        let archive = PathBuf::from(std::env::var_os("STG_BUNDLE_TARGET").context("Missing target fixture")?);
        let bytes = fs::read(archive)?;
        let release = OfficialVise {
            version: "1.2.2".into(),
            stem: "VISE-Runner-Bundle-1.2.2-windows-x64".into(),
            size: bytes.len() as u64,
            digest: VISE_122_RUNNER.into(),
        };
        let sandbox = tempfile::tempdir()?;
        let root = sandbox.path();
        for file in [ACTIVE, "vicehook.dll", "vise_core.dll", "xinput1_4.dll", "vise-bundle.json",
            ".stg-vise-managed.json", "profiles/1.0.2.1.json", "profiles/natives.1.0.2.1.json",
            "plugins/vise-mnk.asi", "plugins/vise-vfs.asi", "plugins/vise-luau.asi"] {
            let from = baseline.join(file);
            let dest = root.join(file);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(from, dest)?;
        }
        let user = root.join("plugins/Kerosene/config.ini");
        fs::create_dir_all(user.parent().unwrap())?;
        fs::write(&user, b"remembered options")?;
        assert_eq!(vise::modern_ready(root)?, "1.2.1");
        assert!(mods::matches_pin(&root.join(ACTIVE), CURRENT));
        let bad = root.join("mods/ViceHook.dll");
        fs::create_dir_all(bad.parent().unwrap())?;
        fs::write(&bad, b"conflicting loader")?;
        assert!(vise::modern_plan(root, &release, bytes.clone(), vise::RunnerChange::Update).is_err());
        assert_eq!(fs::read(&bad)?, b"conflicting loader");
        fs::rename(&bad, root.join("conflict-backup"))?;
        let mut corrupt = bytes.clone();
        corrupt[0] ^= 1;
        assert!(vise::modern_plan(root, &release, corrupt, vise::RunnerChange::Update).is_err());
        let before = fs::read(root.join("vise_core.dll"))?;
        let (expected, plan) = vise::modern_plan(root, &release, bytes, vise::RunnerChange::Update)?;
        assert!(!plan.iter().any(|(path, _)| path == Path::new(ACTIVE)));
        let result = vise::modern_install(root, &release, expected, plan, vise::RunnerChange::Update)?;
        assert_eq!(vise::modern_ready(root)?, "1.2.2");
        assert!(mods::matches_pin(&root.join("ViceHook.dll"), VISE_122_HOOK));
        assert!(mods::matches_pin(&root.join(ACTIVE), CURRENT));
        assert_eq!(fs::read(&user)?, b"remembered options");
        let backup = PathBuf::from(result.split_once("Rollback files: ").context("Missing rollback path")?.1.trim());
        assert!(walk_has_bytes(&backup, &before)?, "previous core missing from rollback");
        Ok(())
    }

    fn walk_has_bytes(root: &Path, expected: &[u8]) -> Result<bool> {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() && walk_has_bytes(&entry.path(), expected)? {
                return Ok(true);
            }
            if entry.file_type()?.is_file() && entry.metadata()?.len() == expected.len() as u64
                && fs::read(entry.path())? == expected {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
