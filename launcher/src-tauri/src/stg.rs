//! StG session controls. Leave launcher-config and the parent environment intact.
use std::{path::Path, process::Command, sync::Mutex};

#[derive(Clone, Copy, Default)]
struct Options {
    four_workers: Option<bool>,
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
        _ => return Err("Unknown StG worker profile".into()),
    };
    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some(Options {
        four_workers,
        engine,
        observe,
        second,
        audit: audit.unwrap_or_default(),
        card: card.unwrap_or_default(),
    });
    Ok(())
}

pub(crate) fn apply(child: &mut Command, console: &str) {
    let options = *SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(options) = options {
        options.configure(child, console);
    }
}

impl Options {
    fn configure(self, child: &mut Command, console: &str) {
        child.env("LARP_DEFER_LISTS", "0");
        child.env_remove("DARNER_DSTORAGE_WORKERS");
        child.env_remove("LARP_DSTORAGE_STARVATION_GUARD");
        if self.four_workers.unwrap_or(console == "series-x") {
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

#[tauri::command]
pub(crate) async fn stg_diagnostics(action: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || diagnostics(&action))
        .await
        .map_err(|e| e.to_string())?
}

fn diagnostics(action: &str) -> Result<String, String> {
    static ROUTE: Mutex<()> = Mutex::new(());
    if !cfg!(windows) {
        return Err("StG route tools require Windows.".into());
    }
    let base = Path::new(r"C:\GTAVI\StG");
    let diag = base.join("diagnostics-dev3");
    let script = match action {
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
            base.join(r"tools\Mark-Dev3.ps1")
        }
        _ => return Err("Unknown StG diagnostics action".into()),
    };
    let _guard = ROUTE
        .try_lock()
        .map_err(|_| "Route action already pending")?;
    let mut cmd =
        crate::platform::command(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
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
    fn child_profiles_and_independent_switches() {
        for (profile, console, four) in [
            (None, "series-x", true),
            (None, "series-s", false),
            (Some(false), "series-x", false),
            (Some(true), "series-s", true),
        ] {
            for mask in 0..32 {
                let mut cmd = Command::new("unused");
                Options {
                    four_workers: profile,
                    engine: mask & 1 != 0,
                    observe: mask & 2 != 0,
                    second: mask & 4 != 0,
                    audit: mask & 8 != 0,
                    card: mask & 16 != 0,
                }
                .configure(&mut cmd, console);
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
