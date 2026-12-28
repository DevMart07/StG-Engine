use super::*;

const MIB: u32 = 1 << 20;
const STAGING_MIB: u64 = 96;

#[derive(Clone, Copy)]
struct Read {
    service_us: u32,
    staging_mib: u32,
    fails: bool,
}

fn read(service_us: u32, staging_mib: u32) -> Read {
    Read { service_us, staging_mib, fails: false }
}

struct BatchAt {
    at: u32,
    lane: u64,
    reads: Vec<Read>,
}

struct Barrier {
    status: Status,
    submitted: u32,
    reads: std::ops::Range<usize>,
    published: Option<u32>,
    result: HRESULT,
}

struct Running {
    job: Job,
    done: u32,
}

struct Metrics {
    queued_p95: u32,
    ready_p95: u32,
    urgent_p95: Option<u32>,
    barriers: Vec<u32>,
    drain: u32,
    peak_waiting: usize,
    peak_staging_mib: u64,
    refusals: usize,
    gated_probes: usize,
    helper_busy_us: u32,
}

fn destination(id: usize) -> usize {
    (id + 1) * 64 * MIB as usize
}

fn p95(mut samples: Vec<u32>) -> u32 {
    samples.sort_unstable();
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

// Drive the real scheduler and status boundaries on a virtual event timeline.
// OS priority, CPU contention and device work are outside this model. An
// identical service time follows each request in both arms, whichever slot
// admits it. Slots are reconsidered at arrivals/completions, not timed polls.
fn replay(batches: &[BatchAt], primary_count: usize, total_workers: usize, threshold: Option<usize>) -> Metrics {
    let mut lanes = test_lanes(STAGING_MIB * u64::from(MIB));
    lanes.barrier_prio = true;
    lanes.primary_workers = primary_count;
    lanes.burst_threshold = threshold;
    for batch in batches {
        let priority = match batch.lane {
            3 => 2,
            4 => 1,
            _ => 0,
        };
        lanes.lanes.entry(batch.lane).or_insert_with(|| Lane::new(priority, 1024));
    }
    let guard = starvation_guard(None, 12, 0, total_workers == primary_count, false);
    let scheduler = test_scheduler(lanes);
    let mut workers: Vec<Option<Running>> = (0..total_workers).map(|_| None).collect();
    let mut arrivals = batches.iter().peekable();
    let mut reads = Vec::new();
    let mut submitted = Vec::new();
    let mut admitted = Vec::new();
    let mut landed: Vec<Option<u32>> = Vec::new();
    let mut barriers: Vec<Barrier> = Vec::new();
    let mut urgent = Vec::new();
    let mut peak_waiting = 0;
    let mut peak_staging = 0;
    let mut refusals = 0;
    let mut gated_probes = 0;
    let mut helper_busy_us = 0;
    let mut now = 0;
    loop {
        for slot in &mut workers {
            if !slot.as_ref().is_some_and(|r| r.done == now) {
                continue;
            }
            let Running { mut job, .. } = slot.take().unwrap();
            let id = job.request.tag as usize;
            let result = if reads.get(id).is_some_and(|r: &Read| r.fails) { Err(END_OF_FILE) } else { Ok(()) };
            assert!(in_flight(&scheduler.lock(), destination(id), 1));
            // Model a title-memory delivery at service end. Real file reads,
            // mip copy handoff and worker priority restoration are exercised
            // by the adjacent mixed file and landing fixtures.
            land_read(&scheduler, &mut job, false, false, &mut None, |_| unreachable!(), None, |into| {
                assert!(matches!(into, Destination::Title));
                assert!(landed[id].replace(now).is_none());
                assert!(in_flight(&scheduler.lock(), destination(id), 1));
            });
            let mut lanes = scheduler.lock();
            lanes.finish(&job, result);
            scheduler.wake_staging(&mut lanes);
            assert!(!in_flight(&lanes, destination(id), 1));
        }

        let mut lanes = scheduler.lock();
        while arrivals.peek().is_some_and(|batch| batch.at == now) {
            let batch = arrivals.next().unwrap();
            let begin = reads.len();
            for work in &batch.reads {
                let id = reads.len();
                let mut request = if work.staging_mib == 0 {
                    test_req(4096, 0)
                } else {
                    test_req(work.staging_mib * MIB, ZLIB)
                };
                request.destination = destination(id) as *mut _;
                request.tag = id as u64;
                lanes.lanes[&batch.lane].unsubmitted.lock().unwrap()
                    .push(Command::Read(QueuedRequest::new(request), Some(Destination::Title)));
                reads.push(*work);
                submitted.push(now);
                admitted.push(None);
                landed.push(None);
            }
            let status = push_status(&mut lanes, batch.lane);
            assert_eq!(status_result(status.array, 0), E_PENDING);
            if batch.lane == 3 || batch.lane == 4 {
                urgent.push(barriers.len());
                status.state().result(0, || u64::from(now) + 1);
            }
            barriers.push(Barrier {
                status,
                submitted: now,
                reads: begin..reads.len(),
                published: None,
                result: if batch.reads.iter().any(|work| work.fails) { END_OF_FILE } else { S_OK },
            });
        }
        peak_waiting = peak_waiting.max(lanes.pressure.waiting);
        for barrier in &mut barriers {
            if barrier.published.is_none() {
                let status = status_result(barrier.status.array, 0);
                if status != E_PENDING {
                    assert_eq!(status, barrier.result);
                    assert!(barrier.reads.clone().all(|id| landed[id].is_some()));
                    barrier.published = Some(now);
                }
            }
        }
        for (reader, worker) in workers.iter_mut().enumerate() {
            if worker.is_some() {
                continue;
            }
            let burst = reader >= primary_count;
            let guard = guard && guard_reader(burst, reader, primary_count);
            match lanes.admit(burst, guard, &scheduler.work) {
                Admission::Started { job, .. } => {
                    let id = job.request.tag as usize;
                    assert!(admitted[id].replace(now).is_none());
                    assert!(in_flight(&lanes, destination(id), 1));
                    assert!(lanes.staged <= STAGING_MIB * u64::from(MIB));
                    peak_staging = peak_staging.max(lanes.staged);
                    let duration = reads[id].service_us;
                    if burst {
                        helper_busy_us += duration;
                    }
                    *worker = Some(Running { job, done: now + duration });
                }
                Admission::BurstGated => gated_probes += 1,
                Admission::StagingRefused => refusals += 1,
                Admission::Empty => (),
            }
        }
        let next = workers.iter().flatten().map(|worker| worker.done)
            .chain(arrivals.peek().map(|batch| batch.at)).min();
        let Some(next) = next else {
            assert_eq!((lanes.staged, lanes.busy_primaries, lanes.pressure.waiting), (0, 0, 0));
            assert!(lanes.lanes.values().all(|lane| lane.running.is_empty() && lane.statuses.is_empty()));
            break;
        };
        assert!(next > now);
        now = next;
    }
    {
        // Close cancels submitted and unsubmitted work. It must drop both
        // destination records without publishing a successful status.
        let mut lanes = scheduler.lock();
        let lane = 30;
        lanes.lanes.insert(lane, Lane::new(0, 8));
        let base = reads.len();
        let enqueue = |lanes: &mut Lanes, id| {
            let mut request = test_req(16, 0);
            request.destination = destination(id) as *mut _;
            lanes.lanes[&lane].unsubmitted.lock().unwrap()
                .push(Command::Read(QueuedRequest::new(request), Some(Destination::Title)));
        };
        enqueue(&mut lanes, base);
        let canceled = push_status(&mut lanes, lane);
        enqueue(&mut lanes, base + 1);
        assert!(in_flight(&lanes, destination(base), 1));
        assert!(in_flight(&lanes, destination(base + 1), 1));
        drop(lanes);
        scheduler.close_lane(lane);
        let lanes = scheduler.lock();
        assert_eq!(status_result(canceled.array, 0), E_PENDING);
        assert!(!in_flight(&lanes, destination(base), 1));
        assert!(!in_flight(&lanes, destination(base + 1), 1));
        assert!(!lanes.reads_waiting());
    }
    for id in batches.iter().map(|batch| batch.lane) {
        scheduler.close_lane(id);
    }
    assert!(scheduler.lock().lanes.is_empty());

    let latency: Vec<_> = barriers.iter().map(|b| b.published.unwrap() - b.submitted).collect();
    Metrics {
        queued_p95: p95(admitted.iter().zip(submitted).map(|(a, s)| a.unwrap() - s).collect()),
        ready_p95: p95(latency.clone()),
        urgent_p95: (!urgent.is_empty()).then(|| p95(urgent.iter().map(|&i| latency[i]).collect())),
        barriers: latency,
        drain: now - batches.last().unwrap().at,
        peak_waiting,
        peak_staging_mib: peak_staging / u64::from(MIB),
        refusals,
        gated_probes,
        helper_busy_us,
    }
}

fn batch(at: u32, lane: u64, reads: impl Into<Vec<Read>>) -> BatchAt {
    BatchAt { at, lane, reads: reads.into() }
}

#[test]
fn gate_only_fixed_workload_replay() {
    let base = || batch(0, 1, [read(24_000, 24), read(30_000, 24)]);
    let same_lane = [base(), batch(1_000, 1, [read(700, 8), read(400, 0)])];
    let other_lane = [base(), batch(1_000, 2, [read(700, 8), read(400, 0)])];
    let urgent = [
        base(),
        batch(1_000, 2, [read(10_000, 24), read(12_000, 24), read(400, 0)]),
        batch(2_000, 3, [read(600, 8)]),
    ];
    let mut mixed = vec![base()];
    for wave in 0..96 {
        let n = match wave {
            14 => 96,
            38..=43 => 92,
            _ => wave % 3 + 1,
        };
        let lane = 2 + u64::from(wave % 16);
        let work: Vec<_> = (0..n).map(|i| Read {
            service_us: if (i + wave) % 17 == 0 { 14_000 } else { 200 + ((i + wave) % 9) * 120 },
            staging_mib: [0, 8, 24, 4, 40, 0][((i + wave) % 6) as usize],
            fails: wave == 14 && i == 1,
        }).collect();
        mixed.push(batch(300 + wave * 610, lane, work));
    }

    let threshold = burst_threshold(2, 2, 12, false).unwrap();
    assert_eq!(threshold, 4);
    for (name, workload) in [
        ("same-lane-tail", &same_lane[..]),
        ("independent-tail", &other_lane[..]),
        ("urgent-behind-early-tail", &urgent[..]),
        ("mixed", &mixed[..]),
    ] {
        let normal = replay(workload, 2, 4, Some(threshold));
        let earlier = replay(workload, 2, 4, Some(2));
        let early = replay(workload, 2, 4, Some(1));
        for (gate, m) in [(threshold, &normal), (2, &earlier), (1, &early)] {
            println!(
                "case={name} gate={gate} p95_queue_us={} p95_status_us={} p95_urgent_us={:?} \
                 drain_us={} peak_waiting={} peak_staging_mib={} staging_refusals={} \
                 gated_probes={} helper_busy_us={} early_status_us={:?}",
                m.queued_p95, m.ready_p95, m.urgent_p95, m.drain, m.peak_waiting,
                m.peak_staging_mib, m.refusals, m.gated_probes, m.helper_busy_us,
                &m.barriers[..m.barriers.len().min(3)],
            );
        }
        for (primary, total) in [(2, 4), (3, 4), (4, 4), (4, 6), (4, 8)] {
            let gate = layout_threshold(primary, total - primary, 12, false, primary == 3);
            let m = replay(workload, primary, total, gate);
            println!(
                "layout={primary}+{} case={name} gate={gate:?} p95_queue_us={} p95_status_us={} \
                 p95_urgent_us={:?} drain_us={} peak_staging_mib={} refusals={} helper_busy_us={} status_us={:?}",
                total - primary, m.queued_p95, m.ready_p95, m.urgent_p95, m.drain,
                m.peak_staging_mib, m.refusals, m.helper_busy_us, &m.barriers[..m.barriers.len().min(3)],
            );
        }
        match name {
            "same-lane-tail" => {
                assert!(early.queued_p95 < normal.queued_p95);
                assert_eq!(early.barriers, normal.barriers);
            }
            "independent-tail" => {
                assert!(early.barriers[1] < normal.barriers[1]);
                assert_eq!(early.barriers[0], normal.barriers[0]);
            }
            "urgent-behind-early-tail" => {
                assert!(early.barriers[1] < normal.barriers[1]);
                assert!(earlier.urgent_p95 > normal.urgent_p95);
                assert!(early.urgent_p95 > normal.urgent_p95);
            }
            _ => (),
        }
    }
}
