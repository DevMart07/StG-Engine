//! Optional reader-local timing. No per-request log or allocation. The sample
//! represents one decoder call, which can be a stage within a larger request.
use super::{Duration, HRESULT, Instant, Job, reader_handoff};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};

const SLOW: Duration = Duration::from_millis(50);

pub(super) fn enabled(profile: bool) -> bool {
    profile && std::env::var("STG_TRIAL_TRACE").as_deref() == Ok("cpu")
        && std::env::var("STG_DSTORAGE_INFLATE").as_deref() == Ok("1")
}

#[derive(Clone, Copy)]
struct RequestSize {
    source: u32,
    destination: u32,
    class: usize,
}

#[derive(Default)]
struct Window {
    calls: u64,
    slow: u64,
    worst: Option<Sample>,
}

struct Sample {
    request: RequestSize,
    compressed: usize,
    capacity: usize,
    uninit: bool,
    success: bool,
    elapsed: Duration,
    priority: i32,
    cpu_us: Option<u64>,
    cycles: Option<u64>,
}

thread_local! {
    static REQUEST: Cell<Option<RequestSize>> = const { Cell::new(None) };
    static WINDOW: RefCell<Window> = RefCell::new(Window::default());
}

pub(super) fn begin(job: &Job) {
    REQUEST.set(Some(RequestSize {
        source: job.request.source_size, destination: job.request.destination_size, class: job.class,
    }));
}

pub(super) fn end() {
    REQUEST.set(None);
}

// As in larp-gpu list/thin/trace.rs, the WindowsProgramming binding is not
// enabled. Cycles are independent evidence of work, not a time conversion.
fn cycles() -> Option<u64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
    }
    let mut value = 0;
    // SAFETY: this thread's pseudo-handle and a live writable counter.
    let ok = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut value) };
    (ok != 0).then_some(value)
}

#[inline]
pub(super) fn measure<T>(
    compressed: usize, capacity: usize, uninit: bool, decode: impl FnOnce() -> Result<T, HRESULT>,
) -> Result<T, HRESULT> {
    let Some(request) = REQUEST.get() else { return decode() };
    // SAFETY: only query the calling thread. The error sentinel is retained.
    let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
    let cpu = reader_handoff::cpu_ticks();
    let before = cycles();
    let start = Instant::now();
    let result = decode();
    let elapsed = start.elapsed();
    WINDOW.with_borrow_mut(|window| {
        window.calls += 1;
        if elapsed < SLOW {
            return;
        }
        window.slow += 1;
        if window.worst.as_ref().is_none_or(|old| elapsed > old.elapsed) {
            window.worst = Some(Sample {
                request, compressed, capacity, uninit, success: result.is_ok(), elapsed, priority,
                cycles: cycles().zip(before).and_then(|(end, start)| end.checked_sub(start)),
                cpu_us: reader_handoff::cpu_us(cpu, reader_handoff::cpu_ticks()),
            });
        }
    });
    result
}

pub(super) fn report(qpc: Option<i64>, seq: u64, reader: usize, burst: bool) {
    let window = WINDOW.take();
    if let Some(s) = window.worst {
        ANNOUNCED.set(true);
        tracing::info!(?qpc, seq, reader, burst, calls=window.calls, slow=window.slow,
            class=s.request.class, request_source=s.request.source, request_destination=s.request.destination,
            compressed=s.compressed, capacity=s.capacity, uninit=s.uninit, success=s.success,
            elapsed_us=s.elapsed.as_micros() as u64, priority=s.priority, cpu_us=?s.cpu_us, cycles=?s.cycles,
            "STG slow inflate");
    } else if window.calls != 0 && !ANNOUNCED.replace(true) {
        tracing::info!(?qpc, seq, reader, burst, calls=window.calls, slow=0, "STG slow inflate");
    }
}

thread_local! {
    static ANNOUNCED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;

    #[test]
    #[ignore = "isolated slow-inflate attribution and cost fixture"]
    fn slow_inflate_probe() {
        let gate = enabled(super::super::reader_profile());
        println!("gate={gate}");
        assert!(!enabled(false));
        let input = [120, 156, 43, 44, 132, 0, 0, 15, 236, 3, 137];
        let mut output = [0; 8];
        let mut buffer = Vec::with_capacity(8);
        let request = RequestSize { source: 11, destination: 8, class: 3 };
        if gate { REQUEST.set(Some(request)); }
        assert_eq!(super::super::inflate(&input, &mut output).unwrap(), 8);
        assert_eq!(output, [0x71; 8]);
        super::super::inflate_cache::inflate_uninit(&input, &mut buffer, 8).unwrap();
        assert_eq!(buffer, output);
        assert!(super::super::inflate(&[0], &mut output).is_err());
        assert_eq!(WINDOW.take().calls, if gate { 3 } else { 0 });
        REQUEST.set(Some(request));
        // Inject delay inside the measured closure only. No timing claims
        // about actual scheduling follow from these calibration controls.
        for busy in [false, true] {
            let result = measure(11, 8, false, || {
                if busy {
                    let until = Instant::now() + Duration::from_millis(80);
                    while Instant::now() < until { black_box(()); }
                } else {
                    std::thread::sleep(Duration::from_millis(80));
                }
                super::super::inflate_into(&input, &mut output)
            });
            assert_eq!(result.unwrap(), 8);
            let window = WINDOW.take();
            assert_eq!((window.calls, window.slow), (1, 1));
            let sample = window.worst.unwrap();
            assert_eq!((sample.request.source, sample.request.destination, sample.compressed, sample.capacity),
                (11, 8, 11, 8));
            assert!(sample.elapsed >= Duration::from_millis(80));
            assert!(sample.success && sample.cycles.is_some() && sample.cpu_us.is_some());
            println!("busy={busy} elapsed={:?} cpu_us={:?} cycles={:?} priority={}",
                sample.elapsed, sample.cpu_us, sample.cycles, sample.priority);
        }
        for delay in [55, 75, 60] {
            assert_eq!(measure(11, delay, true, || {
                std::thread::sleep(Duration::from_millis(delay as u64));
                Err::<(), _>(super::super::INVALID_DATA)
            }), Err(super::super::INVALID_DATA));
        }
        let window = WINDOW.take();
        assert_eq!((window.calls, window.slow), (3, 3));
        assert!(!window.worst.unwrap().success);
        assert!(WINDOW.take().worst.is_none());
        let mut costs = [[Duration::ZERO; 7]; 3];
        for i in 0..7 {
            for j in 0..3 {
                let mode = if i % 2 == 0 { j } else { 2 - j };
                REQUEST.set((mode == 2).then_some(request));
                let start = Instant::now();
                for _ in 0..20_000 {
                    let mut decode = || super::super::inflate_into(black_box(&input), black_box(&mut output));
                    let value = if black_box(mode) == 0 { decode() } else { measure(11, 8, false, decode) };
                    assert_eq!(value.unwrap(), 8);
                }
                costs[mode][i] = start.elapsed() / 20_000;
                assert_eq!(WINDOW.take().calls, if mode == 2 { 20_000 } else { 0 });
            }
        }
        end();
        for row in &mut costs { row.sort_unstable(); }
        println!("median per tiny decode control={:?} off={:?} on={:?}", costs[0][3], costs[1][3], costs[2][3]);
    }
}
