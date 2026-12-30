//! Retain the old mod-profile sidecar for rollback. Active choices are already
//! stored in the loader folders and launcher configuration.
use super::*;

pub(crate) fn check_interrupted(base: &Path) -> Result<()> {
    let Some(bytes) = read_optional(&base.join("mod-profiles.json"), 8 * 1024 * 1024)? else {
        return Ok(());
    };
    let saved: serde_json::Value = serde_json::from_slice(&bytes)?;
    ensure!(saved.is_object() && saved["pending"].is_null(),
        "An earlier mod profile switch was interrupted. Restore it using the previous launcher before playing.");
    Ok(())
}

#[test]
fn legacy_choices_stay_intact_and_interrupted_switches_block_play() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("mod-profiles.json");
    let existing = br#"{"active":"Patrol","saved":{"Default":{}}}"#;
    fs::write(&path, existing)?;
    check_interrupted(root.path())?;
    assert_eq!(fs::read(&path)?, existing);
    fs::write(&path, br#"{"pending":{}}"#)?;
    assert!(check_interrupted(root.path()).is_err());
    Ok(())
}
