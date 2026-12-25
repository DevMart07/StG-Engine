// Private dev.3 opt-in profiling. Wall-clock intervals may overlap across threads.
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::{
    Performance::QueryPerformanceCounter,
    Threading::{GetCurrentThread, GetCurrentThreadId, GetThreadTimes},
};

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        trial_trace() != TrialTrace::Off || std::env::var("STG_PROFILE").as_deref() == Ok("1")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrialTrace {
    Off,
    Cpu,
    Gpu,
}

fn parse_trial_trace(mode: Option<&str>) -> TrialTrace {
    match mode {
        Some("cpu") => TrialTrace::Cpu,
        Some("gpu") => TrialTrace::Gpu,
        _ => TrialTrace::Off,
    }
}

fn trial_trace() -> TrialTrace {
    static MODE: OnceLock<TrialTrace> = OnceLock::new();
    *MODE.get_or_init(|| parse_trial_trace(std::env::var("STG_TRIAL_TRACE").ok().as_deref()))
}

pub(crate) fn trial_gpu_timing() -> bool {
    trial_trace() == TrialTrace::Gpu
}

pub(crate) fn owner_index_enabled() -> bool {
    static INDEXED: OnceLock<bool> = OnceLock::new();
    *INDEXED.get_or_init(|| std::env::var("STG_CARD_OWNER_INDEX").as_deref() == Ok("1"))
}

pub(crate) const LOCK: usize = 0;
pub(crate) const BLOCK: usize = 1;
pub(crate) const CLOSE: usize = 2;
pub(crate) const JOIN: usize = 3;
pub(crate) const GATE: usize = 4;
pub(crate) const SEND: usize = 5;
const N: usize = 6;
static TOTAL: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static CALLS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static CARD_PLAN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn card_plan(at: Option<Instant>, checks: u64, indexed: bool) {
    if let Some(at) = at {
        CARD_PLAN[0].fetch_add(at.elapsed().as_nanos() as u64, Relaxed);
        CARD_PLAN[1].fetch_add(1, Relaxed);
        CARD_PLAN[2].fetch_add(checks, Relaxed);
        CARD_PLAN[3].fetch_add(u64::from(indexed), Relaxed);
    }
}
#[inline]
pub(crate) fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}
#[inline]
pub(crate) fn stop(slot: usize, at: Option<Instant>) {
    if let Some(at) = at {
        TOTAL[slot].fetch_add(at.elapsed().as_nanos() as u64, Relaxed);
        CALLS[slot].fetch_add(1, Relaxed);
    }
}
fn qpc() -> i64 {
    let mut stamp = 0;
    // SAFETY: writable 64-bit counter slot.
    unsafe { QueryPerformanceCounter(&mut stamp) };
    stamp
}
fn cpu() -> Option<(u32, u64)> {
    let mut c = Default::default();
    let mut x = Default::default();
    let mut k = Default::default();
    let mut u = Default::default();
    // SAFETY: distinct valid FILETIME slots and current-thread pseudo handle.
    unsafe {
        if GetThreadTimes(GetCurrentThread(), &mut c, &mut x, &mut k, &mut u) == 0 {
            return None;
        }
        let ticks = |t: windows_sys::Win32::Foundation::FILETIME| {
            ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
        };
        Some((GetCurrentThreadId(), ticks(k) + ticks(u)))
    }
}
fn delta(prev: Option<(u32, u64)>, cur: Option<(u32, u64)>) -> Option<u64> {
    let (a, t) = prev?;
    let (b, s) = cur?;
    if a == b { s.checked_sub(t) } else { None }
}

#[derive(Default)]
struct Batch {
    count: u64,
    worst: u32,
    peak_qpc: i64,
    peak: [u64; 11],
    hitch: [u64; 11],
    long: u64,
}
impl Batch {
    fn add(&mut self, dt: u32, fields: [u64; 11], stamp: impl FnOnce() -> i64) {
        self.count += 1;
        self.long += u64::from(dt >= 100_000);
        if dt > self.worst {
            self.worst = dt;
            self.peak = fields;
            self.peak_qpc = stamp()
        }
        for (total, val) in self.hitch.iter_mut().zip(fields) {
            *total = total.saturating_add(val)
        }
    }
}

pub(crate) struct Window {
    since: Instant,
    last_cpu: Option<(u32, u64)>,
    batch: Batch,
    seq: u64,
    previous_emit: Duration,
}
impl Window {
    pub(crate) fn new() -> Option<Self> {
        if trial_trace() != TrialTrace::Off {
            tracing::info!(
                pid = std::process::id(),
                engine_profile = enabled(),
                gpu_timing = crate::cardzones::times(),
                owner_index_requested = owner_index_enabled(),
                "STG trial trace active"
            );
        }
        enabled().then(|| Self {
            since: Instant::now(),
            last_cpu: cpu(),
            batch: Batch::default(),
            seq: 0,
            previous_emit: Duration::ZERO,
        })
    }
    pub(crate) fn frame(&mut self, now: Instant, dt: u32, h: [u64; 11]) {
        self.batch.add(dt, h, qpc);
        let elapsed = now.duration_since(self.since);
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let begin = Instant::now();
        let stamp = qpc();
        let cur = cpu();
        let cpu_us = delta(self.last_cpu, cur).map(|d| d / 10);
        let tid = cur.map(|x| x.0);
        let totals = TOTAL.each_ref().map(|x| x.swap(0, Relaxed) / 1000);
        let calls = CALLS.each_ref().map(|x| x.swap(0, Relaxed));
        let [plan_ns, card_plan_calls, owner_checks, owner_index_builds] =
            CARD_PLAN.each_ref().map(|x| x.swap(0, Relaxed));
        let b = std::mem::take(&mut self.batch);
        self.seq += 1;
        tracing::info!(qpc=stamp,seq=self.seq,window_us=elapsed.as_micros() as u64,frames=b.count,
            long=b.long,peak_us=b.worst,peak_qpc=b.peak_qpc,peak_hitch_us=?b.peak,hitch_us=?b.hitch,
            submit_us=?totals,submit_calls=?calls,card_plan_us=plan_ns / 1000,card_plan_calls,
            owner_checks,owner_index_builds,?tid,?cpu_us,previous_emit_us=self.previous_emit.as_micros() as u64,
            "STG frame");
        self.since = now;
        self.last_cpu = cur;
        self.previous_emit = begin.elapsed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trial_trace_requires_an_explicit_mode() {
        for value in [None, Some(""), Some("0"), Some("1"), Some("unknown")] {
            assert_eq!(parse_trial_trace(value), TrialTrace::Off);
        }
        assert_eq!(parse_trial_trace(Some("cpu")), TrialTrace::Cpu);
        assert_eq!(parse_trial_trace(Some("gpu")), TrialTrace::Gpu);
    }
    #[test]
    fn stg_peak_keeps_matching_payload() {
        let mut b = Batch::default();
        b.add(100000, [9; 11], || 17);
        b.add(25, [8; 11], || panic!());
        assert_eq!((b.count, b.long, b.worst, b.peak_qpc), (2, 1, 100000, 17));
        assert_eq!(b.peak, [9; 11]);
        assert_eq!(b.hitch, [17; 11]);
        assert_eq!(std::mem::take(&mut b).count, 2);
        assert_eq!(b.count, 0);
    }
    #[test]
    fn stg_rejects_bad_cpu_deltas() {
        assert_eq!(delta(Some((1, 2)), Some((1, 8))), Some(6));
        assert_eq!(delta(Some((1, 2)), Some((2, 8))), None);
        assert_eq!(delta(Some((1, 2)), Some((1, 1))), None);
        assert_eq!(delta(None, Some((1, 2))), None);
    }
}
