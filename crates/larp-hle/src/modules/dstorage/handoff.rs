use super::*;
use larp_gpu::mips;
use std::cell::Cell;
use std::hint::black_box;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;

const PAUSE: Duration = Duration::from_millis(60);
const BYTES: [u8; 8] = [0x71; 8];
// zlib stream for BYTES. A file-backed compressed request reserves staging,
// unlike the memory-backed mip in the status-only fixture.
const ZLIB_BYTES: [u8; 11] = [120, 156, 43, 44, 132, 0, 0, 15, 236, 3, 137];

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    wall: Duration,
    cpu: Duration,
}

pub(in crate::modules::dstorage) struct Start(Instant, u64);

impl Start {
    fn now() -> Self {
        Self(Instant::now(), cpu_ticks())
    }

    fn elapsed(self) -> Sample {
        Sample {
            wall: self.0.elapsed(),
            cpu: Duration::from_nanos(cpu_ticks().saturating_sub(self.1) * 100),
        }
    }
}

fn measure(action: impl FnOnce()) -> Sample {
    let start = Start::now();
    action();
    start.elapsed()
}

thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
    static LOCK: Cell<Option<Sample>> = const { Cell::new(None) };
    static SIGNAL: Cell<Option<SyncSender<()>>> = const { Cell::new(None) };
}

// These two hooks exist only in the test build. The signal is sent with the
// holder already inside the mutex, immediately before the real acquisition.
pub(in crate::modules::dstorage) fn before_lock() -> Option<Start> {
    WATCH.get().then(|| {
        if let Some(tx) = SIGNAL.take() {
            tx.send(()).unwrap();
        }
        Start::now()
    })
}

pub(in crate::modules::dstorage) fn after_lock(start: Option<Start>) {
    if let Some(start) = start {
        LOCK.set(Some(start.elapsed()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delay {
    None,
    Lock,
    Landing,
    Bookkeeping,
    Release,
    OffCpu,
    Busy,
}

fn mixed(path: &std::path::Path, delay: Delay, fail_title: bool) {
    let mut lanes = test_lanes(STAGING);
    lanes.barrier_prio = true;
    lanes.lanes.insert(1, Lane::new(2, 8));
    let file = Instance::create(
        Object::new("dstorage file", &FILE_VTABLE),
        File::new(std::fs::File::open(path).unwrap(), None),
    );
    let mip = mips::read_into(mips::HANDLE, 0, 8);
    let mut title = [0u8; 8];
    let mut request = test_req(ZLIB_BYTES.len() as u32, ZLIB);
    request.destination_size = 8;
    request.destination = mip.cast();
    request.source = file.cast_const();
    let mut plain = test_req(8, MEMORY_SOURCE);
    plain.destination = title.as_mut_ptr().cast();
    plain.source = BYTES.as_ptr().cast();
    for req in [request, plain] {
        let into = mips::destination(req.destination as usize, 8);
        lanes.lanes[&1].unsubmitted.lock().unwrap()
            .push(Command::Read(QueuedRequest::new(req), Some(into)));
    }
    // Only the queued request retains the file from this point.
    assert_eq!(release::<File>(file.cast()), 1);
    let status = push_status(&mut lanes, 1);
    assert_eq!(status_result(status.array, 0), E_PENDING);
    let mut first = lanes.start().unwrap();
    let mut later = lanes.start().unwrap();
    assert!(first.seq < later.seq);
    assert_eq!(first.staging, ZLIB_BYTES.len() as u64);
    assert!(matches!(first.into, Some(Destination::Buffer(_))));
    assert_eq!(later.staging, 0);
    let scheduler = test_scheduler(lanes);
    let pending = || assert_eq!(status_result(status.array, 0), E_PENDING);
    let protected = || {
        pending();
        assert!(in_flight(&scheduler.lock(), mip as usize, 8));
    };
    protected();
    // Complete the later request first. Its result cannot publish the
    // mixed batch before the earlier read has landed and released its file.
    let result = if fail_title {
        Err(END_OF_FILE)
    } else {
        execute(&later.request, later.into.as_ref()).map(|_| ())
    };
    land_read(&scheduler, &mut later, false, false, &mut None, |_| unreachable!(), None, |into| {
        mips::landed(into, result.is_ok());
    });
    later.request.release_file();
    scheduler.lock().finish(&later, result);
    protected();
    if !fail_title {
        assert_eq!(title, BYTES);
    }
    assert!(LOCK.take().is_none());
    let mut window = ReaderWindow::default();
    let mut protection = None;
    let read = score::begin(mip as usize);
    if delay == Delay::None && WATCH.get() {
        let start = Instant::now();
        for _ in 0..20_000 {
            let mut probe = reader_handoff::Read::start(black_box(&first));
            probe.decoded();
            black_box(probe);
        }
        println!("two CPU stamps and read metadata: {:?} per read", start.elapsed() / 20_000);
    }
    let service = Start::now();
    let mut probe = WATCH.get().then(|| reader_handoff::Read::start(&first));
    let execute_start = Instant::now();
    let served = execute(&first.request, first.into.as_ref()).unwrap();
    let execute_time = execute_start.elapsed();
    let decoded = Instant::now();
    if let Some(sample) = &mut probe { sample.decoded(); }
    // SAFETY: the live mip hold owns all eight bytes, and execute has returned.
    assert_eq!(unsafe { std::slice::from_raw_parts(mip, 8) }, &BYTES);
    protected();
    let mut landing = Sample::default();
    let mut off_cpu = Sample::default();
    thread::scope(|scope| {
        if delay == Delay::Lock {
            let (ready, wait) = sync_channel(0);
            let (go, signal) = sync_channel(0);
            SIGNAL.set(Some(go));
            let lanes = &scheduler.lanes;
            scope.spawn(move || {
                let _guard = lanes.lock().unwrap();
                ready.send(()).unwrap();
                signal.recv_timeout(Duration::from_secs(2)).unwrap();
                thread::sleep(PAUSE);
            });
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        land_read(&scheduler, &mut first, false, false, &mut protection, |_| unreachable!(), probe.as_mut(), |into| {
            assert_eq!(scheduler.lanes.try_lock().unwrap().staged, 0);
            pending();
            landing = measure(|| {
                if delay == Delay::Landing {
                    thread::sleep(PAUSE);
                }
                mips::landed(into, true);
            });
        });
        if matches!(delay, Delay::OffCpu | Delay::Busy) {
            off_cpu = measure(|| {
                if delay == Delay::OffCpu {
                    thread::sleep(PAUSE);
                } else {
                    let until = Instant::now() + PAUSE;
                    while Instant::now() < until {
                        black_box(());
                    }
                }
            });
        }
    });
    let lock = LOCK.take();
    assert_eq!(lock.is_some(), WATCH.get());
    let lock = lock.unwrap_or_default();
    protected();
    let bookkeeping = measure(|| {
        if delay == Delay::Bookkeeping {
            thread::sleep(PAUSE);
        }
        if let Some(read) = read {
            score::landed(read, first.class, decoded, &mut protection);
        }
        stats::finished(&first.request, served);
    });
    protected();
    let release = measure(|| {
        if delay == Delay::Release {
            thread::sleep(PAUSE);
        }
        first.request.release_file();
    });
    assert!(first.request.source.is_null());
    protected();
    let service = service.elapsed();
    if let Some(mut sample) = probe {
        if delay == Delay::Lock { assert!(sample.lock >= PAUSE); }
        if delay == Delay::Landing { assert!(sample.landing >= PAUSE); }
        sample.bookkeeping = bookkeeping.wall;
        sample.release = release.wall;
        window.handoff.record(sample, service.wall, execute_time);
        window.handoff.report(Some(123), 1, 0);
    }
    window.record(&first, false, false, false, execute_time, service.wall);
    assert_eq!(window.requests, 1);
    assert_eq!(window.max_service, service.wall);
    assert_eq!(window.execute, execute_time);
    assert_eq!(first.staging, 0);
    scheduler.lock().finish(&first, Ok(()));
    assert_eq!(status_result(status.array, 0), result.err().unwrap_or(0));
    assert!(!in_flight(&scheduler.lock(), mip as usize, 8));
    let injected = match delay {
        Delay::None => None,
        Delay::Lock => Some(lock),
        Delay::Landing => Some(landing),
        Delay::Bookkeeping => Some(bookkeeping),
        Delay::Release => Some(release),
        Delay::OffCpu | Delay::Busy => Some(off_cpu),
    };
    if let Some(sample) = injected {
        assert!(sample.wall >= PAUSE);
        assert!(window.max_service - window.execute >= PAUSE);
        assert_eq!(window.service_50ms, 1);
    }
    println!("{delay:?} title_error={fail_title} probe={} service_cpu={:?} service={service:?} execute={execute_time:?} lock={lock:?} landing={landing:?} bookkeeping={bookkeeping:?} release={release:?} gap={off_cpu:?}", WATCH.get(), service.cpu);
}

#[test]
#[ignore = "isolated handoff timing fixture, run alone with STG_PROFILE unset"]
fn reader_handoff_phases() {
    use std::io::Write;
    let gate = reader_handoff::enabled(reader_profile());
    println!("gate={gate}");
    assert!(!reader_handoff::enabled(false));
    assert!(STG_PHASES.get().is_none());
    assert!(before_lock().is_none());
    let path = std::env::temp_dir().join(format!("stg-handoff-{}.bin", std::process::id()));
    let mut out = std::fs::File::create_new(&path).unwrap();
    out.write_all(&ZLIB_BYTES).unwrap();
    drop(out);
    mixed(&path, Delay::None, false);
    WATCH.set(gate);
    mixed(&path, Delay::None, false);
    WATCH.set(true);
    for delay in [Delay::None, Delay::Lock, Delay::Landing, Delay::Bookkeeping, Delay::Release, Delay::OffCpu, Delay::Busy] {
        mixed(&path, delay, false);
    }
    mixed(&path, Delay::Release, true);
    WATCH.set(false);
    assert!(before_lock().is_none());
    assert!(LOCK.take().is_none());
    assert!(STG_PHASES.get().is_none());
    std::fs::remove_file(path).unwrap();
    measure_probe_cost();
}

fn measure_probe_cost() {
    // Paired samples with alternating order. This measures only the test
    // hooks around an empty boundary, not the cost of a read or a frame.
    const SAMPLES: usize = 9;
    const N: u32 = 20_000;
    let mut cost = [[Duration::ZERO; SAMPLES]; 3];
    for round in 0..SAMPLES {
        for step in 0..3 {
            let mode = if round % 2 == 0 { step } else { 2 - step };
            WATCH.set(mode == 2);
            let start = Instant::now();
            for _ in 0..N {
                if black_box(mode) != 0 {
                    after_lock(black_box(before_lock()));
                } else {
                    black_box(());
                }
            }
            cost[mode][round] = start.elapsed() / N;
            assert_eq!(LOCK.take().is_some(), mode == 2);
        }
    }
    WATCH.set(false);
    for values in &mut cost {
        values.sort_unstable();
    }
    println!("probe median per call pair: control={:?} disabled={:?} enabled={:?}",
        cost[0][SAMPLES / 2], cost[1][SAMPLES / 2], cost[2][SAMPLES / 2]);
}