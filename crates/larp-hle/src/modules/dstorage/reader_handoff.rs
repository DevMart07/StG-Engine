//! Optional reader-local timing. Keep the worst non-execute gap in each
//! existing report window. Never trace per request or under the lanes lock.
use super::{Destination, Duration, Job};
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

const THRESHOLD: Duration = Duration::from_millis(50);

pub(super) fn enabled(profile: bool) -> bool {
    profile && std::env::var("STG_TRIAL_TRACE").as_deref() == Ok("cpu")
        && std::env::var("STG_DSTORAGE_HANDOFF").as_deref() == Ok("1")
}

// FILETIME units are 100 ns. The OS may account CPU in much coarser steps.
pub(super) fn cpu_ticks() -> Option<u64> {
    let (mut birth, mut exit, mut kernel, mut user) = Default::default();
    // SAFETY: the current thread pseudo-handle and four writable FILETIMEs.
    if unsafe { GetThreadTimes(GetCurrentThread(), &mut birth, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: windows_sys::Win32::Foundation::FILETIME| {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    };
    Some(ticks(kernel) + ticks(user))
}

pub(super) fn cpu_us(start: Option<u64>, end: Option<u64>) -> Option<u64> {
    end?.checked_sub(start?).map(|ticks| ticks / 10)
}

#[derive(Default)]
pub(super) struct Window {
    sampled: u64,
    slow: u64,
    worst: Option<Slow>,
}

pub(super) struct Read {
    cpu_start: Option<u64>,
    cpu_decoded: Option<u64>,
    mip: bool,
    staged: bool,
    file: bool,
    class: usize,
    pub(super) lock: Duration,
    pub(super) landing: Duration,
    pub(super) bookkeeping: Duration,
    pub(super) release: Duration,
}

struct Slow {
    read: Read,
    service: Duration,
    execute: Duration,
    outside: Duration,
    cpu_end: Option<u64>,
}

impl Read {
    pub(super) fn start(job: &Job) -> Self {
        Self {
            cpu_start: cpu_ticks(),
            cpu_decoded: None,
            mip: matches!(job.into, Some(Destination::Buffer(_))),
            staged: job.staging != 0,
            file: job.request.file_source().is_some(),
            class: job.class,
            lock: Duration::ZERO,
            landing: Duration::ZERO,
            bookkeeping: Duration::ZERO,
            release: Duration::ZERO,
        }
    }

    pub(super) fn decoded(&mut self) {
        self.cpu_decoded = cpu_ticks();
    }
}

impl Window {
    pub(super) fn record(&mut self, read: Read, service: Duration, execute: Duration) {
        self.sampled += 1;
        let outside = service.saturating_sub(execute);
        if outside < THRESHOLD {
            return;
        }
        self.slow += 1;
        if self.worst.as_ref().is_none_or(|old| outside > old.outside) {
            self.worst = Some(Slow { read, service, execute, outside, cpu_end: cpu_ticks() });
        }
    }

    pub(super) fn report(&self, qpc: Option<i64>, seq: u64, reader: usize) {
        if let Some(s) = &self.worst {
            let r = &s.read;
            let residual = s.outside.saturating_sub(r.lock + r.landing + r.bookkeeping + r.release);
            let us = |d: Duration| d.as_micros() as u64;
            tracing::info!(?qpc, seq, reader, sampled=self.sampled, slow=self.slow,
                class=r.class, mip=r.mip, staged=r.staged, file=r.file,
                service_us=us(s.service), execute_us=us(s.execute), outside_us=us(s.outside),
                lock_us=us(r.lock), landing_us=us(r.landing), bookkeeping_us=us(r.bookkeeping),
                release_us=us(r.release), residual_us=us(residual),
                cpu_us=?cpu_us(r.cpu_start, s.cpu_end), post_execute_cpu_us=?cpu_us(r.cpu_decoded, s.cpu_end),
                "STG reader handoff");
        } else if seq == 1 && self.sampled != 0 {
            tracing::info!(?qpc, seq, reader, sampled=self.sampled, slow=0, "STG reader handoff");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(class: usize) -> Read {
        Read { class, cpu_start: None, cpu_decoded: None, mip: false, staged: false, file: false,
            lock: Duration::ZERO, landing: Duration::ZERO, bookkeeping: Duration::ZERO, release: Duration::ZERO }
    }

    #[test]
    fn only_largest_non_execute_gap_is_kept() {
        let mut window = Window::default();
        for (i, ms) in [49, 50, 90, 60].into_iter().enumerate() {
            let execute = Duration::from_millis(100);
            window.record(sample(i), execute + Duration::from_millis(ms), execute);
        }
        assert_eq!((window.sampled, window.slow), (4, 3));
        assert_eq!(window.worst.unwrap().read.class, 2);
        assert_eq!(cpu_us(None, Some(1)), None);
        assert_eq!(cpu_us(Some(2), Some(1)), None);
        assert_eq!(cpu_us(Some(1), Some(21)), Some(2));
    }
}
