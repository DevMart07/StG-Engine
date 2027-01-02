//! Resolve each official project independently. Only the repository and its
//! package format are configured. Versions and network digests come from GitHub.
use super::*;
use std::collections::{BTreeMap, HashSet};

const RPC: &str = "DevMart07/STGZ-VISE-Rich-Presence";
const PERF: &str = "DevMart07/VISE-Performance";
const PLUGINS: &str = "plugins/Vise_RPC_V2.asi";
const REC: &str = "plugins/Vise_Performance_Diagnostics.asi";
const ACH: &str = "mods/Achievements.dll";
const RADIO: &str = "plugins/Vise_RPC_V2_RadioStations.txt";
const CATALOG: [(&str, &str); 5] = [
    ("vise", V), ("kerosene", K), ("achievements", achievements::REPO),
    ("rpc", RPC), ("recording", PERF),
];

#[derive(Clone)]
struct Published {
    version: Version,
    tag: String,
    name: String,
    size: u64,
    digest: String,
}

fn select(repo: &str, list: Vec<Release>) -> Result<Vec<Published>> {
    let mut releases = Vec::new();
    for release in list {
        if release.draft { continue; }
        let Some(v) = version(&release.tag_name) else { continue };
        if !v.pre.is_empty() && repo != K && channel(&v) != "rc" { continue; }
        let tag = release.tag_name;
        if !tag.bytes().all(|c| c.is_ascii_alphanumeric() || b".-_+".contains(&c)) { continue; }
        let name = match repo {
            V => format!("VISE-Runner-Bundle-{v}-windows-x64.zip"),
            K => format!("Kerosene-{v}-larp.zip"),
            achievements::REPO => "Achievements.dll".into(),
            RPC | PERF => format!("{}-v{v}-windows-x64.zip", repo.split_once('/').unwrap().1),
            _ => bail!("Unknown component"),
        };
        let mut choices = release.assets.iter().filter(|a| a.name == name);
        let Some(asset) = choices.next() else { continue };
        ensure!(choices.next().is_none(), "Duplicate release asset: {name}");
        let Some(digest) = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) else {
            continue;
        };
        ensure!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && (1..=128 << 20).contains(&asset.size), "Invalid release metadata for {name}");
        releases.push(Published { version: v, tag, name, size: asset.size, digest: digest.into() });
    }
    releases.sort_by(|a,b| b.version.cmp_precedence(&a.version));
    ensure!(!releases.is_empty(), "No Windows release with a GitHub SHA-256 digest is available");
    Ok(releases)
}

static DISCOVERED: Mutex<BTreeMap<String, (std::time::Instant, Vec<Published>)>> = Mutex::new(BTreeMap::new());

fn releases(repo: &str, refresh: bool) -> Result<Vec<Published>> {
    if !refresh && let Some((checked, entries)) = DISCOVERED.lock().unwrap().get(repo)
        && checked.elapsed() < Duration::from_secs(600) {
        return Ok(entries.clone());
    }
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=100");
    let list = select(repo, serde_json::from_slice(&get(&url, 16 << 20)?)?)?;
    DISCOVERED.lock().unwrap().insert(repo.to_owned(), (std::time::Instant::now(),list.clone()));
    Ok(list)
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    version: String,
    previous: String,
    files: BTreeMap<String, String>,
}

fn receipt_path(id: &str) -> PathBuf {
    format!(".stg-components/{id}.json").into()
}

fn receipt(root: &Path, id: &str) -> Result<Option<Receipt>> {
    if !mods::check_dir(&root.join(".stg-components"))? { return Ok(None); }
    let Some(bytes) = mods::read_optional(&root.join(receipt_path(id)), 128 << 10)? else {return Ok(None)};
    let item: Receipt = serde_json::from_slice(&bytes)?;
    ensure!(version(&item.version).is_some() && item.files.values().all(|h|
        h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())), "Invalid component receipt");
    Ok(Some(item))
}

fn id_for(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "kerosene.asi" => Some("kerosene"),
        "achievements.dll" => Some("achievements"),
        "vise_rpc_v2.asi" => Some("rpc"),
        "vise_performance_diagnostics.asi" => Some("recording"),
        _ => None,
    }
}

pub(super) fn installed_version(name: &str, path: &Path) -> Option<String> {
    let id = id_for(name)?;
    for root in path.ancestors().skip(2).take(2) {
        let Some(record) = receipt(root, id).ok().flatten() else { continue };
        let pin = record.files.get(name.to_ascii_lowercase().as_str())?;
        if mods::matches_pin(path, pin) { return Some(record.version); }
    }
    None
}

pub(crate) fn recorder_hashes(root:&Path) -> Result<Option<BTreeMap<String,String>>> {
    Ok(receipt(root,"recording")?.map(|record| record.files))
}

fn slot(root: &Path, id: &str) -> Result<PathBuf> {
    let path = match id {
        "achievements" => ACH,
        "rpc" => PLUGINS,
        "recording" => REC,
        "kerosene" if root.join("ViceHook.dll").is_file() || root.join("plugins/Kerosene.asi").is_file() => "plugins/Kerosene.asi",
        "kerosene" => "mods/Kerosene.asi",
        _ => bail!("Invalid component"),
    };
    let path = PathBuf::from(path);
    let name = path.file_name().unwrap().to_string_lossy();
    let mut found = None;
    for dir in ["", "mods", "plugins", "plugins/.disabled", "mods/.disabled"] {
        mods::check_dir(&root.join(dir))?;
        for suffix in ["", ".disabled", ".off", ".stg-off"] {
            let item = Path::new(dir).join(format!("{name}{suffix}"));
            if let Some(meta) = mods::metadata(&root.join(&item))? {
                ensure!(meta.is_file() && found.is_none(), "Duplicate or invalid {name}; resolve the extra copy first");
                found = Some(item);
            }
        }
    }
    if let Some(item) = found {
        ensure!(item.starts_with(path.parent().unwrap()), "Custom {name} location preserved. Move it to the standard component folder first.");
        return Ok(item);
    }
    if id == "recording" { return Ok(PathBuf::from(format!("{REC}.stg-off"))); }
    Ok(path)
}

fn installed(root: &Path, id: &str) -> Result<String> {
    if id == "vise" {
        if !root.join("vise_core.dll").exists() && !root.join(".stg-vise-managed.json").exists() {
            return Ok("Missing".into());
        }
        return vise::modern_ready(root).or_else(|_| vise::repair_ready(root));
    }
    let file = root.join(slot(root, id)?);
    if !file.is_file() {
        return Ok("Missing".into());
    }
    let name = file.file_name().unwrap().to_string_lossy();
    let name = name.trim_end_matches(".disabled").trim_end_matches(".stg-off").trim_end_matches(".off");
    Ok(installed_mod_version(name, &file).unwrap_or_else(|| "Unknown".into()))
}

fn row(root: &Path, id: &str, repo: &str, online: bool) -> Row {
    let mut row = Row { id:id.into(), project: format!("https://github.com/{repo}"), channel: "stable".into(), ..Default::default() };
    let result = (|| -> Result<()> {
        row.installed = installed(root,id)?;
        if let Some(record) = receipt(root,id)? {
            if row.installed == "Missing" {
                row.status = format!("Missing binary. Last installed version: {}", record.version);
            }
            row.previous = record.previous;
        }
        if !online {
            if row.status.is_empty() {row.status = "Check for updates to see official releases.".into();}
            return Ok(());
        }
        let list = releases(repo,true)?;
        let latest = &list[0];
        row.latest = latest.version.to_string();
        row.channel = channel(&latest.version).into();
        row.notes = format!("{}/releases/tag/{}", row.project, latest.tag);
        row.versions = list.iter().map(|r|r.version.to_string()).collect();
        if row.installed == "Missing" {
            row.actions.push("install".into());
        } else if row.installed == "Unknown" {
            row.status = "Unidentified file. Select a version to back up and replace it.".into();
        } else {
            if version(&row.installed) < Some(latest.version.clone()) {
                row.actions.push("update".into());
                row.update_version.clone_from(&row.latest);
            }
            if row.versions.contains(&row.installed) { row.actions.push("repair".into()); }
            if row.versions.contains(&row.previous) { row.actions.push("rollback".into()); }
        }
        if id == "recording" && slot(root,id)?.to_string_lossy().ends_with(".stg-off") && row.installed != "Missing" {
            row.status = "Installed · disabled. Enable recording in Tools when needed.".into();
        }
        if row.status.is_empty() {
            row.status = if id == "rpc" { "Uses the built-in Discord application. Start Discord desktop before playing." }
                else if id == "recording" { "Enable recording in Tools when needed." }
                else { "Official release · verified on download." }.into();
        }
        Ok(())
    })();
    if let Err(e) = result {
        if row.installed.is_empty() {row.installed = "Unknown".into();}
        row.status = format!("Check failed: {e:#}");
    }
    row
}

pub(super) fn rows(root: &Path, online: bool) -> Vec<Row> {
    CATALOG.iter().map(|(id,repo)|row(root,id,repo,online)).collect()
}

fn zip_files(bytes: Vec<u8>) -> Result<zip::ZipArchive<Cursor<Vec<u8>>>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(zip.len() <= 1024, "Too many archive entries");
    let mut names = HashSet::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        let name = entry.name().trim_end_matches('/');
        ensure!(entry.enclosed_name().is_some() && !name.contains(['\\',':','\0'])
            && !name.split('/').any(|p| p.is_empty() || p == ".." || p.ends_with(['.',' ']))
            && entry.unix_mode().is_none_or(|mode| mode & 0o170000 != 0o120000)
            && names.insert(name.to_ascii_lowercase()), "Unsafe or duplicate archive entry");
    }
    Ok(zip)
}

fn plan(root: &Path, id: &str, bytes: Vec<u8>) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let target = slot(root,id)?;
    let mut files = Vec::new();
    if id == "achievements" {
        files.push((target, bytes));
    } else {
        let mut zip = zip_files(bytes)?;
        let member = |z: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str| vise::package_member(z,name,32 << 20);
        match id {
            "kerosene" => {
                bundled_kerosene::bundled_slot(root)?;
                let bundled = target.starts_with("plugins");
                let hook = if bundled { "ViceHook.dll" } else { "mods/ViceHook.dll" };
                ensure!(root.join(hook).is_file(), "Kerosene needs a single ViceHook bridge. Install VISE first.");
                ensure!(!(root.join("ViceHook.dll").exists() && root.join("mods/ViceHook.dll").exists()), "Duplicate ViceHook loaders");
                files.push((target, member(&mut zip,"mods/Kerosene.asi")?));
                let base = if bundled {"plugins/Kerosene"} else {"mods/Kerosene"};
                for name in ["banner.png","items.txt"] {
                    let dest = Path::new(base).join(name);
                    if mods::metadata(&root.join(&dest))?.is_none() {
                        files.push((dest,member(&mut zip,&format!("mods/Kerosene/{name}"))?));
                    }
                }
            }
            "rpc" => {
                files.push((target,member(&mut zip,PLUGINS)?));
                if mods::metadata(&root.join(RADIO))?.is_none() {
                    files.push((RADIO.into(),member(&mut zip,RADIO)?));
                }
            }
            "recording" => {
                let names: Vec<_> = zip.file_names().filter(|n| n.starts_with("diagnostics/") || *n=="licenses/PresentMon.txt").map(str::to_owned).collect();
                for name in names {
                    let leaf = name.strip_prefix("diagnostics/").unwrap_or(&name);
                    ensure!(!leaf.starts_with('.') && !leaf.contains("..")
                        && (leaf == "licenses/PresentMon.txt" || !leaf.contains('/') || leaf.starts_with("tools/"))
                        && [".ps1",".cs",".asi",".exe",".txt"].iter().any(|suffix| leaf.ends_with(suffix))
                        && !leaf.contains("telemetry") && !leaf.contains("recordings"),
                        "Unsupported recorder file: {name}");
                    files.push((PathBuf::from(&name), member(&mut zip,&name)?));
                }
                let binary = files.iter().find(|(path,_)| path == Path::new("diagnostics/Vise_Performance_Diagnostics.asi"))
                    .context("Missing recorder plugin")?.1.clone();
                files.push((target, binary));
            }
            _ => bail!("Unknown component"),
        }
    }
    for (path, data) in &files {
        let name = path.to_string_lossy().to_ascii_lowercase();
        if name.contains(".asi") || name.contains(".dll") || name.ends_with(".exe") {
            ensure!(vise::native_x64(data), "Expected a Windows x64 binary: {}", path.display());
        }
    }
    Ok(files)
}

fn install(root: &Path, id: &str, action: &str, selected: &Published, bytes: Vec<u8>) -> Result<String> {
    let target = selected.version.to_string();
    ensure!(bytes.len() as u64 == selected.size &&
        format!("{:x}",Sha256::digest(&bytes)).eq_ignore_ascii_case(&selected.digest), "Release digest mismatch");
    let current = installed(root,id)?;
    let prior = receipt(root,id)?;
    match action {
        "install" => ensure!(current == "Missing", "Already installed"),
        "repair" => ensure!(current == target, "Repair requires the installed version"),
        "update" | "auto_update" => ensure!(version(&current) < Some(selected.version.clone()) && version(&current).is_some(), "Installed version changed. Check again."),
        "rollback" => ensure!(prior.as_ref().is_some_and(|r| r.previous == target), "Previous version changed"),
        "version" => ensure!(target != current, "Already installed. Use Repair."),
        _ => bail!("Unknown operation"),
    }
    let previous = if current == target {prior.map(|r|r.previous).unwrap_or_default()}
        else if version(&current).is_some() {current.clone()} else {String::new()};
    let mut entries = if id == "vise" {
        let runner = OfficialVise { version: target.clone(), stem: selected.name.trim_end_matches(".zip").into(),
            size: selected.size, digest: selected.digest.clone() };
        if current == "Missing" {
            vise::fresh_plan(root,&runner,bytes)?
        } else {
            let change = if target == current {vise::RunnerChange::Repair}
                else if version(&target) < version(&current) {vise::RunnerChange::Older}
                else {vise::RunnerChange::Update};
            let (_, files) = vise::modern_plan(root,&runner,bytes,change)?;
            files
        }
    } else {
        plan(root,id,bytes)?
    };
    if id == "recording" {
        for (path, data) in &entries {
            let dest = root.join(path);
            if path.starts_with("diagnostics") && dest.is_file() &&
                !mods::matches_pin(&dest,&format!("{:X}",Sha256::digest(data))) {
                let key = path.to_string_lossy().replace('\\',"/");
                let previous = recorder_hashes(root)?.and_then(|r| r.get(&key).cloned());
                let known = previous.or_else(|| include_str!("performance.sha256").lines()
                    .filter_map(|line|line.split_once("  ")).find(|(_,name)|*name==key).map(|(h,_)|h.into()));
                ensure!(known.is_some_and(|pin|mods::matches_pin(&dest,&pin)), "Preserved modified recorder file: {}",path.display());
            }
        }
    }
    let mut files = BTreeMap::new();
    for (path, data) in &entries {
        let leaf = path.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
        let name = leaf.trim_end_matches(".disabled").trim_end_matches(".stg-off").trim_end_matches(".off");
        let key = if path.starts_with("diagnostics") || path.starts_with("licenses") {
            path.to_string_lossy().replace('\\',"/")
        } else {name.to_string()};
        files.insert(key,format!("{:X}",Sha256::digest(data)));
    }
    if id == "recording" {
        for name in ["Start-SessionCapture.ps1","Finish-Route.ps1","Session-Status.ps1","Analyze-Session.ps1",
            "Analyze-FinalDiagnostics.ps1","SessionAnalysis.cs","Mark-Route.ps1","ViseCaptureController.exe",
            "Vise_Performance_Diagnostics.asi","tools/PresentMon-2.5.1-x64.exe"] {
            ensure!(files.contains_key(&format!("diagnostics/{name}")), "Incomplete recorder package: {name}");
        }
    }
    let record = Receipt {version:target.clone(),previous,files};
    entries.push((receipt_path(id),serde_json::to_vec_pretty(&record)?));
    cancelled()?;
    let backup = crate::updater::replace_components(root,&entries,|| {
        for (path, bytes) in &entries {
            ensure!(mods::matches_pin(&root.join(path),&format!("{:X}",Sha256::digest(bytes))),
                "Failed to verify {}",path.display());
        }
        let actual = if id == "vise" { vise::verify_members(root, false)? } else { installed(root,id)? };
        ensure!(actual == target,"Installed version could not be verified");
        Ok(())
    })?;
    Ok(format!("{id} {target} verified. Previous files: {}",backup.display()))
}

pub(super) fn apply(root:&Path, state:&Launcher, id:&str, action:&str, wanted:&str, progress:&Channel<String>) -> Result<String> {
    let repo = CATALOG.iter().find(|(key,_)| *key==id).context("Unknown component")?.1;
    ensure!(!state.runner.busy(), "Stop gameplay before updating");
    let _ = progress.send("Checking official GitHub release".into());
    let selected = releases(repo,false)?.into_iter().find(|r| r.version.to_string()==wanted)
        .context("This version is no longer available. Check for updates again.")?;
    let url = format!("https://github.com/{repo}/releases/download/{}/{}",selected.tag,selected.name);
    let bytes = download(root, Package {url:&url,size:selected.size,sha256:&selected.digest},progress,state)?;
    cancelled()?;
    let _ = progress.send("Verifying and installing files".into());
    let _guard = crate::updater::begin_file_transaction()?;
    let _installation = crate::instance::lock_install(root)?;
    crate::change_mod(state, || {
        let cfg = Config::read_saved(&state.base)?.context("Save your game settings first")?;
        ensure!(cfg.paths.larp_exe == root.join("stg-engine.exe"), "Select the local StG installation first");
        install(root,id,action,&selected,bytes)
    }).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_discovery_is_not_a_fixed_list() -> Result<()> {
        let list = serde_json::from_value(serde_json::json!([
            {"tag_name":"v9.8.7","draft":false,"prerelease":false,
            "assets":[{"name":"Achievements.dll","size":1000,"digest":format!("sha256:{}","b".repeat(64))}]},
            {"tag_name":"v8.7.6","draft":false,"prerelease":false,
            "assets":[{"name":"Achievements.dll","size":1000,"digest":format!("sha256:{}","a".repeat(64))}]}
        ]))?;
        let items = select(achievements::REPO,list)?;
        assert_eq!(items[0].version.to_string(),"9.8.7");
        assert_eq!(items.len(),2);
        Ok(())
    }

    #[test]
    fn corrupt_archive_or_unsafe_paths_never_reach_installation() -> Result<()> {
        assert!(zip_files(vec![0;64]).is_err());
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("../unrelated.dll",zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"file")?;
        assert!(zip_files(zip.finish()?.into_inner()).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Uses downloaded official packages and a portable fixture supplied by STG_UPDATE_FIXTURES"]
    fn official_transactions() -> Result<()> {
        let fixtures = PathBuf::from(std::env::var("STG_UPDATE_FIXTURES")?);
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let data = fixtures.join("packages");
        let base = fixtures.join("rc3-discovery");
        for name in ["vise_core.dll","xinput1_4.dll","ViceHook.dll","vise-bundle.json",".stg-vise-managed.json",
            "profiles/1.0.2.1.json","profiles/natives.1.0.2.1.json","plugins/vise-mnk.asi","plugins/vise-luau.asi",
            "plugins/vise-vfs.asi","plugins/Vise_RPC_V2.asi","mods/Achievements.dll"] {
            let path=root.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::copy(base.join(name),path)?;
        }
        let radio=root.join(RADIO);
        fs::write(&radio,b"private mapping")?;
        fs::write(root.join("plugins/custom.asi"),b"custom")?;
        let package = |repo:&str, version:&str| -> Result<(Published,Vec<u8>)> {
            let file = format!("{}.json",repo.split_once('/').unwrap().1);
            let packages = select(repo,serde_json::from_slice(&fs::read(data.join(file))?)?)?;
            let item = packages.into_iter().find(|r|r.version.to_string()==version).context("Missing version")?;
            let bytes=fs::read(data.join(&item.name))?;
            Ok((item,bytes))
        };
        let (vise,bytes)=package(V,"1.3.0")?;
        let mut corrupt=bytes.clone();
        corrupt[70]^=1;
        assert!(install(root,"vise","update",&vise,corrupt).is_err());
        assert_eq!(installed(root,"vise")?,"1.2.2");
        install(root,"vise","update",&vise,bytes)?;
        let (older,bytes)=package(V,"1.2.6")?;
        install(root,"vise","version",&older,bytes.clone())?;
        install(root,"vise","repair",&older,bytes)?;
        assert_eq!(installed(root,"vise")?,"1.2.6");
        let (kerosene,bytes)=package(K,"0.15.6-alpha")?;
        install(root,"kerosene","install",&kerosene,bytes)?;
        let (old,bytes)=package(K,"0.15.5-alpha")?;
        install(root,"kerosene","version",&old,bytes)?;
        let (kerosene,bytes)=package(K,"0.15.6-alpha")?;
        install(root,"kerosene","rollback",&kerosene,bytes)?;
        assert_eq!(installed(root,"kerosene")?,"0.15.6-alpha");
        assert_eq!(fs::read(&radio)?,b"private mapping");
        assert_eq!(fs::read(root.join("plugins/custom.asi"))?,b"custom");
        assert!(!root.join("mods/ViceHook.dll").exists());
        assert!(!root.join(".stg-vise-pending").exists());
        Ok(())
    }
}
