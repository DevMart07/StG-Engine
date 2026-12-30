//! Opt-in Windows preparation index. VODKA Continued 1.1.3 demonstrated
//! that avoiding the shaderless title archives can shorten discovery.
//! StG records negative results from its own exhaustive discovery instead
//! of assuming that every package has the same shader-bearing files.

use std::{
    fs::File,
    path::{Path, PathBuf},
};

use super::{Fingerprints, load_fingerprints, save_fingerprints};

pub(super) struct NegativeIndex {
    path: PathBuf,
    scope: blake3::Hash,
    prior: Fingerprints,
    observed: Fingerprints,
    pub(super) skipped: usize,
}

impl NegativeIndex {
    pub(super) fn open(cache: &Path) -> Self {
        let path = cache.join("stg-shader-negative-v1.bin");
        let scope =
            blake3::hash(concat!("stg-shader-negative-v1:", env!("VODKA_BUILD_ID")).as_bytes());
        Self {
            prior: load_fingerprints(&path, scope),
            path,
            scope,
            observed: Fingerprints::new(),
            skipped: 0,
        }
    }

    pub(super) fn record(&mut self, stamp: [u8; 32]) {
        self.observed.insert(stamp);
    }

    pub(super) fn skip(&mut self, stamp: [u8; 32]) -> bool {
        if self.prior.contains(&stamp) {
            self.record(stamp);
            self.skipped += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn save(&self) -> std::io::Result<()> {
        if self.observed == self.prior {
            return Ok(());
        }
        save_fingerprints(&self.path, self.scope, &self.observed)
    }
}

/// Keep a read-only, deny-write/rename handle across identity verification
/// and discovery. Unavailable identity or a conflicting open uses the
/// ordinary scanner, without recording a negative result for that file.
#[cfg(windows)]
pub(super) fn stamped_file(path: &Path) -> Option<(File, [u8; 32])> {
    use std::{
        fs::OpenOptions,
        mem::size_of,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_ID_INFO, FILE_SHARE_READ, FileBasicInfo, FileIdInfo,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW,
        VOLUME_NAME_GUID,
    };

    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .ok()?;
    let len = file.metadata().ok()?.len();
    // Metadata probes on tiny files cost about as much as discovery.
    if len < 4 << 20 {
        return None;
    }
    let handle = file.as_raw_handle();
    let mut resolved = [0u16; 512];
    let mut filesystem = [0u16; 16];
    let mut basic = FILE_BASIC_INFO::default();
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the live file handle and output buffers are valid for these
    // calls. A volume GUID rules out SMB paths without a local volume.
    unsafe {
        let size = GetFinalPathNameByHandleW(
            handle,
            resolved.as_mut_ptr(),
            resolved.len() as u32,
            VOLUME_NAME_GUID,
        );
        if size == 0
            || size as usize >= resolved.len()
            || GetVolumeInformationByHandleW(
                handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                filesystem.as_mut_ptr(),
                filesystem.len() as u32,
            ) == 0
            || filesystem[..5] != [78, 84, 70, 83, 0]
            || GetFileInformationByHandleEx(
                handle,
                FileBasicInfo,
                (&mut basic as *mut FILE_BASIC_INFO).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) == 0
            || GetFileInformationByHandleEx(
                handle,
                FileIdInfo,
                (&mut id as *mut FILE_ID_INFO).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            ) == 0
        {
            return None;
        }
    }
    if basic.ChangeTime <= 0 {
        return None;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(&id.VolumeSerialNumber.to_le_bytes());
    hasher.update(&id.FileId.Identifier);
    hasher.update(&len.to_le_bytes());
    for stamp in [basic.CreationTime, basic.LastWriteTime, basic.ChangeTime] {
        hasher.update(&stamp.to_le_bytes());
    }
    Some((file, *hasher.finalize().as_bytes()))
}

#[cfg(not(windows))]
pub(super) fn stamped_file(_: &Path) -> Option<(File, [u8; 32])> {
    None
}
