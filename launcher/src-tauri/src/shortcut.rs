//! One-time migration for the two names used by older StG launchers.
use std::path::Path;

use anyhow::Result;
use crate::platform::shortcut as platform;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Launcher,
    QuickPlay,
}

pub(crate) fn retire() -> Result<()> {
    let exe = std::env::current_exe()?;
    let desktop = platform::desktop()?;
    remove_legacy(&desktop, &exe)
}

fn remove_legacy(desktop: &Path, exe: &Path) -> Result<()> {
    for name in [platform::NAME, platform::ALTERNATE] {
        let path = desktop.join(name);
        let Ok(meta) = path.symlink_metadata() else { continue };
        if !meta.is_file() || meta.permissions().readonly() {
            continue;
        }
        let original = same_file::Handle::from_path(&path)?;
        if platform::inspect(original.as_file(), exe)? == Some(Entry::QuickPlay) {
            platform::remove(&path, exe, &original, || {})?;
        }
    }
    Ok(())
}

#[cfg(test)]
fn inspect(path: &Path, exe: &Path) -> Result<Option<(Entry, same_file::Handle)>> {
    let handle = same_file::Handle::from_path(path)?;
    Ok(platform::inspect(handle.as_file(), exe)?.map(|entry| (entry, handle)))
}

#[cfg(test)]
fn remove_checked(
    path: &Path,
    exe: &Path,
    original: same_file::Handle,
    before_verify: impl FnOnce(),
) -> Result<()> {
    before_verify();
    platform::remove(path, exe, &original, || {})?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let desktop = tempfile::tempdir().unwrap();
        let exe = desktop
            .path()
            .join("Portable StG 日本語")
            .join("stg-launcher.exe");
        fs::create_dir(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"fixture").unwrap();
        (desktop, exe)
    }

    #[test]
    fn removes_only_verified_links_for_this_installation() {
        let (desktop, exe) = fixture();
        let dir = desktop.path();
        let primary = dir.join(platform::NAME);
        let alternate = dir.join(platform::ALTERNATE);
        let other = dir.join("other.exe");
        std::fs::write(&other, b"other").unwrap();
        platform::write(&primary, &exe, Entry::QuickPlay).unwrap();
        platform::write(&alternate, &other, Entry::QuickPlay).unwrap();
        remove_legacy(dir, &exe).unwrap();
        assert!(!primary.exists());
        assert!(alternate.exists());
        remove_legacy(dir, &exe).unwrap();
    }

    #[test]
    fn keeps_launcher_and_customized_links_byte_for_byte() {
        let (desktop, exe) = fixture();
        let dir = desktop.path();
        let primary = dir.join(platform::NAME);
        let alternate = dir.join(platform::ALTERNATE);
        for entry in [Entry::Launcher, Entry::QuickPlay] {
            platform::write(&primary, &exe, entry).unwrap();
            if entry == Entry::QuickPlay {
                platform::customize(&primary).unwrap();
            }
            let original = fs::read(&primary).unwrap();
            platform::write(&alternate, &exe, Entry::QuickPlay).unwrap();
            remove_legacy(dir, &exe).unwrap();
            assert_eq!(fs::read(&primary).unwrap(), original);
            assert!(!alternate.exists());
        }
    }

    #[test]
    fn a_replacement_during_removal_survives_even_with_identical_contents() {
        let (desktop, exe) = fixture();
        let path = desktop.path().join(platform::NAME);
        for identical in [true, false] {
            platform::write(&path, &exe, Entry::QuickPlay).unwrap();
            let replacement = desktop.path().join("incoming");
            if identical {
                fs::copy(&path, &replacement).unwrap();
            } else {
                fs::write(&replacement, b"private file").unwrap();
            }
            let expected = same_file::Handle::from_path(&replacement).unwrap();
            let (_, original) = inspect(&path, &exe).unwrap().unwrap();
            let result = remove_checked(&path, &exe, original, || {
                fs::rename(&replacement, &path).unwrap()
            });
            assert!(result.is_err());
            assert_eq!(same_file::Handle::from_path(&path).unwrap(), expected);
        }
    }

    #[test]
    fn removal_preserves_attributes_of_a_read_only_replacement_and_its_hard_link() {
        let (desktop, exe) = fixture();
        let path = desktop.path().join(platform::NAME);
        let replacement = desktop.path().join("incoming");
        let alias = desktop.path().join("alias");
        platform::write(&path, &exe, Entry::QuickPlay).unwrap();
        let (_, original) = inspect(&path, &exe).unwrap().unwrap();
        fs::write(&replacement, b"keep").unwrap();
        fs::hard_link(&replacement, &alias).unwrap();
        let initial = fs::metadata(&alias).unwrap().permissions();
        let mut read_only = initial.clone();
        read_only.set_readonly(true);
        let result = remove_checked(&path, &exe, original, || {
            fs::rename(&replacement, &path).unwrap();
            fs::set_permissions(&path, read_only).unwrap();
        });
        assert!(result.is_err());
        assert!(same_file::is_same_file(&path, &alias).unwrap());
        for file in [&path, &alias] {
            assert_eq!(fs::read(file).unwrap(), b"keep");
            assert!(fs::metadata(file).unwrap().permissions().readonly());
        }
        fs::set_permissions(alias, initial).unwrap();
    }

    #[test]
    fn replacement_at_final_delete_cannot_be_deleted() {
        let (desktop, exe) = fixture();
        let path = desktop.path().join(platform::NAME);
        let replacement = desktop.path().join("incoming");
        fs::write(&replacement, b"keep").unwrap();
        platform::write(&path, &exe, Entry::QuickPlay).unwrap();
        let (_, original) = inspect(&path, &exe).unwrap().unwrap();
        platform::remove(&path, &exe, &original, || {
            let moved = fs::rename(&replacement, &path);
            #[cfg(windows)]
            assert!(moved.is_err());
            #[cfg(target_os = "linux")]
            moved.unwrap();
        })
        .unwrap();
        drop(original);
        #[cfg(windows)]
        assert_eq!(fs::read(replacement).unwrap(), b"keep");
        #[cfg(target_os = "linux")]
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }

    #[test]
    fn keeps_unrelated_files() {
        let (desktop, exe) = fixture();
        let dir = desktop.path();
        let path = dir.join(platform::NAME);
        fs::write(&path, b"personal").unwrap();
        remove_legacy(dir, &exe).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"personal");
    }
}
