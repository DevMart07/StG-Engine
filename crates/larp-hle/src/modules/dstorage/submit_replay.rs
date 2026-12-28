use super::*;

// Keep each arm on its own lane, warming both before measuring. Both arms
// build the pending index and use the same command mix, including statuses.
struct Trial {
    lanes: Lanes,
    size: usize,
    statuses: bool,
    backlog: bool,
}

impl Trial {
    fn new(size: usize, statuses: bool, backlog: bool) -> Self {
        let mut lanes = test_lanes(STAGING);
        lanes.lanes.insert(1, Lane::new(0, (size + 2) as u16));
        Self { lanes, size, statuses, backlog }
    }

    fn submit<const MIN: usize>(&mut self) -> (u64, u64, u64) {
        const BASE: usize = 0x100000;
        let pending = self.lanes.lanes[&1].unsubmitted.clone();
        let enqueue = |batch: &mut Batch, i: usize| {
            if self.statuses && i % 32 == 31 {
                batch.push(Command::Status(Status {
                    array: test_status_array(), index: 0, submitted: Stamp::now(),
                    submitted_at: None, generation: 0, done_us: 0,
                }));
            } else {
                let mut request = test_req(4, 0);
                request.destination = (BASE + i * 4096) as *mut c_void;
                batch.push(Command::Read(QueuedRequest::new(request), None));
            }
        };
        if self.backlog {
            enqueue(&mut pending.lock().unwrap(), self.size);
            assert!(self.lanes.submit(1));
        }
        let mut batch = pending.lock().unwrap();
        for i in 0..self.size {
            enqueue(&mut batch, i);
        }
        drop(batch);
        let seq = self.lanes.next_seq;
        let cpu = cpu_ticks();
        let cycles = thread_cycles();
        let start = Instant::now();
        let waiting = self.lanes.submit_with_cutoff::<MIN>(1, |_| {});
        let ns = start.elapsed().as_nanos() as u64;
        let cycles = thread_cycles() - cycles;
        let cpu = cpu_ticks() - cpu;
        assert!(waiting);
        let lane = &self.lanes.lanes[&1];
        assert_eq!(lane.destinations.len, lane.reads.len());
        assert_eq!(lane.reads.len(), self.size + usize::from(self.backlog)
            - if self.statuses { self.size / 32 } else { 0 });
        assert_eq!(self.lanes.next_seq, seq + self.size as u64);
        assert!(in_flight(&self.lanes, BASE, 1));
        if self.statuses && self.size >= 32 {
            assert!(!in_flight(&self.lanes, BASE + 31 * 4096, 1));
        }
        let mut previous = None;
        while let Some(job) = self.lanes.start() {
            assert!(previous.is_none_or(|old| old < job.seq));
            previous = Some(job.seq);
            self.lanes.finish(&job, Ok(()));
        }
        let lane = &self.lanes.lanes[&1];
        assert!(lane.statuses.is_empty() && lane.reads.is_empty() && lane.running.is_empty());
        assert!(lane.destinations.groups.is_empty());
        assert!(!in_flight(&self.lanes, BASE, 1));
        (ns, cycles, cpu)
    }
}

fn paired<const MIN: usize>(size: usize, statuses: bool, backlog: bool) {
    let mut baseline = Trial::new(size, statuses, backlog);
    let mut candidate = Trial::new(size, statuses, backlog);
    let first = (baseline.submit::<{ usize::MAX }>(), candidate.submit::<MIN>());
    for _ in 0..3 {
        candidate.submit::<MIN>();
        baseline.submit::<{ usize::MAX }>();
    }
    let count = (8192 / size).clamp(4, 128);
    let mut totals = [[0u64; 3]; 2];
    let mut differences = Vec::new();
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..24 {
        let mut pair = [[0u64; 3]; 2];
        for step in 0..2 {
            let arm = (step + round) % 2;
            for _ in 0..count {
                let (ns, cycles, cpu) = if arm == 0 {
                    baseline.submit::<{ usize::MAX }>()
                } else {
                    candidate.submit::<MIN>()
                };
                samples[arm].push(ns);
                pair[arm][0] += ns;
                pair[arm][1] += cycles;
                pair[arm][2] += cpu;
            }
            for i in 0..3 {
                totals[arm][i] += pair[arm][i];
            }
        }
        differences.push((pair[1][1] as i64 - pair[0][1] as i64) / count as i64);
    }
    differences.sort_unstable();
    let n = (24 * count) as u64;
    let summarize = |arm: usize, times: &mut Vec<u64>| {
        times.sort_unstable();
        let [ns, cycles, cpu] = totals[arm];
        [ns / n, times[times.len() / 2], times[(times.len() * 95).div_ceil(100) - 1], cycles / n, cpu / 10]
    };
    println!("size={size} min={MIN} mixed={statuses} backlog={backlog} n={n} first_ns={}/{} baseline={:?} candidate={:?} paired_cycles_delta={} wins={}/24",
        first.0.0, first.1.0, summarize(0, &mut samples[0]), summarize(1, &mut samples[1]),
        differences[12], differences.iter().filter(|&&d| d < 0).count());
}

#[test]
#[ignore = "isolated optimized submit replay"]
fn replay_steady_submit() {
    // All times are per submission except CPU, which is a batch total
    // because Windows thread time has coarse accounting granularity.
    println!("columns=mean_ns,median_ns,p95_ns,mean_cycles,total_cpu_us");
    for size in [8, 31, 32, 33, 48, 63, 64, 65, 96, 127, 128, 129, 256, 512, 2700, 8192] {
        paired::<GROUP_SIZE>(size, true, false);
        if matches!(size, 32 | 64 | 128 | 512 | 2700) {
            paired::<GROUP_SIZE>(size, false, false);
        }
    }
    for size in [32, 512, 2700] {
        paired::<GROUP_SIZE>(size, true, true);
    }
    // Hold the test inputs constant while changing only the cutoff. These
    // monomorphizations are confined to this test, never a runtime switch.
    for size in [32, 64, 128, 512, 2700] {
        paired::<128>(size, true, false);
    }
}
