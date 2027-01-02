//! Only native, authenticated entries may select executable content. No manifest commands.
use crate::{
    Config, Launcher, Reply, mods,
    transfer::{Action, Outcome, Package, Progress},
};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, ipc::Channel};
pub(crate) const VERSION: &str = "0.1.0-rc.6";
const NAMES: &[&str] = &[
    "vise-mnk.asi",
    "vise-vfs.asi",
    "Vise_RPC_V2.asi",
];
static FEED: Mutex<Option<Feed>> = Mutex::new(None);
static RUN: Mutex<()> = Mutex::new(());
static CONTROL: AtomicU8 = AtomicU8::new(0);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Feed {
    schema: u32,
    channel: String,
    expires: u64,
    items: Vec<Item>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    version: String,
    date: String,
    notes: String,
    url: String,
    size: u64,
    sha256: String,
    minimum: String,
    runtime: String,
    source: String,
    license: String,
    architecture: String,
    game: String,
    dependencies: Vec<String>,
    mods: String,
    abi: String,
    previous: Option<String>,
}
fn hex<const N: usize>(s: &str) -> Result<[u8; N]> {
    ensure!(s.len() == 2 * N && s.is_ascii(), "Invalid hex length");
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?
    }
    Ok(out)
}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn verify(bytes: &[u8], key: &[u8], channel: &str, origin: &str) -> Result<Feed> {
    ensure!(bytes.len() <= 524288, "Catalog too large");
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(
            envelope.payload.as_bytes(),
            &hex::<64>(&envelope.signature)?,
        )
        .map_err(|_| anyhow::anyhow!("Untrusted catalog signature"))?;
    let feed: Feed = serde_json::from_str(&envelope.payload)?;
    ensure!(
        feed.schema == 1
            && feed.channel == channel
            && feed.expires > now()?
            && feed.items.len() <= 64,
        "Expired or incompatible catalog"
    );
    let mut seen = std::collections::HashSet::new();
    for i in &feed.items {
        ensure!(
            seen.insert(&i.id)
                && (matches!(i.id.as_str(), "engine" | "game") || NAMES.contains(&i.id.as_str())),
            "Unapproved or duplicate component"
        );
        let url = reqwest::Url::parse(&i.url)?;
        ensure!(
            url.scheme() == "https"
                && url.origin().ascii_serialization() == origin
                && url.username().is_empty()
                && url.password().is_none(),
            "Untrusted package origin"
        );
        hex::<32>(&i.sha256)?;
        if let Some(h) = &i.previous {
            hex::<32>(h)?;
        }
        ensure!(
            i.size > 0
                && !i.license.is_empty()
                && !i.source.is_empty()
                && !i.date.is_empty()
                && !i.mods.is_empty(),
            "Missing package metadata"
        );
        Version::parse(&i.minimum)?;
        if i.id != "game" {
            Version::parse(&i.version)?;
        }
    }
    Ok(feed)
}
// The public build uses the official GitHub release assets. Private signed
// distributions keep their original, separately configured trust root.
fn github_feed(channel: &str) -> Result<Feed> {
    const REPO: &str = "DevMart07/StG-Engine";
    const NAME: &str = "StG-Engine-Setup.exe";
    #[derive(Deserialize)]
    struct Release { tag_name: String, published_at: Option<String>, draft: bool, prerelease: bool, assets: Vec<Asset> }
    #[derive(Deserialize)]
    struct Asset { name: String, size: u64, digest: Option<String> }
    let bytes = crate::providers::get(&format!("https://api.github.com/repos/{REPO}/releases?per_page=30"), 4 << 20)?;
    let releases: Vec<Release> = serde_json::from_slice(&bytes)?;
    let mut feed = Feed { schema:1, channel:channel.into(), expires:now()?+3600, items:Vec::new() };
    let current = release_order(VERSION)?;
    let Some((version, release)) = releases.into_iter().filter(|r| !r.draft && r.published_at.is_some())
        .filter_map(|r| {
            let v = Version::parse(r.tag_name.strip_prefix('v')?).ok()?;
            let wanted = match channel {
                "stable" => !r.prerelease && v.pre.is_empty(),
                "development" => v.pre.is_empty() || v.pre.as_str().starts_with("rc."),
                "experimental" => true,
                _ => false,
            };
            (wanted && v.cmp_precedence(&current).is_gt() && r.tag_name == format!("v{v}")).then_some((v,r))
        }).max_by(|a,b| a.0.cmp_precedence(&b.0)) else { return Ok(feed) };
    let asset = |name:&str| -> Result<(&Asset,String)> {
        let mut matches = release.assets.iter().filter(|a| a.name == name);
        let entry = matches.next().context("Missing StG release asset")?;
        ensure!(matches.next().is_none(), "Duplicate release asset");
        let digest = entry.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).context("Missing GitHub asset digest")?;
        hex::<32>(digest)?;
        Ok((entry,digest.to_owned()))
    };
    let (setup, sha256) = asset(NAME)?;
    let (checksum, checksum_hash) = asset("StG-Engine-Setup.exe.sha256")?;
    ensure!((1..=1024).contains(&checksum.size) && (1..=1<<30).contains(&setup.size),"Unexpected asset size");
    let url = format!("https://github.com/{REPO}/releases/download/{}/{NAME}",release.tag_name);
    let sum_url = format!("{url}.sha256");
    let dir = downloads()?;
    let package = Package {url:&sum_url, size:checksum.size,sha256:&checksum_hash};
    let Outcome::Verified(path) = package.fetch_github(&dir,||Action::Continue, |_| Ok(()))? else {bail!("Could not retrieve release checksum")};
    ensure!(fs::read_to_string(path)?.trim().eq_ignore_ascii_case(&format!("{sha256}  {NAME}")), "Installer checksum differs from GitHub");
    let item = Item { id:"engine".into(),version:version.to_string(),date:release.published_at.unwrap_or_default(),
        notes:format!("Official GitHub release {}",release.tag_name),url,size:setup.size,sha256,
        minimum:VERSION.into(),runtime:"0.8.1".into(),source:REPO.into(),license:"GPL-3.0-or-later".into(),
        architecture:"windows-x64".into(),game:"1.0.2.1".into(),dependencies:vec![],mods:"preserve".into(),
        abi:String::new(),previous:None };
    compatible(&item)?;
    feed.items.push(item);
    Ok(feed)
}

fn load(channel: &str) -> Result<Feed> {
    ensure!(
        matches!(channel, "stable" | "development" | "experimental"),
        "Unknown channel"
    );
    if option_env!("STG_FEED_ORIGIN").is_none() && option_env!("STG_FEED_ED25519").is_none() {
        return github_feed(channel);
    }
    let base = option_env!("STG_FEED_ORIGIN")
        .context("No authorised StG feed configured for this channel.")?;
    let key = hex::<32>(option_env!("STG_FEED_ED25519").context("Signing key unavailable")?)?;
    let origin = reqwest::Url::parse(base)?;
    ensure!(
        origin.scheme() == "https" && origin.origin().ascii_serialization() == base,
        "Invalid distribution origin"
    );
    let mut buf = Vec::new();
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .get(format!("{base}/{channel}.json"))
        .send()?
        .error_for_status()?
        .take(524289)
        .read_to_end(&mut buf)?;
    verify(&buf, &key, channel, base)
}

fn compatible(item: &Item) -> Result<()> {
    compatible_with(item, VERSION)
}
// SemVer sorts numeric "9" before alphanumeric "8D". Translate just the
// legacy release family for ordering, never rewrite signed metadata.
fn release_order(raw: &str) -> Result<Version> {
    let mut v = Version::parse(raw)?;
    if (v.major, v.minor, v.patch) == (0, 1, 0) {
        if let [b'd', b'e', b'v', b'.', b'8', letter @ b'A'..=b'D'] = *v.pre.as_bytes() {
            v.pre = semver::Prerelease::new(&format!("dev.8.{}", letter - b'A' + 1))?;
        }
    }
    Ok(v)
}

fn compatible_with(item: &Item, installed: &str) -> Result<()> {
    let current = release_order(installed)?;
    ensure!(
        item.architecture == "windows-x64"
            && item.runtime == "0.8.1"
            && item.game == "1.0.2.1"
            && release_order(&item.minimum)?.cmp_precedence(&current).is_le(),
        "Incompatible update"
    );
    ensure!(!item.sha256.eq_ignore_ascii_case("6607AEE7DB670825B49363A04A9BB8A00C2858A844F25C6E91D1F2D6544DCAED"), "Blocked legacy Luau package");
    match item.id.as_str() {
        "engine" => ensure!(
            release_order(&item.version)?.cmp_precedence(&current).is_gt()
                && item.dependencies.is_empty()
                && item.mods == "preserve"
                && item.size <= 1 << 30,
            "No compatible StG upgrade"
        ),
        "game" => ensure!(
            item.version == item.game && item.dependencies.is_empty(),
            "Unsupported game package"
        ),
        id => ensure!(
            NAMES.contains(&id)
                && item.abi == "1.8"
                && item.mods == installed
                && item.dependencies == ["vise-core-0.7.1", "vise-xinput"]
                && item.size < 64 << 20,
            "Incompatible mod requirements"
        ),
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn catalog_check(channel: String) -> Reply<Feed> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply((|| {
            let _run = RUN
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Download in progress"))?;
            *FEED.lock().unwrap() = None;
            let feed = load(&channel)?;
            *FEED.lock().unwrap() = Some(feed.clone());
            Ok(feed)
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}
fn item(id: &str, digest: &str) -> Result<Item> {
    let feed = FEED.lock().unwrap();
    let feed = feed.as_ref().context("Check for updates first")?;
    ensure!(feed.expires > now()?, "Refresh expired release details");
    let i = feed
        .items
        .iter()
        .find(|i| i.id == id && i.sha256 == digest)
        .context("Release changed. Refresh first.")?;
    compatible(i)?;
    Ok(i.clone())
}
fn root() -> Result<PathBuf> {
    let root = std::env::current_exe()?
        .parent()
        .context("Launcher location unavailable")?
        .to_owned();
    ensure!(mods::check_dir(&root)?, "Invalid application folder");
    Ok(root)
}
fn downloads() -> Result<PathBuf> {
    let dir = root()?.join("StG Downloads");
    mods::create_dir(&dir)?;
    Ok(dir)
}
#[tauri::command]
pub(crate) fn catalog_control(cancel: bool) {
    CONTROL.store(if cancel { 2 } else { 1 }, Ordering::Release)
}

#[tauri::command]
pub(crate) async fn catalog_fetch(
    app: tauri::AppHandle,
    id: String,
    digest: String,
    pause: bool,
    progress: Channel<Progress>,
) -> Reply<Option<PathBuf>> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply((|| {
            let _run = RUN
                .try_lock()
                .map_err(|_| anyhow::anyhow!("A download is already running"))?;
            let desc = item(&id, &digest)?;
            CONTROL.store(0, Ordering::Release);
            let state = app.state::<Launcher>();
            let package = Package {
                url: &desc.url,
                size: desc.size,
                sha256: &desc.sha256,
            };
            let fetch = if desc.id == "engine" && desc.url.starts_with("https://github.com/DevMart07/StG-Engine/releases/download/") {
                Package::fetch_github
            } else { Package::fetch };
            match fetch(&package,
                &downloads()?,
                || match CONTROL.load(Ordering::Acquire) {
                    2 => Action::Cancel,
                    1 => Action::Pause,
                    _ if pause && state.runner.busy() => Action::Pause,
                    _ => Action::Continue,
                },
                |p| Ok(progress.send(p)?),
            )? {
                Outcome::Verified(path) => Ok(Some(path)),
                Outcome::Paused => bail!("Paused · resume when ready"),
                Outcome::Cancelled => Ok(None),
            }
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}
fn valid_asi(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.starts_with(b"MZ") && bytes.len() >= 64,
        "Missing PE header"
    );
    let pos = u32::from_le_bytes(bytes[60..64].try_into()?) as usize;
    let h = bytes.get(pos..pos + 26).context("Truncated PE")?;
    ensure!(
        &h[..6] == b"PE\0\0\x64\x86" && h[23] & 0x20 != 0 && h[24..26] == [11, 2],
        "Expected an x64 plugin DLL"
    );
    Ok(())
}
pub(crate) fn game_package(path: &Path) -> Result<File> {
    let digest = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Missing verified game digest")?;
    let i = item("game", digest)?;
    ensure!(
        path == downloads()?.join(format!("{digest}.verified")),
        "Unexpected game package path"
    );
    verified(path, &i)
}
fn verified(path: &Path, i: &Item) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    ensure!(
        mods::metadata(path)?.is_some_and(|m| m.is_file() && m.len() == i.size),
        "Download first"
    );
    let mut f = File::options().read(true).share_mode(1).open(path)?;
    let mut sha = Sha256::new();
    std::io::copy(&mut f, &mut sha)?;
    ensure!(
        sha.finalize()[..] == hex::<32>(&i.sha256)?,
        "Package changed. Download again."
    );
    std::io::Seek::rewind(&mut f)?;
    Ok(f)
}
fn plugin_dir(root: &Path, config: &Config) -> Result<PathBuf> {
    ensure!(
        mods::vise_root(config)? == Some(root)
            && mods::proxy(root)? == root.join("xinput1_4.dll")
            && mods::matches_pin(&root.join("vise_core.dll"), mods::CORE)
            && mods::matches_pin(&root.join("xinput1_4.dll"), mods::ADAPTER),
        "Compatibility unknown. Check VISE and its proxy."
    );
    ensure!(
        crate::first_run::image_version(&config.paths.game_dir.join(crate::config::GAME_EXE))
            .is_some(),
        "Unsupported game version"
    );
    let dir = mods::vise_config(root)?.plugins;
    ensure!(
        dir == root.join("plugins") && mods::check_dir(&dir)?,
        "Use manual updates for custom plugin folders."
    );
    Ok(dir)
}
fn mod_action(dir: &Path, i: &Item, download: &Path, remove: bool) -> Result<()> {
    ensure!(NAMES.contains(&i.id.as_str()), "Manual update required");
    let current = mods::scan(dir, Some("asi"))?
        .into_iter()
        .find(|m| m.name.eq_ignore_ascii_case(&i.id));
    let dest = dir.join(&i.id);
    if let Some(existing) = current {
        ensure!(
            !existing.conflict && existing.enabled,
            "Disabled or duplicate plugin. No change."
        );
        if remove {
            ensure!(
                mods::matches_pin(&dest, &i.sha256.to_uppercase()),
                "Only matching managed versions can be removed"
            );
            let parked = dir.join(".stg-removed");
            mods::create_dir(&parked)?;
            mods::rename_new(&dest, &parked.join(&i.id))?;
            return Ok(());
        }
        ensure!(
            i.previous
                .as_ref()
                .is_some_and(|pin| mods::matches_pin(&dest, &pin.to_uppercase())),
            "Installed version unknown or already current"
        );
    } else {
        ensure!(
            !remove
                && i.previous.is_none()
                && !dir.join(".stg-removed").join(&i.id).try_exists()?,
            "Manual installation required"
        );
    }
    let mut bytes = Vec::new();
    verified(download, i)?.read_to_end(&mut bytes)?;
    valid_asi(&bytes)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    ensure!(
        mods::matches_pin(tmp.path(), &i.sha256.to_uppercase()),
        "Staged file changed"
    );
    if let Some(pin) = &i.previous {
        retain_previous(dir, &dest, pin)?;
        ensure!(
            mods::matches_pin(&dest, &pin.to_uppercase()),
            "Plugin changed"
        );
        tmp.persist(&dest)?;
    } else {
        tmp.persist_noclobber(&dest)?;
    }
    Ok(())
}

// Keep only known content under a non-loadable name. Never overwrite an
// existing recovery file, including after an interrupted replacement.
fn retain_previous(dir: &Path, dest: &Path, pin: &str) -> Result<()> {
    hex::<32>(pin)?;
    let recovery = dir.join(".stg-previous");
    mods::create_dir(&recovery)?;
    let saved = recovery.join(format!("{}.bak", pin.to_ascii_lowercase()));
    let expected = pin.to_ascii_uppercase();
    if !saved.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(&recovery)?;
        std::io::copy(&mut File::open(dest)?, &mut tmp)?;
        tmp.as_file().sync_all()?;
        ensure!(mods::matches_pin(tmp.path(), &expected), "Previous plugin changed");
        tmp.persist_noclobber(&saved)?;
    }
    ensure!(mods::matches_pin(&saved, &expected), "Check the plugin recovery copy");
    Ok(())
}

// Locally validated builds only. Do not assign a version to an ASI without release metadata.
fn approved(name: &str) -> Option<&'static str> {
    match name {
        "Vise_RPC_V2.asi" => {
            Some("CAC86950D3CDB6E54C78BF1A5D461165F07C1BDC87FF0B64845DEFBF5E82F5E1")
        }
        "vise-mnk.asi" => Some("6D7583FD1A0A08C03E0DAEC527CE0602C2EFA8E8C0F5BF5330ABE7D695F384FA"),
        "vise-vfs.asi" => Some("55E9961450505F916E128784D9560AF049788755EEBCCCBAED1DE0C4409EADF7"),
        _ => None,
    }
}

#[tauri::command]
pub(crate) async fn catalog_local(
    app: tauri::AppHandle,
    id: String,
    file: Option<PathBuf>,
) -> Reply<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Launcher>();
        crate::change_mod(&state, || {
            let _guard = crate::updater::begin_file_transaction()?;
            let root = root()?;
            let _lock = crate::instance::lock_install(&root)?;
            let config =
                Config::read_saved(&state.base)?.context("Save your game settings first")?;
            let dir = plugin_dir(&root, &config)?;
            let hash = approved(&id).context("Manual update required")?;
            let list = mods::list(&config);
            ensure!(
                list.warnings.is_empty()
                    && !list.mods.iter().any(|m| m.name.eq_ignore_ascii_case(&id)),
                "Resolve mod conflicts first"
            );
            let dest = dir.join(&id);
            let parked = dir.join(".stg-removed");
            let existing = mods::scan(&dir, Some("asi"))?
                .into_iter()
                .find(|f| f.name.eq_ignore_ascii_case(&id));
            if let Some(path) = file {
                ensure!(
                    existing.is_none() && !parked.join(&id).try_exists()?,
                    "Existing or disabled mod preserved"
                );
                ensure!(
                    path.is_absolute()
                        && path
                            .file_name()
                            .is_some_and(|s| s.eq_ignore_ascii_case(id.as_str()))
                        && mods::matches_pin(&path, hash),
                    "Unrecognised local file. Select the reviewed version."
                );
                let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
                let mut bytes = Vec::new();
                File::open(path)?.take(64 << 20).read_to_end(&mut bytes)?;
                valid_asi(&bytes)?;
                tmp.write_all(&bytes)?;
                tmp.as_file().sync_all()?;
                ensure!(mods::matches_pin(tmp.path(), hash), "File changed");
                tmp.persist_noclobber(dest)?;
                Ok("Verified local plugin installed.".into())
            } else {
                ensure!(
                    existing.is_some_and(|f| f.enabled && !f.conflict)
                        && mods::matches_pin(&dest, hash),
                    "Unrecognised, disabled or conflicting mod"
                );
                mods::create_dir(&parked)?;
                mods::rename_new(&dest, &parked.join(&id))?;
                Ok("Removed from active plugins. Original kept in plugins/.stg-removed.".into())
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub(crate) struct Installed {
    local: &'static str,
    name: String,
    version: String,
    status: String,
}
#[tauri::command]
pub(crate) async fn catalog_inventory(config: Config) -> Reply<Vec<Installed>> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply((|| {
            let root = root()?;
            let plugins = mods::vise_config(&root)?.plugins;
            let allowed = plugin_dir(&root, &config).is_ok();
            let scan = mods::scan(&plugins, Some("asi"))?;
            let snapshot = FEED.lock().unwrap().clone();
            let time = now()?;
            let feed = snapshot.filter(|f| f.expires > time);
            let mut rows = Vec::new();
            if let Some(i) = feed.as_ref().and_then(|f| f.items.iter().find(|i| i.id == "engine")) {
                let status = if compatible(i).is_err() {
                    "No compatible upgrade"
                } else if fs::read_to_string(root.join(".stg-owner")).ok() != Some(format!("StG Engine {VERSION}")) {
                    "Manual update required for this development installation"
                } else {
                    "Compatible update available"
                };
                rows.push(Installed {
                    local: "", name: i.id.clone(), version: VERSION.into(), status: status.into(),
                });
            }
            for name in NAMES.iter().copied().chain([
                mods::REC,
                "vise_core.dll",
                "ViceHook.dll",
                "Kerosene.asi",
                "Achievements.dll",
            ]) {
                let path = if name == "vise_core.dll" {
                    root.join(name)
                } else if NAMES.contains(&name) || name == mods::REC {
                    plugins.join(name)
                } else if name == "ViceHook.dll" && mods::metadata(&root.join(name)).is_ok_and(|entry| entry.is_some()) {
                    root.join(name)
                } else {
                    root.join("mods").join(name)
                };
                let found = scan.iter().find(|m| m.name.eq_ignore_ascii_case(name));
                let mut version = if name == "vise_core.dll" && mods::matches_pin(&path, mods::CORE)
                {
                    "0.7.1"
                } else if name == "Kerosene.asi"
                    && mods::matches_pin(
                        &path,
                        "8321B7124935A1C71FE711380E0146CE3C87551AC836508C0FB6C2542573FDA7",
                    )
                {
                    "0.13.5-alpha"
                } else if name == "ViceHook.dll"
                    && mods::matches_pin(
                        &path,
                        "52D79F182A0486EDDD4FCC830918D12BA18F92AAC5DB484493AF648F5B3D726B",
                    )
                {
                    "0.15.0"
                } else if name == "ViceHook.dll" && path == root.join(name)
                    && ["269EAD21C13AC73069191A5B5827A78FFABC15B787DAB1CEC468DAF1E809DC54",
                        "2A006C2FB1532A7D496FD7C6753493864BA6A39E03C024C3022D40CC6000497A"]
                        .iter().any(|digest| mods::matches_pin(&path, digest))
                {
                    "0.34.0 (VISE bridge)"
                } else if found.is_some() || path.is_file() {
                    "Installed · version unknown"
                } else if name == mods::REC && mods::metadata(&plugins.join(format!("{name}.stg-off"))).is_ok_and(|entry| entry.is_some())
                {
                    "Installed · disabled"
                } else if name == mods::REC && root.join("diagnostics").join(name).is_file() {
                    "Available to enable in Tools"
                } else {
                    "Not detected"
                };
                let mut status = if NAMES.contains(&name) && approved(name).is_some_and(|pin| mods::matches_pin(&path, pin)) {
                    "Reviewed local build • no signed update selected"
                } else if name == mods::REC && version == "Installed · disabled" {
                    "Enable Performance Recording in Tools. The launcher verifies it before play."
                } else if version == "0.34.0 (VISE bridge)" {
                    "Verified in the StG installation folder. Managed with VISE."
                } else {
                    "Manual management • compatibility unverified"
                };
                if let Some(i) = feed
                    .as_ref()
                    .and_then(|f| f.items.iter().find(|i| i.id == name))
                {
                    status = if found.is_some_and(|m| m.conflict || !m.enabled) {
                        "Disabled or duplicate"
                    } else if mods::matches_pin(&path, &i.sha256.to_uppercase()) {
                        version = &i.version;
                        "Up to date"
                    } else if compatible(i).is_err() {
                        "Incompatible update"
                    } else if !allowed {
                        "Compatibility unknown"
                    } else if i
                        .previous
                        .as_ref()
                        .is_some_and(|pin| mods::matches_pin(&path, &pin.to_uppercase()))
                    {
                        "Compatible update available"
                    } else if i.previous.is_none() && found.is_none() {
                        "Ready to install"
                    } else {
                        "Compatibility unknown"
                    };
                }
                let local = match approved(name) {
                    Some(pin)
                        if allowed
                            && found.is_some_and(|m| m.enabled && !m.conflict)
                            && mods::matches_pin(&path, pin) =>
                    {
                        "remove"
                    }
                    Some(_)
                        if allowed
                            && found.is_none()
                            && !plugins.join(".stg-removed").join(name).exists() =>
                    {
                        "install"
                    }
                    _ => "",
                };
                rows.push(Installed {
                    local,
                    name: name.into(),
                    version: version.into(),
                    status: status.into(),
                });
            }
            Ok(rows)
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn catalog_apply(
    app: tauri::AppHandle,
    id: String,
    digest: String,
    remove: bool,
) -> Reply<String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply((|| {
            let _run = RUN
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another download is active"))?;
            let i = item(&id, &digest)?;
            let root = root()?;
            let state = app.state::<Launcher>();
            let package = downloads()?.join(format!("{}.verified", digest.to_ascii_lowercase()));
            let _guard = crate::updater::begin_file_transaction()?;
            let _installation = crate::instance::lock_install(&root)?;
            if id == "engine" {
                ensure!(
                    !remove
                        && fs::read_to_string(root.join(".stg-owner"))?
                            == format!("StG Engine {VERSION}"),
                    "Automatic updates require an installed StG edition."
                );
                crate::freeze_for_update(&state, || {
                    let mut source = verified(&package, &i)?;
                    let mut tmp = tempfile::Builder::new()
                        .suffix(".exe")
                        .tempfile_in(downloads()?)?;
                    std::io::copy(&mut source, &mut tmp)?;
                    tmp.as_file().sync_all()?;
                    let exe = tmp.into_temp_path();
                    let _verified = verified(&exe, &i)?;
                    use std::os::windows::process::CommandExt;
                    let mut cmd = std::process::Command::new(&exe);
                    cmd.current_dir(&root);
                    if root.join("stg-portable.txt").is_file() { cmd.arg("/PORTABLE"); }
                    cmd.arg("/S").arg("/COREONLY").arg("/STGUPDATE")
                        .raw_arg(format!("/D={}", root.display()))
                        .spawn()?;
                    exe.keep()?;
                    Ok(())
                })?;
                drop(_guard);
                app.exit(0);
                return Ok("Setup started. Complete installation to restart.".into());
            }
            crate::change_mod(&state, || {
                let cfg =
                    Config::read_saved(&state.base)?.context("Save your game settings first")?;
                let dir = plugin_dir(&root, &cfg)?;
                let list = mods::list(&cfg);
                ensure!(
                    list.warnings.is_empty()
                        && !list.mods.iter().any(|m| m.name.eq_ignore_ascii_case(&i.id)),
                    "Resolve mod conflicts first"
                );
                mod_action(&dir, &i, &package, remove)
            })
            .map_err(anyhow::Error::msg)?;
            Ok(if remove {
                "Removed from active plugins. Preserved in .stg-removed."
            } else {
                "Verified plugin installed. Refresh Mods."
            }
            .into())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    fn fixture() -> Item {
        Item {
            id: "engine".into(),
            version: "0.1.1".into(),
            date: "fixture".into(),
            notes: "offline only".into(),
            url: "https://fixture.invalid/setup".into(),
            size: 3,
            sha256: format!("{:x}", Sha256::digest(b"abc")),
            minimum: VERSION.into(),
            runtime: "0.8.1".into(),
            source: "local fixture".into(),
            license: "GPL-3.0-or-later".into(),
            architecture: "windows-x64".into(),
            game: "1.0.2.1".into(),
            dependencies: vec![],
            mods: "preserve".into(),
            abi: "".into(),
            previous: None,
        }
    }
    #[test]
    fn recovery_copy_is_verified_before_replacement() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.asi");
        fs::write(&path, b"old")?;
        let hash = format!("{:x}", Sha256::digest(b"old"));
        retain_previous(dir.path(), &path, &hash)?;
        let saved = dir.path().join(".stg-previous").join(format!("{hash}.bak"));
        assert_eq!(fs::read(&saved)?, b"old");
        fs::write(&saved, b"unexpected")?;
        assert!(retain_previous(dir.path(), &path, &hash).is_err());
        assert_eq!(fs::read(&path)?, b"old");
        Ok(())
    }
    #[test]
    fn legacy_release_order() -> Result<()> {
        let mut item = fixture();
        item.minimum = "0.1.0-dev.8B".into();
        item.version = "0.1.0-dev.11.2".into();
        compatible_with(&item, "0.1.0-dev.8D")?;
        compatible_with(&item, "0.1.0-dev.9")?;
        assert!(compatible_with(&item, "0.1.0-dev.8A").is_err());
        item.version = "0.1.0-dev.8D".into();
        assert!(compatible_with(&item, "0.1.0-dev.11.2").is_err());
        item.version = "0.1.0-dev.11.2+repack".into();
        assert!(compatible_with(&item, "0.1.0-dev.11.2").is_err());
        Ok(())
    }
    #[test]
    #[ignore = "requires the packaged release in STG_FIXTURE_SETUP"]
    fn owned_setup_transition() -> Result<()> {
        let path = PathBuf::from(std::env::var("STG_FIXTURE_SETUP")?);
        let mut item = fixture();
        item.minimum = "0.1.0-dev.8B".into();
        item.version = VERSION.into();
        item.size = fs::metadata(&path)?.len();
        item.sha256 = format!("{:x}", Sha256::digest(fs::read(&path)?));
        let random = ring::rand::SystemRandom::new();
        let key = Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&random).unwrap().as_ref()).unwrap();
        let payload = serde_json::to_string(&Feed {
            schema: 1, channel: "development".into(), expires: now()? + 600, items: vec![item]
        })?;
        let signature = key.sign(payload.as_bytes()).as_ref().iter()
            .map(|b| format!("{b:02x}")).collect::<String>();
        let envelope = serde_json::json!({"payload":payload,"signature":signature}).to_string();
        let feed = verify(envelope.as_bytes(), key.public_key().as_ref(), "development", "https://fixture.invalid")?;
        let selected = &feed.items[0];
        compatible_with(selected, "0.1.0-dev.8B")?;
        assert!(compatible(selected).is_err());
        drop(verified(&path, selected)?);
        Ok(())
    }
    #[test]
    fn catalog_signed_local_release() -> Result<()> {
        let random = ring::rand::SystemRandom::new();
        let key =
            Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&random).unwrap().as_ref())
                .unwrap();
        let feed = Feed {
            schema: 1,
            channel: "development".into(),
            expires: now()? + 600,
            items: vec![fixture()],
        };
        let payload = serde_json::to_string(&feed)?;
        let signature = key
            .sign(payload.as_bytes())
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let json = serde_json::json!({"payload":payload,"signature":signature}).to_string();
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("development.json");
        fs::write(&input, &json)?;
        let read =
            |b: &[u8], c: &str| verify(b, key.public_key().as_ref(), c, "https://fixture.invalid");
        let verified_feed = read(&fs::read(input)?, "development")?;
        compatible(&verified_feed.items[0])?;
        assert!(read(json.replace("0.1.1", "0.1.2").as_bytes(), "development").is_err());
        assert!(read(json.as_bytes(), "stable").is_err());
        let p = tmp.path().join("package");
        fs::write(&p, b"abc")?;
        drop(verified(&p, &fixture())?);
        fs::write(&p, b"abd")?;
        assert!(verified(&p, &fixture()).is_err());
        Ok(())
    }
    #[test]
    fn catalog_local_pins_cover_only_reviewed_plugins() -> Result<()> {
        for name in NAMES {
            hex::<32>(approved(name).context("Missing approved pin")?)?;
        }
        for name in ["vise-luau.asi", "../bad.asi", "ViceHook.dll", "Kerosene.asi", mods::REC] {
            assert!(approved(name).is_none());
        }
        Ok(())
    }
    #[test]
    fn catalog_mod_guards() -> Result<()> {
        let mut i = fixture();
        i.id = NAMES[0].into();
        assert!(compatible(&i).is_err());
        i.abi = "1.8".into();
        i.mods = VERSION.into();
        i.dependencies = vec!["vise-core-0.7.1".into(), "vise-xinput".into()];
        compatible(&i)?;
        let t = tempfile::tempdir()?;
        let dir = t.path();
        let path = dir.join(&i.id);
        let download = dir.join("package");
        let mut fake = vec![0u8; 128];
        fake[..2].copy_from_slice(b"MZ");
        fake[60] = 64;
        fake[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        fake[87] = 32;
        fake[88] = 11;
        fake[89] = 2;
        i.size = fake.len() as u64;
        i.sha256 = format!("{:x}", Sha256::digest(&fake));
        fs::write(&download, &fake)?;
        mod_action(dir, &i, &download, false)?;
        assert_eq!(fs::read(&path)?, fake);
        assert!(mod_action(dir, &i, &download, false).is_err());
        let off = dir.join(format!("{}.off", i.id));
        fs::rename(&path, &off)?;
        assert!(mod_action(dir, &i, &download, false).is_err());
        fs::rename(off, &path)?;
        mod_action(dir, &i, &download, true)?;
        assert!(!path.exists());
        assert!(mod_action(dir, &i, &download, false).is_err());
        Ok(())
    }
}
