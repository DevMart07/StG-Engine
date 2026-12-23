use super::*;

pub(super) const VERSION: &str = "0.9.7";
pub(super) const SIZE: u64 = 16_076_139;
pub(super) const ARCHIVE: &str = "22A939CAAE53E8982E54E299B98D354DC501DD2632234C28A84C3F2228F204E8";
pub(super) const NAME: &str = "VISE-Runner-Bundle-0.9.7-windows-x64";
const HOOK: &str = "52D79F182A0486EDDD4FCC830918D12BA18F92AAC5DB484493AF648F5B3D726B";
const RECORDER: &str = "Vise_Performance_Diagnostics.asi";
const OLD_RECORDER: &str = "976693B7EBAF405300B45A00038CAA276B942ECD35402CAD9403050F6563EF07";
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
    let active = root.join("plugins").join(RECORDER);
    let parked = active.with_extension("asi.stg-off");
    let recorder = [mods::metadata(&active)?.is_some(), mods::metadata(&parked)?.is_some()];
    let candidate = root.join(".stg-vise-097-recorder.asi");
    if recorder.contains(&true) || mods::metadata(&candidate)?.is_some() {
        ensure!(recorder.iter().filter(|present| **present).count() == 1
            && mods::matches_pin(if recorder[0] { &active } else { &parked }, OLD_RECORDER),
            "The existing Performance Recording plugin is unrecognised or duplicated");
        ensure!(mods::matches_pin(&candidate, NEW_RECORDER),
            "The reviewed VISE 0.9.7 replacement for Performance Recording is missing or changed");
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
    if mods::metadata(&candidate)?.is_some() {
        ensure!(mods::matches_pin(&candidate, NEW_RECORDER), "Unexpected VISE 0.9.7 recorder");
        let active = root.join("plugins").join(RECORDER);
        let parked = active.with_extension("asi.stg-off");
        let existing: Vec<_> = [&active, &parked].into_iter().filter(|p| p.exists()).collect();
        ensure!(existing.len() == 1 && mods::matches_pin(existing[0], OLD_RECORDER), "Unexpected installed recorder");
        entries.push((existing[0].strip_prefix(root)?.to_owned(), fs::read(&candidate)?));
    }
    let backup = crate::updater::replace_components(root, &entries, || {
        for (name, bytes) in &entries {
            ensure!(mods::matches_pin(&root.join(name), &format!("{:X}", Sha256::digest(bytes))),
                "Could not verify installed {}", name.display());
        }
        mods::proxy(root)?;
        Ok(())
    })?;
    Ok(format!("VISE {VERSION} installed. Rollback files: {}", backup.display()))
}
