//! Platform file-manager logic ported from shared Kotlin `PlatformLogic.kt` (round 2 Rust migration):
//! file sorting/search, zip/unzip with hostile-archive limits, imported-font validation.
//! The generic UndoStack stays Kotlin (a state container, not logic).

use std::collections::HashSet;
use std::io::{Cursor, Read, Write};

/// Zero-pads digit runs so plain string comparison orders numbers naturally.
pub fn natural_key(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_numeric() {
            let mut j = i;
            while j < chars.len() && chars[j].is_numeric() {
                j += 1;
            }
            let run: String = chars[i..j].iter().collect();
            for _ in run.chars().count()..12 {
                out.push('0');
            }
            out.push_str(&run);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Indices of [names] in the requested order: 0 date desc, 1 date asc, 2 name asc, 3 name desc,
/// 4 size desc, 5 size asc, 6 type. Name comparison is case-insensitive and numeric-aware;
/// every other order falls back to it. Stable, like Kotlin's sortedWith.
pub fn file_sort_order(names: &[String], sizes: &[i64], times: &[i64], types: &[String], order: i32) -> Vec<i32> {
    let keys: Vec<String> = names.iter().map(|n| natural_key(&n.to_lowercase())).collect();
    let mut idx: Vec<usize> = (0..names.len()).collect();
    idx.sort_by(|a, b| {
        let by_name = keys[*a].cmp(&keys[*b]);
        match order {
            0 => times[*b].cmp(&times[*a]).then(by_name),
            1 => times[*a].cmp(&times[*b]).then(by_name),
            3 => by_name.reverse(),
            4 => sizes[*b].cmp(&sizes[*a]).then(by_name),
            5 => sizes[*a].cmp(&sizes[*b]).then(by_name),
            6 => types[*a].cmp(&types[*b]).then(by_name),
            _ => by_name,
        }
    });
    idx.into_iter().map(|i| i as i32).collect()
}

/// Every whitespace-separated token of [query] must appear in [name] (case-insensitive); blank matches all.
pub fn name_matches(name: &str, query: &str) -> bool {
    let n = name.to_lowercase();
    query.to_lowercase().split_whitespace().all(|t| n.contains(t))
}

// ------------------------------------------------------------------ Zip

pub const MAX_ENTRIES: usize = 512;
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

/// A name safe to write inside a folder: no leading slash/drive, no "..", no backslashes, no control chars.
pub fn safe_entry_name(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw
        .split(['\\', '/'])
        .map(|p| p.trim())
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() || parts.iter().any(|p| *p == "..") {
        return None;
    }
    let cleaned: String = parts
        .iter()
        .map(|p| {
            let replaced: String = p
                .chars()
                .map(|c| if (c as u32) <= 0x1F || "<>:\"|?*".contains(c) { '_' } else { c })
                .collect();
            replaced.trim_end_matches(['.', ' ']).to_string()
        })
        .collect::<Vec<_>>()
        .join("/")
        .chars()
        .take(240)
        .collect();
    if cleaned.trim().is_empty() || cleaned.ends_with('/') {
        None
    } else {
        Some(cleaned)
    }
}

/// Writes entries as a zip. Duplicate names are made unique ("a.txt", "a (1).txt"); unsafe names
/// are skipped. Returns (zip bytes, files written).
pub fn zip_write(names: &[String], datas: &[Vec<u8>]) -> Result<(Vec<u8>, i32), String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut written = 0;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (raw, data) in names.iter().zip(datas) {
        let Some(safe) = safe_entry_name(raw) else { continue };
        let mut name = safe.clone();
        if !used.insert(name.to_lowercase()) {
            let (base, ext) = match safe.rfind('.') {
                Some(i) => (safe[..i].to_string(), safe[i + 1..].to_string()),
                None => (safe.clone(), String::new()),
            };
            let mut i = 1;
            loop {
                name = if ext.is_empty() { format!("{base} ({i})") } else { format!("{base} ({i}).{ext}") };
                i += 1;
                if used.insert(name.to_lowercase()) {
                    break;
                }
            }
        }
        z.start_file(&name, opts).map_err(|e| e.to_string())?;
        z.write_all(data).map_err(|e| e.to_string())?;
        written += 1;
    }
    let cursor = z.finish().map_err(|e| e.to_string())?;
    Ok((cursor.into_inner(), written))
}

/// Reads a zip fully (bounded). Errors when a limit is exceeded, so a zip bomb fails with a
/// message instead of filling the disk. Directory and unsafe entries are skipped; a file that is
/// not a zip at all reads as empty, as Kotlin's ZipInputStream did.
pub fn zip_read(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(_) => return Ok(Vec::new()),
    };
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            return Err("Too many files in the archive".into());
        }
        let Ok(raw_name) = entry.name() else { continue };
        let Some(name) = safe_entry_name(&raw_name) else { continue };
        let mut buf = Vec::new();
        // Read one byte past the tighter cap so an over-limit entry is detected, not truncated.
        let cap = (MAX_ENTRY_BYTES + 1).min(MAX_TOTAL_BYTES - total + 1);
        entry.by_ref().take(cap).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        total += buf.len() as u64;
        if buf.len() as u64 > MAX_ENTRY_BYTES || total > MAX_TOTAL_BYTES {
            return Err("The archive is too large to extract".into());
        }
        out.push((name, buf));
    }
    Ok(out)
}

pub fn is_zip(name: &str, head: &[u8]) -> bool {
    name.to_lowercase().ends_with(".zip")
        || (head.len() >= 4 && head[0] == 0x50 && head[1] == 0x4B && matches!(head[2], 0x03 | 0x05 | 0x07))
}

// ------------------------------------------------------------------ Fonts

/// True for TrueType, OpenType/CFF, TrueType Collection and legacy 'true'/'typ1' sfnt flavours.
pub fn font_is(head: &[u8]) -> bool {
    if head.len() < 4 {
        return false;
    }
    matches!(&head[0..4], b"OTTO" | b"ttcf" | b"true" | b"typ1") || head[0..4] == [0, 1, 0, 0]
}

pub fn font_extension(head: &[u8], name: &str) -> &'static str {
    if head.len() >= 4 && &head[0..4] == b"OTTO" {
        "otf"
    } else if name.to_lowercase().ends_with(".otf") {
        "otf"
    } else {
        "ttf"
    }
}

/// Best-effort family name from the sfnt 'name' table (nameID 1, preferring Windows UTF-16BE then Mac ASCII).
pub fn font_family_name(bytes: &[u8]) -> Option<String> {
    let u16at = |o: usize| -> Option<usize> {
        Some(((*bytes.get(o)? as usize) << 8) | *bytes.get(o + 1)? as usize)
    };
    let u32at = |o: usize| -> Option<usize> { Some((u16at(o)? << 16) | u16at(o + 2)?) };
    let mut base = 0usize;
    if bytes.len() >= 16 && &bytes[0..4] == b"ttcf" {
        base = u32at(12)?;
    }
    if base + 12 > bytes.len() {
        return None;
    }
    let tables = u16at(base + 4)?;
    let (mut name_off, mut name_len) = (usize::MAX, 0usize);
    for i in 0..tables {
        let rec = base + 12 + i * 16;
        if rec + 16 > bytes.len() {
            break;
        }
        if &bytes[rec..rec + 4] == b"name" {
            name_off = u32at(rec + 8)?;
            name_len = u32at(rec + 12)?;
            break;
        }
    }
    if name_off == usize::MAX || name_off + 6 > bytes.len() {
        return None;
    }
    let count = u16at(name_off + 2)?;
    let storage = name_off + u16at(name_off + 4)?;
    let mut mac: Option<String> = None;
    for i in 0..count {
        let rec = name_off + 6 + i * 12;
        if rec + 12 > bytes.len() {
            break;
        }
        let platform = u16at(rec)?;
        let name_id = u16at(rec + 6)?;
        let len = u16at(rec + 8)?;
        let off = storage + u16at(rec + 10)?;
        if name_id != 1 || len == 0 || off + len > bytes.len() || off + len > name_off + name_len.max(len) {
            continue;
        }
        match platform {
            3 | 0 => {
                let units: Vec<u16> = bytes[off..off + len]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                let s: String = char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect();
                let s = s.trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
            1 => {
                if mac.is_none() {
                    mac = Some(bytes[off..off + len].iter().map(|b| *b as char).collect::<String>().trim().to_string());
                }
            }
            _ => {}
        }
    }
    mac.filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_every_way() {
        let names: Vec<String> = ["b10.txt", "B2.txt", "a.pdf"].iter().map(|s| s.to_string()).collect();
        let sizes = [30, 10, 20];
        let times = [3, 1, 2];
        let types: Vec<String> = ["txt", "txt", "pdf"].iter().map(|s| s.to_string()).collect();
        let sorted = |order| -> Vec<&str> {
            file_sort_order(&names, &sizes, &times, &types, order)
                .iter()
                .map(|i| names[*i as usize].as_str())
                .collect()
        };
        assert_eq!(sorted(2), ["a.pdf", "B2.txt", "b10.txt"]);
        assert_eq!(sorted(3), ["b10.txt", "B2.txt", "a.pdf"]);
        assert_eq!(sorted(0), ["b10.txt", "a.pdf", "B2.txt"]);
        assert_eq!(sorted(1), ["B2.txt", "a.pdf", "b10.txt"]);
        assert_eq!(sorted(4), ["b10.txt", "a.pdf", "B2.txt"]);
        assert_eq!(sorted(5), ["B2.txt", "a.pdf", "b10.txt"]);
        assert_eq!(sorted(6), ["a.pdf", "B2.txt", "b10.txt"]);
        assert!(name_matches("Q3 Report final.docx", "report q3"));
        assert!(name_matches("anything", "  "));
        assert!(!name_matches("Q3 Report.docx", "report q4"));
    }

    #[test]
    fn zip_round_trip_dedupes_and_sanitises() {
        let names: Vec<String> = ["a.txt", "a.txt", "../evil.txt", "dir/b.txt"].iter().map(|s| s.to_string()).collect();
        let datas: Vec<Vec<u8>> = ["one", "two", "x", "three"].iter().map(|s| s.as_bytes().to_vec()).collect();
        let (bytes, n) = zip_write(&names, &datas).unwrap();
        assert_eq!(n, 3);
        let back = zip_read(&bytes).unwrap();
        assert_eq!(back.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["a.txt", "a (1).txt", "dir/b.txt"]);
        assert_eq!(back[1].1, b"two");
        assert_eq!(safe_entry_name("../../etc/passwd"), None);
        assert_eq!(safe_entry_name("a<b>:c.txt").as_deref(), Some("a_b__c.txt"));
        assert!(is_zip("x.bin", b"PK\x03\x04"));
        assert!(is_zip("x.ZIP", b""));
        assert_eq!(zip_read(b"not a zip").unwrap().len(), 0);
        // Entry cap.
        let many_names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("f{i}.txt")).collect();
        let many_data: Vec<Vec<u8>> = many_names.iter().map(|_| vec![1]).collect();
        let (bytes, _) = zip_write(&many_names, &many_data).unwrap();
        assert_eq!(zip_read(&bytes).unwrap_err(), "Too many files in the archive");
    }

    #[test]
    fn font_magic_and_family() {
        assert!(font_is(&[0, 1, 0, 0, 0, 0]));
        assert!(font_is(b"OTTO...."));
        assert!(font_is(b"ttcf...."));
        assert!(!font_is(b"PK\x03\x04...."));
        assert_eq!(font_extension(b"OTTO", "x.ttf"), "otf");
        assert_eq!(font_family_name(&[0, 1, 0, 0]), None);
        // Minimal sfnt with one 'name' table: Windows record, nameID 1 = "Test Sans" (mirrors the Kotlin test).
        let name: Vec<u8> = "Test Sans".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        let mut table = vec![0, 0, 0, 1, 0, 18];
        table.extend_from_slice(&[0, 3, 0, 1, 0x04, 0x09, 0, 1, 0, name.len() as u8, 0, 0]);
        table.extend_from_slice(&name);
        let mut font = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        font.extend_from_slice(b"name");
        font.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 28]);
        font.extend_from_slice(&[0, 0, 0, table.len() as u8]);
        font.extend_from_slice(&table);
        assert_eq!(font_family_name(&font).as_deref(), Some("Test Sans"));
    }
}
