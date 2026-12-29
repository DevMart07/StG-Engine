#include <windows.h>
#include <psapi.h>
#include <dxgi1_4.h>
#include <process.h>
#include <vise.h>
#include "project_path.h"
#include "diagnostics_core.h"
#include "telemetry_spool.h"
#include "cpu_memory_detail.h"

#include <array>
#include <atomic>
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <cwchar>
#include <string>

namespace {
constexpr DWORD period_ms = 250, gpu_period_ms = 1000;
constexpr size_t capacity = 256, event_capacity = 128;
#ifdef VISE_DIAGNOSTICS_TEST_HOST
constexpr wchar_t disable_path[] = VISE_PERF_ROOT L"/validation/worker-test-disable.flag";
constexpr wchar_t disable_gpu_path[] = VISE_PERF_ROOT L"/validation/worker-test-disable-gpu.flag";
constexpr wchar_t output_dir[] = VISE_PERF_ROOT L"/validation";
constexpr wchar_t session_prefix[] = L"/spool-test-worker-";
#else
constexpr wchar_t disable_path[] = VISE_PERF_ROOT L"/disable.flag";
constexpr wchar_t disable_gpu_path[] = VISE_PERF_ROOT L"/disable-gpu.flag";
constexpr wchar_t output_dir[] = VISE_PERF_ROOT L"/telemetry";
constexpr wchar_t session_prefix[] = L"/session-";
#endif

HANDLE stop_event = nullptr, wake_event = nullptr;
HANDLE route_event = nullptr;
HANDLE cpu_thread = nullptr, gpu_thread = nullptr, writer_thread = nullptr, detail_thread = nullptr;
HANDLE csv_handle = INVALID_HANDLE_VALUE, log_handle = INVALID_HANDLE_VALUE;
HANDLE spool_handle = INVALID_HANDLE_VALUE;
std::atomic<HANDLE> capture_helper{nullptr};
std::wstring session_directory;
uint64_t process_creation = 0;
LARGE_INTEGER frequency{};
bool initialized = false;
std::atomic<bool> cpu_done{true}, gpu_done{true};
std::atomic<bool> writer_alive{false};
thread_local bool reliable_events = false;
std::atomic<const char*> stop_reason{nullptr};
std::atomic<uint64_t> dropped_samples{0}, dropped_events{0};
std::array<perf::sample, capacity> samples{};
std::atomic<size_t> head{0}, tail{0};
SRWLOCK gpu_lock = SRWLOCK_INIT, event_lock = SRWLOCK_INIT;
perf::gpu_snapshot latest_gpu{};
struct diagnostic_event { int64_t tick; char message[384]; };
std::array<diagnostic_event, event_capacity> events{};
size_t event_count = 0;

vise_str_view_t view(const char* text) noexcept { return {text, std::strlen(text)}; }
int64_t qpc() noexcept {
    LARGE_INTEGER t{};
    return QueryPerformanceCounter(&t) ? t.QuadPart : 0;
}
double elapsed_ms(int64_t start, int64_t end) noexcept {
    return start > 0 && end >= start && frequency.QuadPart > 0
        ? 1000.0 * static_cast<double>(end - start) / frequency.QuadPart : -1;
}
uint64_t ft(FILETIME t) noexcept {
    return (static_cast<uint64_t>(t.dwHighDateTime) << 32) | t.dwLowDateTime;
}
void event(const char* format, ...) noexcept {
    diagnostic_event e{};
    e.tick = qpc();
    va_list args;
    va_start(args, format);
    std::vsnprintf(e.message, sizeof(e.message), format, args);
    va_end(args);
    // CPU telemetry never waits for the writer. The GPU worker can wait for
    // diagnostic log capacity without delaying CPU collection.
    for (;;) {
        if (reliable_events) AcquireSRWLockExclusive(&event_lock);
        else if (!TryAcquireSRWLockExclusive(&event_lock)) { ++dropped_events; return; }
        const bool stored = event_count < events.size();
        if (stored) events[event_count++] = e;
        ReleaseSRWLockExclusive(&event_lock);
        if (stored) return;
        if (!reliable_events || !writer_alive.load(std::memory_order_acquire)) {
            ++dropped_events; return;
        }
        SetEvent(wake_event);
        Sleep(10);
    }
}
void request_stop(const char* reason) noexcept {
    const char* expected = nullptr;
    stop_reason.compare_exchange_strong(expected, reason);
    if (stop_event) SetEvent(stop_event);
    if (wake_event) SetEvent(wake_event);
}
bool flag_present(const wchar_t* path) noexcept {
    if (GetFileAttributesW(path) != INVALID_FILE_ATTRIBUTES) return true;
    // Fail closed on access errors.
    return GetLastError() != ERROR_FILE_NOT_FOUND;
}
bool write_bytes(HANDLE h, const char* data, size_t size, DWORD& error) noexcept {
    error = ERROR_SUCCESS;
    if (size > MAXDWORD) { error = ERROR_INVALID_PARAMETER; return false; }
    DWORD written = 0;
    if (!WriteFile(h, data, static_cast<DWORD>(size), &written, nullptr)) {
        error = GetLastError(); return false;
    }
    if (written != size) { error = ERROR_WRITE_FAULT; return false; }
    return true;
}
bool stage_record(uint32_t kind, uint64_t sequence, const perf::sample* sample) noexcept {
    perf::spool_record record;
    perf::spool_init(record, kind, sequence, sample);
    DWORD error = ERROR_SUCCESS;
    const int64_t begin = qpc();
    const bool ok = write_bytes(spool_handle, reinterpret_cast<const char*>(&record), sizeof(record), error);
    const double ms = elapsed_ms(begin, qpc());
    if (!ok) event("Telemetry staging write failed error=%lu sequence=%llu", error,
        static_cast<unsigned long long>(sequence));
    else if (ms >= 10) event("Telemetry staging write slow sequence=%llu elapsed_ms=%.3f",
        static_cast<unsigned long long>(sequence), ms);
    return ok;
}
void direct_log(const char* message) noexcept {
    if (log_handle == INVALID_HANDLE_VALUE) return;
    DWORD error;
    static bool reported = false; // Only the writer uses this function.
    if (!write_bytes(log_handle, message, std::strlen(message), error) && !reported) {
        reported = true;
        char line[128]{};
        std::snprintf(line, sizeof(line), "Vise diagnostics log write failed: %lu\n", error);
        OutputDebugStringA(line);
        request_stop("diagnostic log write failure");
    }
}
void publish_gpu(const perf::gpu_snapshot& g) noexcept {
    AcquireSRWLockExclusive(&gpu_lock);
    latest_gpu = g;
    ReleaseSRWLockExclusive(&gpu_lock);
}
void adapter_description(const wchar_t* source, char* dest, int capacity_bytes) noexcept {
    if (!WideCharToMultiByte(CP_UTF8, 0, source, -1, dest, capacity_bytes, nullptr, nullptr))
        std::snprintf(dest, capacity_bytes, "(description conversion failed)");
}
template<class F> HRESULT dxgi_call(const char* name, F operation) noexcept {
    const int64_t begin = qpc();
    const HRESULT hr = operation();
    const int64_t end = qpc();
    event("DXGI %s hr=0x%08lX elapsed_ms=%.3f", name, static_cast<unsigned long>(hr),
        elapsed_ms(begin, end));
    return hr;
}
// All COM objects are created, used and released on the GPU worker.
IDXGIAdapter3* find_adapter(perf::gpu_snapshot& result) noexcept {
    IDXGIFactory1* factory = nullptr;
    HRESULT hr = dxgi_call("CreateDXGIFactory1", [&] {
        return CreateDXGIFactory1(__uuidof(IDXGIFactory1), reinterpret_cast<void**>(&factory));
    });
    if (FAILED(hr) || !factory) { result.state = perf::gpu_state::failed; return nullptr; }
    IDXGIAdapter1* candidate = nullptr;
    DXGI_ADAPTER_DESC1 selected{};
    unsigned matches = 0;
    bool enumeration_ok = true;
    for (UINT i = 0; ; ++i) {
        IDXGIAdapter1* adapter = nullptr;
        const int64_t begin = qpc();
        hr = factory->EnumAdapters1(i, &adapter);
        event("DXGI EnumAdapters1 index=%u hr=0x%08lX elapsed_ms=%.3f", i,
            static_cast<unsigned long>(hr), elapsed_ms(begin, qpc()));
        if (hr == DXGI_ERROR_NOT_FOUND) break;
        if (FAILED(hr) || !adapter) { enumeration_ok = false; break; }
        DXGI_ADAPTER_DESC1 desc{};
        hr = dxgi_call("GetDesc1", [&] { return adapter->GetDesc1(&desc); });
        if (SUCCEEDED(hr)) {
            char description[128]{};
            adapter_description(desc.Description, description, sizeof(description));
            event("DXGI adapter index=%u name=\"%s\" vendor=0x%04X device=0x%04X "
                "luid=%08lX:%08lX flags=0x%08X", i, description, desc.VendorId, desc.DeviceId,
                static_cast<unsigned long>(desc.AdapterLuid.HighPart),
                static_cast<unsigned long>(desc.AdapterLuid.LowPart), desc.Flags);
            if (perf::target_adapter(desc.VendorId, desc.DeviceId, desc.Flags)) {
                ++matches;
                if (matches == 1) { candidate = adapter; adapter = nullptr; selected = desc; }
            }
        } else {
            // An unreadable description makes uniqueness impossible to establish.
            enumeration_ok = false;
        }
        if (adapter) adapter->Release();
    }
    factory->Release();
    if (!enumeration_ok || matches != 1) {
        if (candidate) candidate->Release();
        result.state = !enumeration_ok ? perf::gpu_state::failed :
            (matches > 1 ? perf::gpu_state::ambiguous : perf::gpu_state::no_match);
        event("DXGI selection state=%s matches=%u enumeration_complete=%d",
            perf::state_name(result.state), matches, enumeration_ok ? 1 : 0);
        return nullptr;
    }
    IDXGIAdapter3* adapter3 = nullptr;
    hr = dxgi_call("QueryInterface(IDXGIAdapter3)", [&] {
        return candidate->QueryInterface(__uuidof(IDXGIAdapter3), reinterpret_cast<void**>(&adapter3));
    });
    candidate->Release();
    if (FAILED(hr) || !adapter3) {
        result.state = perf::gpu_state::failed;
        event("DXGI selection failed at IDXGIAdapter3");
        return nullptr;
    }
    result.identity = true;
    result.vendor = selected.VendorId; result.device = selected.DeviceId; result.flags = selected.Flags;
    result.luid_low = selected.AdapterLuid.LowPart; result.luid_high = selected.AdapterLuid.HighPart;
    adapter_description(selected.Description, result.description, sizeof(result.description));
    event("DXGI selected vendor=0x%04X device=0x%04X luid=%08lX:%08lX", result.vendor,
        result.device, static_cast<unsigned long>(result.luid_high), static_cast<unsigned long>(result.luid_low));
    return adapter3;
}
void gpu_worker_body() {
    IDXGIAdapter3* adapter = nullptr;
    perf::gpu_snapshot g{};
    // No locks are held while calling DXGI.
    for (unsigned attempt = 1; attempt <= 3 && !adapter; ++attempt) {
        if (WaitForSingleObject(stop_event, 0) != WAIT_TIMEOUT) return;
        g = {};
        event("DXGI initialization attempt=%u", attempt);
        adapter = find_adapter(g);
        g.snapshot_qpc = qpc();
        publish_gpu(g);
        if (!adapter && attempt < 3 &&
            WaitForSingleObject(stop_event, attempt == 1 ? 250 : 1000) != WAIT_TIMEOUT) return;
    }
    if (!adapter) { event("GPU worker stopped: initialization exhausted"); return; }
    unsigned failures = 0;
    bool have_query_status = false;
    HRESULT previous_local_hr = S_OK, previous_nonlocal_hr = S_OK;
    int64_t last_query_report = 0;
    while (WaitForSingleObject(stop_event, 0) == WAIT_TIMEOUT) {
        DXGI_QUERY_VIDEO_MEMORY_INFO local{}, nonlocal{};
        g.local_attempted = g.nonlocal_attempted = true;
        g.query_begin = qpc();
        const int64_t local_begin = qpc();
        const HRESULT local_hr = adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &local);
        const int64_t local_end = qpc();
        const HRESULT nonlocal_hr = adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &nonlocal);
        const int64_t nonlocal_end = qpc();
        const double local_ms = elapsed_ms(local_begin, local_end);
        const double nonlocal_ms = elapsed_ms(local_end, nonlocal_end);
        const bool changed = !have_query_status || local_hr != previous_local_hr || nonlocal_hr != previous_nonlocal_hr;
        const bool periodic = !last_query_report || nonlocal_end - last_query_report >= 60 * frequency.QuadPart;
        if (changed || periodic || local_ms >= 10 || nonlocal_ms >= 10) {
            event("DXGI memory LOCAL hr=0x%08lX elapsed_ms=%.3f NON_LOCAL hr=0x%08lX elapsed_ms=%.3f",
                static_cast<unsigned long>(local_hr), local_ms, static_cast<unsigned long>(nonlocal_hr), nonlocal_ms);
            if (changed || periodic) last_query_report = nonlocal_end;
        }
        have_query_status = true; previous_local_hr = local_hr; previous_nonlocal_hr = nonlocal_hr;
        g.query_end = qpc(); g.snapshot_qpc = g.query_end;
        g.local_hr = local_hr; g.nonlocal_hr = nonlocal_hr;
        g.local_ok = SUCCEEDED(local_hr); g.nonlocal_ok = SUCCEEDED(nonlocal_hr);
        if (g.local_ok) { g.local_usage = local.CurrentUsage; g.local_budget = local.Budget; }
        if (g.nonlocal_ok) { g.nonlocal_usage = nonlocal.CurrentUsage; g.nonlocal_budget = nonlocal.Budget; }
        g.state = g.local_ok && g.nonlocal_ok ? perf::gpu_state::ready :
            (g.local_ok || g.nonlocal_ok ? perf::gpu_state::partial : perf::gpu_state::failed);
        publish_gpu(g);
        failures = g.local_ok || g.nonlocal_ok ? 0 : failures + 1;
        if (failures >= 3) { event("GPU worker stopped: three consecutive total query failures"); break; }
        if (WaitForSingleObject(stop_event, gpu_period_ms) != WAIT_TIMEOUT) break;
    }
    adapter->Release();
}
unsigned __stdcall gpu_worker(void*) noexcept {
    reliable_events = true;
    event("GPU worker started");
    try { gpu_worker_body(); }
    catch (...) {
        perf::gpu_snapshot g{}; g.state = perf::gpu_state::failed; g.snapshot_qpc = qpc();
        publish_gpu(g); event("GPU worker exception");
    }
    event("GPU worker stopped");
    gpu_done.store(true, std::memory_order_release);
    SetEvent(wake_event);
    return 0;
}

struct previous_times {
    bool valid = false;
    int64_t time = 0;
    uint64_t process = 0, idle = 0, kernel = 0, user = 0;
};
void api_error(const char* name, DWORD error, uint64_t sequence) noexcept {
    // Keep repeated failures from flooding the log.
    if (sequence <= 4 || sequence % 20 == 0) event("API %s error=%lu sample=%llu", name,
        error, static_cast<unsigned long long>(sequence));
}
perf::sample collect(previous_times& prev, uint64_t seq, DWORD processors) noexcept {
    perf::sample s{};
    s.sequence = seq; s.frequency = frequency.QuadPart;
    s.processors = processors; s.begin = qpc();
    int64_t t = qpc();
    s.pid = GetCurrentProcessId();
    s.process_id_ms = elapsed_ms(t, qpc());
    t = qpc();
    const HANDLE process = GetCurrentProcess();
    s.process_handle_ms = elapsed_ms(t, qpc());
    FILETIME creation{}, exit{}, pk{}, pu{}, idle{}, kernel{}, user{};
    t = qpc();
    const BOOL process_ok = GetProcessTimes(process, &creation, &exit, &pk, &pu);
    const DWORD process_error = process_ok ? ERROR_SUCCESS : GetLastError();
    s.process_times_ms = elapsed_ms(t, qpc());
    t = qpc();
    const BOOL system_ok = GetSystemTimes(&idle, &kernel, &user);
    const DWORD system_error = system_ok ? ERROR_SUCCESS : GetLastError();
    s.system_times_ms = elapsed_ms(t, qpc());
    if (!process_ok) api_error("GetProcessTimes", process_error, seq);
    if (!system_ok) api_error("GetSystemTimes", system_error, seq);
    if (process_ok && system_ok) {
        const uint64_t p = ft(pk) + ft(pu), i = ft(idle), k = ft(kernel), u = ft(user);
        if (prev.valid) s.cpu = perf::calculate_cpu(p, i, k, u, prev.process, prev.idle,
            prev.kernel, prev.user, s.begin - prev.time, frequency.QuadPart, processors);
        prev = {true, s.begin, p, i, k, u};
    } else prev.valid = false;
    IO_COUNTERS io{};
    t = qpc();
    s.io_ok = GetProcessIoCounters(process, &io) != FALSE;
    const DWORD io_error = s.io_ok ? ERROR_SUCCESS : GetLastError();
    s.io_ms = elapsed_ms(t, qpc());
    if (s.io_ok) {
        s.read_ops = io.ReadOperationCount; s.write_ops = io.WriteOperationCount;
        s.other_ops = io.OtherOperationCount; s.read_bytes = io.ReadTransferCount;
        s.write_bytes = io.WriteTransferCount; s.other_bytes = io.OtherTransferCount;
    } else api_error("GetProcessIoCounters", io_error, seq);
    if (seq % 2 == 1) {
        PROCESS_MEMORY_COUNTERS_EX pm{}; pm.cb = sizeof(pm);
        t = qpc();
        s.memory_ok = GetProcessMemoryInfo(process, reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&pm), sizeof(pm)) != FALSE;
        const DWORD memory_error = s.memory_ok ? ERROR_SUCCESS : GetLastError();
        s.process_memory_ms = elapsed_ms(t, qpc());
        if (s.memory_ok) {
            s.working_set = pm.WorkingSetSize; s.private_bytes = pm.PrivateUsage; s.page_faults = pm.PageFaultCount;
        } else api_error("GetProcessMemoryInfo", memory_error, seq);
        MEMORYSTATUSEX mem{}; mem.dwLength = sizeof(mem);
        t = qpc();
        s.system_memory_ok = GlobalMemoryStatusEx(&mem) != FALSE;
        const DWORD system_memory_error = s.system_memory_ok ? ERROR_SUCCESS : GetLastError();
        s.system_memory_ms = elapsed_ms(t, qpc());
        if (s.system_memory_ok) s.available_ram = mem.ullAvailPhys;
        else api_error("GlobalMemoryStatusEx", system_memory_error, seq);
    }
    if (TryAcquireSRWLockShared(&gpu_lock)) {
        s.gpu = latest_gpu;
        ReleaseSRWLockShared(&gpu_lock);
    } else {
        s.gpu.state = perf::gpu_state::initializing;
    }
    s.end = qpc();
    s.gpu_fresh = perf::fresh(s.gpu, s.end, frequency.QuadPart) &&
        (s.gpu.state == perf::gpu_state::ready || s.gpu.state == perf::gpu_state::partial);
    if (s.gpu.snapshot_qpc > 0) s.gpu_age_ms = elapsed_ms(s.gpu.snapshot_qpc, s.end);
    s.collection_ms = elapsed_ms(s.begin, s.end);
    return s;
}
bool enqueue(const perf::sample& s) noexcept {
    const size_t h = head.load(std::memory_order_relaxed);
    const size_t next = (h + 1) % capacity;
    if (next == tail.load(std::memory_order_acquire)) return false;
    samples[h] = s;
    head.store(next, std::memory_order_release);
    return true;
}
unsigned __stdcall cpu_worker(void*) noexcept {
    event("CPU worker started");
    uint64_t seq = 0;
    bool stage_ok = true;
    try {
        const int64_t processor_begin = qpc();
        const DWORD processors = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
        const DWORD processor_error = processors ? ERROR_SUCCESS : GetLastError();
        event("GetActiveProcessorCount count=%lu error=%lu elapsed_ms=%.3f",
            processors, processor_error, elapsed_ms(processor_begin, qpc()));
        previous_times prev{};
        int64_t last_begin = 0, deadline = qpc();
        double previous_wait = -1;
        const int64_t period = frequency.QuadPart * period_ms / 1000;
        while (WaitForSingleObject(stop_event, 0) == WAIT_TIMEOUT) {
            const int64_t flag_begin = qpc();
            const bool disabled = flag_present(disable_path);
            const int64_t flag_end = qpc();
            if (disabled) { request_stop("disable.flag or inaccessible flag"); break; }
            const int64_t now = qpc();
            perf::sample s = collect(prev, ++seq, processors);
            s.flag_check_ms = elapsed_ms(flag_begin, flag_end);
            s.wait_ms = previous_wait;
            s.gap_qpc = last_begin ? s.begin - last_begin : 0;
            s.schedule_late_ms = now > deadline ? elapsed_ms(deadline, now) : 0;
            s.dropped = dropped_samples.load(std::memory_order_relaxed);
            last_begin = s.begin;
            // Commit the collected sample before publishing it to the CSV writer.
            if (!stage_record(perf::spool_sample, seq, &s)) {
                stage_ok = false; request_stop("telemetry staging write failure"); break;
            }
            if (!enqueue(s)) ++dropped_samples;
            else SetEvent(wake_event); // Minimise the unwritten tail if the host exits without a shutdown callback.
            deadline += period;
            const int64_t after = qpc();
            // Skip missed periods rather than generating a burst of samples.
            if (period > 0 && deadline < after) deadline += ((after - deadline) / period + 1) * period;
            const double remaining = elapsed_ms(after, deadline);
            const DWORD wait_ms = remaining > 0 ? static_cast<DWORD>(remaining + 0.999) : 0;
            const int64_t wait_begin = qpc();
            // End an explicitly marked route before an abrupt launcher exit.
            // Keep the existing sampling cadence and the same stop/drain path.
            const HANDLE controls[] = {stop_event, route_event};
            const DWORD wait = WaitForMultipleObjects(route_event ? 2 : 1, controls, FALSE, wait_ms);
            const DWORD wait_error = wait == WAIT_FAILED ? GetLastError() : ERROR_SUCCESS;
            previous_wait = elapsed_ms(wait_begin, qpc());
            if (wait == WAIT_OBJECT_0 + 1) {
                event("Route end received");
                request_stop("route end");
            }
            if (wait == WAIT_FAILED) {
                event("CPU worker wait failed error=%lu", wait_error);
                request_stop("CPU worker wait failed");
            }
            if (wait != WAIT_TIMEOUT) break;
        }
    } catch (...) { stage_ok = false; event("CPU worker exception"); request_stop("CPU worker exception"); }
    if (stage_ok && !stage_record(perf::spool_stopped, seq, nullptr)) request_stop("staging footer failure");
    event("CPU worker stopped");
    cpu_done.store(true, std::memory_order_release);
    SetEvent(wake_event);
    return 0;
}

size_t drain_samples(std::array<perf::sample, capacity>& batch) noexcept {
    size_t count = 0;
    size_t t = tail.load(std::memory_order_relaxed);
    const size_t h = head.load(std::memory_order_acquire);
    while (t != h && count < batch.size()) {
        batch[count++] = samples[t];
        t = (t + 1) % capacity;
    }
    tail.store(t, std::memory_order_release);
    return count;
}
void drain_events() noexcept {
    std::array<diagnostic_event, event_capacity> batch{};
    AcquireSRWLockExclusive(&event_lock);
    const size_t count = event_count;
    for (size_t i = 0; i < count; ++i) batch[i] = events[i];
    event_count = 0;
    ReleaseSRWLockExclusive(&event_lock);
    char line[480]{};
    for (size_t i = 0; i < count; ++i) {
        std::snprintf(line, sizeof(line), "qpc=%lld %s\n",
            static_cast<long long>(batch[i].tick), batch[i].message);
        direct_log(line);
    }
}
void close_handle(HANDLE& h) noexcept {
    if (h && h != INVALID_HANDLE_VALUE) CloseHandle(h);
    h = nullptr;
}
unsigned __stdcall writer_worker(void*) noexcept {
    direct_log("Writer started\n");
    uint64_t write_seq = 0, last_sample = 0;
    int64_t last_write = 0;
    bool failed = false;
    bool helper_exit_reported = false;
    std::array<perf::sample, capacity> batch{};
    try {
        for (;;) {
            const HANDLE helper = capture_helper.load(std::memory_order_acquire);
            if (helper && !helper_exit_reported && WaitForSingleObject(helper, 0) == WAIT_OBJECT_0) {
                DWORD code = 0;
                if (GetExitCodeProcess(helper, &code)) {
                    char status[160]{};
                    std::snprintf(status, sizeof(status), "Capture helper exited while host active exit_code=%lu\n", code);
                    direct_log(status);
                    if (code != 0) request_stop("capture helper failed");
                }
                helper_exit_reported = true;
            }
            // Producers publish their final queue entries before setting done.
            const bool finished = cpu_done.load(std::memory_order_acquire) &&
                gpu_done.load(std::memory_order_acquire);
            const size_t count = drain_samples(batch);
            drain_events();
            if (count && !failed) {
                const int64_t format_begin = qpc();
                const std::string data = perf::format_batch(batch.data(), count, write_seq + 1, last_write);
                const int64_t format_end = qpc();
                DWORD error = ERROR_SUCCESS;
                const int64_t write_begin = qpc();
                const bool ok = write_bytes(csv_handle, data.data(), data.size(), error);
                const int64_t write_end = qpc();
                char line[512]{};
                if (ok) {
                    ++write_seq;
                    last_sample = batch[count - 1].sequence;
                    last_write = write_end;
                    std::snprintf(line, sizeof(line), "write_sequence=%llu last_sample=%llu last_successful_write_qpc=%lld "
                        "count=%zu format_ms=%.3f write_ms=%.3f\n",
                        static_cast<unsigned long long>(write_seq), static_cast<unsigned long long>(last_sample),
                        static_cast<long long>(last_write), count, elapsed_ms(format_begin, format_end),
                        elapsed_ms(write_begin, write_end));
                } else {
                    failed = true;
                    std::snprintf(line, sizeof(line), "CSV write failed error=%lu attempted_write_sequence=%llu "
                        "first_sample=%llu last_sample=%llu write_ms=%.3f\n", error,
                        static_cast<unsigned long long>(write_seq + 1),
                        static_cast<unsigned long long>(batch[0].sequence),
                        static_cast<unsigned long long>(batch[count - 1].sequence), elapsed_ms(write_begin, write_end));
                    request_stop("CSV write failure");
                }
                direct_log(line);
            }
            if (finished && head.load(std::memory_order_acquire) == tail.load(std::memory_order_acquire)) break;
            WaitForSingleObject(wake_event, 1000);
        }
    } catch (...) {
        direct_log("Writer exception; requesting stop, pending samples may be lost\n");
        request_stop("writer exception");
        // The module remains loaded until shutdown joins the producers.
    }
    DWORD flush_error = ERROR_SUCCESS;
    const int64_t flush_begin = qpc();
    if (!FlushFileBuffers(csv_handle)) flush_error = GetLastError();
    const DWORD spool_error = FlushFileBuffers(spool_handle) ? ERROR_SUCCESS : GetLastError();
    // The CPU producer has finished. Release the spool before publishing the footer
    // so recovery can take exclusive ownership while the game stays open.
    close_handle(spool_handle);
    char line[512]{};
    std::snprintf(line, sizeof(line), "Writer stopped reason=%s writes=%llu last_sample=%llu "
        "last_successful_write_qpc=%lld dropped_samples=%llu dropped_events=%llu flush_error=%lu spool_error=%lu flush_ms=%.3f\n",
        stop_reason.load() ? stop_reason.load() : "producers stopped",
        static_cast<unsigned long long>(write_seq), static_cast<unsigned long long>(last_sample),
        static_cast<long long>(last_write), static_cast<unsigned long long>(dropped_samples.load()),
        static_cast<unsigned long long>(dropped_events.load()), flush_error, spool_error, elapsed_ms(flush_begin, qpc()));
    direct_log(line);
    if (!FlushFileBuffers(log_handle)) OutputDebugStringA("StG diagnostic log flush failed\n");
    writer_alive.store(false, std::memory_order_release);
    CloseHandle(csv_handle); csv_handle = INVALID_HANDLE_VALUE;
    CloseHandle(log_handle); log_handle = INVALID_HANDLE_VALUE;
    return 0;
}
bool open_outputs() {
    if (!CreateDirectoryW(output_dir, nullptr) && GetLastError() != ERROR_ALREADY_EXISTS) return false;
    FILETIME now{}; GetSystemTimeAsFileTime(&now);
    FILETIME creation{}, exit{}, kernel{}, user{};
    if (!GetProcessTimes(GetCurrentProcess(), &creation, &exit, &kernel, &user)) return false;
    process_creation = ft(creation);
    session_directory = std::wstring(output_dir) + session_prefix +
        std::to_wstring(GetCurrentProcessId()) + L"-" + std::to_wstring(ft(now));
    if (!CreateDirectoryW(session_directory.c_str(), nullptr)) return false;
    csv_handle = CreateFileW((session_directory + L"/vise-telemetry.csv").c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
        CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (csv_handle == INVALID_HANDLE_VALUE) return false;
    log_handle = CreateFileW((session_directory + L"/vise.diagnostics.log").c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
        CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    spool_handle = CreateFileW((session_directory + L"/telemetry-staging.bin").c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
        CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    DWORD error = ERROR_SUCCESS;
    return log_handle != INVALID_HANDLE_VALUE && spool_handle != INVALID_HANDLE_VALUE &&
        write_bytes(csv_handle, perf::csv_header(), std::strlen(perf::csv_header()), error);
}
void start_capture_helper() {
    wchar_t system_dir[MAX_PATH]{};
    const UINT length = GetSystemDirectoryW(system_dir, MAX_PATH);
    if (!length || length >= MAX_PATH) { event("Capture helper: system directory unavailable"); return; }
    const std::wstring exe = std::wstring(system_dir) + L"\\WindowsPowerShell\\v1.0\\powershell.exe";
    const std::wstring script = VISE_PERF_ROOT L"/Start-SessionCapture.ps1";
    std::wstring command = L"\"" + exe + L"\" -NoLogo -NoProfile -NonInteractive -File \"" + script +
        L"\" -GamePid " + std::to_wstring(GetCurrentProcessId()) +
        L" -ProcessCreationFileTime " + std::to_wstring(process_creation) +
        L" -QpcFrequency " + std::to_wstring(frequency.QuadPart) +
        L" -SessionDirectory \"" + session_directory + L"\"";
    STARTUPINFOW startup{}; startup.cb = sizeof(startup);
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(exe.c_str(), command.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW,
        nullptr, VISE_PERF_ROOT, &startup, &process)) {
        event("Capture helper launch failed error=%lu", GetLastError()); return;
    }
    CloseHandle(process.hThread);
    capture_helper.store(process.hProcess, std::memory_order_release);
    event("Capture helper started pid=%lu", process.dwProcessId);
}
void join(HANDLE& h, const vise_host_api_v1* host) noexcept {
    if (!h) return;
    const DWORD wait = WaitForSingleObject(h, 5000);
    if (wait != WAIT_OBJECT_0) {
        if (host && host->log) host->log(host->ctx, VISE_LOG_ERROR,
            view("Diagnostics worker still running; waiting before module unload."));
        // A live thread must never execute code from an unloaded module.
        WaitForSingleObject(h, INFINITE);
    }
    close_handle(h);
}
unsigned __stdcall detail_worker(void*) noexcept {
    run_cpu_memory_detail(stop_event, session_directory, frequency.QuadPart);
    return 0;
}
void cleanup(const vise_host_api_v1* host) noexcept {
    request_stop("host shutdown");
    join(cpu_thread, host);
    join(gpu_thread, host);
    join(detail_thread, host);
    SetEvent(wake_event);
    join(writer_thread, host);
    HANDLE helper = capture_helper.exchange(nullptr, std::memory_order_acq_rel);
    if (helper) CloseHandle(helper); // Helper exits after the host process exits.
    close_handle(csv_handle); close_handle(log_handle); close_handle(spool_handle);
    close_handle(route_event);
    close_handle(stop_event); close_handle(wake_event);
}
} // namespace

VISE_PLUGIN_ENTRY(const vise_host_api_v1* host, vise_plugin_info_v1* info) {
    if (!host || !info) return VISE_ERR_INVALID_ARG;
    if (!vise_host_compatible(host)) return VISE_ERR_ABI_MISMATCH;
    if (!host->log) return VISE_ERR_INVALID_ARG;
    if (initialized) return VISE_ERR_ALREADY_REGISTERED;
    *info = {sizeof(*info), VISE_ABI_MAJOR, VISE_ABI_MINOR,
        view("Vise Performance Diagnostics"), view("0.3.0"), view("Vise_Performance_V1")};
    if (flag_present(disable_path)) {
        initialized = true;
        host->log(host->ctx, VISE_LOG_INFO, view("Performance diagnostics disabled by flag."));
        return VISE_OK;
    }
    try {
        if (!QueryPerformanceFrequency(&frequency) || frequency.QuadPart <= 0 || !open_outputs()) {
            close_handle(csv_handle); close_handle(log_handle); close_handle(spool_handle);
            host->log(host->ctx, VISE_LOG_ERROR, view("Diagnostics output or clock unavailable."));
            return VISE_ERR_UNAVAILABLE;
        }
        stop_event = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        wake_event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        if (!stop_event || !wake_event) {
            close_handle(stop_event); close_handle(wake_event);
            close_handle(csv_handle); close_handle(log_handle); close_handle(spool_handle);
            return VISE_ERR_INTERNAL;
        }
        head.store(0); tail.store(0); dropped_samples.store(0); dropped_events.store(0);
        writer_alive.store(true);
        event_count = 0; stop_reason.store(nullptr); latest_gpu = {};
        wchar_t route_name[128]{};
        std::swprintf(route_name, 128, L"Local\\StG-Dev3-Route-%lu-%llu", GetCurrentProcessId(),
            static_cast<unsigned long long>(process_creation));
        route_event = CreateEventW(nullptr, TRUE, FALSE, route_name);
        if (route_event && GetLastError() == ERROR_ALREADY_EXISTS) close_handle(route_event);
        if (!route_event) event("Route end event unavailable; host shutdown still enabled");
        const bool gpu_disabled = flag_present(disable_gpu_path);
        cpu_done.store(false); gpu_done.store(gpu_disabled);
        if (gpu_disabled) latest_gpu.state = perf::gpu_state::disabled;
        writer_thread = reinterpret_cast<HANDLE>(_beginthreadex(nullptr, 0, writer_worker, nullptr, 0, nullptr));
        if (!writer_thread) {
            writer_alive.store(false);
            cpu_done.store(true); gpu_done.store(true);
            cleanup(host); return VISE_ERR_INTERNAL;
        }
        if (!gpu_disabled) {
            gpu_thread = reinterpret_cast<HANDLE>(_beginthreadex(nullptr, 0, gpu_worker, nullptr, 0, nullptr));
            if (!gpu_thread) {
                gpu_done.store(true, std::memory_order_release);
                latest_gpu.state = perf::gpu_state::failed;
                event("GPU worker creation failed; CPU sampling continues");
            }
        }
        cpu_thread = reinterpret_cast<HANDLE>(_beginthreadex(nullptr, 0, cpu_worker, nullptr, 0, nullptr));
        if (!cpu_thread) {
            cpu_done.store(true, std::memory_order_release);
            request_stop("CPU worker creation failed");
            cleanup(host); return VISE_ERR_INTERNAL;
        }
        detail_thread = reinterpret_cast<HANDLE>(_beginthreadex(nullptr, 0, detail_worker, nullptr, 0, nullptr));
        if (!detail_thread) event("Detail worker creation failed; standard telemetry continues");
#ifndef VISE_DIAGNOSTICS_TEST_HOST
        start_capture_helper();
#endif
    } catch (...) {
        // A helper launch can throw after producers have started. Let each
        // running producer publish its own completion after its final write.
        if (!cpu_thread) cpu_done.store(true);
        if (!gpu_thread) gpu_done.store(true);
        cleanup(host); return VISE_ERR_INTERNAL;
    }
    initialized = true;
    host->log(host->ctx, VISE_LOG_INFO, view("Performance diagnostics started."));
    return VISE_OK;
}

VISE_PLUGIN_SHUTDOWN(const vise_host_api_v1* host) {
    if (!initialized) return;
    if (stop_event) cleanup(host && vise_host_compatible(host) ? host : nullptr);
    initialized = false;
    if (host && vise_host_compatible(host) && host->log)
        host->log(host->ctx, VISE_LOG_INFO, view("Performance diagnostics stopped."));
}
