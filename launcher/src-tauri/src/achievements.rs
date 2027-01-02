// Read-only compatibility with the LMB 0.9.1 schema and Victory progress.txt.
// An installed notifier is not evidence that a compatible catalog exists.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[cfg(windows)]
mod sumonoir;

struct Metadata {
    name: Option<String>,
    description: String,
    points: Option<u32>,
}

#[derive(Deserialize)]
struct Store {
    schema: u32,
    title_id: String,
    entries: BTreeMap<u32, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    percent: u8,
}

#[derive(Serialize)]
struct Achievement {
    id: u32,
    name: Option<String>,
    description: String,
    points: Option<u32>,
    percent: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Progress {
    source: &'static str,
    entries: Vec<Achievement>,
    total: Option<usize>,
    unlocked: usize,
    earned: Option<u64>,
    available: Option<u64>,
}

fn read(dir: &Path, name: &str) -> Result<Option<String>> {
    if !crate::mods::check_dir(dir)? { return Ok(None); }
    let Some(bytes) = crate::mods::read_optional(&dir.join(name), 4 * 1024 * 1024)? else { return Ok(None) };
    // SumoNoir also accepts packs and progress files saved by Notepad in UTF-16 LE.
    if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (units, tail) = bytes.as_chunks::<2>();
        ensure!(tail.is_empty(), "Invalid UTF-16 achievement data");
        let text: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
        return Ok(Some(String::from_utf16(&text)?));
    }
    Ok(Some(String::from_utf8(bytes)?))
}

fn parse_text(text: &str) -> Result<BTreeMap<u32, u8>> {
    let mut progress = BTreeMap::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let mut fields = line.split_whitespace();
        let id = fields.next().context("Missing achievement ID")?.parse::<u32>()?;
        let percent = fields.next().context("Missing achievement progress")?.parse::<u8>()?;
        ensure!(id > 0 && percent <= 100 && progress.insert(id, percent).is_none(), "Invalid achievement progress");
    }
    Ok(progress)
}

fn legacy_catalog(catalog: Option<&str>) -> Result<BTreeMap<u32, Metadata>> {
    let mut entries = BTreeMap::new();
    if let Some(text) = catalog.filter(|text| text.trim_start_matches('\u{feff}').lines().next()
        .is_some_and(|header| header == "# title=7952987A build=1.0.2.1"))
    {
        for line in text.trim_start_matches('\u{feff}').lines() {
            if line.trim().is_empty() || line.starts_with('#') || line.starts_with("id\t") { continue; }
            let mut fields = line.split('\t');
            let id = fields.next().context("Missing ID")?.parse::<u32>()?;
            let name = fields.next().context("Missing name")?.trim().to_owned();
            let description = fields.next().context("Missing description")?.trim().to_owned();
            let points = fields.next().filter(|s| !s.is_empty()).map(str::parse::<u32>).transpose()?;
            ensure!(id > 0 && !name.is_empty() && !entries.contains_key(&id), "Invalid achievement catalog");
            entries.insert(id, Metadata { name: Some(name), description, points });
        }
    }
    Ok(entries)
}

fn summarize(source: &'static str, mut progress: BTreeMap<u32, u8>, catalog: BTreeMap<u32, Metadata>) -> Result<Progress> {
    ensure!(progress.iter().all(|(&id, &p)| id > 0 && p <= 100), "Invalid achievement progress");
    let mut entries: BTreeMap<_, _> = catalog.into_iter().map(|(id, meta)| {
        (id, Achievement { id, name: meta.name, description: meta.description, points: meta.points,
            percent: progress.remove(&id).unwrap_or(0) })
    }).collect();
    let total = (!entries.is_empty() && progress.is_empty()).then_some(entries.len());
    for (id, percent) in progress {
        entries.insert(id, Achievement { id, name: None, description: String::new(), points: None, percent });
    }
    let entries: Vec<_> = entries.into_values().collect();
    let unlocked = entries.iter().filter(|a| a.percent == 100).count();
    let available = total.and_then(|_| entries.iter().map(|a| a.points.map(u64::from)).sum());
    let earned = available.map(|_| entries.iter().filter(|a| a.percent == 100).map(|a| u64::from(a.points.unwrap_or_default())).sum());
    Ok(Progress { source, entries, total, unlocked, earned, available })
}

#[tauri::command]
pub(crate) async fn stg_achievements(config: crate::config::Config) -> Result<Option<Progress>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        selected_progress(&config).map_err(|e| format!("Achievement data unavailable. {e}"))
    }).await.map_err(|e| e.to_string())?
}

fn selected_progress(config: &crate::config::Config) -> Result<Option<Progress>> {
    let data = &config.paths.data_dir;
    if !data.is_absolute() {
        return Ok(None);
    }
    let dir = data.join("achievements");
    let progress = read(&dir, "progress.txt")?;
    if progress.is_none() && let Some(local) = load(data)? {
        return Ok(Some(local));
    }
    #[cfg(windows)]
    let catalog = config.paths.larp_exe.parent().and_then(|root| {
        // A missing or unreadable catalog must not hide valid progress.
        sumonoir::catalog(&root.join("mods"), &dir).ok()
    }).unwrap_or_default();
    #[cfg(not(windows))]
    let catalog = BTreeMap::new();

    let (source, entries) = match progress {
        Some(text) => ("SumoNoir · selected data folder (all saves in that folder)", parse_text(&text)?),
        None if !catalog.is_empty() => ("SumoNoir · installed catalog (no progress recorded in this folder)", BTreeMap::new()),
        None => return Ok(None),
    };
    Ok(Some(summarize(source, entries, catalog)?))
}

fn load(data: &Path) -> Result<Option<Progress>> {
    let title = data.join("7952987A");
    if let Some(json) = read(&title, "achievements.json")? {
        let store: Store = serde_json::from_str(json.trim_start_matches('\u{feff}'))?;
        ensure!(store.schema == 1 && store.title_id.eq_ignore_ascii_case("7952987A"), "Unsupported achievement store");
        let catalog = read(&title, "achievements-catalog.tsv")?;
        return Ok(Some(summarize("Local profile", store.entries.into_iter().map(|(id, e)| (id, e.percent)).collect(), legacy_catalog(catalog.as_deref())?)?));
    }
    if let Some(text) = read(&title, "achievements.txt")? {
        let catalog = read(&title, "achievements-catalog.tsv")?;
        return Ok(Some(summarize("Local profile", parse_text(&text)?, legacy_catalog(catalog.as_deref())?)?));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn totals_require_a_matching_catalog() -> Result<()> {
        let data = "# id percent unlocked_unix\n1 100 123\n2 30 0";
        let catalog = "# title=7952987A build=1.0.2.1\nid\tname\tdescription\tpoints\n1\tA\tFirst\t10\n2\tB\tNext\t20";
        let summary = summarize("fixture", parse_text(data)?, legacy_catalog(Some(catalog))?)?;
        assert_eq!((summary.total, summary.unlocked, summary.earned, summary.available), (Some(2), 1, Some(10), Some(30)));
        let partial = summarize("fixture", parse_text(data)?, BTreeMap::new())?;
        assert_eq!((partial.total, partial.earned), (None, None));
        assert!(partial.entries.iter().all(|entry| entry.name.is_none()));
        let wrong_title = catalog.replace("7952987A", "2053159A");
        assert_eq!(summarize("fixture", parse_text(data)?, legacy_catalog(Some(&wrong_title))?)?.total, None);
        let empty = summarize("fixture", BTreeMap::new(), BTreeMap::new())?;
        assert_eq!((empty.unlocked, empty.total), (0, None));
        assert!(parse_text("1 101").is_err());
        assert!(parse_text("1 40\n1 50").is_err());
        assert_eq!(summarize("fixture", parse_text("3 100")?, legacy_catalog(Some(catalog))?)?.total, None);
        Ok(())
    }
}