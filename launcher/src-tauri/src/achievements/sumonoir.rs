//! Read SumoNoir Achievements' installed catalog without loading its DLL.
//! The pack format is described in the upstream MIT-licensed pack.rs/build.rs.
//! Current x64 builds link the files as UTF-8 slices and the gamerscore as a
//! bounded u32 lookup. Follow those references rather than DLL offsets or hashes.
use super::{Metadata, read};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::Path};

const MAX_DLL: u64 = 32 * 1024 * 1024;
const MAX_TSV: usize = 256 * 1024;
const MAX_IDS: usize = 4096;

pub(super) fn catalog(mods: &Path, progress_dir: &Path) -> Result<BTreeMap<u32, Metadata>> {
    if !crate::mods::check_dir(mods)? {
        return Ok(BTreeMap::new());
    }
    let Some(bytes) = crate::mods::read_optional(&mods.join("Achievements.dll"), MAX_DLL)? else {
        return Ok(BTreeMap::new());
    };
    let image = Image::parse(&bytes);
    let list = image.as_ref().and_then(Image::list);
    let ids = list.map(parse_ids).transpose()?;
    let scores = ids.as_deref().and_then(|ids| {
        // Upstream indexes scores by id - 1, independent of display order.
        (1..=ids.len() as u32).all(|id| ids.binary_search(&id).is_ok())
            .then(|| image.as_ref()?.scores(ids.len())).flatten()
    });
    // Match the mod's precedence when the player supplies a pack.
    for dir in [mods.join("achievements"), progress_dir.join("pack")] {
        if let Some(list) = read(&dir, "list.tsv")? {
            let ids = parse_ids(&list)?;
            let names = read(&dir, "names.en.tsv")?.map(|text| parse_names(&text)).transpose()?
                .unwrap_or_default();
            return Ok(join(&ids, names, scores.as_deref()));
        }
    }
    let Some(ids) = ids else { return Ok(BTreeMap::new()) };
    let names = image.as_ref().and_then(Image::english).map(parse_names).transpose()?.unwrap_or_default();
    if !names.is_empty() {
        ensure!(names.len() == ids.len() && ids.iter().all(|id| names.contains_key(id)),
            "SumoNoir list and names do not describe the same catalog");
    }
    Ok(join(&ids, names, scores.as_deref()))
}

fn join(ids: &[u32], mut names: BTreeMap<u32, (String, String)>, scores: Option<&[u32]>) -> BTreeMap<u32, Metadata> {
    ids.iter().map(|&id| {
        let (name, description) = names.remove(&id).map_or((None, String::new()), |(n, d)| (Some(n), d));
        let points = scores.and_then(|scores| scores.get((id - 1) as usize)).copied();
        (id, Metadata { name, description, points })
    }).collect()
}

fn rows(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}').lines().map(str::trim_end)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

fn parse_ids(text: &str) -> Result<Vec<u32>> {
    ensure!(text.len() <= MAX_TSV, "Oversized SumoNoir list");
    let mut ids = Vec::new();
    for row in rows(text) {
        let (id, hidden) = row.split_once('\t').context("Missing SumoNoir list column")?;
        let id = id.parse::<u32>()?;
        ensure!(id > 0 && matches!(hidden, "0" | "1" | "yes" | "hidden" | "true" | "false"),
            "Invalid SumoNoir list row");
        ids.push(id);
    }
    ids.sort_unstable();
    ensure!(!ids.is_empty() && ids.len() <= MAX_IDS && ids.windows(2).all(|pair| pair[0] != pair[1]),
        "Empty, duplicated or oversized SumoNoir catalog");
    Ok(ids)
}

fn parse_names(text: &str) -> Result<BTreeMap<u32, (String, String)>> {
    ensure!(text.len() <= MAX_TSV, "Oversized SumoNoir names");
    let mut names = BTreeMap::new();
    for row in rows(text) {
        let mut cols = row.splitn(3, '\t');
        let id = cols.next().context("Missing ID")?.parse::<u32>()?;
        let name = cols.next().context("Missing name")?.trim();
        let description = cols.next().unwrap_or("").trim();
        ensure!(id > 0 && !name.is_empty() && !name.chars().chain(description.chars()).any(char::is_control)
            && names.insert(id, (name.into(), description.into())).is_none(), "Invalid SumoNoir names");
    }
    Ok(names)
}

struct Section<'a> {
    rva: usize,
    bytes: &'a [u8],
}

impl<'a> Section<'a> {
    fn at(&self, rva: usize, len: usize) -> Option<&'a [u8]> {
        let start = rva.checked_sub(self.rva)?;
        self.bytes.get(start..start.checked_add(len)?)
    }
}

struct Image<'a> {
    code: Section<'a>,
    data: Section<'a>,
}

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn dword(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn relative(next: usize, displacement: &[u8]) -> Option<usize> {
    next.checked_add_signed(i32::from_le_bytes(displacement.try_into().ok()?) as isize)
}

impl<'a> Image<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        if !bytes.starts_with(b"MZ") {
            return None;
        }
        let pe = dword(bytes, 60)? as usize;
        let coff = bytes.get(pe..pe.checked_add(26)?)?;
        if !coff.starts_with(b"PE\0\0\x64\x86") || word(coff, 22)? & 0x2000 == 0
            || word(coff, 24)? != 0x20b {
            return None;
        }
        let count = word(coff, 6)? as usize;
        let optional_len = word(coff, 20)? as usize;
        if count == 0 || count > 96 || optional_len < 112 {
            return None;
        }
        let start = pe.checked_add(24 + optional_len)?;
        let mut code = None;
        let mut data = None;
        for header in bytes.get(start..start.checked_add(count * 40)?)?.chunks_exact(40) {
            let flags = dword(header, 36)?;
            let slot = match header.get(..8)? {
                b".text\0\0\0" if flags & 0xe000_0000 == 0x6000_0000 => &mut code,
                b".rdata\0\0" if flags & 0xe000_0000 == 0x4000_0000 => &mut data,
                _ => continue,
            };
            let raw = dword(header, 20)? as usize;
            let len = dword(header, 16)?.min(dword(header, 8)?) as usize;
            if slot.is_some() {
                return None;
            }
            *slot = Some(Section {
                rva: dword(header, 12)? as usize,
                bytes: bytes.get(raw..raw.checked_add(len)?)?,
            });
        }
        Some(Self { code: code?, data: data? })
    }

    /// The compiler's embedded-file return stub: lea rax,[rip+data];
    /// mov edx,length; ret. Bounds are checked against read-only section data.
    fn slice_return(&self, index: usize, stub: &[u8]) -> Option<&'a [u8]> {
        if !stub.starts_with(b"\x48\x8d\x05") || stub.get(7) != Some(&0xba) || stub.get(12) != Some(&0xc3) {
            return None;
        }
        let len = dword(stub, 8)? as usize;
        if !(1..=MAX_TSV).contains(&len) {
            return None;
        }
        let rva = relative(self.code.rva.checked_add(index)?.checked_add(7)?, stub.get(3..7)?)?;
        self.data.at(rva, len)
    }

    fn list(&self) -> Option<&'a str> {
        let entries = self.code.bytes.windows(13).enumerate()
            .filter_map(|(i, stub)| self.slice_return(i, stub))
            .filter(|body| body.starts_with(b"# id\thidden\n") || body.starts_with(b"# id\thidden\r\n"));
        std::str::from_utf8(unique(entries)?).ok()
    }

    fn english(&self) -> Option<&'a str> {
        // The names.en.tsv dispatch compares the 8-byte prefix and the
        // four remaining bytes, then branches to its own slice.
        const NAME_TEST: &[u8] = b"\x48\xb8names.en\x48\x33\x01\x8b\x51\x08\x48\x81\xf2.tsv\x48\x09\xc2\x0f\x84";
        let entries = self.code.bytes.windows(NAME_TEST.len() + 4).enumerate().filter_map(|(i, bytes)| {
            if !bytes.starts_with(NAME_TEST) {
                return None;
            }
            let target = relative(i + bytes.len(), bytes.get(NAME_TEST.len()..)?)?;
            let stub = self.code.bytes.get(target..target.checked_add(13)?)?;
            let body = self.slice_return(target, stub)?;
            (body.starts_with(b"# id\tname\tdescription\n") || body.starts_with(b"# id\tname\tdescription\r\n"))
                .then_some(body)
        });
        std::str::from_utf8(unique(entries)?).ok()
    }

    fn scores(&self, count: usize) -> Option<Vec<u32>> {
        // Inlined score(id): build id-1, bounds-check it, then load u32
        // from the RIP-relative table using the original id as the index.
        const BOUNDS: &[u8] = b"\x44\x89\xc0\x4c\x8d\x60\xff\x49\x83\xfc";
        let candidates = self.code.bytes.windows(24).enumerate().filter_map(|(i, bytes)| {
            if !bytes.starts_with(BOUNDS) || usize::from(bytes[10]) != count
                || bytes[11] != 0x73 || !(11..=127).contains(&bytes[12])
                || bytes[13..16] != [0x48, 0x8d, 0x0d] || bytes[20..] != [0x8b, 0x44, 0x81, 0xfc] {
                return None;
            }
            let next = self.code.rva.checked_add(i)?.checked_add(20)?;
            let rva = relative(next, &bytes[16..20])?;
            let table = self.data.at(rva, count.checked_mul(4)?)?;
            let scores: Vec<_> = table.chunks_exact(4).map(|p| dword(p, 0).unwrap()).collect();
            scores.iter().all(|&score| score <= 1000)
                .then_some(scores).filter(|scores| scores.iter().any(|&score| score > 0))
        });
        unique(candidates)
    }
}

fn unique<T: PartialEq>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.all(|item| item == first).then_some(first)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_pe_and_ambiguous_or_damaged_catalogs() {
        for bytes in [&[][..], b"MZ", &[0xff; 64]] {
            assert!(Image::parse(bytes).is_none());
        }
        assert!(unique([b"a", b"b"].into_iter()).is_none());
        assert_eq!(unique([b"a", b"a"].into_iter()), Some(b"a"));
        assert!(parse_ids("# id\thidden\n1\t0\n1\t1").is_err());
        assert!(parse_names("1\tFirst\tA\n1\tSecond\tB").is_err());
        let meta = join(&[1, 2], parse_names("2\tSecond\tB").unwrap(), Some(&[5, 15]));
        assert!(meta[&1].name.is_none());
        assert_eq!(meta[&2].points, Some(15));
        assert_eq!(meta[&2].description, "B");
    }

    #[test]
    #[ignore = "requires two local copies of released SumoNoir Achievements DLLs"]
    fn reads_installed_release_catalogs_without_version_approval() -> Result<()> {
        let fixtures = std::path::PathBuf::from(std::env::var_os("STG_SUMONOIR_FIXTURES").context("Fixture folder")?);
        let install = tempfile::tempdir()?;
        let mods = install.path().join("mods");
        let progress = install.path().join("achievements");
        std::fs::create_dir(&mods)?;
        std::fs::create_dir(&progress)?;
        let dll = mods.join("Achievements.dll");
        for name in ["v3.2.1/mods/Achievements.dll", "installed.dll"] {
            std::fs::copy(fixtures.join(name), &dll)?;
            let original = std::fs::read(&dll)?;
            let entries = catalog(&mods, &progress)?;
            assert_eq!(entries.len(), 54);
            assert_eq!(entries.values().map(|m| m.points).sum::<Option<u32>>(), Some(1000));
            assert!(entries.values().all(|m| m.name.is_some() && !m.description.is_empty()));
            assert_eq!(std::fs::read(&dll)?, original);

            // An unrecognized score reader must leave names intact without
            // falling back to the points from a different installed build.
            let mut changed = original;
            let image = Image::parse(&changed).unwrap();
            let text_offset = image.code.bytes.as_ptr() as usize - changed.as_ptr() as usize;
            let candidates: Vec<_> = image.code.bytes.windows(24).enumerate()
                .filter(|(_, s)| s.starts_with(b"\x44\x89\xc0\x4c\x8d\x60\xff\x49\x83\xfc\x36\x73")
                    && s[20..] == [0x8b, 0x44, 0x81, 0xfc])
                .map(|(i, _)| text_offset + i).collect();
            assert!(!candidates.is_empty());
            for offset in candidates { changed[offset] = 0xcc; }
            std::fs::write(&dll, changed)?;
            let entries = catalog(&mods, &progress)?;
            assert_eq!(entries.len(), 54);
            assert!(entries.values().all(|m| m.name.is_some() && m.points.is_none()));
        }
        let custom = mods.join("achievements");
        std::fs::create_dir(&custom)?;
        std::fs::write(custom.join("list.tsv"), "# id\thidden\n2\t0\n3\t0")?;
        std::fs::write(custom.join("names.en.tsv"), "# id\tname\tdescription\n2\tCustom name\tFrom the active pack.")?;
        let entries = catalog(&mods, &progress)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[&2].description, "From the active pack.");
        assert!(entries[&3].name.is_none());
        Ok(())
    }
}