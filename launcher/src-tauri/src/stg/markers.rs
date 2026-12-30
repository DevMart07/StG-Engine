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
const EVENTS: [&str; 7] = [
    "RouteStart",
    "RouteEnd",
    "Stutter",
    "Texture",
    "VisualGlitch",
    "General",
    "Pedestrian",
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

static PAD: AtomicU8 = AtomicU8::new(0);

pub(super) fn controller(value: &str) -> Result<String, String> {
    let enabled = match value {
        "On" => 1,
        "Off" => 0,
        _ => return Err("Unknown controller shortcut.".into()),
    };
    PAD.store(enabled, Ordering::Relaxed);
    Ok(format!("Controller markers {value} for this launcher session."))
}

// Read the OS controller state only during an opted-in, foreground recording.
// No input is consumed. Back + left/right bumper marks pedestrians/textures.
#[link(name = "xinput9_1_0")]
unsafe extern "system" {
    fn XInputGetState(slot: u32, state: *mut [u32; 4]) -> u32;
}

fn pad_mask(buttons: u16) -> u8 {
    match buttons {
        0x0120 => 1 << 6,
        0x0220 => 1 << 3,
        _ => 0,
    }
}

fn controller_mask() -> u8 {
    let mut mask = 0;
    for slot in 0..4 {
        let mut state = [0; 4];
        if unsafe { XInputGetState(slot, &mut state) } == 0 {
            mask |= pad_mask(state[1] as u16);
        }
    }
    mask
}

static VOLUME: AtomicU8 = AtomicU8::new(1);
pub(super) fn volume(value: &str) -> Result<String, String> {
    let v = value
        .parse::<u8>()
        .ok()
        .filter(|v| *v <= 2)
        .ok_or("Unknown sound level")?;
    VOLUME.store(v, Ordering::Relaxed);
    Ok(format!(
        "Marker confirmation · {}",
        ["Off", "Quiet", "Medium"][v as usize]
    ))
}
fn cue() {
    let v = VOLUME.load(Ordering::Relaxed);
    if v == 0 {
        return;
    }
    // One short PCM stream per successful manual edge. No default sound or persistent thread.
    let _=std::thread::Builder::new().name("marker cue".into()).spawn(move || {
        #[link(name="winmm")]
        unsafe extern "system" {fn PlaySoundW(data:*const u8,module:isize,flags:u32)->i32;}
        let mut wav=b"RIFF....WAVEfmt \x10\0\0\0\x01\0\x01\0\xc0\x5d\0\0\x80\xbb\0\0\x02\0\x10\0data....".to_vec();
        let size=4800u32;
        wav[4..8].copy_from_slice(&(36+size).to_le_bytes());
        wav[40..44].copy_from_slice(&size.to_le_bytes());
        for i in 0..2400 {
            let t=i as f32/24000.;
            let env=(t*250.).min(1.)*(1.-t*10.).powi(2);
            let phase=t*std::f32::consts::TAU;
            let sample=(env*1700.*v as f32*((phase*740.).sin()+0.38*(phase*1110.).sin())) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        // SND_MEMORY | SND_NODEFAULT | SND_NOSTOP, synchronous on this short-lived thread.
        unsafe { PlaySoundW(wav.as_ptr(),0,0x16); }
    });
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

// The pinned recorder publishes checking-analysis only after controller exit,
// writer verification and recovery. The remaining reports are session-local.
// Never infer report status from this gate. A partial manifest must still
// follow the legacy path (wait for analysis, or time out without relaunch).
fn capture_released(m: &serde_json::Value) -> bool {
    if m["PresentMonExitCode"] != 0 || m["RecoveryExitCode"] != 0
        || !m["GameExitedObservedQpc"].as_u64().or_else(|| m["CaptureStoppedQpc"].as_u64()).is_some_and(|q| q > 0)
    {
        return false;
    }
    if m["AnalysisCompletedUtc"].is_string() {
        return super::verified_recording(m);
    }
    let Some(count) = m["StagedSamples"].as_u64().filter(|n| *n > 0) else {
        return false;
    };
    m["Status"] == "checking-analysis"
        && m["InvalidRouteMarker"].is_null()
        && m["WriterDroppedSamples"] == 0
        && m["WriterDroppedEvents"] == 0
        && ["StagingRecoveryVerified", "CpuStopConfirmed", "ViseFlushConfirmed",
            "WrittenTelemetryFlushed", "WrittenTelemetrySequenceVerified"]
            .iter().all(|key| m[*key] == true)
        && ["RecoveredSamples", "LiveWrittenRows", "LastVerifiedSample", "WriterLastSample"]
            .iter().all(|key| m[*key] == count)
        && match m["WriterStopReason"].as_str() {
            Some("host shutdown") => m["RouteEndRequestQpc"].is_null(),
            Some("route end") => matches!(
                (m["ControllerStartedQpc"].as_u64(), m["RouteEndRequestQpc"].as_u64()),
                (Some(start), Some(end)) if start > 0 && start <= end
                    && end <= m["GameExitedObservedQpc"].as_u64().or_else(|| m["CaptureStoppedQpc"].as_u64()).unwrap_or_default()
            ),
            _ => false,
        }
}

// A terminated process cannot emit the two in-process stop markers. Exit 6
// alone is ambiguous: also require the recovery tool's intact, flushed output.
// The session remains partial even when it is safe to release the next child.
fn detached(dir: &Path, m: &serde_json::Value) -> Result<bool> {
    let Some(n) = m["StagedSamples"].as_u64().filter(|n| *n > 0) else { return Ok(false) };
    if m["PresentMonExitCode"] != 0 || m["RecoveryExitCode"] != 6
        || !matches!(m["Status"].as_str(), Some("checking-analysis" | "partial"))
        || m["WrittenTelemetryFlushed"] != true || m["WrittenTelemetrySequenceVerified"] != true
        || m["CpuStopConfirmed"] != false || m["ViseFlushConfirmed"] != false
        || m["RecoveredSamples"] != n || m["LiveWrittenRows"] != n || m["LastVerifiedSample"] != n
        || !matches!((m["ControllerStartedQpc"].as_u64(), m["GameExitedObservedQpc"].as_u64()),
            (Some(start), Some(end)) if start > 0 && end > start)
    { return Ok(false) }
    let log = dir.join("telemetry-recovery.log");
    let output = dir.join("vise-telemetry-final.csv");
    if !crate::mods::metadata(&log)?.is_some_and(|s| s.is_file() && s.len() < 4096)
        || !crate::mods::metadata(&output)?.is_some_and(|s| s.is_file() && s.len() > n)
    { return Ok(false) }
    let proof = fs::read_to_string(log)?;
    Ok(proof.trim_start_matches('\u{feff}').lines().eq([
        format!("StagedSamples={n}"), format!("RecoveredSamples={n}"),
        "CpuStopped=0".into(), "Damaged=0".into(), "OutputFlushed=1".into()
    ]))
}

fn find_session(
    root: &Path,
    pid: u32,
    created: u64,
    frequency: i64,
    finished: bool,
) -> Result<PathBuf> {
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
        let Ok(raw) = fs::read_to_string(file) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
        else {
            continue;
        };
        if m["SessionId"].as_str() == Some(name.as_ref())
            && m["GamePid"] == pid
            && m["ProcessCreationFileTime"] == created
            && m["QpcFrequency"] == frequency
        {
            ensure!(matched.is_none(), "Ambiguous recording");
            if finished {
                ensure!(m["PresentMonExitCode"] == 0, "PresentMon exit not confirmed");
                ensure!(capture_released(&m) || detached(&dir, &m)?,
                    "Recorder recovery or flush not verified (recovery {})", m["RecoveryExitCode"]);
            } else {
                ensure!(m["Status"] == "recording"
                    && crate::mods::metadata(&dir.join("route-end.json"))?.is_none(), "Recording closed");
            }
            matched = Some(dir);
        }
    }
    matched.ok_or_else(|| anyhow::anyhow!("No matching active recording"))
}

impl Tracker {
    pub(crate) fn identity(&self) -> (u32, u64) {
        (self.pid, self.created)
    }

    pub(crate) fn release_check(&self) -> Result<()> {
        find_session(&self.root, self.pid, self.created, self.frequency, true).map(|_| ())
    }
    #[cfg(test)]
    fn released(&self) -> bool {
        self.release_check().is_ok()
    }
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
        let pad = PAD.load(Ordering::Relaxed) != 0;
        if mode == 0 && !pad {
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
            if pid == self.pid && mode != 0
                && down(0x11)
                && down(mode as i32)
                && !down(if mode == 0x10 { 0x12 } else { 0x10 })
            {
                for i in 0..7 {
                    if down(0x31 + i) {
                        mask |= 1 << i;
                    }
                }
            }
            if pid == self.pid && pad {
                mask |= controller_mask();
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
        } else if !event.starts_with("Auto") {
            cue();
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
        let file = find_session(&self.root, self.pid, self.created, self.frequency, false)?
            .join("markers.csv");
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
        out.flush()?;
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
        assert_eq!(key_event(&mut mask, 0), None);
        assert_eq!(key_event(&mut mask, 64), Some("Pedestrian"));
        assert_eq!(key_event(&mut mask, 64), None);
        assert_eq!(pad_mask(0x120), 64);
        assert_eq!(pad_mask(0x220), 8);
        assert_eq!(pad_mask(0x320), 0);
        assert_eq!(pad_mask(0x100), 0);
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
        assert!(!t.released());
        let mut final_state = manifest;
        let mut partial = final_state.clone();
        partial.as_object_mut().unwrap().extend(serde_json::json!({
            "PresentMonExitCode":0,"RecoveryExitCode":6,"Status":"checking-analysis",
            "CpuStopConfirmed":false,"ViseFlushConfirmed":false,"ControllerStartedQpc":5,
            "GameExitedObservedQpc":987,"WrittenTelemetryFlushed":true,
            "WrittenTelemetrySequenceVerified":true,"LiveWrittenRows":871,
            "LastVerifiedSample":871,"StagedSamples":871,"RecoveredSamples":871
        }).as_object().unwrap().clone());
        fs::write(dir.join("session-manifest.json"), partial.to_string())?;
        assert!(!t.released());
        fs::write(dir.join("vise-telemetry-final.csv"), vec![b'x'; 900])?;
        let proof = "\u{feff}StagedSamples=871\r\nRecoveredSamples=871\r\nCpuStopped=0\r\nDamaged=0\r\nOutputFlushed=1\r\n";
        fs::write(dir.join("telemetry-recovery.log"), proof)?;
        assert!(t.released());
        partial["Status"] = "partial".into();
        assert!(detached(&dir, &partial)?);
        fs::write(dir.join("telemetry-recovery.log"), proof.replace("Damaged=0","Damaged=1"))?;
        assert!(!t.released());
        fs::write(dir.join("telemetry-recovery.log"), proof)?;
        partial["RecoveredSamples"] = 870.into();
        assert!(!detached(&dir, &partial)?);
        final_state["PresentMonExitCode"] = 0.into();
        final_state["RecoveryExitCode"] = 0.into();
        final_state["GameExitedObservedQpc"] = 987.into();
        final_state["Status"] = "checking-analysis".into();
        let mut ready = final_state.clone();
        let fields = serde_json::json!({
            "StagingRecoveryVerified":true,"CpuStopConfirmed":true,"ViseFlushConfirmed":true,
            "WrittenTelemetryFlushed":true,"WrittenTelemetrySequenceVerified":true,
            "StagedSamples":2,"RecoveredSamples":2,"LiveWrittenRows":2,"LastVerifiedSample":2,
            "WriterLastSample":2,"WriterDroppedSamples":0,"WriterDroppedEvents":0,
            "WriterStopReason":"route end","ControllerStartedQpc":5,"RouteEndRequestQpc":980
        });
        ready.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        fs::write(dir.join("session-manifest.json"), ready.to_string())?;
        assert!(t.released());
        t.created += 1;
        assert!(!t.released());
        t.created -= 1;
        for key in fields.as_object().unwrap().keys() {
            let mut missing = ready.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!capture_released(&missing), "{key}");
        }
        for (key, bad) in [("RecoveryExitCode", 6), ("PresentMonExitCode", 1),
            ("WriterDroppedSamples", 1), ("LiveWrittenRows", 1), ("RouteEndRequestQpc", 988)] {
            let mut invalid = ready.clone();
            invalid[key] = bad.into();
            assert!(!capture_released(&invalid), "{key}");
        }
        final_state = ready;
        final_state["AnalysisCompletedUtc"] = "now".into();
        final_state["PresentMonDataVerified"] = true.into();
        final_state["PresentMonLostEvents"] = 0.into();
        final_state["Status"] = "route-only".into();
        fs::write(dir.join("session-manifest.json"), final_state.to_string())?;
        assert!(t.released());
        let marks = fs::read_to_string(dir.join("markers.csv"))?;
        assert_eq!(marks.lines().count(), 3);
        assert!(marks.contains("RouteStart") && marks.contains("Stutter"));
        Ok(())
    }
}
