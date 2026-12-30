//! Official release discovery and digest-verified component transactions.
use crate::{
    Config, Launcher, Reply, mods,
    transfer::{Action, Outcome, Package},
};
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
mod achievements;
mod bundled_kerosene;
mod managed;
#[cfg(windows)]
mod stg_plugins;
pub(crate) mod vise;
const K: &str = "ACDevkit/Kerosene";
const V: &str = "letilav0/VISE";
const CURRENT: &str = "0.14.5-alpha";
const ARCHIVE: &str = "499CDBD3E5A0D3D32EBA5689A3531C4BDC996DBF641D42320F0DE3C4D23463EA";
const SIZE: u64 = 11870655;
pub(crate) const BUNDLED_VICEHOOK: [&str; 2] = [
    "269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54",
    bundled_kerosene::VISE_122_HOOK,
];

pub(crate) fn installed_mod_version(name: &str, path: &Path) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "kerosene.asi" => bundled_kerosene::VERSIONS.into_iter()
            .find_map(|(hash, version)| mods::matches_pin(path, hash).then_some(version))
            .or_else(|| managed::verified_version(path)),
        "achievements.dll" => achievements::verified_version(path),
        "vicehook.dll" => BUNDLED_VICEHOOK.into_iter()
            .any(|hash| mods::matches_pin(path, hash)).then_some("0.34.0"),
        #[cfg(windows)]
        "vise_rpc_v2.asi" => stg_plugins::verified_version(path, false),
        #[cfg(windows)]
        "vise_performance_diagnostics.asi" => stg_plugins::verified_version(path, true),
        _ => None,
    }
}
static CANCEL: AtomicBool = AtomicBool::new(false);
static RUN: Mutex<()> = Mutex::new(());
#[derive(Serialize, Default)]
pub(crate) struct Row {
    manual: bool,
    id: String,
    installed: String,
    latest: String,
    update_version: String,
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
fn get(url: &str, size: u64) -> Result<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("StG-Engine-component-check")
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(16))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client.get(url).send().map_err(|e| e.without_url())?;
    ensure!(
        response.status().is_success(),
        "GitHub returned {}. Check network, access or rate limit before retrying.",
        response.status()
    );
    let mut bytes = Vec::new();
    response.take(size + 1).read_to_end(&mut bytes).context("Interrupted release check")?;
    ensure!(bytes.len() as u64 <= size, "Release metadata exceeds size limit");
    Ok(bytes)
}

fn download(root: &Path, package: Package<'_>, progress: &Channel<String>, state: &Launcher) -> Result<Vec<u8>> {
    let dir = root.join("StG Downloads");
    mods::create_dir(&dir)?;
    match package.fetch_github(
        &dir,
        || {
            if CANCEL.load(Ordering::Acquire) {
                Action::Cancel
            } else if state.runner.busy() {
                Action::Pause
            } else {
                Action::Continue
            }
        },
        |p| {
            let text = if p.verifying {
                "Checking cached download".into()
            } else {
                format!("Downloading {}%", p.received * 100 / package.size)
            };
            // A closed window should not invalidate the verified file.
            let _ = progress.send(text);
            Ok(())
        },
    )? {
        Outcome::Verified(path) => {
            // Validate what the installer opens, even if a local process changed the cache after fetch.
            let mut bytes = Vec::new();
            File::open(path)?.take(package.size + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 == package.size
                && format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(package.sha256),
                "Verified archive changed before staging");
            Ok(bytes)
        }
        Outcome::Paused => bail!("Update paused for gameplay. Resume when the game closes."),
        Outcome::Cancelled => bail!("Download cancelled"),
    }
}
fn find_release(releases: Vec<Release>, repo: &str, wanted: Option<&str>) -> Result<(Version, Release)> {
    releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| version(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, r)| match channel(v) {
            "stable" => !r.prerelease,
            "alpha" => repo == K,
            _ => false,
        })
        .filter(|(v, _)| wanted.is_none_or(|tag| v.to_string() == tag))
        .max_by(|a, b| a.0.cmp_precedence(&b.0))
        .context("No supported GitHub release found")
}

fn discover(repo: &str, wanted: Option<&str>) -> Result<(Version, String)> {
    let resource = match wanted {
        Some(tag) => format!("tags/v{tag}"),
        None => "?per_page=10".into(),
    };
    let separator = if wanted.is_some() { "/" } else { "" };
    let bytes = get(
        &format!("https://api.github.com/repos/{repo}/releases{separator}{resource}"),
        4 << 20,
    )?;
    let releases = if wanted.is_some() {
        vec![serde_json::from_slice(&bytes)?]
    } else {
        serde_json::from_slice(&bytes)?
    };
    let (v, r) = find_release(releases, repo, wanted)?;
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
struct OfficialVise {
    version: String,
    stem: String,
    size: u64,
    digest: String,
}

const REVIEWED_RUNNER: &str = "1.2.2";

fn official_vise(tag: &str) -> Result<OfficialVise> {
    let reviewed = match tag {
        "1.2.1" => Some((19_389_362, "b874dc72a866b4664751e998f58dc87a9cf3fdd95afe233f6984e1f7f20348aa")),
        REVIEWED_RUNNER => Some((19_569_618, bundled_kerosene::VISE_122_RUNNER)),
        _ => None,
    };
    if let Some((size, digest)) = reviewed {
        return Ok(OfficialVise {
            version: tag.into(),
            stem: format!("VISE-Runner-Bundle-{tag}-windows-x64"),
            size,
            digest: digest.into(),
        });
    }
    let v = version(tag).context("Invalid VISE release version")?;
    ensure!(v.pre.is_empty() && v.build.is_empty() && v.to_string() == tag, "Expected a stable official VISE version");
    let bytes = get(&format!("https://api.github.com/repos/{V}/releases/tags/v{v}"), 4 << 20)?;
    let (_, release) = find_release(vec![serde_json::from_slice(&bytes)?], V, Some(tag))?;
    let stem = format!("VISE-Runner-Bundle-{v}-windows-x64");
    let name = format!("{stem}.zip");
    let mut assets = release.assets.iter().filter(|asset| asset.name == name);
    let asset = assets.next().context("No official Windows x64 VISE runner asset")?;
    ensure!(assets.next().is_none() && (1..=64 * 1024 * 1024).contains(&asset.size), "Invalid VISE runner asset metadata");
    let digest = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("The official release has no usable SHA-256 asset digest")?;
    Ok(OfficialVise { version: tag.into(), stem, size: asset.size, digest: digest.into() })
}

fn runner_archive(root: &Path, release: &OfficialVise, progress: &Channel<String>, state: &Launcher) -> Result<Vec<u8>> {
    let filename = format!("{}.zip", release.stem);
    let local = root.join(&filename);
    if let Some(meta) = mods::metadata(&local)? {
        ensure!(meta.is_file() && meta.len() == release.size, "Local official runner archive has an unexpected size");
        let bytes = fs::read(local)?;
        ensure!(format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(&release.digest),
            "Local official runner archive failed SHA-256 verification");
        let _ = progress.send("Verified the local official runner archive".into());
        return Ok(bytes);
    }
    let url = format!("https://github.com/{V}/releases/download/v{}/{filename}", release.version);
    download(root, Package { url: &url, size: release.size, sha256: &release.digest }, progress, state)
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
        match discover(repo, None) {
            Ok((v, notes)) => {
                r.latest = v.to_string();
                r.channel = channel(&v).into();
                r.notes = notes
            }
            Err(e) => r.status = format!("Check failed ({e}). "),
        }
    } else {
        r.status = "Official releases unchecked. ".into()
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
        let pending = root.join(".stg-vise-pending");
        match mods::metadata(&pending) {
            Ok(None) => {}
            Ok(Some(_)) => {
                r.status.push_str("VISE update interrupted. Open .stg-vise-pending in the StG folder for the backup location and keep the game closed until recovery.");
                return r;
            }
            Err(error) => {
                r.status.push_str(&format!("Cannot verify the VISE transaction state. {error}"));
                return r;
            }
        }
        if r.installed != "0.7.1" {
            match vise::modern_ready(root) {
                Ok(installed) => {
                    r.installed = installed;
                    r.status.push_str("Official VISE runner. Custom plugins are managed separately. ");
                    r.actions.push("repair".into());
                    if vise::RunnerChange::Older.matches("1.2.1", &r.installed) {
                        r.actions.push("install 1.2.1".into());
                    }
                    let target = if r.latest.is_empty() && online { REVIEWED_RUNNER } else { &r.latest };
                    if version(target) > version(&r.installed) {
                        match official_vise(target) {
                            Ok(_) => {
                                r.update_version = target.to_owned();
                                r.actions.push("update".into());
                                r.status.push_str("Official bundle update available. Custom plugin compatibility may need follow-up.");
                            }
                            Err(error) => r.status.push_str(&format!("Update blocked. {error}")),
                        }
                    }
                }
                Err(error) => {
                    r.status.push_str(&format!("Update blocked. {error}"));
                    if let Ok(installed) = vise::repair_ready(root) {
                        r.installed = installed;
                        r.actions.push("repair".into());
                        r.status.push_str(" Repair can restore the missing foundation files.");
                    } else if vise::fresh_ready(root).is_ok() && !r.latest.is_empty() {
                        match official_vise(&r.latest) {
                            Ok(_) => {
                                r.actions.push("install".into());
                                r.status = "Verified official VISE foundation available. Optional plugins are separate.".into();
                            }
                            Err(error) => r.status = format!("Installation blocked. {error}"),
                        }
                    }
                }
            }
            return r;
        }
        let local = root.join(format!("{}.zip", vise::NAME));
        let local_available = match mods::metadata(&local) {
            Ok(entry) => entry.is_some(),
            Err(error) => {
                r.status.push_str(&format!("Cannot verify the local VISE archive path. {error}"));
                return r;
            }
        };
        advise_vise(&mut r, || vise::ready(root), || {
            if local_available {
                ensure!(mods::matches_pin(&local, vise::ARCHIVE), "Local VISE archive failed SHA-256 verification");
            } else {
                discover(V, Some(vise::VERSION))?;
            }
            Ok(())
        }, local_available);
        return r;
    }
    // The official VISE bundle owns this layout. A standalone Kerosene
    // transaction would conflict with the already-installed root ViceHook.
    if mods::check_dir(&root.join("plugins")).unwrap_or(false)
        && ["56ADBC3049CD710E0D89271B681FF76AC324AB35DB83F56A9BA964A218690F17",
            "269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54", bundled_kerosene::VISE_122_HOOK]
            .iter().any(|pin| mods::matches_pin(&root.join("ViceHook.dll"), pin))
        && mods::metadata(&root.join("mods/ViceHook.dll")).is_ok_and(|entry| entry.is_none())
        && mods::metadata(&root.join("mods/Kerosene.asi")).is_ok_and(|entry| entry.is_none())
    {
        let active = root.join("plugins/Kerosene.asi");
        let parked = root.join("plugins/Kerosene.asi.disabled");
        let state = match (mods::metadata(&active), mods::metadata(&parked)) {
            (Ok(Some(_)), Ok(None)) => Some((&active, "Enabled")),
            (Ok(None), Ok(Some(_))) => Some((&parked, "Disabled")),
            _ => None,
        };
        if let Some((file, state)) = state
            && let Some((_, version)) = bundled_kerosene::VERSIONS.iter().find(|(hash, _)| mods::matches_pin(file, hash))
        {
            r.installed = (*version).into();
            r.manual = true;
            r.status = format!("{state} · Installed with a single VISE ViceHook.");
            if *version == "0.14.5-alpha" {
                if bundled_kerosene::available(root).unwrap_or(false) {
                    r.manual = false;
                    r.update_version = "0.15.0-alpha".into();
                    r.actions.push("update".into());
                    r.status.push_str(" A verified update is available for this VISE foundation.");
                } else {
                    r.status.push_str(" Update VISE first. The reviewed VISE transition includes the bundled Kerosene update.");
                }
            }
            return r;
        }
    }
    if let Err(e) = managed::inventory(root, &mut r) {
        r.actions.clear();
        r.status.push_str(&format!("Blocked. {e}"))
    }
    if r.actions.iter().any(|action| action == "update") {
        r.update_version.clone_from(&r.latest);
    }
    r
}

fn advise_vise(
    row: &mut Row,
    ready: impl FnOnce() -> Result<()>,
    verify_release: impl FnOnce() -> Result<()>,
    local_available: bool,
) {
    if row.installed == vise::VERSION {
        row.status.push_str("The reviewed VISE 0.9.7 core and proxy are installed. ");
    }
    if version(&row.latest) > version(vise::VERSION) {
        row.status.push_str(&format!(
            "VISE {} is check-only. Its runner has no reviewed migration for StG’s standalone ViceHook, recorder and plugins. ",
            row.latest
        ));
    }
    if row.installed == vise::VERSION {
        return;
    }
    if row.latest.is_empty() && !local_available {
        row.status.push_str("Check official releases for the reviewed VISE package.");
        return;
    }
    match ready().and_then(|_| {
        if local_available || row.latest != vise::VERSION {
            verify_release()?;
        }
        Ok(())
    }) {
        Ok(()) => {
            row.update_version = vise::VERSION.into();
            row.actions.push("update".into());
            row.status.push_str("Verified upgrade to 0.9.7 available. Keeps standalone ViceHook and mod settings.");
        }
        Err(e) => row.status.push_str(&format!("Update blocked. {e}")),
    }
}
#[tauri::command]
pub(crate) async fn provider_check(online: bool) -> Reply<Vec<Row>> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply(root().map(|root| vec![
            row(&root, K, online),
            row(&root, V, online),
            achievements::inventory(&root, online),
            #[cfg(windows)]
            stg_plugins::inventory(&root, online, true),
            #[cfg(windows)]
            stg_plugins::inventory(&root, online, false),
        ]))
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
    if id == "kerosene" && version == "0.15.0-alpha" && bundled_kerosene::available(&root).unwrap_or(false) {
        ensure!(matches!(action.as_str(), "update" | "auto_update") && !state.runner.busy(), "Stop gameplay before updating");
        let release = official_vise("1.2.1")?;
        let bytes = runner_archive(&root, &release, &progress, &state)?;
        cancelled()?;
        let _guard = crate::updater::begin_file_transaction()?;
        let _installation = crate::instance::lock_install(&root)?;
        return crate::change_mod(&state, || bundled_kerosene::apply(&root, &release, &bytes))
            .map_err(anyhow::Error::msg);
    }
    #[cfg(windows)]
    if matches!(id.as_str(), "rpc" | "recording") {
        return stg_plugins::apply(&root, &state, &id, &action, &version, &progress);
    }
    if id == "achievements" {
        return achievements::apply(&root, &state, &action, &version, &progress);
    }
    if id == "vise" {
        ensure!(matches!(action.as_str(), "update" | "auto_update" | "repair" | "install" | "install 1.2.1"), "Unsupported VISE action");
        let repair = action == "repair";
        let fresh = action == "install";
        let change = match action.as_str() {
            "repair" => vise::RunnerChange::Repair,
            "install 1.2.1" => vise::RunnerChange::Older,
            _ => vise::RunnerChange::Update,
        };
        let legacy = version == vise::VERSION && mods::matches_pin(&root.join("vise_core.dll"), mods::CORE);
        if !legacy || repair || fresh || matches!(change, vise::RunnerChange::Older) {
            ensure!(!state.runner.busy(), "Stop gameplay before updating");
            let _ = progress.send("Checking official VISE asset and local ownership".into());
            let release = official_vise(&version)?;
            if fresh {
                vise::fresh_ready(&root)?;
            } else {
                let installed = if repair { vise::repair_ready(&root)? } else { vise::modern_ready(&root)? };
                ensure!(change.matches(&version, &installed),
                    "VISE release does not match the requested operation");
            }
            cancelled()?;
            let bytes = runner_archive(&root, &release, &progress, &state)?;
            let _ = progress.send("Verifying official VISE archive and staging files".into());
            if fresh {
                let entries = vise::fresh_plan(&root, &release, bytes)?;
                cancelled()?;
                let _guard = crate::updater::begin_file_transaction()?;
                let _installation = crate::instance::lock_install(&root)?;
                return crate::change_mod(&state, || {
                    let cfg = Config::read_saved(&state.base)?.context("Save your game settings first")?;
                    ensure!(cfg.paths.larp_exe == root.join("stg-engine.exe"), "Select the paired local StG core first");
                    vise::fresh_install(&root, &release, entries)
                }).map_err(anyhow::Error::msg);
            }

            cancelled()?;
            let _guard = crate::updater::begin_file_transaction()?;
            let _installation = crate::instance::lock_install(&root)?;
            return crate::change_mod(&state, || {
                let cfg = Config::read_saved(&state.base)?.context("Save your game settings first")?;
                ensure!(cfg.paths.larp_exe == root.join("stg-engine.exe"), "Select the paired local StG core first");
                let (expected, entries) = vise::modern_plan(&root, &release, bytes, change)?;
                vise::modern_install(&root, &release, expected, entries, change)
            }).map_err(anyhow::Error::msg);
        }
        ensure!(action == "update", "Legacy VISE migration needs your approval");
        ensure!(!state.runner.busy(), "Stop gameplay before updating");
        vise::ready(&root)?;
        let local = root.join(format!("{}.zip", vise::NAME));
        let bytes = if let Some(meta) = mods::metadata(&local)? {
            ensure!(meta.is_file() && meta.len() == vise::SIZE, "Unexpected local VISE archive");
            let _ = progress.send("Reading local reviewed archive".into());
            fs::read(local)?
        } else {
            let _ = progress.send("Checking official VISE release".into());
            discover(V, Some(vise::VERSION))?;
            download(&root, Package {
                url: &format!("https://github.com/{V}/releases/download/v{version}/{}.zip", vise::NAME),
                size: vise::SIZE,
                sha256: vise::ARCHIVE,
            }, &progress, &state)?
        };
        let _ = progress.send("Verifying VISE archive and staging files".into());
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
        ensure!(discover(K, None)?.0.to_string() == CURRENT, "Release changed. Refresh first.");
        cancelled()?;
        ensure!(!state.runner.busy(), "Retry after closing the game");
        let bytes = download(&root, Package {
            url: &format!("https://github.com/{K}/releases/download/v{CURRENT}/Kerosene-{CURRENT}-larp.zip"),
            size: SIZE,
            sha256: ARCHIVE,
        }, &progress, &state)?;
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
    fn vise_check_only_latest_preserves_the_reviewed_upgrade() -> Result<()> {
        let releases = || -> Result<Vec<Release>> {
            Ok(serde_json::from_str(r#"[
                {"tag_name":"v0.9.8","draft":false,"prerelease":false,"assets":[]},
                {"tag_name":"v0.9.7","draft":false,"prerelease":false,"assets":[]}
            ]"#)?)
        };
        assert_eq!(find_release(releases()?, V, None)?.0.to_string(), "0.9.8");
        assert_eq!(find_release(releases()?, V, Some(vise::VERSION))?.0.to_string(), "0.9.7");

        let mut row = Row { installed: "0.9.7".into(), latest: "0.9.8".into(), ..Default::default() };
        advise_vise(&mut row, || panic!("already installed"), || panic!("unreviewed"), false);
        assert!(row.status.contains("0.9.8 is check-only"));
        assert!(row.actions.is_empty());

        let mut row = Row { installed: "0.7.1".into(), latest: "0.9.8".into(), ..Default::default() };
        advise_vise(&mut row, || Ok(()), || Ok(()), false);
        assert_eq!(row.latest, "0.9.8");
        assert_eq!(row.update_version, "0.9.7");
        assert_eq!(row.actions, ["update"]);

        let mut row = Row { installed: "0.7.1".into(), ..Default::default() };
        advise_vise(&mut row, || Ok(()), || bail!("Checksum mismatch"), true);
        assert!(row.actions.is_empty());
        assert!(row.status.contains("Checksum mismatch"));
        Ok(())
    }

    #[test]
    fn vise_transaction_restores_originals_on_failed_verification() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        let core = PathBuf::from("vise_core.dll");
        let plugin = PathBuf::from("plugins/vise-mnk.asi");
        fs::write(root.join(&core), b"original")?;
        let entries = [
            (core.clone(), b"candidate".to_vec()),
            (plugin.clone(), b"new plugin".to_vec()),
        ];
        let result = crate::updater::replace_components(root, &entries, || {
            assert_eq!(fs::read(root.join(&core))?, b"candidate");
            bail!("Verification failed")
        });
        assert!(result.unwrap_err().to_string().contains("Verification failed"));
        assert_eq!(fs::read(root.join(core))?, b"original");
        assert!(!root.join(plugin).exists());
        assert!(!root.join(".stg-vise-pending").exists());
        Ok(())
    }

    #[test]
    #[ignore = "Set STG_TEST_VISE to the reviewed official 0.9.7 Windows ZIP"]
    fn vise_reviewed_archive_contains_only_selected_migration_files() -> Result<()> {
        let path = std::env::var_os("STG_TEST_VISE").context("Missing STG_TEST_VISE")?;
        let entries = vise::package(fs::read(path)?)?;
        assert_eq!(entries.len(), 5);
        assert!(entries.iter().all(|(path, _)| !path.ends_with("vise-luau.asi") && !path.ends_with("ViceHook.dll")));
        assert!(entries.iter().any(|(path, data)| {
            path.ends_with("vise_core.dll") && format!("{:X}", Sha256::digest(data)) == vise::CORE
        }));
        Ok(())
    }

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
            ensure!(discover(K, None)?.0.to_string() == CURRENT, "New release");
            let dir = tempfile::tempdir()?;
            let url = format!("https://github.com/{K}/releases/download/v{CURRENT}/Kerosene-{CURRENT}-larp.zip");
            let pkg = Package { url: &url, size: SIZE, sha256: ARCHIVE };
            let Outcome::Verified(path) = pkg.fetch_github(dir.path(), || Action::Continue, |_| Ok(()))? else {
                bail!("Live transfer did not complete");
            };
            fs::read(path)?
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
