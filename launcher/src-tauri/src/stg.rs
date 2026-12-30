//! StG session controls. Leave launcher-config and the parent environment intact.
use std::{path::Path, process::Command, sync::Mutex};

#[derive(Clone, Copy, Default)]
struct Options {
    four_workers: Option<bool>,
    inherit_workers: bool,
    engine: bool,
    observe: bool,
    second: bool,
    audit: bool,
    card: bool,
}

// Until the UI makes an explicit selection, preserve existing wrapper launches.
static SESSION: Mutex<Option<Options>> = Mutex::new(None);

#[tauri::command]
pub(crate) fn stg_set_options(
    state: tauri::State<'_, crate::Launcher>,
    profile: String,
    engine: bool,
    observe: bool,
    second: bool,
    audit: Option<bool>,
    card: Option<bool>,
) -> Result<(), String> {
    let (_operation, _settings) = crate::begin_operation(&state, "Launcher busy")?;
    if state.runner.busy() {
        return Err("Stop the current run before changing launch options.".into());
    }
    let four_workers = match profile.as_str() {
        "auto" => None,
        "A" => Some(true),
        "B" => Some(false),
        "C" => None,
        _ => return Err("Unknown StG worker profile".into()),
    };
    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some(Options {
        four_workers,
        inherit_workers: profile == "C",
        engine,
        observe,
        second,
        audit: audit.unwrap_or_default(),
        card: card.unwrap_or_default(),
    });
    Ok(())
}

pub(crate) fn apply(child: &mut Command, console: &str, ram_mib: u64) {
    let options = *SESSION.lock().unwrap_or_else(|e| e.into_inner());
    options.unwrap_or_default().configure(child, console, ram_mib);
}

impl Options {
    fn configure(self, child: &mut Command, _console: &str, ram_mib: u64) {
        if self.inherit_workers {
            return;
        }
        child.env("LARP_DEFER_LISTS", "0");
        child.env_remove("DARNER_DSTORAGE_WORKERS");
        child.env_remove("LARP_DSTORAGE_STARVATION_GUARD");
        child.env_remove("STG_DSTORAGE_LAYOUT");
        if self.four_workers.is_none() {
            // The paired engine checks RAM, topology and all scheduler protections.
            // Unsupported hosts retain its automatic pool rather than overriding it.
            // The engine rounds physical memory down to whole GiB. Its <=16 GiB
            // tier permits four readers, even if its automatic pool is 2+2.
            // Unknown RAM must also use the engine's own fallback.
            if ram_mib / 1024 > 16 {
                child.env("STG_DSTORAGE_LAYOUT", "4+2");
            }
            child.env("LARP_CARRIERS", "0");
            child.env("LARP_THIN_ADAPTIVE_SHED", "0");
            for key in ["LARP_DSTORAGE_PRIORITY", "STG_DSTORAGE_HELPER_BASE",
                "LARP_DSTORAGE_TOPOLOGY_V2", "LARP_DSTORAGE_SHIELD", "LARP_DSTORAGE_LAND_PROTECT",
                "LARP_DSTORAGE_BARRIER_PRIO"] {
                child.env_remove(key);
            }
        }
        if self.four_workers == Some(true) {
            child.env("LARP_DSTORAGE_WORKERS", "4");
        } else {
            // B uses the runtime's automatic selection, including burst helpers.
            child.env_remove("LARP_DSTORAGE_WORKERS");
        }
        for (key, enabled) in [
            ("STG_PROFILE", self.engine),
            ("STG_MIP_OBSERVE", self.observe),
            ("STG_MIP_SECOND_CHANCE", self.second),
            ("STG_SHADER_AUDIT", self.audit),
            ("LARP_CARD_TIMES", self.card),
        ] {
            if enabled {
                child.env(key, "1");
            } else {
                child.env_remove(key);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn profile_c_preserves_child_environment() {
    let mut child = Command::new("fixture");
    child.env("LARP_DSTORAGE_WORKERS", "7");
    child.env("LARP_DEFER_LISTS", "1");
    child.env("LARP_CARRIERS", "1");
    child.env("LARP_THIN_ADAPTIVE_SHED", "1");
    child.env("LARP_CARD_TIMES", "2");
    child.env_remove("LARP_DSTORAGE_STARVATION_GUARD");
    let before = child.get_envs().map(|(key, value)| {
        (key.to_owned(), value.map(|value| value.to_owned()))
    }).collect::<Vec<_>>();
    for console in ["series-s", "series-x"] {
        Options { inherit_workers: true, ..Options::default() }.configure(&mut child, console, 32 * 1024);
        assert!(child.get_envs().eq(before.iter().map(|(key, value)| {
            (key.as_os_str(), value.as_deref())
        })));
    }
}

// No background watcher. Read only the current launch's manifest on explicit request.
static LAST_PLAY: Mutex<Option<(u32, u64)>> = Mutex::new(None);
#[cfg(windows)]
pub(crate) mod markers;

#[cfg(windows)]
pub(crate) fn note_play(process: Option<(u32, u64)>) {
    *LAST_PLAY.lock().unwrap_or_else(|e| e.into_inner()) = process;
}

fn verified_recording(m: &serde_json::Value) -> bool {
    let Some(count) = m["StagedSamples"].as_u64().filter(|n| *n > 0) else { return false };
    let stopped = m["CaptureStoppedQpc"].as_u64().or_else(|| m["GameExitedObservedQpc"].as_u64());
    let route = match m["Status"].as_str() {
        Some("route-only") => m["WriterStopReason"] == "route end" && matches!(
            (m["ControllerStartedQpc"].as_u64(), m["RouteEndRequestQpc"].as_u64(), stopped),
            (Some(start), Some(end), Some(stop)) if start > 0 && start <= end && end <= stop),
        Some("captured") => m["WriterStopReason"] == "host shutdown" && m["RouteEndRequestQpc"].is_null()
            && m["GameExitedObservedQpc"].as_u64().is_some_and(|q| q > 0),
        _ => false,
    };
    route && m["AnalysisCompletedUtc"].is_string() && m["InvalidRouteMarker"].is_null()
        && ["PresentMonDataVerified", "ViseFlushConfirmed", "CpuStopConfirmed", "StagingRecoveryVerified",
            "WrittenTelemetryFlushed", "WrittenTelemetrySequenceVerified"].iter().all(|key| m[*key] == true)
        && ["PresentMonExitCode", "PresentMonLostEvents", "RecoveryExitCode", "WriterDroppedSamples",
            "WriterDroppedEvents"].iter().all(|key| m[*key] == 0)
        && ["LastVerifiedSample", "WriterLastSample", "LiveWrittenRows", "RecoveredSamples"]
            .iter().all(|key| m[*key] == count)
}

fn recording_status(root: &Path, pid: u32, created: u64) -> Result<String, String> {
    let mut found = None;
    for entry in std::fs::read_dir(root).map_err(|_| "No recording folder yet.")? {
        let entry = entry.map_err(|_| "Could not read recording folder.")?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(&format!("session-{pid}-")) { continue; }
        let path = entry.path();
        let Ok(raw) = std::fs::read_to_string(path.join("session-manifest.json")) else { continue };
        let Ok(m) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')) else { continue };
        if m["GamePid"] != pid || m["SessionId"].as_str() != Some(name.as_ref())
            || m["ProcessCreationFileTime"].as_u64() != Some(created) { continue; }
        if found.is_some() { return Err("Multiple sessions matched. Review recorded results.".into()); }
        let has_data = |file: &str| path.join(file).metadata().is_ok_and(|f| f.is_file() && f.len() > 0);
        let verified = verified_recording(&m) && has_data("analysis-report.md")
            && has_data("presentmon.csv") && has_data("vise-telemetry-final.csv");
        found = Some(match m["Status"].as_str() {
            Some("recording") if path.join("route-end.json").exists() => "Save requested. Keep the game open while the recording is verified.",
            Some("recording") if has_data("presentmon.csv.pending") && has_data("vise-telemetry.csv") => "Recording session open. Frame and hardware files contain data.",
            Some("recording") => "Session open. Waiting for frame and hardware data.",
            Some("route-only") if verified => "Test route saved. Only the marked route was verified.",
            Some("captured") if verified => "Recording complete. Open recorded results.",
            Some("finalizing" | "checking-analysis") => "Finalizing recording. Wait for verification.",
            Some("partial" | "recovered-unconfirmed-shutdown" | "failed-or-incomplete") => {
                return Err(format!("Recording incomplete. {} ETW events lost: {}. See {}.",
                    m["Error"].as_str().unwrap_or("Check the session report."),
                    m["PresentMonLostEvents"], path.display()));
            }
            _ => "Completion unconfirmed. Open recorded results and check the report.",
        });
    }
    Ok(found.unwrap_or("No confirmed capture yet. Check the recording permission prompt.").into())
}

#[tauri::command]
pub(crate) fn stg_game_folder(config: crate::config::Config) -> Result<(), String> {
    crate::config::validate_path("gameDir", &config.paths.game_dir).map_err(|e| e.to_string())?;
    crate::open_directory(&config.paths.game_dir).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn stg_diagnostics(action: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || diagnostics(&action))
        .await
        .map_err(|e| e.to_string())?
}

fn diagnostics(action: &str) -> Result<String, String> {
    static ROUTE: Mutex<()> = Mutex::new(());
    #[cfg(windows)]
    if let Some(level) = action.strip_prefix("Cue:") { return markers::volume(level); }
    #[cfg(windows)]
    if let Some(value) = action.strip_prefix("Pad:") { return markers::controller(value); }
    #[cfg(windows)]
    if let Some(keys) = action.strip_prefix("Keys:") {
        return markers::configure(keys);
    }
    if !cfg!(windows) {
        return Err("StG route tools require Windows.".into());
    }
    let exe=std::env::current_exe().map_err(|e|e.to_string())?;
    let root=exe.parent().ok_or("Missing launcher directory")?;
    #[cfg(windows)]
    let diag=crate::mods::diag_root(root);
    #[cfg(not(windows))]
    let diag=root.join("diagnostics");
    let script = match action {
        "Status" => {
            let (pid, created) = (*LAST_PLAY.lock().unwrap_or_else(|e| e.into_inner()))
                .ok_or("Launch the game from this window first.")?;
            return recording_status(&diag.join("telemetry"), pid, created);
        }
        "Open" => {
            let folder = diag.join("telemetry");
            if !folder.is_dir() {
                return Err("No StG telemetry folder yet.".into());
            }
            crate::open_directory(&folder).map_err(|e| e.to_string())?;
            return Ok(folder.display().to_string());
        }
        "Finish" => diag.join("Finish-Route.ps1"),
        "Gameplay" | "City" | "RouteStart" | "Texture" | "Pedestrian" | "Stutter" | "RouteEnd" => {
            if diag==root.join("diagnostics"){diag.join("Mark-Route.ps1")}else{diag.join("../tools/Mark-Dev3.ps1")}
        }
        _ => return Err("Unknown StG diagnostics action".into()),
    };
    let _guard = ROUTE
        .try_lock()
        .map_err(|_| "Route action already pending")?;
    let mut cmd =
        crate::platform::command(std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows folder unavailable")?).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    cmd.args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(script);
    if action != "Finish" {
        cmd.args(["-Event", action]);
    }
    let result = cmd.output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(format!(
            "{} {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    if action == "Finish" {
        return Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned());
    }
    Ok(format!("Recorded {action}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_ignores_old_pid_and_never_promotes_partial() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("session-77-123");
        std::fs::create_dir(&folder).unwrap();
        let write = |status: &str, flush: bool| std::fs::write(folder.join("session-manifest.json"),
            serde_json::json!({"GamePid":77,"SessionId":"session-77-123","ProcessCreationFileTime":120,
                "Status":status,"ViseFlushConfirmed":flush,"PresentMonExitCode":0}).to_string()).unwrap();
        write("partial", false);
        assert!(recording_status(dir.path(),77,121).unwrap().starts_with("No confirmed"));
        assert!(recording_status(dir.path(),77,120).unwrap_err().contains("incomplete"));
        write("captured", false);
        assert!(recording_status(dir.path(),77,120).unwrap().contains("unconfirmed"));
        write("captured", true);
        assert!(recording_status(dir.path(),77,120).unwrap().contains("unconfirmed"));
        let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("session-manifest.json")).unwrap()).unwrap();
        m.as_object_mut().unwrap().extend(serde_json::json!({
            "PresentMonDataVerified":true,"CpuStopConfirmed":true,"StagingRecoveryVerified":true,
            "WrittenTelemetryFlushed":true,"WrittenTelemetrySequenceVerified":true,
            "WriterDroppedSamples":0,"WriterDroppedEvents":0,"PresentMonLostEvents":0,"RecoveryExitCode":0,
            "WriterStopReason":"host shutdown","GameExitedObservedQpc":1000,"AnalysisCompletedUtc":"now",
            "LastVerifiedSample":2,"WriterLastSample":2,"StagedSamples":2,"LiveWrittenRows":2,"RecoveredSamples":2
        }).as_object().unwrap().clone());
        for name in ["analysis-report.md","presentmon.csv","vise-telemetry-final.csv"] {
            std::fs::write(folder.join(name), "fixture").unwrap();
        }
        std::fs::write(folder.join("session-manifest.json"), m.to_string()).unwrap();
        assert!(recording_status(dir.path(),77,120).unwrap().contains("Recording complete"));
        m["PresentMonLostEvents"] = 1.into();
        assert!(!verified_recording(&m));
    }

    #[test]
    fn auto_respects_the_engine_memory_tier() {
        for console in ["series-s", "series-x"] {
            for (ram, expected) in [(0, None), (8192, None), (16 * 1024 + 1023, None),
                (17 * 1024, Some("4+2")), (32 * 1024, Some("4+2")), (64 * 1024, Some("4+2"))] {
                let mut cmd = Command::new("unused");
                cmd.env("STG_DSTORAGE_LAYOUT", "4+4");
                Options::default().configure(&mut cmd, console, ram);
                let layout = cmd.get_envs().find(|(k, _)| *k == "STG_DSTORAGE_LAYOUT").unwrap().1;
                assert_eq!(layout.and_then(|v| v.to_str()), expected);
            }
        }
    }

    #[test]
    fn child_profiles_and_independent_switches() {
        for (profile, console, four) in [
            (None, "series-x", false),
            (None, "series-s", false),
            (Some(false), "series-x", false),
            (Some(true), "series-s", true),
        ] {
            for mask in 0..32 {
                let mut cmd = Command::new("unused");
                Options {
                    four_workers: profile,
                    inherit_workers: false,
                    engine: mask & 1 != 0,
                    observe: mask & 2 != 0,
                    second: mask & 4 != 0,
                    audit: mask & 8 != 0,
                    card: mask & 16 != 0,
                }
                .configure(&mut cmd, console, 32 * 1024);
                let env = |key: &str| {
                    cmd.get_envs()
                        .find(|(k, _)| *k == key)
                        .unwrap()
                        .1
                        .unwrap_or_default()
                        .to_owned()
                };
                assert_eq!(env("LARP_DSTORAGE_WORKERS"), if four { "4" } else { "" });
                assert_eq!(env("LARP_DEFER_LISTS"), "0");
                if profile.is_none() {
                    assert_eq!(env("LARP_CARRIERS"), "0");
                    assert_eq!(env("LARP_THIN_ADAPTIVE_SHED"), "0");
                }
                assert_eq!(env("STG_DSTORAGE_LAYOUT"), if profile.is_none() { "4+2" } else { "" });
                assert_eq!(env("LARP_DSTORAGE_STARVATION_GUARD"), "");
                assert_eq!(env("DARNER_DSTORAGE_WORKERS"), "");
                for (i, key) in [
                    "STG_PROFILE",
                    "STG_MIP_OBSERVE",
                    "STG_MIP_SECOND_CHANCE",
                    "STG_SHADER_AUDIT",
                    "LARP_CARD_TIMES",
                ]
                .iter()
                .enumerate()
                {
                    assert_eq!(env(key), if mask & (1 << i) != 0 { "1" } else { "" });
                }
            }
        }
        assert!(diagnostics("Invalid").is_err());
    }
}

fn windows_vise_release(data: &serde_json::Value) -> Option<String> {
    let v = data["tag_name"].as_str()?.trim_start_matches('v');
    if data["prerelease"] != false
        || data["draft"] != false
        || v.split('.').count() != 3
        || !v.split('.').all(|s| s.parse::<u32>().is_ok())
    {
        return None;
    }
    let file = format!("VISE-Runner-Bundle-{v}-windows-x64.zip");
    data["assets"]
        .as_array()?
        .iter()
        .any(|a| a["name"] == file)
        .then(|| v.to_string())
}

fn check_vise() -> Result<String, &'static str> {
    use std::io::Read;
    let reply = reqwest::blocking::Client::builder()
        .user_agent("StG-Engine/0.1.0")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(8))
        .build().map_err(|_| "network client unavailable")?
        .get("https://api.github.com/repos/letilav0/VISE/releases/latest")
        .send().map_err(|_| "offline or GitHub unreachable")?;
    match reply.status().as_u16() {
        200 => (),
        403 | 429 => return Err("GitHub access limited. Retry later"),
        _ => return Err("release service unavailable"),
    }
    windows_vise_release(&serde_json::from_reader(reply.take(524288)).map_err(|_| "invalid release metadata")?)
        .ok_or("no verified stable Windows bundle listed")
}

fn vise_status(known: bool, result: Result<String, &'static str>) -> String {
    let installed = if known { "0.7.1" } else { "unknown or absent" };
    let release = match result {
        Ok(v) => {
            let comparison = match (known, semver::Version::parse(&v)) {
                (true, Ok(latest)) => match latest.cmp(&semver::Version::new(0, 7, 1)) {
                    std::cmp::Ordering::Less => "Installed version is newer",
                    std::cmp::Ordering::Equal => "Current",
                    std::cmp::Ordering::Greater => "Update available • manual review required",
                },
                _ => "Compatibility unknown",
            };
            format!("Stable Windows bundle {v} • {comparison}")
        }
        Err(reason) => format!("Check unavailable • {reason}"),
    };
    format!("VISE installed {installed}\n{release}")
}

#[tauri::command]
pub(crate) async fn stg_component_status(
    state: tauri::State<'_, crate::Launcher>,
) -> Result<String, String> {
    let path = state.base.join("vise_core.dll");
    tauri::async_runtime::spawn_blocking(move || {
        vise_status(crate::mods::matches_pin(&path, crate::mods::CORE), check_vise())
    })
    .await
    .map_err(|e| e.to_string())
}

#[test]
fn vise_distinguishes_installed_from_newer_and_unavailable() {
    assert!(vise_status(true, Ok("0.9.5".into())).contains("Update available"));
    assert!(vise_status(true, Ok("0.7.1".into())).contains("Current"));
    assert!(vise_status(true, Ok("0.10.0".into())).contains("Update available"));
    assert!(!vise_status(false, Ok("0.9.5".into())).contains("Current"));
    assert!(!vise_status(true, Err("offline")).contains("Current"));
}

#[test]
fn vise_release_requires_matching_stable_windows_asset() {
    let mut r = serde_json::json!({"tag_name":"v0.8.0","draft":false,"prerelease":false,
        "assets":[{"name":"VISE-Runner-Bundle-0.8.0-windows-x64.zip"}]});
    assert_eq!(windows_vise_release(&r).as_deref(), Some("0.8.0"));
    r["prerelease"] = true.into();
    assert!(windows_vise_release(&r).is_none());
    r["prerelease"] = false.into();
    r["tag_name"] = "v0.8.1".into();
    assert!(windows_vise_release(&r).is_none());
}
