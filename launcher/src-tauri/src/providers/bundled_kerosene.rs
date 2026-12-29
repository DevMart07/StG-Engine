//! Kerosene is distributed by VISE in the bundled-loader layout.
use super::*;

const ACTIVE: &str = "plugins/Kerosene.asi";
const PARKED: &str = "plugins/Kerosene.asi.disabled";
const PREVIOUS: &str = "B494E73BE65BECAD41958E3625811750ADDAA68816007E312DCA3C85BFA19B99";
const CURRENT: &str = "6DAA7D6BBDC27DEFFC791898D262D6F075C9F659A11D296479FCC9CB03754D95";
const HOOK: &str = "269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54";
const TARGET: &str = "1.2.1";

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
    if mods::matches_pin(&active, CURRENT) && release.version == TARGET { return Ok(Vec::new()); }
    ensure!(release.version == TARGET && mods::matches_pin(&active, PREVIOUS),
        "The installed bundled Kerosene and the requested VISE release are not a reviewed pair");
    ensure!(runner.len() as u64 == release.size &&
        format!("{:x}", Sha256::digest(runner)).eq_ignore_ascii_case(&release.digest),
        "VISE runner verification failed");
    let mut zip = zip::ZipArchive::new(Cursor::new(runner))?;
    let packed = vise::package_member(&mut zip, &format!("{}/optional/kerosene.zip", release.stem), 16 << 20)?;
    let hook = vise::package_member(&mut zip, &format!("{}/ViceHook.dll", release.stem), 16 << 20)?;
    ensure!(format!("{:X}", Sha256::digest(&hook)) == HOOK,
        "VISE's bundled ViceHook does not match the reviewed Kerosene foundation");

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
