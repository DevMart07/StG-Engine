//! Buffer shader resource views by byte offset.
//!
//! `ID3D12Device::CreateShaderResourceView` places a buffer view by element
//! and, on Microsoft's runtime, takes none that ends past the buffer's
//! first 4 GiB: it removes the device (DXGI_ERROR_INVALID_CALL), with or
//! without the debug layer, for raw, typed and structured views alike
//! (measured on D3D12Core 10.0.26100.9278 and on the Agility SDK's
//! 1.620.2; a raw view ending at byte
//! 0xFFFFFFC0 is taken, one ending at 0xFFFFFFF0 is not; unordered access
//! views are not held to it; vkd3d-proton takes any). A view inside a
//! host copy longer than 4 GiB needs a byte offset; the buffers of pieces
//! (`crate::pieces`) are far shorter.
//!
//! `ID3D12Device15::TryCreateShaderResourceView` with
//! `D3D12_SRV_DIMENSION_BUFFER_BYTE_OFFSET` places the view by a 64-bit
//! byte offset and size (Microsoft's `D3D12RevisedCreateViews.md`), is
//! taken anywhere in the buffer, and answers a view it refuses with an
//! error in place of the removal. It needs the Agility SDK's runtime
//! (`apps/larp` names it to the loader) and a driver that reports
//! `D3D12_OPTIONS22.CreateByteOffsetViewsSupported`. Where the device has
//! it every buffer view is made that way; where it has not (vkd3d-proton),
//! by element as before.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// `ID3D12Device15`.
const DEVICE15: GUID = GUID::from_u128(0x76cff76f_1e9b_4450_8cdc_34f1af788e5b);
/// `D3D12_FEATURE_D3D12_OPTIONS22`.
const OPTIONS22: D3D12_FEATURE = D3D12_FEATURE(65);
/// `D3D12_SRV_DIMENSION_BUFFER_BYTE_OFFSET`.
const BYTE_OFFSET: D3D12_SRV_DIMENSION = D3D12_SRV_DIMENSION(12);

/// `D3D12_SHADER_RESOURCE_VIEW_DESC` with its `D3D12_BUFFER_SRV_BYTE_OFFSET`.
#[repr(C)]
struct Desc {
    format: DXGI_FORMAT,
    dimension: D3D12_SRV_DIMENSION,
    mapping: u32,
    offset: u64,
    size: u64,
    stride: u32,
    flags: D3D12_BUFFER_SRV_FLAGS,
}
const _: () = assert!(size_of::<Desc>() == size_of::<D3D12_SHADER_RESOURCE_VIEW_DESC>());

type TryCreate =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *const Desc, D3D12_CPU_DESCRIPTOR_HANDLE) -> HRESULT;

/// The device as `ID3D12Device15`, with its `TryCreateShaderResourceView`.
struct ByOffset {
    device: IUnknown,
    create: TryCreate,
}
// SAFETY: a D3D12 device is free-threaded.
unsafe impl Send for ByOffset {}
// SAFETY: as above.
unsafe impl Sync for ByOffset {}

/// Asked of the host device once, and said.
fn by_offset(device: &ID3D12Device) -> Option<&'static ByOffset> {
    static BY_OFFSET: OnceLock<Option<ByOffset>> = OnceLock::new();
    BY_OFFSET
        .get_or_init(|| {
            // `D3D12_FEATURE_DATA_D3D12_OPTIONS22`: BOOL ShaderExecutionReorderingActuallyReorders,
            // BOOL CreateByteOffsetViewsSupported, UINT Max1DDispatchSize, UINT Max1DDispatchMeshSize.
            let mut options = [0i32; 4];
            // SAFETY: writes `options` of the given size.
            let asked =
                unsafe { device.CheckFeatureSupport(OPTIONS22, options.as_mut_ptr().cast(), size_of_val(&options) as u32) };
            let supported = asked.is_ok() && options[1] != 0;
            let mut raw: *mut c_void = std::ptr::null_mut();
            // SAFETY: a live device; `raw` takes a reference of its own.
            let device15 = unsafe { device.query(&DEVICE15, &mut raw) }
                .ok()
                .ok()
                .filter(|()| !raw.is_null())
                // SAFETY: the reference `query` gave.
                .map(|()| unsafe { IUnknown::from_raw(raw) });
            tracing::info!(
                device15 = device15.is_some(),
                asked = ?asked.as_ref().err(),
                supported,
                "buffer views by byte offset (ID3D12Device15, D3D12_OPTIONS22): without them a view ending past a \
                 buffer's first 4 GiB is refused by Microsoft's runtime, which removes the device"
            );
            let device = device15.filter(|_| supported)?;
            // `ID3D12Device15` adds RegisterTrimNotificationCallback,
            // UnregisterTrimNotificationCallback and then
            // TryCreateShaderResourceView to `ID3D12Device14`'s methods.
            let index = size_of::<ID3D12Device14_Vtbl>() / size_of::<usize>() + 2;
            // SAFETY: a COM object's first word is its table of methods,
            // which for this interface has more than `index` entries.
            let create = unsafe { *(*device.as_raw().cast::<*const TryCreate>()).add(index) };
            Some(ByOffset { device, create })
        })
        .as_ref()
}

/// The buffer view `desc` (dimension BUFFER) of `buffer` into the slot `at`:
/// by byte offset where the device has it, else by element. `element` is the
/// bytes of one of its elements (4 for a raw view, the stride of a
/// structured one, the format's size of a typed one). On refusal, returns
/// false and the caller must supply a null view before binding the slot.
pub(crate) fn srv(
    device: &ID3D12Device,
    buffer: &ID3D12Resource,
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
    element: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> bool {
    let Some(by_offset) = by_offset(device).filter(|_| element > 0) else {
        // SAFETY: a live buffer and a slot of a heap of ours.
        unsafe { device.CreateShaderResourceView(buffer, Some(desc), at) };
        crate::shows::wrote(at, Some(buffer), "as a buffer view");
        return true;
    };
    // SAFETY: the caller's view is a buffer's.
    let view = unsafe { desc.Anonymous.Buffer };
    create_at(by_offset, buffer, desc, view.FirstElement * element, element, at)
}

// Rare fallback only. Cumulative totals separate the two reported base
// offsets from other views. A successful descriptor is not a draw or a hit.
pub(crate) static RECOVERED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];
pub(crate) static REFUSED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

fn view_trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::stg::trial_cpu_only()
        && std::env::var("STG_VIEW_RECOVERY").as_deref() == Ok("1"))
}

pub(crate) fn note_recovery(base: u64, made: bool) {
    if !view_trace() { return; }
    let slot = match base { 91856 => 0, 90464 => 1, _ => 2 };
    let counts = if made { &RECOVERED } else { &REFUSED };
    counts[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn report_recovery(qpc: i64, seq: u64) {
    if !view_trace() { return; }
    let Some(host) = crate::host::host() else { return };
    let supported = by_offset(&host.device).is_some();
    let load = |v: &std::sync::atomic::AtomicU64| v.load(std::sync::atomic::Ordering::Relaxed);
    let [a, b, other] = RECOVERED.each_ref().map(load);
    let [bad_a, bad_b, bad_other] = REFUSED.each_ref().map(load);
    tracing::info!(qpc, seq, supported,
        recovered_91856=a, recovered_90464=b, recovered_other=other,
        refused_91856=bad_a, refused_90464=bad_b, refused_other=bad_other,
        "STG view recovery");
}

#[cfg(test)]
thread_local! {
    static NO_BYTE_VIEWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A typed three-component view that cannot be placed on an alias grid.
/// The caller has validated the format and count against the remaining width.
/// A legacy element-based descriptor cannot represent this byte offset.
pub(crate) fn srv_at_byte_offset(
    device: &ID3D12Device,
    buffer: &ID3D12Resource,
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
    offset: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> bool {
    #[cfg(test)]
    if NO_BYTE_VIEWS.get() { return false; }
    let Some(by_offset) = by_offset(device) else { return false };
    create_at(by_offset, buffer, desc, offset, 12, at)
}

#[cfg(test)]
pub(crate) fn without_byte_views<T>(test: impl FnOnce() -> T) -> T {
    NO_BYTE_VIEWS.set(true);
    let result = test();
    NO_BYTE_VIEWS.set(false);
    result
}

fn create_at(
    by_offset: &ByOffset,
    buffer: &ID3D12Resource,
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
    offset: u64,
    element: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> bool {
    // SAFETY: the caller's view is a buffer's.
    let view = unsafe { desc.Anonymous.Buffer };
    let by_bytes = Desc {
        format: desc.Format,
        dimension: BYTE_OFFSET,
        mapping: desc.Shader4ComponentMapping,
        offset,
        size: u64::from(view.NumElements) * element,
        stride: view.StructureByteStride,
        flags: view.Flags,
    };
    // SAFETY: the device's own method, a live buffer, a slot of a heap of ours.
    let made = unsafe { (by_offset.create)(by_offset.device.as_raw(), buffer.as_raw(), &by_bytes, at) };
    if made.is_ok() {
        crate::shows::wrote(at, Some(buffer), "as a buffer view");
    }
    if made.is_err() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = %windows::core::Error::from(made),
                format = desc.Format.0,
                offset = format_args!("{:#x}", by_bytes.offset),
                size = format_args!("{:#x}", by_bytes.size),
                stride = by_bytes.stride,
                flags = by_bytes.flags.0,
                "buffer view by byte offset: refused, falling back to a null view"
            );
        });
    }
    made.is_ok()
}
