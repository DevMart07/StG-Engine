//! StG dev.4, 2026-12-20. Original bounded experiment inspired by SHADDER
//! V11.5 keptagain and AMER. GPL-3.0-or-later. No retained resource references.
use super::{Name, Store};
use std::time::Instant;

const SLOTS: usize = 8192;
const TTL_MS: u64 = 10_000;
const PASSES: u8 = 4;
fn enabled(key: &str) -> bool {
    std::env::var(key).as_deref() == Ok("1")
}

#[derive(Clone, Copy)]
struct Eviction {
    name: Name,
    key: [u32; 14],
    bytes: u64,
    ms: u64,
}

#[derive(Default, Clone, Copy, Debug)]
struct Counts {
    pressure_drops: u64,
    drops: u64,
    bytes: u64,
    collisions: u64,
    expired: u64,
    conflicts: u64,
    repeats: u64,
    repeat_bytes: u64,
    delay_bins: [u64; 4],
    repeat_size_bins: [u64; 4],
    queued_bytes: u64,
    prep_ns: u64,
    eviction_ns: u64,
    passes: u64,
}

pub(super) struct Tracker {
    history: Box<[Option<Eviction>]>,
    start: Instant,
    counts: Counts,
    pub(super) observe: bool,
    pub(super) policy: bool,
    frame: u64,
    passes: u8,
}

impl Default for Mode {
    fn default() -> Self {
        Self::configured()
    }
}
pub(super) struct Mode(pub(super) Option<Box<Tracker>>);
impl Mode {
    pub(super) fn configured() -> Self {
        let observe = enabled("STG_MIP_OBSERVE");
        let policy = enabled("STG_MIP_SECOND_CHANCE");
        Self((observe || policy).then(|| Box::new(Tracker::new(observe, policy))))
    }
    pub(super) fn observe(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.observe)
    }
    pub(super) fn request(&mut self, name: Name, key: &[u32; 14]) -> bool {
        self.0.as_mut().is_some_and(|t| t.take(name, key, t.ms()))
    }
    pub(super) fn queued(&mut self, bytes: u64, ns: u64) {
        if let Some(t) = self.0.as_mut().filter(|t| t.observe) {
            t.counts.queued_bytes += bytes;
            t.counts.prep_ns += ns;
        }
    }
}

impl Tracker {
    fn new(observe: bool, policy: bool) -> Self {
        Self {
            history: vec![None; SLOTS].into_boxed_slice(),
            start: Instant::now(),
            counts: Counts::default(),
            observe,
            policy,
            frame: 0,
            passes: 0,
        }
    }
    fn ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    fn slot(n: Name) -> usize {
        let x = n.path.wrapping_mul(0x9e3779b1)
            ^ n.index.wrapping_mul(0x85ebca77)
            ^ n.first.wrapping_mul(0xc2b2ae3d);
        ((x ^ (x >> 16)) as usize) & (SLOTS - 1)
    }
    fn record(&mut self, e: Eviction) {
        let prev = self.history[Self::slot(e.name)].replace(e);
        if self.observe {
            self.counts.collisions += u64::from(prev.is_some_and(|p| p.name != e.name));
            self.counts.drops += 1;
            self.counts.bytes += e.bytes;
        }
    }
    fn take(&mut self, n: Name, key: &[u32; 14], now: u64) -> bool {
        let slot = &mut self.history[Self::slot(n)];
        if !slot.is_some_and(|e| e.name == n) {
            return false;
        }
        let e = slot.take().unwrap();
        let delta = now.saturating_sub(e.ms);
        if delta > TTL_MS {
            self.counts.expired += 1;
            return false;
        }
        if e.key != *key {
            self.counts.conflicts += 1;
            return false;
        }
        if self.observe {
            self.counts.repeats += 1;
            self.counts.repeat_bytes += e.bytes;
            self.counts.delay_bins[[250, 1000, 5000].partition_point(|&v| v < delta)] += 1;
            self.counts.repeat_size_bins
                [[65536, 262144, 1048576].partition_point(|&v| v < e.bytes)] += 1;
        }
        true
    }
    fn choose(&mut self, frame: u64, first: bool, alternate: Option<bool>) -> bool {
        if !self.policy || !first {
            return false;
        }
        if self.frame != frame {
            self.frame = frame;
            self.passes = 0
        }
        if self.passes >= PASSES {
            return false;
        }
        self.passes += 1;
        if alternate != Some(false) {
            return false;
        }
        self.counts.passes += 1;
        true
    }
}

impl Store {
    // Only the capacity loop calls this. Remove the alternate directly so
    // the surviving entry retains its original age and map key.
    pub(super) fn capacity_drop(&mut self, frame: u64) -> Option<(u64, std::sync::Arc<super::Hosted>)> {
        if self.limit == 0 || self.retention.0.is_none() {
            return self.drop_oldest(frame);
        }
        let tracker = self.retention.0.as_mut()?;
        let start = tracker.observe.then(Instant::now);
        let mut candidates = self.kept.iter();
        let (&old_age, &old_name) = candidates.next()?;
        let mut victim = (old_age, old_name);
        if self.under_pressure && tracker.observe {
            tracker.counts.pressure_drops += 1;
        }
        if !self.under_pressure
            && tracker.policy
            && (frame != tracker.frame || tracker.passes < PASSES)
            && self.by_name.get(&old_name).is_some_and(|s| s.chance)
            && let Some((&age, &name)) = candidates.next()
            && tracker.choose(frame, true, self.by_name.get(&name).map(|s| s.chance))
        {
            self.by_name.get_mut(&old_name)?.chance = false;
            victim = (age, name);
        }
        let (age, name) = victim;
        let s = self.by_name.get(&name)?;
        debug_assert_eq!((s.users, s.since), (0, age));
        let e = Eviction {
            name,
            key: s.key,
            bytes: s.bytes,
            ms: tracker.ms(),
        };
        self.kept.remove(&age);
        let removed = self.drop_named(frame, name)?;
        if let Some(t) = self.retention.0.as_mut() {
            t.record(e);
            if let Some(at) = start {
                t.counts.eviction_ns += at.elapsed().as_nanos() as u64
            }
        }
        Some(removed)
    }
}

pub(crate) fn report() {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| enabled("STG_MIP_OBSERVE")) {
        return;
    }
    let snapshot = super::MIPS.try_read().ok().and_then(|m| {
        let t = m.as_ref()?.store.retention.0.as_ref()?;
        Some((t.policy, t.ms(), t.counts))
    });
    if let Some((policy, elapsed_ms, counts)) = snapshot {
        tracing::info!(policy, elapsed_ms, ?counts, "STG mip totals");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Hosted, Stored};
    use super::*;
    fn n(index: u32) -> Name {
        Name {
            path: 3,
            index,
            first: 1,
        }
    }
    fn ev(i: u32) -> Eviction {
        Eviction {
            name: n(i),
            key: [1; 14],
            ms: 1,
            bytes: 64,
        }
    }
    fn fixture(policy: bool, flags: &[bool]) -> Store {
        let mut s = Store::default();
        s.retention = Mode(Some(Box::new(Tracker::new(true, policy))));
        s.limit = 64;
        for (i, &chance) in flags.iter().enumerate() {
            let age = i as u64 + 1;
            let name = n(i as u32);
            s.kept.insert(age, name);
            s.by_name.insert(
                name,
                Stored {
                    hosted: Hosted::for_compaction_test(0),
                    chance,
                    key: [1; 14],
                    users: 0,
                    since: age,
                    bytes: 64,
                    hashes: None,
                },
            );
            s.kept_bytes += 64;
        }
        s
    }
    #[test]
    fn exact_identity_expiry_and_bounded_history() {
        let mut t = Tracker::new(true, true);
        t.record(ev(1));
        assert!(!t.take(Name { path: 9, ..n(1) }, &[1; 14], 2));
        assert!(!t.take(n(1), &[2; 14], 2));
        assert!(!t.take(n(1), &[1; 14], 2));
        t.record(ev(1));
        assert!(!t.take(n(1), &[1; 14], TTL_MS + 2));
        t.record(ev(1));
        assert!(t.take(n(1), &[1; 14], TTL_MS + 1));
        assert!(!t.take(n(1), &[1; 14], TTL_MS + 1));
        for i in 0..SLOTS as u32 * 3 {
            t.record(ev(i));
        }
        assert_eq!(t.history.len(), SLOTS);
        assert!(t.counts.collisions > 0);
        assert_eq!(t.counts.repeat_bytes, 64);
    }
    #[test]
    fn repeated_request_changes_only_policy_order() {
        for policy in [false, true] {
            let mut s = fixture(policy, &[false, false, false]);
            s.capacity_drop(1);
            assert!(s.retention.request(n(0), &[1; 14]));
            // Model a completed reinsert after a miss, then a later cold arrival.
            let mut renewed = s.by_name.remove(&n(1)).unwrap();
            s.kept.remove(&2);
            renewed.chance = policy;
            renewed.since = 4;
            s.by_name.insert(n(0), renewed);
            s.kept.insert(4, n(0));
            let cold = s.by_name.get_mut(&n(2)).unwrap();
            cold.since = 5;
            s.kept.remove(&3);
            s.kept.insert(5, n(2));
            s.trim_to_limit(2, &mut drop);
            assert_eq!(s.by_name.contains_key(&n(0)), policy);
            assert_eq!(s.kept_bytes, 64);
            assert_eq!(s.kept.len(), 1);
            let (age, name) = s.kept.first_key_value().unwrap();
            assert_eq!(*age, s.by_name[name].since);
            assert!(!s.by_name[name].chance);
            assert_eq!(s.going.iter().map(|r| r.2).sum::<u64>(), 128);
        }
    }
    #[test]
    fn emergency_zero_all_protected_and_off() {
        for mode in 0..4 {
            let mut s = fixture(true, &[true, mode == 2]);
            match mode {
                0 => s.under_pressure = true,
                1 => s.limit = 0,
                3 => s.retention = Mode(None),
                _ => (),
            }
            s.trim_to_limit(1, &mut drop);
            assert!(!s.by_name.contains_key(&n(0)));
            assert_eq!(s.kept_bytes, s.limit);
            assert_eq!(s.by_name.len(), s.kept.len());
            assert!(s.retention.0.is_none_or(|t| t.counts.passes == 0));
        }
    }
    #[test]
    fn bounded_per_frame_and_one_alternate() {
        let mut t = Tracker::new(true, true);
        assert!(!t.choose(0, true, None));
        assert!(!t.choose(0, true, Some(true)));
        for _ in 0..PASSES {
            assert!(t.choose(1, true, Some(false)))
        }
        assert!(!t.choose(1, true, Some(false)));
        assert!(t.choose(2, true, Some(false)));
        let mut s = fixture(true, &[true, true, false]);
        s.capacity_drop(1);
        assert!(!s.by_name.contains_key(&n(0)));
    }
}
