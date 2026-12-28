//! Writes the VBA project of an Office file ([MS-OVBA]): an OLE file with the packed text of each module and a list of them.
//!
//! Office keeps a second, translated form of each module beside its text. A new text makes that form wrong, so the file that
//! comes out has only the texts, and Office translates them again when it opens the file. The format describes this.

use super::source::{decoded, dir_path, encoded, unpacked, vba};
use super::store::Refusal;
use super::{Module, ModuleKind, Project};
use crate::legacy::Cfb;
use sha2::{Digest, Sha256};

/// Packs a stream of a VBA project.
pub(super) fn packed(text: &[u8]) -> Vec<u8> {
    let mut out = vec![1];
    for piece in text.chunks(4096) {
        let mut b: Vec<u8> = Vec::with_capacity(piece.len());
        // Where three bytes with the same sum of their values stood last.
        let mut last = vec![usize::MAX; 4096];
        let key = |i: usize| (usize::from(piece[i]) << 8 ^ usize::from(piece[i + 1]) << 4 ^ usize::from(piece[i + 2])) & 0xFFF;
        let mut at = 0;
        while at < piece.len() {
            let flags = b.len();
            b.push(0);
            for bit in 0..8 {
                if at >= piece.len() {
                    break;
                }
                let bits = (4..12).find(|n| 1usize << n >= at).unwrap_or(12);
                let most = (0xFFFFusize >> bits) + 3;
                let same = (at + 2 < piece.len()).then(|| last[key(at)]).filter(|f| *f != usize::MAX).map(|f| (f, piece[at..].iter().zip(&piece[f..]).take(most).take_while(|(a, b)| a == b).count()));
                let step = match same {
                    Some((from, n)) if n >= 3 => {
                        b[flags] |= 1 << bit;
                        let token = ((at - from - 1) << (16 - bits) | (n - 3)) as u16;
                        b.extend(token.to_le_bytes());
                        n
                    }
                    _ => {
                        b.push(piece[at]);
                        1
                    }
                };
                for i in at..(at + step).min(piece.len().saturating_sub(2)) {
                    last[key(i)] = i;
                }
                at += step;
            }
        }
        if b.len() > 4096 {
            // It is shorter without packing. Such a piece always has its full length.
            out.extend(0x3FFFu16.to_le_bytes());
            out.extend(piece);
            out.extend(std::iter::repeat_n(b' ', 4096 - piece.len()));
        } else {
            out.extend((0xB000 | (b.len() - 1) as u16).to_le_bytes());
            out.extend(b);
        }
    }
    out
}

/// One entry of the list: what it is, and its bytes.
type Record = (u16, Vec<u8>);

fn records(b: &[u8]) -> Vec<Record> {
    let (mut at, mut out) = (0, Vec::new());
    while let Some(h) = b.get(at..at + 6) {
        let id = u16::from_le_bytes([h[0], h[1]]);
        // The version has two more bytes than it says.
        let len = if id == 9 { 6 } else { u32::from_le_bytes([h[2], h[3], h[4], h[5]]) as usize };
        let Some(data) = b.get(at + 6..(at + 6).saturating_add(len)) else { break };
        out.push((id, data.to_vec()));
        at += 6 + len;
    }
    out
}

fn put(out: &mut Vec<u8>, (id, data): &Record) {
    out.extend(id.to_le_bytes());
    out.extend((if *id == 9 { 4 } else { data.len() as u32 }).to_le_bytes());
    out.extend(data);
}

fn wide(t: &str) -> Vec<u8> {
    t.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn of_wide(b: &[u8]) -> String {
    String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}

/// The entries of one module.
struct Listed {
    name: String,
    stream: String,
    offset: usize,
    records: Vec<Record>,
}

fn listed(records: Vec<Record>, page: u32) -> Listed {
    let text = |narrow: u16, broad: u16| {
        let find = |id: u16| records.iter().find(|r| r.0 == id).map(|r| &r.1[..]);
        find(broad).map(of_wide).or_else(|| find(narrow).map(|b| decoded(b, page))).unwrap_or_default()
    };
    let offset = records.iter().find(|r| r.0 == 0x31).and_then(|r| r.1.get(..4)).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    Listed { name: text(0x19, 0x47), stream: text(0x1A, 0x32), offset, records }
}

/// The entries of a new module.
fn new_entry(m: &Module, page: u32) -> Result<Vec<Record>, Refusal> {
    let name = encoded(&m.name, page).map_err(Refusal::Letter)?;
    let kind = if m.kind == ModuleKind::Code { 0x21 } else { 0x22 };
    let none = Vec::new;
    Ok(vec![
        (0x19, name.clone()),
        (0x47, wide(&m.name)),
        (0x1A, name),
        (0x32, wide(&m.name)),
        (0x1C, none()),
        (0x48, none()),
        (0x31, vec![0; 4]),
        (0x1E, vec![0; 4]),
        (0x2C, vec![0xFF; 2]),
        (kind, none()),
        (0x2B, none()),
    ])
}

/// Hides a value as the project asks. It is no protection: the number that opens it stands in the same file.
fn hidden(id: &str, seed: u8, data: &[u8]) -> String {
    let key = id.bytes().fold(0u8, u8::wrapping_add);
    let (mut plain, mut one, mut two) = (key, seed ^ key, seed ^ 2);
    let mut out = vec![seed, two, one];
    let fill = std::iter::repeat_n(0u8, usize::from(seed & 6) / 2);
    for v in fill.chain((data.len() as u32).to_le_bytes()).chain(data.iter().copied()) {
        let b = v ^ two.wrapping_add(plain);
        out.push(b);
        (two, one, plain) = (one, b, v);
    }
    out.iter().map(|b| format!("{b:02X}")).collect()
}

/// The text list of a new project.
fn new_list(p: &Project) -> String {
    let h = p.modules.iter().fold(Sha256::new(), |h, m| h.chain_update(&m.name).chain_update([0]).chain_update(&m.text)).finalize();
    let x: String = h.iter().take(16).map(|b| format!("{b:02X}")).collect();
    let id = format!("{{{}-{}-4{}-A{}-{}}}", &x[..8], &x[8..12], &x[13..16], &x[17..20], &x[20..32]);
    let [a, b, c] = [h[16], h[17], h[18]];
    format!(
        "ID=\"{id}\"\r\nName=\"{}\"\r\nHelpContextID=\"0\"\r\nVersionCompatible32=\"393222000\"\r\nCMG=\"{}\"\r\nDPB=\"{}\"\r\nGC=\"{}\"\r\n\r\n[Host Extender Info]\r\n&H00000001={{3832D640-CF90-11CF-8E43-00A0C911005A}};VBE;&H00000000\r\n\r\n[Workspace]\r\n",
        p.name,
        hidden(&id, a, &[0; 4]),
        hidden(&id, b, &[0]),
        hidden(&id, c, &[0xFF])
    )
}

/// The text list with the modules that are there now.
fn with_modules(list: &str, before: &[Listed], p: &Project) -> String {
    let has = |n: &str| p.modules.iter().any(|m| m.name.eq_ignore_ascii_case(n));
    let gone = |n: &str| !has(n) && before.iter().any(|l| l.name.eq_ignore_ascii_case(n));
    let of = |l: &str| {
        let (k, v) = l.split_once('=')?;
        match k {
            "Module" | "Class" | "BaseClass" | "Document" => Some(v.split('/').next().unwrap_or("").to_string()),
            _ => None,
        }
    };
    let mut work = false;
    let mut out: Vec<String> = Vec::new();
    for l in list.lines() {
        work |= l.starts_with("[Workspace]");
        let name = if work { l.split_once('=').map(|x| x.0.to_string()) } else { of(l) };
        if !name.is_some_and(|n| gone(&n)) {
            out.push(l.to_string());
        }
    }
    let new = p.modules.iter().filter(|m| !before.iter().any(|l| l.name.eq_ignore_ascii_case(&m.name))).map(|m| match m.kind {
        ModuleKind::Document => format!("Document={}/&H00000000", m.name),
        ModuleKind::Code => format!("Module={}", m.name),
        _ => format!("Class={}", m.name),
    });
    let at = out.iter().rposition(|l| of(l).is_some()).map_or(1.min(out.len()), |i| i + 1);
    out.splice(at..at, new);
    out.join("\r\n") + "\r\n"
}

/// The code page of a new project: the first one that has all letters.
fn page_for(p: &Project) -> u32 {
    let all: String = p.modules.iter().map(|m| m.text.as_str()).collect();
    [1252, 1250, 1251, 1253, 1254, 1255, 1256, 1257, 1258, 874, 932, 936, 949, 950].into_iter().find(|n| encoded(&all, *n).is_ok()).unwrap_or(1252)
}

/// The OLE file with the macros of `p`. `old`: the file that has the project now (an Office file of the old kind, or the
/// part of a new one). The dialogs, the references and all that a project has beside its modules stay.
pub(super) fn build(old: Option<&Cfb>, p: &Project) -> Result<Vec<u8>, Refusal> {
    let at = old.and_then(|f| Some((f, dir_path(f)?)));
    let mut streams: Vec<(String, Vec<u8>)> = Vec::new();
    let (mut head, mut before, mut list) = (Vec::new(), Vec::new(), None);
    let mut texts = Vec::new();
    let page;
    if let Some((f, path)) = &at {
        let folder = &path[..path.len() - 3];
        let above = folder.trim_end_matches('/').rsplit_once('/').map_or(0, |x| x.0.len() + 1);
        let dir = f.open_path(path).and_then(|b| unpacked(&b)).ok_or(Refusal::Damaged)?;
        let mut all = records(&dir);
        page = all.iter().find(|r| r.0 == 3).and_then(|r| r.1.get(..2)).map_or(1252, |b| u32::from(u16::from_le_bytes([b[0], b[1]])));
        let modules = all.iter().position(|r| r.0 == 0x0F).ok_or(Refusal::Damaged)?;
        let rest = all.split_off(modules);
        head = all;
        let mut one = Vec::new();
        for r in rest.into_iter().skip_while(|r| r.0 != 0x19) {
            let end = r.0 == 0x2B;
            one.push(r);
            if end {
                before.push(listed(std::mem::take(&mut one), page));
            }
        }
        texts = vba(f).ok_or(Refusal::Damaged)?.modules;
        for path in f.paths().filter(|x| x.len() > above && x.is_char_boundary(above) && x[..above].eq_ignore_ascii_case(&folder[..above])) {
            let name = &path[above..];
            let low = name.to_ascii_lowercase();
            if low == "project" || low == "projectwm" {
                if low == "project" {
                    list = f.open_path(path).map(|b| decoded(&b, page));
                }
                continue;
            }
            if let Some(n) = low.strip_prefix("vba/") {
                if n == "dir" || n == "_vba_project" || n.starts_with("__srp_") || before.iter().any(|l| l.stream.eq_ignore_ascii_case(&name[4..])) {
                    continue;
                }
            }
            // The parts of a dialog go with it.
            let owner = name.split('/').next().unwrap_or("");
            let gone = name.contains('/') && before.iter().any(|l| l.name.eq_ignore_ascii_case(owner)) && !p.modules.iter().any(|m| m.name.eq_ignore_ascii_case(owner));
            if !gone {
                streams.push((name.to_string(), f.open_path(path).ok_or(Refusal::Damaged)?));
            }
        }
    } else {
        page = page_for(p);
        let name = encoded(&p.name, page).map_err(Refusal::Letter)?;
        head.extend([
            (1, vec![1, 0, 0, 0]),
            (2, vec![9, 4, 0, 0]),
            (0x14, vec![9, 4, 0, 0]),
            (3, (page as u16).to_le_bytes().to_vec()),
            (4, name),
            (5, vec![]),
            (0x40, vec![]),
            (6, vec![]),
            (0x3D, vec![]),
            (7, vec![0; 4]),
            (8, vec![0; 4]),
            (9, vec![1, 0, 0, 0, 1, 0]),
            (0x0C, vec![]),
            (0x3C, vec![]),
        ]);
    }

    let mut dir = Vec::new();
    head.iter().for_each(|r| put(&mut dir, r));
    put(&mut dir, &(0x0F, (p.modules.len() as u16).to_le_bytes().to_vec()));
    put(&mut dir, &(0x13, vec![0xFF; 2]));
    let mut names = Vec::new();
    for m in &p.modules {
        let was = before.iter().find(|l| l.name.eq_ignore_ascii_case(&m.name));
        let (stream, entry) = match was {
            Some(l) => (l.stream.clone(), l.records.iter().map(|r| if r.0 == 0x31 { (0x31, vec![0; 4]) } else { r.clone() }).collect()),
            None => (m.name.clone(), new_entry(m, page)?),
        };
        // A text that nobody changed goes back byte by byte.
        let same = was.filter(|l| texts.iter().any(|t| t.name == l.name && t.text == m.text)).and_then(|l| {
            let (f, path) = at.as_ref()?;
            Some(f.open_path(&format!("{}{}", &path[..path.len() - 3], l.stream))?.get(l.offset..)?.to_vec())
        });
        let bytes = match same.filter(|b| b.first() == Some(&1)) {
            Some(b) => b,
            None => packed(&encoded(&m.text.replace("\r\n", "\n").replace('\n', "\r\n"), page).map_err(Refusal::Letter)?),
        };
        entry.iter().for_each(|r| put(&mut dir, r));
        streams.push((format!("VBA/{stream}"), bytes));
        names.extend(encoded(&m.name, page).map_err(Refusal::Letter)?);
        names.push(0);
        names.extend(wide(&m.name));
        names.extend([0, 0]);
    }
    put(&mut dir, &(0x10, vec![]));
    names.extend([0, 0]);
    let list = with_modules(&list.unwrap_or_else(|| new_list(p)), &before, p);
    streams.push(("VBA/dir".into(), packed(&dir)));
    // Only the head: it says that there is no translated form.
    streams.push(("VBA/_VBA_PROJECT".into(), vec![0xCC, 0x61, 0xFF, 0xFF, 0, 0, 0]));
    streams.push(("PROJECT".into(), encoded(&list, page).map_err(Refusal::Letter)?));
    streams.push(("PROJECTwm".into(), names));
    Ok(crate::office_crypto::compound(&streams))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_packs_and_unpacks() {
        let mixed: Vec<u8> = (0..20_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 21) as u8).collect();
        let words = "Sub Main()\r\n    MsgBox \"Hello\"\r\nEnd Sub\r\n".repeat(400);
        for t in [&b""[..], b"a", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", words.as_bytes(), &mixed[..16_384]] {
            assert_eq!(unpacked(&packed(t)).unwrap(), t);
        }
        assert!(packed(words.as_bytes()).len() * 4 < words.len());
    }

    #[test]
    fn hidden_values_are_as_office_writes_them() {
        // The value opens again with the steps of the format, backwards.
        let id = "{A4C68239-17BC-418B-92D1-AC0AFFBDFA7A}";
        for (seed, data) in [(0u8, &[0u8; 4][..]), (0x7D, &[0]), (0xFE, &[0xFF])] {
            let h = hidden(id, seed, data);
            let b: Vec<u8> = (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect();
            let key = b[0] ^ b[2];
            assert_eq!((b[0] ^ b[1], key), (2, id.bytes().fold(0u8, u8::wrapping_add)));
            let (mut plain, mut one, mut two, mut out) = (key, b[2], b[1], Vec::new());
            for v in &b[3..] {
                plain = v ^ two.wrapping_add(plain);
                (two, one) = (one, *v);
                out.push(plain);
            }
            let skip = usize::from(seed & 6) / 2;
            assert_eq!(&out[skip + 4..], data);
        }
    }
}
