use crate::hardware::{AdditionalAdapter, Hardware, architecture};
#[cfg(test)]
#[path = "../linux/hardware.rs"]
mod linux_tests;

pub(super) struct Adapter {
    pub(super) luid: windows::Win32::Foundation::LUID,
    pub gpu: String,
    pub vendor: u32,
    pub vram: usize,
    pub umd: Option<u64>,
}

// Keep setup, launch and diagnostics in the same DXGI preference order.
pub(super) fn adapters() -> Vec<Adapter> {
    enumerate()
}

// Driver records are display-only. Never change adapter order, engine selection
// or shader policy based on a friendly name from another source.
fn display_name(vendor: u32, device: u32) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let pci = format!("pci\\ven_{vendor:04x}&dev_{device:04x}");
    let mut matched = None;
    for slot in 0..32 {
        let path = HSTRING::from(format!(r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{slot:04}"));
        let read = |key: &str| {
            let mut buf = [0u16; 512];
            let mut bytes = size_of_val(&buf) as u32;
            // SAFETY: strings live through the synchronous call and bytes is buffer capacity.
            unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &path, &HSTRING::from(key), RRF_RT_REG_SZ,
                None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) }.ok().ok()?;
            if bytes % 2 != 0 {
                return None;
            }
            let units = buf.get(..(bytes / 2) as usize)?;
            decode_description(units)
        };
        let Some(id) = read("MatchingDeviceId") else { continue };
        if !matches_pci(&id, &pci) { continue }
        let Some(name) = read("DriverDesc") else { continue };
        if matched.as_ref().is_some_and(|prior| prior != &name) { return None }
        matched = Some(name);
    }
    matched
}

fn decode_description(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    let text = String::from_utf16(&units[..end]).ok()?;
    let name = text.trim();
    (!name.starts_with('@')
        && name.chars().any(char::is_alphanumeric)
        && !name.chars().any(|c| c.is_control() || c == '\u{fffd}'))
        .then(|| name.to_owned())
}

fn matches_pci(id: &str, pci: &str) -> bool {
    id.to_ascii_lowercase().strip_prefix(pci).is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('&'))
}

#[test]
fn matching_driver_requires_both_exact_ids() {
    let pci = r"pci\ven_10de&dev_2882";
    assert!(matches_pci(r"PCI\VEN_10DE&DEV_2882&SUBSYS_0000", pci));
    assert!(!matches_pci(r"PCI\VEN_10DE&DEV_28820", pci));
    assert!(!matches_pci(r"PCI\VEN_1002&DEV_2882", pci));
}

fn enumerate() -> Vec<Adapter> {
    use windows::{
        Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIFactory6,
        },
        core::Interface,
    };

    // SAFETY: DXGI owns the adapter handles and fills the descriptor and UMD version.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return Vec::new();
        };
        let preferred = factory.cast::<IDXGIFactory6>().ok();
        (0..)
            .map_while(|index| {
                match &preferred {
                    Some(f) => f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                        index,
                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                    ),
                    None => factory.EnumAdapters1(index),
                }
                .ok()
            })
            .filter_map(|device| {
                let desc = device.GetDesc1().ok()?;
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
                    || (desc.DedicatedVideoMemory == 0
                        && !matches!(desc.VendorId, 0x10de | 0x1002 | 0x8086))
                {
                    return None;
                }
                // Never borrow another card's version when this query fails.
                let umd = device
                    .CheckInterfaceSupport(&IDXGIDevice::IID)
                    .ok()
                    .filter(|v| *v > 0)
                    .map(|v| v as u64);
                Some(Adapter {
                    luid: desc.AdapterLuid,
                    gpu: display_name(desc.VendorId, desc.DeviceId)
                        .or_else(|| decode_description(&desc.Description))
                        .unwrap_or_else(|| "Unknown GPU".into()),
                    vendor: desc.VendorId,
                    vram: desc.DedicatedVideoMemory,
                    umd,
                })
            })
            .collect()
    }
}

pub fn detect() -> Hardware {
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::System::SystemInformation::OSVERSIONINFOW,
    };
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: ntdll fills the sized version structure.
    let os = if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        let name = if version.dwBuildNumber >= 22000 {
            "Windows 11"
        } else {
            "Windows"
        };
        format!(
            "{name} · {}.{}.{}",
            version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
        )
    } else {
        "Windows".into()
    };
    let mut hw = describe(enumerate(), os);
    (hw.display_width, hw.display_height) = super::display::primary_display().unzip();
    hw
}

fn describe(adapters: Vec<Adapter>, os: String) -> Hardware {
    let mut cards = adapters.into_iter();
    let primary = cards.next();
    let (driver, driver_version) = primary.as_ref().map(driver_versions).unwrap_or_default();
    let additional_adapters = cards
        .map(|card| AdditionalAdapter {
            driver_version: driver_versions(&card).1,
            gpu: card.gpu,
            vram_bytes: card.vram,
        })
        .collect();
    Hardware {
        driver,
        driver_version,
        additional_adapters,
        memory_modules: crate::memory::detect().to_vec(),
        arch: architecture(primary.as_ref().map(|card| card.gpu.as_str())),
        vendor_id: primary.as_ref().map(|card| card.vendor),
        vram_bytes: primary.as_ref().map(|card| card.vram),
        gpu: primary.map(|card| card.gpu),
        display_width: None,
        display_height: None,
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
        os,
    }
}

// Preserve the legacy driver label alongside the full version for triage.
fn driver_versions(card: &Adapter) -> (Option<String>, Option<String>) {
    let Some(version) = card.umd.filter(|v| *v != 0) else {
        return (None, None);
    };
    let [a, b, c, d] = [48, 32, 16, 0].map(|shift| (version >> shift) & 0xffffu64);
    let raw = format!("{a}.{b}.{c}.{d}");
    if card.vendor == 0x10de
        && let Some((major, minor)) = super::checks::nvidia_version(version)
    {
        let label = format!("{major}.{minor:02}");
        return (Some(label.clone()), Some(format!("{raw} (NVIDIA {label})")));
    }
    (Some(format!("UMD {raw}")), Some(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_preserve_valid_unicode_and_reject_invalid_data() {
        for name in ["NVIDIA GeForce RTX 4060", "AMD Radeon", "Intel Arc 顯示卡"] {
            let buffer: Vec<_> = name.encode_utf16().chain([0, 0xd800]).collect();
            assert_eq!(decode_description(&buffer).as_deref(), Some(name));
        }
        for input in [vec![], vec![0], vec![0xd800, 0], vec![0xfffd, 0],
                      "@driver.dll,-123".encode_utf16().collect()] {
            assert_eq!(decode_description(&input), None);
        }
    }

    fn card(vendor: u32, umd: Option<u64>) -> Adapter {
        Adapter {
            luid: Default::default(),
            gpu: format!("GPU {vendor:x}"),
            vendor,
            vram: 8 << 30,
            umd,
        }
    }

    #[test]
    fn nvidia_keeps_the_umd_and_pads_the_release_number() {
        for (c, d, expected) in [
            (15, 7242, "572.42"),
            (15, 7205, "572.05"),
            (16, 7, "600.07"),
            (16, 0, "600.00"),
        ] {
            let umd = (32u64 << 48) | (c << 16) | d;
            let (label, full) = driver_versions(&card(0x10de, Some(umd)));
            assert_eq!(label.as_deref(), Some(expected));
            assert_eq!(full.unwrap(), format!("32.0.{c}.{d} (NVIDIA {expected})"));
        }
    }

    #[test]
    fn other_vendors_and_nonstandard_nvidia_versions_keep_only_the_raw_version() {
        for (vendor, c, d) in [
            (0x1002, 21001, 9024),
            (0x8086, 101, 6559),
            (0xffff, 15, 7242),
            (0x10de, 15, 10000),
            (0x10de, 0, 42),
            (0x10de, 10, 0),
        ] {
            let umd = (32u64 << 48) | (1 << 32) | (c << 16) | d;
            let (label, full) = driver_versions(&card(vendor, Some(umd)));
            assert_eq!(full.unwrap(), format!("32.1.{c}.{d}"));
            assert_eq!(label.unwrap(), format!("UMD 32.1.{c}.{d}"));
        }
    }

    #[test]
    fn unavailable_versions_stay_with_their_own_adapter() {
        let hw = describe(
            vec![
                card(0x1002, None),
                card(0x10de, Some((32u64 << 48) | (15 << 16) | 7242)),
                card(0x8086, Some(0)),
            ],
            "Windows".into(),
        );
        assert_eq!(hw.vendor_id, Some(0x1002));
        assert_eq!(hw.gpu.as_deref(), Some("GPU 1002"));
        assert!(hw.driver.is_none() && hw.driver_version.is_none());
        assert_eq!(hw.additional_adapters.len(), 2);
        assert_eq!(hw.additional_adapters[0].gpu, "GPU 10de");
        assert_eq!(
            hw.additional_adapters[0].driver_version.as_deref(),
            Some("32.0.15.7242 (NVIDIA 572.42)")
        );
        assert!(hw.additional_adapters[1].driver_version.is_none());
        let empty = describe(vec![], "Windows".into());
        assert!(empty.gpu.is_none() && empty.driver_version.is_none());
    }
}
