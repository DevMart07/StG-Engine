use super::*;

pub(super) const VERSION: &str = "0.9.7";
pub(super) const SIZE: u64 = 16_076_139;
pub(super) const ARCHIVE: &str = "22A939CAAE53E8982E54E299B98D354DC501DD2632234C28A84C3F2228F204E8";
pub(super) const NAME: &str = "VISE-Runner-Bundle-0.9.7-windows-x64";
const HOOK: &str = "52D79F182A0486EDDD4FCC830918D12BA18F92AAC5DB484493AF648F5B3D726B";
const RECORDER: &str = "Vise_Performance_Diagnostics.asi";
pub(crate) const OLD_RECORDER: &str = "976693B7EBAF405300B45A00038CAA276B942ECD35402CAD9403050F6563EF07";
pub(crate) const NEW_RECORDER: &str = "6416938679D30D856392D65DFD9A2C4A83AC9883E95740E0B75D50502DA6E343";
pub(crate) const CORE: &str = "DB3E5C593E59865D51EB7619873FC8BD6BFC9089377F1534D3E2AA052B435C0E";
pub(crate) const PROXY: &str = "BD1106B3AB66C4A902D23BD49E8696B08C7A7633D85D8511D309F87137323D6D";
const FILES: [(&str, Option<&str>); 5] = [
    ("vise_core.dll", Some(mods::CORE)),
    ("xinput1_4.dll", Some(mods::ADAPTER)),
    ("plugins/vise-mnk.asi", Some("6D7583FD1A0A08C03E0DAEC527CE0602C2EFA8E8C0F5BF5330ABE7D695F384FA")),
    ("plugins/vise-vfs.asi", Some("55E9961450505F916E128784D9560AF049788755EEBCCCBAED1DE0C4409EADF7")),
    ("vise-bundle.json", None),
];

pub(super) fn ready(root: &Path) -> Result<()> {
    ensure!(mods::metadata(&root.join(".stg-vise-pending"))?.is_none(), "Resolve the unfinished VISE update first");
    ensure!(mods::vise_config(root)?.plugins == root.join("plugins"), "Custom VISE plugin directory");
    ensure!(mods::check_dir(&root.join("plugins"))?, "Missing VISE plugin directory");
    ensure!(mods::proxy(root)? == root.join("xinput1_4.dll"), "Enable VISE before updating");
    ensure!(
        mods::metadata(&root.join("ViceHook.dll"))?.is_none()
            && mods::matches_pin(&root.join("mods/ViceHook.dll"), HOOK),
        "Expected the reviewed standalone ViceHook used by StG mods"
    );
    // Keep an absent optional Luau absent. A legacy copy needs independent
    // compatibility review and must never be replaced as a side effect.
    for (name, old) in FILES.into_iter().chain([("plugins/vise-luau.asi", None)]) {
        let path = root.join(name);
        if let Some(pin) = old {
            ensure!(mods::matches_pin(&path, pin), "Unrecognised or disabled VISE file: {name}");
        } else {
            ensure!(mods::metadata(&path)?.is_none(), "Unmanaged VISE file: {name}");
        }
        if let Some(plugin) = name.strip_prefix("plugins/") {
            for other in [root.join(format!("plugins/.disabled/{plugin}")), path.with_extension("asi.disabled")] {
                ensure!(mods::metadata(&other)?.is_none(), "Resolve the parked copy of {plugin}");
            }
        }
    }
    for manifest in [".vise-manage-manifest.json", ".vise-stage-manifest.json"] {
        ensure!(mods::metadata(&root.join(manifest))?.is_none(), "Use the original installation manager for {manifest}");
    }
    Ok(())
}

pub(super) fn package(bytes: Vec<u8>) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    ensure!(bytes.len() as u64 == SIZE && format!("{:X}", Sha256::digest(&bytes)) == ARCHIVE,
        "VISE archive failed SHA-256 verification");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut result = Vec::new();
    // Keep the existing external ViceHook, Kerosene and optional plugin choices.
    for (name, _) in FILES {
        let mut file = zip.by_name(&format!("{NAME}/{name}"))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        result.push((PathBuf::from(name), data));
    }
    Ok(result)
}

pub(super) fn install(root: &Path, mut entries: Vec<(PathBuf, Vec<u8>)>) -> Result<String> {
    ready(root)?;
    let candidate = root.join(".stg-vise-097-recorder.asi");
    // Optional recorder qualification is independent of the VISE transaction.
    // Replace only the explicitly reviewed legacy binary with its reviewed successor.
    if mods::matches_pin(&candidate, NEW_RECORDER) {
        let active = root.join("plugins").join(RECORDER);
        let parked = active.with_extension("asi.stg-off");
        let existing: Vec<_> = [&active, &parked].into_iter().filter(|p| p.exists()).collect();
        if existing.len() == 1 && mods::matches_pin(existing[0], OLD_RECORDER) {
            entries.push((existing[0].strip_prefix(root)?.to_owned(), fs::read(&candidate)?));
        }
    }
    let backup = crate::updater::replace_components(root, &entries, || {
        for (name, bytes) in &entries {
            ensure!(mods::matches_pin(&root.join(name), &format!("{:X}", Sha256::digest(bytes))),
                "Could not verify installed {}", name.display());
        }
        mods::proxy(root)?;
        Ok(())
    })?;
    Ok(format!("VISE {VERSION} installed. Check optional recorder compatibility separately. Rollback files: {}", backup.display()))
}

use std::collections::{BTreeMap, HashSet};

const OWNERSHIP: &str = ".stg-vise-managed.json";
const MANIFEST: &str = "vise-bundle.json";
const CORE_PATH: &str = "vise_core.dll";
const PROXY_PATH: &str = "xinput1_4.dll";
const BUNDLED_HOOK: &str = "ViceHook.dll";
const PROFILES: [&str; 2] = ["profiles/1.0.2.1.json", "profiles/natives.1.0.2.1.json"];
const BUNDLED_PLUGINS: [&str; 6] = [
    "plugins/vise-luau.asi", "plugins/vise-menu.asi", "plugins/vise-mnk.asi",
    "plugins/vise-textures.asi", "plugins/vise-vfs.asi", "plugins/vise-console.asi",
];

#[derive(Deserialize, Serialize)]
struct Ownership {
    schema: u32,
    version: String,
    files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct BundleManifest {
    schema: String,
    version: String,
    platform: String,
    target_build: String,
    #[serde(default)]
    abi: serde_json::Value,
    entry_proxy: String,
    core_library: String,
    compat_libraries: Vec<String>,
    bundled_plugins: Vec<String>,
}

fn tracked(path: &str) -> bool {
    [CORE_PATH, PROXY_PATH, MANIFEST, BUNDLED_HOOK].contains(&path)
        || PROFILES.contains(&path) || BUNDLED_PLUGINS.contains(&path)
}

fn pinned_097() -> Ownership {
    let files = BTreeMap::from([
        (CORE_PATH, CORE), (PROXY_PATH, PROXY),
        (BUNDLED_HOOK, "2A8D9D238E3DA2A074D01C17E3930D58F514FB9053D596813E0A2BAE6BE58F12"),
        (MANIFEST, "65C84826092F808C124438F900E086F94C2D44979A813E2F5241DEC32A299E86"),
        (BUNDLED_PLUGINS[0], "3A6394D09DC5DEB65711822CD38F249E146C47879B82D689959B73EEE5506F6E"),
        (BUNDLED_PLUGINS[2], "661A4B0B8E11AE93864DDE8E4AF5C4DAC7D16B83FB2DB393198F123B86104316"),
        (BUNDLED_PLUGINS[4], "AC7CB4A1170B564B922FE9D0EC7A910EAFC1DB81E2D14E47EAD0B3AEBEBC8C3D"),
        (PROFILES[0], "4716AFF968E8541F5920D983673C901961A6A1DB96353110E928FF70D6BDFA22"),
        (PROFILES[1], "2AE5631F14F1C71BA3309EC6371226841128AF288C10C6068C3819B2E24E15FD"),
    ]).into_iter().map(|(name, hash)| (name.into(), hash.into())).collect();
    Ownership { schema: 1, version: VERSION.into(), files }
}

fn ownership(root: &Path) -> Result<Ownership> {
    let path = root.join(OWNERSHIP);
    let Some(meta) = mods::metadata(&path)? else { return Ok(pinned_097()) };
    ensure!(meta.is_file() && meta.len() <= 32768, "Invalid VISE ownership record");
    let record: Ownership = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(record.schema == 1 && version(&record.version).is_some()
        && [CORE_PATH, PROXY_PATH, MANIFEST].iter().all(|key| record.files.contains_key(*key))
        && record.files.iter().all(|(key, value)| tracked(key)
            && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())),
        "Invalid VISE ownership record");
    Ok(record)
}

/// A disabled VISE installation keeps its proxy name and plugin state.
fn member_location(root: &Path, name: &str) -> Result<Option<PathBuf>> {
    if name == PROXY_PATH {
        return Ok(Some(mods::proxy(root)?.strip_prefix(root)?.to_owned()));
    }
    let mut candidates = vec![PathBuf::from(name)];
    if let Some(plugin) = name.strip_prefix("plugins/") {
        mods::check_dir(&root.join("plugins/.disabled"))?;
        candidates.push(PathBuf::from("plugins/.disabled").join(plugin));
        candidates.push(PathBuf::from(name).with_extension("asi.disabled"));
    }
    let mut found = None;
    for candidate in candidates {
        if let Some(meta) = mods::metadata(&root.join(&candidate))? {
            ensure!(meta.is_file() && found.is_none(), "Resolve duplicate or invalid VISE file {name}");
            found = Some(candidate);
        }
    }
    Ok(found)
}

pub(crate) fn verified_bundle_plugins(root: &Path, paths: &[PathBuf]) -> Result<(String, Vec<PathBuf>)> {
    let record = ownership(root)?;
    let proxy = mods::proxy(root)?;
    let manifest = root.join(MANIFEST);
    ensure!(mods::matches_pin(&root.join(CORE_PATH), &record.files[CORE_PATH])
        && mods::matches_pin(&proxy, &record.files[PROXY_PATH])
        && mods::matches_pin(&manifest, &record.files[MANIFEST]), "Unverified VISE foundation");
    let data: BundleManifest = serde_json::from_slice(
        &mods::read_optional(&manifest, 65536)?.context("Missing VISE manifest")?)?;
    ensure!(data.version == record.version && data.schema == "vise.bundle_manifest.v1", "Unverified VISE manifest");
    let verified = paths.iter().filter(|path| BUNDLED_PLUGINS.iter().any(|name| {
        data.bundled_plugins.iter().any(|entry| entry == name)
            && member_location(root, name).ok().flatten().is_some_and(|location| root.join(location) == **path)
            && record.files.get(*name).is_some_and(|pin| mods::matches_pin(path, pin))
    })).cloned().collect();
    Ok((record.version, verified))
}

/// Check installed bytes against the digest-verified updater's ownership record.
/// The legacy runner marker "1.1" also ships in ABI 1.10 bundles. The
/// recorder checks the actual ABI and vtable size before calling the host.
pub(crate) fn recorder_foundation(root: &Path) -> Result<()> {
    for name in [".stg-vise-pending", ".vise-install-manifest.json", ".vise-manage-manifest.json", ".vise-stage-manifest.json"] {
        ensure!(mods::metadata(&root.join(name))?.is_none(), "Resolve VISE installer state {name} before recording");
    }
    let record = ownership(root)?;
    for name in [CORE_PATH, PROXY_PATH, MANIFEST] {
        let path = root.join(name);
        ensure!(mods::matches_pin(&path, &record.files[name]),
            "VISE {name} is missing or differs from the managed SHA-256");
    }
    let bytes = fs::read(root.join(MANIFEST))?;
    ensure!(bytes.len() <= 65536, "Invalid VISE runner manifest size");
    let manifest: BundleManifest = serde_json::from_slice(&bytes).context("Invalid VISE runner manifest")?;
    ensure!(manifest.schema == "vise.bundle_manifest.v1" && manifest.version == record.version
        && manifest.platform == "windows-x64" && manifest.target_build == "1.0.2.1"
        && manifest.entry_proxy == PROXY_PATH && manifest.core_library == CORE_PATH,
        "VISE runner manifest does not match the managed Windows bundle and game build");
    let abi = manifest.abi.as_str().unwrap_or("");
    let supported = abi.split_once('.').is_some_and(|(major, minor)| {
        major == "1" && minor.parse::<u16>().is_ok_and(|minor| minor == 1 || minor >= 10)
    });
    ensure!(supported, "VISE runner ABI marker {abi:?} is unsupported for the ABI 1.10 recorder");
    Ok(())
}

pub(crate) fn has_managed_foundation(root: &Path) -> Result<bool> {
    Ok(mods::metadata(&root.join(OWNERSHIP))?.is_some())
}

fn installed_members(root: &Path, record: &Ownership, repair: bool) -> Result<BTreeMap<String, PathBuf>> {
    ensure!(mods::vise_config(root)?.plugins == root.join("plugins"), "Use the default VISE plugins folder for managed updates");
    for folder in ["plugins", "profiles"] {
        mods::check_dir(&root.join(folder))?;
    }
    mods::check_dir(&root.join("mods"))?;
    if mods::metadata(&root.join(BUNDLED_HOOK))?.is_some() {
        ensure!(mods::metadata(&root.join("mods/ViceHook.dll"))?.is_none(),
            "Resolve the duplicate bundled and standalone ViceHook before updating");
    }
    let mut found = BTreeMap::new();
    for name in [CORE_PATH, PROXY_PATH, MANIFEST, BUNDLED_HOOK].into_iter().chain(PROFILES).chain(BUNDLED_PLUGINS) {
        let path = member_location(root, name)?;
        if let Some(path) = path {
            let hash = record.files.get(name).with_context(|| format!("Unmanaged VISE file {name}"))?;
            ensure!(mods::matches_pin(&root.join(&path), hash), "Changed VISE file {name}. Restore the managed original or use the existing installer.");
            found.insert(name.into(), path);
        } else {
            if repair && [CORE_PATH, MANIFEST].contains(&name) {
                // In recovery a verified proxy still establishes the installation
                // and its enabled/parked state. Never recreate an absent optional plugin.
                found.insert(name.into(), PathBuf::from(name));
            } else {
                ensure!(![CORE_PATH, PROXY_PATH, MANIFEST].contains(&name), "Missing VISE foundation file {name}");
            }
        }
    }
    Ok(found)
}

pub(super) fn modern_ready(root: &Path) -> Result<String> {
    readiness(root, false)
}

pub(super) fn repair_ready(root: &Path) -> Result<String> {
    readiness(root, true)
}

fn readiness(root: &Path, repair: bool) -> Result<String> {
    for name in [".stg-vise-pending", ".vise-install-manifest.json", ".vise-manage-manifest.json", ".vise-stage-manifest.json"] {
        ensure!(mods::metadata(&root.join(name))?.is_none(), "Resolve {name} with its owning installer before updating");
    }
    let record = ownership(root)?;
    installed_members(root, &record, repair)?;
    Ok(record.version)
}

pub(super) fn fresh_ready(root: &Path) -> Result<()> {
    ensure!(mods::vise_config(root)?.plugins == root.join("plugins"), "Use the default VISE plugins folder for installation");
    for folder in ["plugins", "profiles", "mods"] {
        mods::check_dir(&root.join(folder))?;
    }
    for name in [
        CORE_PATH, PROXY_PATH, MANIFEST, BUNDLED_HOOK, OWNERSHIP,
        "xinput1_4.dll.off", "xinput1_4.dll.disabled", "mods/ViceHook.dll", "mods/ViceHook.dll.disabled",
        ".stg-vise-pending", ".vise-install-manifest.json", ".vise-manage-manifest.json", ".vise-stage-manifest.json",
    ].into_iter().chain(PROFILES) {
        ensure!(mods::metadata(&root.join(name))?.is_none(), "Resolve existing {name} with its owning installer");
    }
    for name in BUNDLED_PLUGINS {
        ensure!(member_location(root, name)?.is_none(), "Existing VISE plugin {name} has no managed foundation");
    }
    Ok(())
}

pub(super) fn fresh_plan(root: &Path, release: &OfficialVise, bytes: Vec<u8>) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    fresh_ready(root)?;
    let members = [CORE_PATH, PROXY_PATH, MANIFEST, BUNDLED_HOOK].into_iter().chain(PROFILES)
        .map(|name| (name.into(), PathBuf::from(name)))
        .collect();
    modern_package(bytes, release, &members)
}

pub(super) fn fresh_install(root: &Path, release: &OfficialVise, entries: Vec<(PathBuf, Vec<u8>)>) -> Result<String> {
    fresh_ready(root)?;
    let backup = crate::updater::replace_components(root, &entries, || {
        mods::proxy(root)?;
        let record = ownership(root)?;
        installed_members(root, &record, false)?;
        ensure!(record.version == release.version, "Unexpected installed VISE version");
        Ok(())
    })?;
    Ok(format!("VISE {} installed. Optional plugins remain separate. Transaction files: {}", release.version, backup.display()))
}
pub(super) fn package_member<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, path: &str, limit: u64) -> Result<Vec<u8>> {
    let mut file = zip.by_name(path)?;
    ensure!(file.is_file() && file.size() <= limit, "Unexpected VISE member size or type: {path}");
    let mut bytes = Vec::new();
    (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == file.size(), "Invalid VISE archive member: {path}");
    Ok(bytes)
}

fn native_x64(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"MZ") { return false; }
    let Some(offset) = bytes.get(60..64).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes) else { return false };
    bytes.get(offset as usize..).is_some_and(|pe| pe.starts_with(b"PE\0\0\x64\x86"))
}

fn modern_package(bytes: Vec<u8>, release: &OfficialVise, members: &BTreeMap<String, PathBuf>) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    ensure!(bytes.len() as u64 == release.size && format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(&release.digest),
        "VISE archive failed SHA-256 verification");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(zip.len() <= 1024, "VISE archive has too many members");
    let prefix = format!("{}/", release.stem);
    let mut names = HashSet::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        let name = entry.name();
        ensure!(name.starts_with(&prefix) && entry.enclosed_name().is_some() && !name.contains(['\\', ':', '\0'])
            && !name.trim_end_matches('/').split('/').any(|part| part.is_empty() || part.ends_with(['.', ' ']))
            && entry.unix_mode().is_none_or(|mode| mode & 0o170000 != 0o120000)
            && names.insert(name.trim_end_matches('/').to_ascii_lowercase()),
            "Invalid, duplicate or unsafe VISE archive entry");
    }
    let bytes = package_member(&mut zip, &format!("{prefix}{MANIFEST}"), 65536)?;
    let manifest: BundleManifest = serde_json::from_slice(&bytes)?;
    ensure!(manifest.schema == "vise.bundle_manifest.v1" && manifest.version == release.version
        && manifest.platform == "windows-x64" && manifest.target_build == "1.0.2.1"
        && manifest.entry_proxy == PROXY_PATH && manifest.core_library == CORE_PATH
        && manifest.compat_libraries.iter().all(|name| name == BUNDLED_HOOK)
        && manifest.bundled_plugins.iter().all(|name| BUNDLED_PLUGINS.contains(&name.as_str())),
        "Unsupported VISE runner archive layout");
    let mut record = Ownership { schema: 1, version: release.version.clone(), files: BTreeMap::new() };
    let mut entries = Vec::new();
    for (name, destination) in members {
        let data = if name == MANIFEST { bytes.clone() } else {
            package_member(&mut zip, &format!("{prefix}{name}"), 16 * 1024 * 1024)?
        };
        if name.starts_with("plugins/") {
            ensure!(manifest.bundled_plugins.contains(name), "Installed VISE plugin was removed from the official bundle: {name}");
        }
        if name == BUNDLED_HOOK {
            ensure!(manifest.compat_libraries.contains(name), "Installed VISE compatibility library is absent from the official bundle");
        }
        if name.ends_with(".dll") || name.ends_with(".asi") {
            ensure!(native_x64(&data), "Not a Windows x64 VISE binary: {name}");
        } else if name.starts_with("profiles/") {
            let parsed: serde_json::Value = serde_json::from_slice(&data)?;
            ensure!(parsed.is_object(), "Invalid VISE profile {name}");
        }
        record.files.insert(name.clone(), format!("{:X}", Sha256::digest(&data)));
        entries.push((destination.clone(), data));
    }
    entries.push((OWNERSHIP.into(), serde_json::to_vec_pretty(&record)?));
    Ok(entries)
}

#[derive(Clone, Copy)]
pub(super) enum RunnerChange { Update, Repair, Older }

impl RunnerChange {
    pub(super) fn matches(self, target: &str, installed: &str) -> bool {
        match self {
            Self::Update => version(target) > version(installed),
            Self::Repair => target == installed,
            Self::Older => target == "1.2.1" && installed == "1.2.2",
        }
    }
}

pub(super) fn modern_plan(root: &Path, release: &OfficialVise, bytes: Vec<u8>, change: RunnerChange) -> Result<(BTreeMap<String, PathBuf>, Vec<(PathBuf, Vec<u8>)>)> {
    let repair = matches!(change, RunnerChange::Repair);
    let installed = readiness(root, repair)?;
    ensure!(change.matches(&release.version, &installed), "VISE release does not match the requested operation");
    let record = ownership(root)?;
    let expected = installed_members(root, &record, repair)?;
    let addons = if repair { Vec::new() } else { bundled_kerosene::transition(root, release, &bytes)? };
    let mut entries = modern_package(bytes, release, &expected)?;
    if repair {
        let repaired: Ownership = serde_json::from_slice(&entries.last().context("Missing repair receipt")?.1)?;
        ensure!(repaired.files.iter().all(|(name, hash)| record.files.get(name) == Some(hash)),
            "The official archive does not match the installed release. Use Update to select a newer release.");
    }
    entries.extend(addons);
    Ok((expected, entries))
}

pub(super) fn modern_install(root: &Path, release: &OfficialVise, expected: BTreeMap<String, PathBuf>, entries: Vec<(PathBuf, Vec<u8>)>, change: RunnerChange) -> Result<String> {
    let repair = matches!(change, RunnerChange::Repair);
    let current = readiness(root, repair)?;
    let matching_version = change.matches(&release.version, &current);
    ensure!(matching_version && installed_members(root, &ownership(root)?, repair)? == expected,
        "VISE files changed during the download. Refresh component status and retry.");
    let backup = crate::updater::replace_components(root, &entries, || {
        for (path, bytes) in &entries {
            ensure!(mods::matches_pin(&root.join(path), &format!("{:X}", Sha256::digest(bytes))),
                "Unable to verify installed {}", path.display());
        }
        mods::proxy(root)?;
        Ok(())
    })?;
    let result = if repair { "repaired" } else { "installed" };
    let addons = if entries.iter().any(|(path, _)| path.file_name().and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("Kerosene.asi"))) { " Bundled ViceHook and Kerosene updated together." } else { "" };
    Ok(format!("VISE {} {result}.{addons} Custom plugins were retained and may require updates. Rollback files: {}", release.version, backup.display()))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Supply the two digest-verified official fixture ZIPs through STG_TEST_VISE_OLD and STG_TEST_VISE_NEW"]
    fn official_097_to_current_transaction() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let old_archive = fs::read(std::env::var_os("STG_TEST_VISE_OLD").context("Missing old fixture ZIP")?)?;
        ensure!(format!("{:X}", Sha256::digest(&old_archive)) == ARCHIVE, "Wrong 0.9.7 fixture");
        let mut zip = zip::ZipArchive::new(Cursor::new(old_archive))?;
        for name in [CORE_PATH, PROXY_PATH, MANIFEST, BUNDLED_HOOK].into_iter().chain(PROFILES).chain([BUNDLED_PLUGINS[2], BUNDLED_PLUGINS[4]]) {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, package_member(&mut zip, &format!("{NAME}/{name}"), 16 * 1024 * 1024)?)?;
        }
        let off = root.join("plugins/vise-mnk.asi.disabled");
        fs::rename(root.join(BUNDLED_PLUGINS[2]), &off)?;
        fs::create_dir(root.join("mods"))?;
        fs::write(root.join("mods/OwnMod.dll"), b"separately owned")?;
        fs::write(root.join("plugins/custom.asi"), b"custom")?;
        assert_eq!(modern_ready(root)?, "0.9.7");

        let stem = "VISE-Runner-Bundle-0.9.10-windows-x64".to_owned();
        let release = OfficialVise {
            version: "0.9.10".into(), stem, size: 17_798_413,
            digest: "41347F3544E188437C1A8F82CA8F8CFAA033301BB4F0F22086AE75AD530D2468".into(),
        };
        let mut bytes = fs::read(std::env::var_os("STG_TEST_VISE_NEW").context("Missing new fixture ZIP")?)?;
        bytes[100] ^= 1;
        assert!(modern_plan(root, &release, bytes.clone(), RunnerChange::Update).unwrap_err().to_string().contains("SHA-256"));
        assert!(!root.join(".stg-vise-pending").exists());
        bytes[100] ^= 1;
        let (expected, entries) = modern_plan(root, &release, bytes, RunnerChange::Update)?;
        assert!(!entries.iter().any(|(path, _)| path.ends_with("vise-luau.asi")));
        let status = modern_install(root, &release, expected, entries, RunnerChange::Update)?;
        assert!(status.contains("0.9.10 installed"));
        assert!(off.is_file() && !root.join(BUNDLED_PLUGINS[2]).exists());
        assert!(!root.join(BUNDLED_PLUGINS[0]).exists());
        assert_eq!(fs::read(root.join("mods/OwnMod.dll"))?, b"separately owned");
        assert_eq!(fs::read(root.join("plugins/custom.asi"))?, b"custom");
        assert_eq!(modern_ready(root)?, "0.9.10");

        // A missing managed foundation file can be restored while a parked
        // optional plugin and an independently installed mod stay untouched.
        fs::remove_file(root.join(CORE_PATH))?;
        assert!(modern_ready(root).is_err());
        assert_eq!(repair_ready(root)?, "0.9.10");
        let archive = || fs::read(std::env::var_os("STG_TEST_VISE_NEW").unwrap());
        let (expected, entries) = modern_plan(root, &release, archive()?, RunnerChange::Repair)?;
        assert!(modern_install(root, &release, expected, entries, RunnerChange::Repair)?.contains("repaired"));
        assert_eq!(modern_ready(root)?, "0.9.10");
        assert!(off.is_file());
        assert!(!root.join(BUNDLED_PLUGINS[0]).exists());
        assert_eq!(fs::read(root.join("plugins/custom.asi"))?, b"custom");

        let clean = tempfile::tempdir()?;
        let root_clean = clean.path();
        let fresh = fresh_plan(root_clean, &release, archive()?)?;
        assert!(fresh_install(root_clean, &release, fresh)?.contains("Optional plugins remain separate"));
        assert_eq!(modern_ready(root_clean)?, "0.9.10");
        assert!(root_clean.join(BUNDLED_HOOK).is_file());
        assert!(!root_clean.join(BUNDLED_PLUGINS[2]).exists());
        assert!(fresh_ready(root_clean).is_err());
        let conflicting = tempfile::tempdir()?;
        fs::create_dir(conflicting.path().join("mods"))?;
        fs::write(conflicting.path().join("mods/ViceHook.dll"), b"standalone")?;
        assert!(fresh_ready(conflicting.path()).is_err());
        fs::write(root.join(CORE_PATH), b"user-modified core")?;
        assert!(repair_ready(root).is_err());
        assert!(modern_plan(root, &release, archive()?, RunnerChange::Repair).is_err());
        assert_eq!(fs::read(root.join(CORE_PATH))?, b"user-modified core");
        Ok(())
    }
}
