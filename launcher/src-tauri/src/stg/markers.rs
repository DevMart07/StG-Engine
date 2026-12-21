//! Recording-only input, sampled by the existing process reader. No hooks,
//! global reservations, focus changes or permanent worker. QPC is receipt time.
use anyhow::{Result, ensure};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
    time::{Duration, Instant},
};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> isize;
    fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
    fn GetAsyncKeyState(key: i32) -> i16;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcessTimes(
        process: *mut std::ffi::c_void,
        created: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn QueryPerformanceCounter(ticks: *mut i64) -> i32;
    fn QueryPerformanceFrequency(ticks: *mut i64) -> i32;
    fn GetSystemTime(time: *mut [u16; 8]);
}

static MODE: AtomicU8 = AtomicU8::new(0x10);
const EVENTS: [&str; 6] = [
    "RouteStart",
    "RouteEnd",
    "Stutter",
    "Texture",
    "VisualGlitch",
    "General",
];

pub(super) fn configure(mode: &str) -> Result<String, String> {
    let key = match mode {
        "Shift" => 0x10,
        "Alt" => 0x12,
        "Off" => 0,
        _ => return Err("Unknown marker shortcut.".into()),
    };
    MODE.store(key, Ordering::Relaxed);
    Ok("Marker shortcut updated for this launcher session.".into())
}

fn key_event(previous: &mut u8, mask: u8) -> Option<&'static str> {
    let old = std::mem::replace(previous, mask);
    (old == 0 && mask.count_ones() == 1).then(|| EVENTS[mask.trailing_zeros() as usize])
}

#[derive(Default)]
struct Evidence {
    low: u8,
}
impl Evidence {
    fn parse(&mut self, line: &str) -> Option<&'static str> {
        if let Some((before, after)) = line.split_once(" fps, ")
            && after.contains(" ms/frame (")
            && after.contains(" ms preparing:")
            && let Some(rate) = before
                .split_whitespace()
                .last()
                .and_then(|v| v.parse::<f64>().ok())
        {
            self.low = if (0.0..20.0).contains(&rate) {
                self.low.saturating_add(1)
            } else {
                0
            };
            return match self.low {
                3 => Some("AutoLowEngineFpsRisk"),
                _ => None,
            };
        }
        let wait: f64 = line
            .split_once("gpu_wait_ms=")?
            .1
            .split_whitespace()
            .next()?
            .parse()
            .ok()?;
        (wait.is_finite() && wait >= 50.).then_some("AutoGpuWait50ms")
    }
}

pub(crate) struct Tracker {
    pid: u32,
    created: u64,
    root: PathBuf,
    frequency: i64,
    mask: u8,
    next: Instant,
    next_auto: Instant,
    evidence: Evidence,
}

fn session(root: &Path, pid: u32, created: u64, frequency: i64) -> Result<PathBuf> {
    ensure!(crate::mods::check_dir(root)?, "No telemetry folder");
    let prefix = format!("session-{pid}-");
    let mut matched = None;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(&prefix) {
            continue;
        }
        let dir = entry.path();
        if !crate::mods::check_dir(&dir)? {
            continue;
        }
        let file = dir.join("session-manifest.json");
        if !crate::mods::metadata(&file)?.is_some_and(|m| m.is_file() && m.len() < 1024 * 1024) {
            continue;
        }
        // PID reuse is normal. An older interrupted session can have a truncated manifest.
        let Ok(raw) = fs::read_to_string(file) else { continue };
        let Ok(m) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')) else { continue };
        if m["SessionId"].as_str() == Some(name.as_ref())
            && m["GamePid"] == pid
            && m["ProcessCreationFileTime"] == created
            && m["QpcFrequency"] == frequency
            && m["Status"] == "recording"
            && crate::mods::metadata(&dir.join("route-end.json"))?.is_none()
        {
            ensure!(matched.is_none(), "Ambiguous recording");
            matched = Some(dir);
        }
    }
    matched.ok_or_else(|| anyhow::anyhow!("No matching active recording"))
}

impl Tracker {
    pub(crate) fn new(child: &std::process::Child) -> Option<Self> {
        let (mut created, mut exit, mut kernel, mut user, mut frequency) = (0, 0, 0, 0, 0);
        // Child owns the live handle for this call. FILETIME is two little-endian DWORDs.
        unsafe {
            if GetProcessTimes(
                child.as_raw_handle(),
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            ) == 0
                || QueryPerformanceFrequency(&mut frequency) == 0
                || frequency <= 0
            {
                return None;
            }
        }
        let root =
            crate::mods::diag_root(std::env::current_exe().ok()?.parent()?).join("telemetry");
        Some(Self {
            pid: child.id(),
            created,
            root,
            frequency,
            mask: 0,
            next: Instant::now(),
            next_auto: Instant::now(),
            evidence: Evidence::default(),
        })
    }

    pub(crate) fn poll(&mut self, log: impl FnOnce(String)) -> Duration {
        let mode = MODE.load(Ordering::Relaxed);
        if mode == 0 {
            return Duration::from_millis(60);
        }
        let interval = Duration::from_millis(32);
        let now = Instant::now();
        if now >= self.next {
            self.next = now + interval;
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
            let down = |k| unsafe { GetAsyncKeyState(k) < 0 };
            let mut mask = 0;
            if pid == self.pid
                && down(0x11)
                && down(mode as i32)
                && !down(if mode == 0x10 { 0x12 } else { 0x10 })
            {
                for i in 0..6 {
                    if down(0x31 + i) {
                        mask |= 1 << i;
                    }
                }
            }
            if let Some(event) = key_event(&mut self.mask, mask) {
                self.write(event, log);
            }
        }
        interval
    }

    pub(crate) fn observe(&mut self, line: &str, log: impl FnOnce(String)) {
        if let Some(event) = self.evidence.parse(line) {
            let now = Instant::now();
            if event == "AutoGpuWait50ms" {
                if now < self.next_auto {
                    return;
                }
                self.next_auto = now + Duration::from_secs(2);
            }
            self.write(event, log);
        }
    }

    fn write(&self, event: &str, log: impl FnOnce(String)) {
        if let Err(e) = self.append(event) {
            log(format!("Marker {event} skipped. {e}"))
        }
    }

    fn append(&self, event: &str) -> Result<()> {
        let mut ticks = 0;
        let mut utc = [0; 8];
        ensure!(
            unsafe { QueryPerformanceCounter(&mut ticks) } != 0,
            "QPC unavailable"
        );
        unsafe { GetSystemTime(&mut utc) };
        let [y, m, _, d, h, min, s, ms] = utc;
        let file = session(&self.root, self.pid, self.created, self.frequency)?.join("markers.csv");
        let meta = crate::mods::metadata(&file)?;
        ensure!(
            meta.as_ref().is_none_or(|m| m.is_file()),
            "Unsafe marker file"
        );
        let mut out = OpenOptions::new()
            .append(true)
            .create_new(meta.is_none())
            .open(file)?;
        let header = if out.metadata()?.len() == 0 {
            "\"Event\",\"Qpc\",\"Frequency\",\"Utc\",\"Pid\"\r\n"
        } else {
            ""
        };
        let row = format!(
            "{header}\"{event}\",\"{ticks}\",\"{}\",\"{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{ms:03}0000Z\",\"{}\"\r\n",
            self.frequency, self.pid
        );
        out.write_all(row.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_and_evidence() {
        let mut mask = 0;
        assert_eq!(key_event(&mut mask, 4), Some("Stutter"));
        assert_eq!(key_event(&mut mask, 4), None);
        assert_eq!(key_event(&mut mask, 0), None);
        assert_eq!(key_event(&mut mask, 3), None);
        let mut e = Evidence::default();
        for i in 1..=4 {
            assert_eq!(
                e.parse("info 19.8 fps, 50.5 ms/frame (30 ms preparing: copies"),
                (i == 3).then_some("AutoLowEngineFpsRisk")
            );
        }
        assert_eq!(e.parse("gpu_wait_ms=49.0"), None);
        assert_eq!(
            e.parse("gpu_wait_ms=50.0 frame_wait_ms=0"),
            Some("AutoGpuWait50ms")
        );
    }
    #[test]
    fn scoped_marker_and_flush() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let stale = tmp.path().join("session-77-110");
        fs::create_dir(&stale)?;
        fs::write(stale.join("session-manifest.json"), "{")?;
        let dir = tmp.path().join("session-77-120");
        fs::create_dir(&dir)?;
        let mut freq = 0;
        assert_ne!(unsafe { QueryPerformanceFrequency(&mut freq) }, 0);
        let manifest = serde_json::json!({"GamePid":77,"SessionId":"session-77-120","ProcessCreationFileTime":115,"QpcFrequency":freq,"Status":"recording"});
        fs::write(dir.join("session-manifest.json"), manifest.to_string())?;
        let mut t = Tracker {
            pid: 77,
            created: 116,
            root: tmp.path().to_owned(),
            frequency: freq,
            mask: 0,
            next: Instant::now(),
            next_auto: Instant::now(),
            evidence: Evidence::default(),
        };
        assert!(t.append("General").is_err());
        t.created = 115;
        t.append("RouteStart")?;
        t.append("Stutter")?;
        fs::write(dir.join("route-end.json"), "{}")?;
        assert!(t.append("General").is_err());
        let marks = fs::read_to_string(dir.join("markers.csv"))?;
        assert_eq!(marks.lines().count(), 3);
        assert!(marks.contains("RouteStart") && marks.contains("Stutter"));
        Ok(())
    }
}
