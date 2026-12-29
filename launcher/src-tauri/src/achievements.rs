// Read-only compatibility with the LMB 0.9.1 schema and Victory progress.txt.
// An installed notifier is not evidence that a compatible catalog exists.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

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
    let file = dir.join(name);
    let Some(meta) = crate::mods::metadata(&file)? else { return Ok(None) };
    ensure!(meta.is_file() && meta.len() <= 4 * 1024 * 1024, "Invalid achievement data file");
    Ok(Some(std::fs::read_to_string(file)?))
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

fn summarize(source: &'static str, mut progress: BTreeMap<u32, u8>, catalog: Option<&str>) -> Result<Progress> {
    ensure!(progress.iter().all(|(&id, &p)| id > 0 && p <= 100), "Invalid achievement progress");
    let mut entries = BTreeMap::new();
    // TSV metadata is optional and user-supplied. Legacy unlabelled catalogs
    // are not enough to assert that the IDs belong to this title and build.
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
            entries.insert(id, Achievement { id, name: Some(name), description, points, percent: progress.remove(&id).unwrap_or(0) });
        }
    }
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


#[cfg(windows)]
fn sumonoir_catalog(config: &crate::config::Config) -> Result<Option<String>> {
    use sha2::{Digest, Sha256};
    let Some(root) = config.paths.larp_exe.parent() else { return Ok(None) };
    let dll = root.join("mods").join("Achievements.dll");
    let Some(meta) = crate::mods::metadata(&dll)? else { return Ok(None) };
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 { return Ok(None); }
    let bytes = std::fs::read(dll)?;
    // Official v3.2.1 asset digest. Only that exact file has these verified
    // offsets. Read its own metadata locally without redistributing the content.
    if format!("{:X}", Sha256::digest(&bytes)) !=
        "6C5E386FE6D20D7D93411F0E4E4FA3E1E5BE2BE3148BBF46F53E1A508E4DFD83" {
        return Ok(None);
    }
    let names = std::str::from_utf8(bytes.get(774840..777686).context("Missing SumoNoir catalog")?)?;
    // SumoNoir Achievements 3.2.1, src/xbox.rs. Copyright 2026 SumoNoir, MIT.
    const SCORES: [u32; 54] = [
        5,20,20,20,20,50,10,25,15,15,25,25,100,40,20,40,15,20,10,10,15,15,15,30,
        20,15,10,15,30,30,5,20,20,20,10,10,10,10,40,10,20,20,5,5,5,5,5,5,5,5,
        20,15,15,15,
    ];
    let mut output = "# title=7952987A build=1.0.2.1".to_owned();
    for (index, row) in names.lines().filter(|row| !row.starts_with('#')).enumerate() {
        let id = row.split('\t').next().unwrap_or_default().parse::<usize>()?;
        ensure!(id == index + 1, "SumoNoir catalog order changed");
        let score = SCORES.get(index).context("Unexpected SumoNoir achievement")?;
        use std::fmt::Write;
        write!(output, "\n{row}\t{score}")?;
    }
    ensure!(output.lines().count() == 55, "Incomplete SumoNoir catalog");
    Ok(Some(output))
}
#[tauri::command]
pub(crate) fn stg_achievements(config: crate::config::Config) -> Result<Option<Progress>, String> {
    let progress = || -> Result<Option<Progress>> {
        #[cfg(windows)]
        if let Some(catalog) = sumonoir_catalog(&config)?
            && let Some(local) = std::env::var_os("LOCALAPPDATA")
        {
            let folder = Path::new(&local).join("victory").join("Achievements");
            if let Some(text) = read(&folder, "progress.txt")? {
                return Ok(Some(summarize("SumoNoir Achievements 3.2.1", parse_text(&text)?, Some(&catalog))?));
            }
        }
        load(&config.paths.data_dir)
    };
    progress().map_err(|e| format!("Achievement data unavailable. {e}"))
}

fn load(data: &Path) -> Result<Option<Progress>> {
    let title = data.join("7952987A");
    if let Some(json) = read(&title, "achievements.json")? {
        let store: Store = serde_json::from_str(json.trim_start_matches('\u{feff}'))?;
        ensure!(store.schema == 1 && store.title_id.eq_ignore_ascii_case("7952987A"), "Unsupported achievement store");
        let catalog = read(&title, "achievements-catalog.tsv")?;
        return Ok(Some(summarize("Local profile", store.entries.into_iter().map(|(id, e)| (id, e.percent)).collect(), catalog.as_deref())?));
    }
    if let Some(text) = read(&title, "achievements.txt")? {
        let catalog = read(&title, "achievements-catalog.tsv")?;
        return Ok(Some(summarize("Local profile", parse_text(&text)?, catalog.as_deref())?));
    }
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        let folder = Path::new(&root).join("victory").join("Achievements");
        if let Some(text) = read(&folder, "progress.txt")? {
            return Ok(Some(summarize("Achievements mod", parse_text(&text)?, None)?));
        }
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
        let summary = summarize("fixture", parse_text(data)?, Some(catalog))?;
        assert_eq!((summary.total, summary.unlocked, summary.earned, summary.available), (Some(2), 1, Some(10), Some(30)));
        let partial = summarize("fixture", parse_text(data)?, None)?;
        assert_eq!((partial.total, partial.earned), (None, None));
        assert!(partial.entries.iter().all(|entry| entry.name.is_none()));
        let wrong_title = catalog.replace("7952987A", "2053159A");
        assert_eq!(summarize("fixture", parse_text(data)?, Some(&wrong_title))?.total, None);
        let empty = summarize("fixture", BTreeMap::new(), None)?;
        assert_eq!((empty.unlocked, empty.total), (0, None));
        assert!(parse_text("1 101").is_err());
        assert!(parse_text("1 40\n1 50").is_err());
        assert_eq!(summarize("fixture", parse_text("3 100")?, Some(catalog))?.total, None);
        Ok(())
    }
}