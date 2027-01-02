//! Adapted from @mkipp77-labs, https://git.vodka.build/skuza/vodka/pulls/35.
//! Repository associations belong to this launcher, never to a downloaded mod.
//! Checking requests release metadata only and never changes a mod file.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tauri::{State, async_runtime};

use super::{ModList, list, read_optional, runtime_file};
use crate::{Launcher, Reply, change_mod, config::Config, reply, settings};

mod releases;
const CHANGED: &str = "The local file changed. Review the repository and save the link again.";
const STORAGE: &str = "Could not read or save mod links.";
const REGISTRY: &str = "mod-sources.json";
const MAX_REGISTRY: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    repo: String,
    version: String,
}

type Registry = BTreeMap<PathBuf, Source>;

fn load(base: &Path) -> Result<Registry> {
    match read_optional(&base.join(REGISTRY), MAX_REGISTRY).map_err(|_| anyhow::anyhow!(STORAGE))? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!(STORAGE)),
        None => Ok(Registry::new()),
    }
}

fn save(base: &Path, records: &Registry) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(records)?;
    ensure!(bytes.len() as u64 <= MAX_REGISTRY, STORAGE);
    settings::atomic_write(&base.join(REGISTRY), &bytes).map_err(|_| anyhow::anyhow!(STORAGE))
}

// Persist the logical path so .off, .disabled and VISE's parked files retain
// their origin. Bind every action to the *physical* path from a fresh scan.
fn managed(list: &ModList) -> BTreeMap<PathBuf, PathBuf> {
    let mut paths = BTreeMap::new();
    for file in &list.mods {
        if !file.conflict && !file.shadowed && !runtime_file(&file.name) && !official_component(&file.name) {
            paths.insert(file.path.clone(), file.folder.join(&file.name));
        }
    }
    if let Some(vise) = &list.vise {
        for (folder, items) in [
            (&vise.plugins_dir, &vise.plugins),
            (&vise.scripts_dir, &vise.scripts),
        ] {
            for item in items.iter().filter(|f| !f.conflict && !official_component(&f.name)) {
                paths.insert(item.path.clone(), folder.join(&item.name));
            }
        }
    }
    paths
}

fn official_component(name: &str) -> bool {
    [
        "ViceHook.dll", "Kerosene.asi", "Achievements.dll", "Vise_RPC_V2.asi",
        "vise-luau.asi", "vise-vfs.asi", "vise-mnk.asi", "vise-menu.asi",
        "vise-textures.asi", "vise-console.asi", super::REC,
    ].iter().any(|official| official.eq_ignore_ascii_case(name))
}

pub fn list_with_sources(base: &Path, config: &Config) -> ModList {
    let mut list = list(config);
    super::describe_installed(config, &mut list);
    match load(base) {
        Ok(records) => {
            for (path, key) in managed(&list) {
                list.updates.insert(path, records.get(&key).cloned());
            }
        }
        Err(e) => list.warnings.push(format!("{e:#}")),
    }
    list
}

fn link(
    base: &Path,
    config: &Config,
    path: &Path,
    repo: Option<String>,
    version: &str,
) -> Result<()> {
    let key = managed(&list(config)).remove(path).context(CHANGED)?;
    let mut records = load(base)?;
    if let Some(repo) = repo {
        let repo = releases::normalize_repo(&repo)?;
        let version = version.trim();
        ensure!(
            version.len() <= 255 && !version.chars().any(char::is_control),
            "Invalid installed version."
        );
        let source = Source {
            repo,
            version: version.to_owned(),
        };
        records.insert(key, source);
    } else {
        records.remove(&key);
    }
    save(base, &records)
}

#[tauri::command]
pub async fn link_mod(
    state: State<'_, Launcher>,
    config: Config,
    path: PathBuf,
    repo: Option<String>,
    version: String,
) -> Reply<()> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        change_mod(&state, || link(&state.base, &config, &path, repo, &version))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Update {
    source: Source,
    tag: String,
    available: Option<bool>,
    versions: Vec<String>,
}

fn available(source: &Source, tag: &str) -> Option<bool> {
    if source.version == tag {
        return Some(false);
    }
    let installed = crate::providers::version(&source.version)?;
    let published = crate::providers::version(tag)?;
    Some(installed.cmp_precedence(&published).is_lt())
}

fn check(base: &Path, config: &Config, path: PathBuf) -> Result<Update> {
    let key = managed(&list(config)).remove(&path).context(CHANGED)?;
    let source = load(base)?.remove(&key).context(CHANGED)?;
    let versions = if source.repo.starts_with("https://") { Vec::new() }
        else { custom_assets(&source.repo, &key)?.into_iter().map(|a| a.tag).collect() };
    let tag = match versions.first() {
        Some(tag) => tag.clone(),
        None => releases::latest_tag(&source.repo)?,
    };
    let available = available(&source, &tag);
    Ok(Update {
        source,
        tag,
        available,
        versions,
    })
}

#[tauri::command]
pub async fn check_mod_update(
    state: State<'_, Launcher>,
    config: Config,
    path: PathBuf,
) -> Reply<Update> {
    let base = state.base.clone();
    async_runtime::spawn_blocking(move || reply(check(&base, &config, path)))
        .await
        .map_err(|e| e.to_string())?
}

// A linked GitHub project can supply a single binary matching the local
// filename. Never guess which DLL inside a multi-mod archive to install.
struct CustomAsset { tag: String, url: String, digest: String, size: u64 }

fn custom_assets(repo: &str, key: &Path) -> Result<Vec<CustomAsset>> {
    ensure!(releases::normalize_repo(repo)? == repo && !repo.starts_with("https://"), "Expected a linked GitHub repository");
    let name = key.file_name().and_then(|n| n.to_str()).context(CHANGED)?;
    if !name.to_ascii_lowercase().ends_with(".asi") && !name.to_ascii_lowercase().ends_with(".dll") { return Ok(Vec::new()); }
    ensure!(name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)), "Unsupported asset filename");
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=100");
    let items: Vec<crate::providers::Release> = serde_json::from_slice(&crate::providers::get(&url,16<<20)?)?;
    let mut result = Vec::new();
    for release in items {
        if release.draft || release.prerelease || crate::providers::version(&release.tag_name).is_none() {continue;}
        let mut matches = release.assets.iter().filter(|a|a.name.eq_ignore_ascii_case(name));
        let Some(asset) = matches.next() else {continue};
        ensure!(matches.next().is_none(),"Duplicate custom mod assets");
        let Some(digest) = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) else {continue};
        ensure!(digest.len()==64 && digest.bytes().all(|b|b.is_ascii_hexdigit()) && (1..=64<<20).contains(&asset.size),"Invalid asset metadata");
        let tag = release.tag_name;
        let url = format!("https://github.com/{repo}/releases/download/{tag}/{}",asset.name);
        result.push(CustomAsset {tag,url,digest:digest.into(),size:asset.size});
    }
    result.sort_by_key(|a| std::cmp::Reverse(crate::providers::version(&a.tag)));
    Ok(result)
}

#[tauri::command]
pub async fn apply_mod_update(state: State<'_,Launcher>,config:Config,path:PathBuf,tag:String) -> Reply<String> {
    let state=state.inner().clone();
    async_runtime::spawn_blocking(move || reply((|| -> Result<String> {
        let root = super::runner(&config)?;
        let key = managed(&list(&config)).remove(&path).context(CHANGED)?;
        let relative = path.strip_prefix(root).context("Custom updates require a mod inside the StG installation")?;
        ensure!(relative.starts_with("mods") || relative.starts_with("plugins"),"Unsupported mod folder");
        let source = load(&state.base)?.remove(&key).context(CHANGED)?;
        let bytes = std::fs::read(&path)?;
        let asset = custom_assets(&source.repo,&key)?.into_iter().find(|a|a.tag==tag).context("No matching verified release file")?;
        let dir = root.join("StG Downloads");
        super::create_dir(&dir)?;
        let package = crate::transfer::Package { url:&asset.url, sha256:&asset.digest, size:asset.size };
        let crate::transfer::Outcome::Verified(download) = package.fetch_github(&dir,||crate::transfer::Action::Continue, |_| Ok(()))? else {
            anyhow::bail!("Download cancelled")
        };
        let data=std::fs::read(download)?;
        use sha2::{Sha256, Digest};
        ensure!(format!("{:x}",Sha256::digest(&data)).eq_ignore_ascii_case(&asset.digest) &&
            crate::providers::vise::native_x64(&data),"Invalid Windows x64 mod");
        let _guard = crate::updater::begin_file_transaction()?;
        let _lock = crate::instance::lock_install(root)?;
        change_mod(&state,||{
            let mut registry = load(&state.base)?;
            ensure!(registry.get(&key)==Some(&source) && std::fs::read(&path)?==bytes
                && managed(&list(&config)).get(&path)==Some(&key),CHANGED);
            registry.get_mut(&key).unwrap().version=tag.clone();
            let backup=crate::updater::replace_components(root,&[(relative.to_owned(),data)],||{
                ensure!(super::matches_pin(&path,&asset.digest.to_uppercase()), "Verification failed");
                save(&state.base,&registry)
            })?;
            Ok(format!("Installed {tag}. Backup: {}",backup.display()))
        }).map_err(anyhow::Error::msg)
    })())).await.map_err(|e|e.to_string())?
}

#[cfg(test)]
mod tests;
