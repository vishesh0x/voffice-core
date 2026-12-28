//! The text of the macros in a file. Nothing here runs a macro.
//!
//! Office files hold a "VBA project": an OLE file whose modules are packed texts (published as [MS-OVBA]). OpenDocument files
//! hold each module as an XML part.

use super::{dialog, Language, Module, ModuleKind, Project};
use crate::legacy::Cfb;
use crate::slides::model::Entries;
use crate::xml::parse_lenient;

/// The largest text of one module.
const MAX_TEXT: usize = 16_000_000;

/// The macros of a file (.docm, .xlsm, .pptm, .doc, .xls, .odt, .ods, .odp and their templates). None: it has none.
pub fn read(bytes: &[u8]) -> Option<Project> {
    if bytes.starts_with(b"PK") {
        let parts = crate::slides::model::read_entries(bytes).ok()?;
        if let Some((_, b)) = parts.iter().find(|(n, _)| n.to_ascii_lowercase().ends_with("vbaproject.bin")) {
            return vba(&Cfb::new(b.clone()).ok()?);
        }
        return basic(&parts);
    }
    vba(&Cfb::new(bytes.to_vec()).ok()?)
}

/// Unpacks a stream of a VBA project.
pub(super) fn unpacked(b: &[u8]) -> Option<Vec<u8>> {
    if b.first() != Some(&1) {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut at = 1;
    while at + 2 <= b.len() && out.len() < MAX_TEXT {
        let head = u16::from_le_bytes([b[at], b[at + 1]]);
        let end = (at + usize::from(head & 0x0FFF) + 3).min(b.len());
        at += 2;
        let start = out.len();
        if head & 0x8000 == 0 {
            out.extend(&b[at..end.min(at + 4096)]);
            at = end;
            continue;
        }
        while at < end {
            let flags = b[at];
            at += 1;
            for bit in 0..8 {
                if at >= end {
                    break;
                }
                if flags >> bit & 1 == 0 {
                    out.push(b[at]);
                    at += 1;
                    continue;
                }
                let Some(two) = b.get(at..at + 2) else { return Some(out) };
                at += 2;
                // How many bits say the distance depends on how much of the piece is there.
                let token = u16::from_le_bytes([two[0], two[1]]);
                let have = out.len() - start;
                let bits = (4..12).find(|n| 1usize << n >= have).unwrap_or(12);
                let length = usize::from(token & (0xFFFF >> bits)) + 3;
                let back = usize::from(token >> (16 - bits)) + 1;
                let from = out.len().checked_sub(back)?;
                for k in 0..length {
                    out.push(out[from + k]);
                }
            }
        }
        at = end;
    }
    Some(out)
}

fn table(page: u32) -> &'static encoding_rs::Encoding {
    use encoding_rs as e;
    match page {
        874 => e::WINDOWS_874,
        932 => e::SHIFT_JIS,
        936 => e::GBK,
        949 => e::EUC_KR,
        950 => e::BIG5,
        1250 => e::WINDOWS_1250,
        1251 | 10007 => e::WINDOWS_1251,
        1253 => e::WINDOWS_1253,
        1254 => e::WINDOWS_1254,
        1255 => e::WINDOWS_1255,
        1256 => e::WINDOWS_1256,
        1257 => e::WINDOWS_1257,
        1258 => e::WINDOWS_1258,
        10000 => e::MACINTOSH,
        65001 => e::UTF_8,
        _ => e::WINDOWS_1252,
    }
}

pub(super) fn decoded(b: &[u8], page: u32) -> String {
    table(page).decode_without_bom_handling(b).0.into_owned()
}

/// The bytes of a text in a code page, or the first letter that the page does not have.
pub(super) fn encoded(text: &str, page: u32) -> Result<Vec<u8>, char> {
    let has = |t: &str| {
        let (b, _, bad) = table(page).encode(t);
        (!bad).then(|| b.into_owned())
    };
    has(text).ok_or_else(|| text.chars().find(|c| has(c.encode_utf8(&mut [0; 4])).is_none()).unwrap_or('?'))
}

/// Where the list of the modules is in the file.
pub(super) fn dir_path(file: &Cfb) -> Option<String> {
    Some(file.paths().filter(|p| p.to_ascii_lowercase().ends_with("vba/dir")).min_by_key(|p| p.len())?.to_string())
}

pub(super) fn vba(file: &Cfb) -> Option<Project> {
    let path = dir_path(file)?;
    let folder = &path[..path.len() - 3];
    let dir = unpacked(&file.open_path(&path)?)?;
    let mut project = Project { language: Language::Vba, ..Default::default() };
    let (mut at, mut page) = (0, 1252);
    let mut stream = String::new();
    let mut module: Option<Module> = None;
    let mut offset = 0usize;
    while let Some(h) = dir.get(at..at + 6) {
        let id = u16::from_le_bytes([h[0], h[1]]);
        let mut len = u32::from_le_bytes([h[2], h[3], h[4], h[5]]) as usize;
        // The version has two more bytes than it says.
        if id == 9 {
            len = 6;
        }
        let Some(data) = dir.get(at + 6..(at + 6).saturating_add(len)) else { break };
        at += 6 + len;
        let wide = || String::from_utf16_lossy(&data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
        match id {
            0x03 if len >= 2 => page = u32::from(u16::from_le_bytes([data[0], data[1]])),
            0x04 => {
                project.name = decoded(data, page);
                project.page = page;
            }
            0x19 => module = Some(Module { name: decoded(data, page), ..Default::default() }),
            0x47 => module.iter_mut().for_each(|m| m.name = wide()),
            0x1A => stream = decoded(data, page),
            0x32 => stream = wide(),
            0x31 if len >= 4 => offset = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize,
            0x22 => module.iter_mut().for_each(|m| m.kind = ModuleKind::Class),
            0x2B => {
                if let Some(mut m) = module.take() {
                    let text = file.open_path(&format!("{folder}{stream}")).and_then(|b| unpacked(b.get(offset..)?)).map(|b| decoded(&b, page));
                    project.damaged |= text.is_none();
                    m.text = text.unwrap_or_default().replace("\r\n", "\n");
                    project.modules.push(m);
                }
            }
            _ => {}
        }
    }
    // The list of the project says which classes are pages of the document and which are forms.
    let above = folder.trim_end_matches('/').rsplit_once('/').map_or(String::new(), |p| format!("{}/", p.0));
    if let Some(list) = file.open_path(&format!("{above}PROJECT")) {
        for line in decoded(&list, page).lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let name = v.split('/').next().unwrap_or("").trim_matches('"');
            let kind = match k {
                "Document" => ModuleKind::Document,
                "BaseClass" => ModuleKind::Form,
                "DPB" => {
                    // A project without a password has a short value here.
                    project.locked = v.trim_matches('"').len() > 40;
                    continue;
                }
                _ => continue,
            };
            project.modules.iter_mut().filter(|m| m.name.eq_ignore_ascii_case(name)).for_each(|m| m.kind = kind);
        }
    }
    let forms: Vec<String> = project.modules.iter().filter(|m| m.kind == ModuleKind::Form).map(|m| m.name.clone()).collect();
    project.dialogs = forms.iter().filter_map(|n| dialog::of_vba(file, &above, n, |b| decoded(b, page))).collect();
    (!project.modules.is_empty()).then_some(project)
}

pub(super) fn basic(parts: &Entries) -> Option<Project> {
    let mut project = Project { language: Language::Basic, name: "Standard".into(), ..Default::default() };
    // A library with a password has its modules packed in another part, or as encrypted XML.
    for (path, b) in parts.iter().filter(|(p, _)| p.starts_with("Basic/") && p.ends_with(".xml")) {
        let Some(root) = parse_lenient(b).ok().filter(|r| r.name.ends_with("module")) else { continue };
        let library = path.split('/').nth(1).unwrap_or("Standard").to_string();
        let name = root.attr_local("name").unwrap_or("Module").to_string();
        let kind = match root.attr_local("moduleType") {
            Some("class") => ModuleKind::Class,
            Some("document") => ModuleKind::Document,
            Some("form") => ModuleKind::Form,
            _ => ModuleKind::Code,
        };
        project.modules.push(Module { name, library, kind, text: root.text.replace("\r\n", "\n") });
    }
    // The library says the order of its modules.
    let mut order: Vec<(String, String)> = Vec::new();
    for (path, b) in parts.iter().filter(|(p, _)| p.starts_with("Basic/") && p.ends_with("/script-lb.xml")) {
        let library = path.split('/').nth(1).unwrap_or("Standard");
        let names = parse_lenient(b).map(|r| r.all_local("element").iter().filter_map(|e| e.attr_local("name").map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
        order.extend(names.into_iter().map(|n| (library.to_string(), n)));
    }
    project.modules.sort_by_cached_key(|m| order.iter().position(|o| o.0 == m.library && o.1 == m.name).unwrap_or(usize::MAX));
    for (path, b) in parts.iter().filter(|(p, _)| p.starts_with("Dialogs/") && p.ends_with(".xml")) {
        if let Some(d) = parse_lenient(b).ok().and_then(|r| dialog::of_xml(&r, path.split('/').nth(1).unwrap_or("Standard"))) {
            project.dialogs.push(d);
        }
    }
    // Macros in other languages can only be named.
    project.others = parts.iter().filter(|(p, _)| p.starts_with("Scripts/") && [".py", ".js", ".bsh"].iter().any(|e| p.ends_with(e))).map(|p| p.0.clone()).collect();
    project.locked = parts.iter().any(|(p, _)| p.starts_with("Basic/") && (p.ends_with(".pba") || p.ends_with(".bin")));
    (!project.modules.is_empty() || !project.others.is_empty() || project.locked).then_some(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_of_the_format_unpacks() {
        // From the published format: a text with copies, and one without.
        let b: [u8; 25] = [0x01, 0x16, 0xB0, 0x00, 0x23, 0x61, 0x61, 0x61, 0x62, 0x63, 0x64, 0x65, 0x82, 0x66, 0x00, 0x70, 0x61, 0x67, 0x68, 0x69, 0x6A, 0x01, 0x38, 0x08, 0x61];
        assert!(unpacked(&b).unwrap().starts_with(b"#aaabcdef"));
        assert!(unpacked(b"no").is_none());
    }
}
