//! What a save takes over from the first file: its title, author, dates and other properties, and what it cannot take over.

use super::lex::{Lex, Tok};
use crate::doc::codepage;
use std::fmt::Write as _;

/// The property group (`\info`) of a file, with its letters written as numbers: the saved file has another code page.
fn info(src: &[u8]) -> Option<String> {
    let (mut depth, mut page, mut first) = (0usize, 1252, false);
    // The depth of the group, once it has begun.
    let mut inside: Option<usize> = None;
    let mut out = String::new();
    let mut lead = None;
    for t in Lex::new(src).take(2_000_000) {
        let start = std::mem::replace(&mut first, t == Tok::Open);
        match t {
            Tok::Open => depth += 1,
            Tok::Close => {
                if inside == Some(depth) {
                    out.push('}');
                    return Some(out);
                }
                depth = depth.checked_sub(1)?;
            }
            Tok::Word("ansicpg", Some(n)) if n > 0 => page = n as u32,
            Tok::Word("info", _) if start && depth == 2 => {
                inside = Some(depth);
                out.push_str("{\\info ");
                continue;
            }
            // The properties stand before the text.
            Tok::Word("par" | "sect" | "cell", _) if depth < 3 && inside.is_none() => return None,
            _ => {}
        }
        if inside.is_none() {
            continue;
        }
        let mut put = |b: u8, out: &mut String| {
            let c = match lead.take() {
                Some(l) => codepage::decode2(page, l, b).unwrap_or('\u{FFFD}'),
                None if codepage::is_lead(page, b) => return lead = Some(b),
                None => codepage::decode(page, b).unwrap_or_else(|| super::cp1252(b)),
            };
            if c.is_ascii() && !c.is_ascii_control() {
                out.push(c);
            } else {
                for u in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{}?", *u as i16);
                }
            }
        };
        match t {
            Tok::Open => out.push('{'),
            Tok::Close => out.push('}'),
            Tok::Word(w, n) => {
                let _ = write!(out, "\\{w}{} ", n.map_or(String::new(), |n| n.to_string()));
            }
            Tok::Sign(b'\n' | b'\'') | Tok::Bin(_) => {}
            Tok::Sign(c) => {
                out.push('\\');
                out.push(c as char);
            }
            Tok::Hex(b) => put(b, &mut out),
            Tok::Text(b) => b.iter().for_each(|b| put(*b, &mut out)),
        }
    }
    None
}

/// Puts the properties of the first file into the saved one.
pub fn keep_info(original: &[u8], saved: Vec<u8>) -> Vec<u8> {
    const AT: &[u8] = b"\\viewkind4";
    let (Some(info), Some(at)) = (info(original), saved.windows(AT.len()).position(|w| w == AT)) else { return saved };
    let mut out = saved;
    out.splice(at..at, info.into_bytes());
    out
}

/// What the first file has more of than the saved one, by the names of the save report.
pub fn lost(original: &[u8], saved: &[u8]) -> Vec<(&'static str, u32, u32)> {
    let count = |b: &[u8]| {
        let mut n = [0u32; 2];
        for t in Lex::new(b) {
            match t {
                Tok::Word("objdata", _) => n[0] += 1,
                Tok::Word("formfield", _) => n[1] += 1,
                _ => {}
            }
        }
        n
    };
    let (a, b) = (count(original), count(saved));
    ["embedded_objects", "form_controls"].into_iter().enumerate().filter(|(k, _)| b[*k] < a[*k]).map(|(k, id)| (id, a[k], b[k])).collect()
}
