//! Remaining shared-core logic ported from Kotlin (see docs/RUST_MIGRATION.md, "core_more pass").
//!
//! Everything here is a faithful port of a Kotlin function that used to live in
//! `shared/.../core/PlatformLogic.kt`, `office/Docx.kt`, `office/DocxPart2.kt`, `office/Xlsx.kt` or
//! `office/Pptx.kt`/`PptxPart2.kt`. The Kotlin API is unchanged and delegates here through
//! `rust/ffi/src/core_more.rs`; the Kotlin tests are the parity tests. Where a Kotlin function
//! manipulated observable model state (Compose snapshot lists/maps), only its decision /
//! transformation part lives here and the Kotlin side applies the result to the model.
//!
//! Offsets into paragraph text are UTF-16 code units, as in Kotlin/Java strings and the editor's
//! selections. A boundary that would split a surrogate pair snaps to the whole character (a Rust
//! `String` cannot hold a lone surrogate); every other behaviour matches, including quirks.
//! Case-insensitive *regex* matching folds ASCII only, as Java's `Pattern.CASE_INSENSITIVE`
//! (Kotlin `RegexOption.IGNORE_CASE`) does; `String.contains(ignoreCase)` folds per character
//! with the simple Unicode case mappings, as Kotlin does.

use crate::doc::{endnotes, lists, notes, PStyle, Run};
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------- Java/Kotlin text helpers

/// Java `Character.isWhitespace` (Kotlin `Char.isWhitespace`, `String.trim`).
pub fn java_ws(c: char) -> bool {
    matches!(c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' | ' '
        | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{205F}' | '\u{3000}')
}

pub fn trim_java(s: &str) -> &str {
    s.trim_matches(java_ws)
}
pub fn trim_start_java(s: &str) -> &str {
    s.trim_start_matches(java_ws)
}
pub fn trim_end_java(s: &str) -> &str {
    s.trim_end_matches(java_ws)
}
pub fn is_blank(s: &str) -> bool {
    s.chars().all(java_ws)
}

/// The simple (single-character) lowercase mapping, as Java `Character.toLowerCase`:
/// characters whose full mapping is longer (İ, ß upper, ligatures) keep themselves.
pub fn simple_lower(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}
pub fn simple_upper(c: char) -> char {
    let mut it = c.to_uppercase();
    match (it.next(), it.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// Kotlin `String.equals(other, ignoreCase = true)`: per character, simple case mappings.
pub fn eq_ignore_case(a: &str, b: &str) -> bool {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if x != y && simple_upper(x) != simple_upper(y) && simple_lower(x) != simple_lower(y) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// Kotlin `String.contains(other, ignoreCase = true)`.
pub fn contains_ignore_case(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h: Vec<char> = hay.chars().collect();
    let n: Vec<char> = needle.chars().collect();
    if n.len() > h.len() {
        return false;
    }
    (0..=h.len() - n.len()).any(|at| {
        n.iter().enumerate().all(|(k, &y)| {
            let x = h[at + k];
            x == y || simple_upper(x) == simple_upper(y) || simple_lower(x) == simple_lower(y)
        })
    })
}

pub fn utf16_len(s: &str) -> i32 {
    s.chars().map(|c| c.len_utf16() as i32).sum()
}

/// `s[from..to]` with UTF-16 unit offsets, clamped; a boundary inside a surrogate pair snaps
/// outward to the whole character (see the module note).
pub fn slice_utf16(s: &str, from: i32, to: i32) -> String {
    let mut out = String::new();
    let mut at = 0i32;
    for c in s.chars() {
        let w = c.len_utf16() as i32;
        if at + w > from && at < to {
            out.push(c);
        }
        at += w;
    }
    out
}

/// Java `Double.parseDouble` as Kotlin `String.toDoubleOrNull` exposes it (no trimming here;
/// callers trim as the Kotlin code did). Accepts the `f`/`d` suffix and hex floats Java accepts.
pub fn java_double(s: &str) -> Option<f64> {
    let t = trim_java(s);
    // parseDouble itself trims; toDoubleOrNull goes through it, so surrounding space is fine.
    match t {
        "NaN" | "+NaN" | "-NaN" => return Some(f64::NAN),
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let body = t.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(t);
    if let Some(v) = hex_float(body) {
        return Some(v);
    }
    // Rust's parser is stricter than Java's about a bare "." or sign; both reject those.
    // Java also rejects underscores and a missing exponent digit, as does Rust.
    if body.is_empty() || body.contains('_') {
        return None;
    }
    body.parse::<f64>().ok()
}

fn hex_float(s: &str) -> Option<f64> {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };
    let rest = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"))?;
    let (mant, exp) = rest.split_once(['p', 'P'])?;
    let exp: i32 = exp.parse().ok()?;
    let (int, frac) = match mant.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mant, ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut v = 0.0f64;
    for c in int.chars() {
        v = v * 16.0 + c.to_digit(16)? as f64;
    }
    let mut place = 1.0 / 16.0;
    for c in frac.chars() {
        v += c.to_digit(16)? as f64 * place;
        place /= 16.0;
    }
    Some(sign * v * 2f64.powi(exp))
}

/// Kotlin `Char.isLetter` / `isLetterOrDigit` on a BMP character (a surrogate unit is neither,
/// so characters outside the BMP answer false here, as the Kotlin `Char` versions did).
fn is_letter(c: char) -> bool {
    (c as u32) <= 0xFFFF && c.is_alphabetic() && !c.is_numeric()
}
fn is_letter_or_digit(c: char) -> bool {
    is_letter(c) || ((c as u32) <= 0xFFFF && c.is_numeric())
}

// ---------------------------------------------------------------- PlatformLogic

/// `ZipFiles.dedupeName`: [name] made unique against [taken] (the lowercase names already used),
/// case-insensitively ("a.txt" -> "a (1).txt"). The caller adds the result's lowercase to its set.
pub fn dedupe_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == &name.to_lowercase()) {
        return name.to_string();
    }
    let dot = name.rfind('.').map(|i| i as i32).unwrap_or(-1);
    // Kotlin compares the UTF-16 index with 0; a dot after a surrogate pair is still > 0.
    let (base, ext) = if dot > 0 {
        (&name[..dot as usize], &name[dot as usize..])
    } else {
        (name, "")
    };
    let mut i = 1;
    loop {
        let cand = format!("{base} ({i}){ext}");
        if !taken.iter().any(|t| t == &cand.to_lowercase()) {
            return cand;
        }
        i += 1;
    }
}

/// `PageChars.text`: the code points in [from]..=[to] (clamped to the page), trimmed.
pub fn page_chars_text(cps: &[i32], from: i32, to: i32) -> String {
    let mut s = String::new();
    let end = cps.len().min((i64::from(to) + 1).max(0) as usize);
    s.extend(cps.get(from.max(0) as usize..end).unwrap_or(&[]).iter().filter_map(|&c| char::from_u32(c as u32)));
    trim_java(&s).to_string()
}

// ---------------------------------------------------------------- Runs (Docx.kt)

pub fn runs_plain(l: &[Run]) -> String {
    crate::doc::runs::plain(l)
}
pub fn runs_norm(l: Vec<Run>) -> Vec<Run> {
    crate::doc::runs::norm(l)
}
pub fn runs_resolve(l: &[Run], accept: bool) -> Vec<Run> {
    crate::doc::runs::resolve(l, accept)
}

pub fn runs_slice(l: &[Run], from: i32, to: i32) -> Vec<Run> {
    let mut out = Vec::new();
    let mut o = 0i32;
    for r in l {
        let len = utf16_len(&r.text);
        let s = from.max(o);
        let e = to.min(o + len);
        if s < e {
            out.push(Run { text: slice_utf16(&r.text, s - o, e - o), ..r.clone() });
        }
        o += len;
    }
    out
}

pub fn runs_format_at(l: &[Run], pos: i32) -> Run {
    let mut o = 0i32;
    let mut last = Run::plain("");
    for r in l {
        let len = utf16_len(&r.text);
        if pos <= o + len && pos > o {
            return r.clone();
        }
        if pos == o && o == 0 {
            return r.clone();
        }
        o += len;
        last = r.clone();
    }
    last
}

fn common_affixes(old: &str, new: &str) -> (i32, i32) {
    let a: Vec<u16> = old.encode_utf16().collect();
    let b: Vec<u16> = new.encode_utf16().collect();
    let mut p = 0usize;
    while p < a.len() && p < b.len() && a[p] == b[p] {
        p += 1;
    }
    let mut s = 0usize;
    while s < a.len() - p && s < b.len() - p && a[a.len() - 1 - s] == b[b.len() - 1 - s] {
        s += 1;
    }
    (p as i32, s as i32)
}

fn edit_base_of(runs: &[Run], pending: &Option<Run>, p: i32, replacing: bool) -> Run {
    if let Some(pending) = pending {
        return pending.clone();
    }
    if replacing {
        runs_format_at(runs, p + 1)
    } else if p > 0 {
        runs_format_at(runs, p)
    } else {
        runs.first().cloned().unwrap_or_else(|| Run::plain(""))
    }
}

/// `edit_base_of`, without the small letters of Japanese text and the like when the new text stands beside them and not among them.
fn edit_base(runs: &[Run], pending: &Option<Run>, pos: i32, replacing: bool) -> Run {
    let mut base = edit_base_of(runs, pending, pos, replacing);
    if !replacing && base.marks.is_some() && runs_slice(runs, pos, pos + 1).first().is_none_or(|n| n.marks != base.marks) {
        base.marks = None;
    }
    base
}

/// `Runs.edit`: applies a text change while keeping formatting (diff by common prefix/suffix).
pub fn runs_edit(runs: &[Run], new: &str, pending: Option<Run>) -> Vec<Run> {
    let old = runs_plain(runs);
    if old == new {
        return runs.to_vec();
    }
    let (p, s) = common_affixes(&old, new);
    let ins = slice_utf16(new, p, utf16_len(new) - s);
    let before = runs_slice(runs, 0, p);
    let after = runs_slice(runs, utf16_len(&old) - s, utf16_len(&old));
    let replacing = utf16_len(&old) - s - p > 0;
    let base = edit_base(runs, &pending, p, replacing);
    let mut out = before;
    if !ins.is_empty() {
        out.push(Run { text: ins, rev: if base.rev == 2 { 0 } else { base.rev }, ..base });
    }
    out.extend(after);
    runs_norm(out)
}

/// `Runs.editTracked`: the same change with Track Changes on; returns the runs and the cursor.
pub fn runs_edit_tracked(runs: &[Run], new: &str, pending: Option<Run>, sel_end: i32) -> (Vec<Run>, i32) {
    let old = runs_plain(runs);
    if old == new {
        return (runs.to_vec(), sel_end);
    }
    let (p, s) = common_affixes(&old, new);
    let ins = slice_utf16(new, p, utf16_len(new) - s);
    let b = utf16_len(&old) - s;
    let kept: Vec<Run> = runs_slice(runs, p, b)
        .into_iter()
        .filter(|r| r.rev != 1)
        .map(|r| Run { rev: 2, ..r })
        .collect();
    let base = edit_base(runs, &pending, p, b > p);
    let mut out = runs_slice(runs, 0, p);
    out.extend(kept.iter().cloned());
    if !ins.is_empty() {
        out.push(Run { text: ins.clone(), rev: 1, ..base });
    }
    out.extend(runs_slice(runs, b, utf16_len(&old)));
    let kept_len: i32 = kept.iter().map(|r| utf16_len(&r.text)).sum();
    let cursor = if ins.is_empty() && sel_end == b && b > p {
        p
    } else {
        p + kept_len + utf16_len(&ins)
    };
    (runs_norm(out), cursor)
}

fn run_has(r: &Run, attr: i32) -> bool {
    match attr {
        0 => r.b,
        1 => r.i,
        _ => r.u,
    }
}
fn run_with(r: &Run, attr: i32, v: bool) -> Run {
    let mut r = r.clone();
    match attr {
        0 => r.b = v,
        1 => r.i = v,
        _ => r.u = v,
    }
    r
}

/// Whether the text from `from` to `to` is bold (0), italic (1) or underlined (2). `style`: what the style of the paragraph gives by
/// itself, [Run::NOT_BOLD] and [Run::NOT_ITALIC].
pub fn runs_all_have(runs: &[Run], from: i32, to: i32, attr: i32, style: u8) -> bool {
    let sl = runs_slice(runs, from, to);
    !sl.is_empty() && sl.iter().all(|r| run_has_in(r, attr, style))
}

/// Whether a run has a format in a paragraph whose style gives `style`.
pub fn run_has_in(r: &Run, attr: i32, style: u8) -> bool {
    run_has(r, attr) || (0..=1).contains(&attr) && style & !r.off & 1 << attr != 0
}

/// A run with or without a format, in a paragraph whose style gives `style`.
pub fn run_with_in(r: &Run, attr: i32, on: bool, style: u8) -> Run {
    let bit = if (0..=1).contains(&attr) { style & 1 << attr } else { 0 };
    let mut r = run_with(r, attr, on && bit == 0);
    r.off = if on { r.off & !bit } else { r.off | bit };
    r
}

/// Switches bold (0), italic (1) or underline (2) for the text from `from` to `to`.
pub fn runs_toggle(runs: &[Run], from: i32, to: i32, attr: i32, style: u8) -> Vec<Run> {
    let on = !runs_all_have(runs, from, to, attr, style);
    let len = utf16_len(&runs_plain(runs));
    let mut out = runs_slice(runs, 0, from);
    out.extend(runs_slice(runs, from, to).iter().map(|r| run_with_in(r, attr, on, style)));
    out.extend(runs_slice(runs, to, len));
    runs_norm(out)
}

// ---------------------------------------------------------------- Find / replace (literal)

/// One literal match: paragraph index and UTF-16 [start, end) offsets in its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindHit {
    pub para: i32,
    pub start: i32,
    pub end: i32,
}

fn word_char(c: char) -> bool {
    // \p{L}\p{M}\p{N}_ , approximated with the alphanumeric + combining-mark sets the
    // earlier ports use (logic.rs `is_mark` is private; the common marks are covered here).
    c == '_' || c.is_alphanumeric() || matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F
        | 0x0900..=0x0902 | 0x093A | 0x093C | 0x0941..=0x0948 | 0x094D | 0x0951..=0x0957
        | 0x0962..=0x0963 | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x3099..=0x309A
        | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F)
}

/// Literal matches of [find] in [text] as UTF-16 (start, end) pairs, left to right,
/// non-overlapping — what `Find.regex(...).findAll(text)` returned. Case folding is the
/// regex one (ASCII only); whole words means no letter, digit, mark or underscore touches it.
pub fn find_in_text(text: &str, find: &str, match_case: bool, whole_words: bool) -> Vec<(i32, i32)> {
    if find.is_empty() {
        return Vec::new();
    }
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = find.chars().collect();
    if f.len() > t.len() {
        return Vec::new();
    }
    let eq = |x: char, y: char| x == y || (!match_case && x.eq_ignore_ascii_case(&y));
    let mut out = Vec::new();
    let mut at = 0usize;
    // The UTF-16 position of t[at], kept as `at` moves: summing t[..at] at each match made many matches quadratic.
    let mut at16: i32 = 0;
    let len: i32 = f.iter().map(|c| c.len_utf16() as i32).sum();
    while at + f.len() <= t.len() {
        if (0..f.len()).all(|k| eq(t[at + k], f[k]))
            && (!whole_words
                || ((at == 0 || !word_char(t[at - 1]))
                    && (at + f.len() >= t.len() || !word_char(t[at + f.len()]))))
        {
            out.push((at16, at16 + len));
            at += f.len();
            at16 += len;
        } else {
            at16 += t[at].len_utf16() as i32;
            at += 1;
        }
    }
    out
}

/// `DocModel.matches`: every match in document order, stopping at [limit].
pub fn find_matches(texts: &[String], find: &str, match_case: bool, whole_words: bool, limit: i64) -> Vec<FindHit> {
    let mut out = Vec::new();
    for (i, text) in texts.iter().enumerate() {
        for (start, end) in find_in_text(text, find, match_case, whole_words) {
            if out.len() as i64 >= limit {
                return out;
            }
            out.push(FindHit { para: i as i32, start, end });
        }
    }
    out
}

/// Literal replace in each text (the replacement is literal, as `quoteReplacement` made it).
/// Returns the new texts and how many matches were replaced in all.
pub fn find_replace_texts(
    texts: &[String],
    find: &str,
    replacement: &str,
    match_case: bool,
    whole_words: bool,
) -> (Vec<String>, i32) {
    let mut count = 0i32;
    let out = texts
        .iter()
        .map(|text| {
            let hits = find_in_text(text, find, match_case, whole_words);
            if hits.is_empty() {
                return text.clone();
            }
            count += hits.len() as i32;
            let mut s = String::new();
            let mut at = 0i32;
            for (start, end) in hits {
                s.push_str(&slice_utf16(text, at, start));
                s.push_str(replacement);
                at = end;
            }
            s.push_str(&slice_utf16(text, at, utf16_len(text)));
            s
        })
        .collect();
    (out, count)
}

// ---------------------------------------------------------------- TextCase (Docx.kt)

/// Word's Change Case; [mode] is the Kotlin enum ordinal (0 sentence, 1 lower, 2 upper,
/// 3 title, 4 toggle). Every mode keeps the text's length in UTF-16 units.
pub fn text_case_apply(t: &str, mode: i32) -> String {
    // Kotlin cases Char by Char (UTF-16 units): a character outside the BMP is untouched.
    let lower = |c: char| if (c as u32) <= 0xFFFF { simple_lower(c) } else { c };
    let upper = |c: char| if (c as u32) <= 0xFFFF { simple_upper(c) } else { c };
    match mode {
        1 => t.chars().map(lower).collect(),
        2 => t.chars().map(upper).collect(),
        4 => t
            .chars()
            .map(|c| if (c as u32) <= 0xFFFF && c.is_uppercase() { lower(c) } else { upper(c) })
            .collect(),
        3 => {
            let mut start = true;
            let mut out = String::new();
            for c in t.chars() {
                out.push(if start { upper(c) } else { lower(c) });
                start = !is_letter_or_digit(c) && c != '\'' && c != '’';
            }
            out
        }
        _ => {
            let mut start = true;
            let mut out = String::new();
            for c in t.chars() {
                out.push(if start && is_letter(c) {
                    upper(c)
                } else if is_letter(c) {
                    lower(c)
                } else {
                    c
                });
                if is_letter(c) {
                    start = false;
                }
                if matches!(c, '.' | '!' | '?' | '\n' | '।') {
                    start = true;
                }
            }
            out
        }
    }
}

/// `TextCase.change`: changes the case of [from]..[to] in [runs]; each character keeps its format.
pub fn text_case_change(runs: &[Run], from: i32, to: i32, mode: i32) -> Vec<Run> {
    let text = runs_plain(runs);
    let a = from.clamp(0, utf16_len(&text));
    let b = to.clamp(a, utf16_len(&text));
    let cased = slice_utf16(&text_case_apply(&slice_utf16(&text, 0, b), mode), a, b);
    let mut o = 0i32;
    let mut out = Vec::new();
    for r in runs {
        let len = utf16_len(&r.text);
        let s = a.max(o);
        let e = b.min(o + len);
        if s < e {
            let text = format!(
                "{}{}{}",
                slice_utf16(&r.text, 0, s - o),
                slice_utf16(&cased, s - a, e - a),
                slice_utf16(&r.text, e - o, len)
            );
            out.push(Run { text, ..r.clone() });
        } else {
            out.push(r.clone());
        }
        o += len;
    }
    runs_norm(out)
}

/// `TextCase.wordAt`: the word around [pos] as [start, end) UTF-16 offsets.
pub fn text_case_word_at(text: &str, pos: i32) -> Vec<i32> {
    let chars: Vec<char> = text.chars().collect();
    let mut starts = Vec::with_capacity(chars.len() + 1);
    let mut at = 0i32;
    for c in &chars {
        starts.push(at);
        at += c.len_utf16() as i32;
    }
    starts.push(at);
    let p = pos.clamp(0, at);
    // Character index of the first character starting at or after p.
    let mut a = starts.iter().position(|&s| s >= p).unwrap_or(chars.len());
    let mut b = a;
    while a > 0 && is_letter_or_digit(chars[a - 1]) {
        a -= 1;
    }
    while b < chars.len() && is_letter_or_digit(chars[b]) {
        b += 1;
    }
    vec![starts[a], starts[b]]
}

// ---------------------------------------------------------------- DocLists / Notes / bookmarks

pub fn doc_list_bullet(level: i32) -> String {
    lists::bullet(level).to_string()
}
pub fn doc_list_number(level: i32, n: i32) -> String {
    lists::number(level, n)
}
pub fn doc_list_alpha(n: i32) -> String {
    lists::alpha(n)
}
pub fn doc_list_roman(n: i32) -> String {
    lists::roman(n)
}
/// `DocLists.label` for a paragraph of style ordinal [style] at [level], numbered [n].
pub fn doc_list_label(style: i32, level: i32, n: i32) -> String {
    match PStyle::from_index(style.clamp(0, 12) as u8) {
        PStyle::Bullet => doc_list_bullet(level),
        PStyle::Number => doc_list_number(level, n),
        _ => String::new(),
    }
}
/// `DocLists.numbers`: the number of each paragraph (0 for paragraphs that are not numbered).
pub fn doc_list_numbers(styles: &[i32], levels: &[i32], blocks: &[bool]) -> Vec<i32> {
    doc_list_numbers_from(styles, levels, blocks, &[])
}

/// [doc_list_numbers] where an item with a start number above 0 in [starts] begins its list at that number.
pub fn doc_list_numbers_from(styles: &[i32], levels: &[i32], blocks: &[bool], starts: &[i32]) -> Vec<i32> {
    let mut out = vec![0i32; styles.len()];
    let mut counters = [0i32; (lists::MAX + 1) as usize];
    for i in 0..styles.len() {
        let style = PStyle::from_index(styles[i].clamp(0, 12) as u8);
        let is_list = !blocks.get(i).copied().unwrap_or(false)
            && matches!(style, PStyle::Bullet | PStyle::Number);
        if !is_list {
            counters = [0; (lists::MAX + 1) as usize];
            continue;
        }
        let l = levels.get(i).copied().unwrap_or(0).clamp(0, lists::MAX) as usize;
        for c in counters.iter_mut().skip(l + 1) {
            *c = 0;
        }
        if style == PStyle::Number {
            match starts.get(i).copied().filter(|&n| n > 0) {
                Some(n) => counters[l] = n,
                None => counters[l] += 1,
            }
            out[i] = counters[l];
        } else {
            counters[l] = 0;
        }
    }
    out
}

pub fn notes_sup(n: i32) -> String {
    // Kotlin: n.toString() digits mapped; a negative n maps '-' through SUP[-3] and throws.
    // Footnote numbers are positive; keep the positive behaviour and pass others through.
    if n < 0 {
        return n.to_string();
    }
    notes::sup(n as usize)
}
pub fn notes_number(mark: &str) -> i32 {
    notes::number(mark) as i32
}
/// `Notes.tabParts`: the left, centre and right parts of a header or footer line.
pub fn notes_tab_parts(line: &str) -> Vec<String> {
    notes::tab_parts(line).to_vec()
}
pub fn notes_fields(text: &str, page: i32, pages: i32) -> String {
    text.replace(notes::PAGE, &page.to_string())
        .replace(notes::PAGES, &pages.to_string())
}
/// `Notes.split`: plain pieces and footnote marks of notes 1..=[count] as (text, note) pairs.
pub fn notes_split(text: &str, count: i32) -> Vec<(String, i32)> {
    if count <= 0 {
        // Kotlin only special-cases 0; a negative count matches no mark and returns the same.
        return vec![(text.to_string(), 0)];
    }
    notes::split(text, count as usize)
        .into_iter()
        .map(|(t, n)| (t, n as i32))
        .collect()
}

/// The cleaned bookmark name of `DocModel.setBookmark`: Word's names are letters, digits and
/// underscore, no spaces, at most 40 characters, not starting with a digit.
pub fn bookmark_clean(name: &str) -> String {
    let cleaned: String = trim_java(name)
        .encode_utf16()
        .map(|u| {
            let c = u as u8 as char;
            if u < 128 && (c.is_ascii_alphanumeric() || c == '_') { c } else { '_' }
        })
        .collect();
    let clean: String = cleaned.chars().take(40).collect();
    let clean = if clean.is_empty() { "Bookmark".to_string() } else { clean };
    if clean.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("_{clean}")
    } else {
        clean
    }
}

// ---------------------------------------------------------------- TableData (Docx.kt)

/// `TableData.fractions`: each column's share of the table width (sums to 1).
pub fn table_fractions(widths: &[f32], col_count: i32) -> Vec<f32> {
    let n = col_count.clamp(0, 65_536) as usize;
    if widths.len() != n || n == 0 {
        return vec![1.0 / n.max(1) as f32; n];
    }
    // Normalise by the largest width first: huge finite widths sum to infinity.
    let clean: Vec<f32> = widths.iter().map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 }).collect();
    let max = clean.iter().copied().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return vec![1.0 / n as f32; n];
    }
    let scaled: Vec<f32> = clean.iter().map(|w| w / max).collect();
    let t: f32 = scaled.iter().sum();
    scaled.iter().map(|w| w / t).collect()
}

/// `TableData.autoFitWidths`: column widths from the longest cell text in each column.
pub fn table_auto_fit(cells: &[Vec<String>]) -> Vec<f32> {
    let cols = cells.iter().map(|r| r.len()).max().unwrap_or(0);
    (0..cols)
        .map(|c| {
            let longest = cells
                .iter()
                .map(|r| {
                    r.get(c)
                        .map(|cell| cell.split('\n').map(|l| utf16_len(l)).max().unwrap_or(0))
                        .unwrap_or(0)
                })
                .max()
                .unwrap_or(0);
            ((longest + 2) as f32).clamp(6.0, 42.0)
        })
        .collect()
}

/// `TableData.sortBy` row order: a permutation of all rows (the header, when kept, stays first).
/// Numbers sort numerically before text, text case-insensitively.
pub fn table_sort_order(rows: &[Vec<String>], col: i32, ascending: bool, header: bool) -> Vec<i32> {
    let all: Vec<i32> = (0..rows.len() as i32).collect();
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0) as i32;
    if rows.len() < 2 || col < 0 || col >= cols {
        return all;
    }
    let start = if header { 1 } else { 0 };
    let mut body: Vec<i32> = (start..rows.len() as i32).collect();
    let cell = |r: i32| rows[r as usize].get(col as usize).cloned().unwrap_or_default();
    // Kotlin's sortedWith is stable, as is sort_by here.
    body.sort_by(|&a, &b| {
        let na = java_double(trim_java(&cell(a)));
        let nb = java_double(trim_java(&cell(b)));
        let c = match (na, nb) {
            (Some(x), Some(y)) => kotlin_double_cmp(x, y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => trim_java(&cell(a))
                .to_lowercase()
                .cmp(&trim_java(&cell(b)).to_lowercase()),
        };
        if ascending { c } else { c.reverse() }
    });
    let mut out: Vec<i32> = if header { vec![0] } else { Vec::new() };
    out.extend(body);
    out
}

/// `TableData.transpose`.
pub fn table_transpose(cells: &[Vec<String>]) -> Vec<Vec<String>> {
    let cols = cells.iter().map(|r| r.len()).max().unwrap_or(0);
    (0..cols)
        .map(|c| cells.iter().map(|r| r.get(c).cloned().unwrap_or_default()).collect())
        .collect()
}

/// `TableData.coveredBy`: the top-left cell covering (r, c) as [row, col], or empty.
/// [keys] are `richKey`s and [spans] the matching (rowSpan, colSpan) pairs, flattened.
pub fn table_covered_by(keys: &[i32], spans: &[i32], r: i32, c: i32) -> Vec<i32> {
    for (i, &k) in keys.iter().enumerate() {
        let (sr, sc) = (k >> 16, k & 0xFFFF);
        let (rs, cs) = (
            spans.get(i * 2).copied().unwrap_or(1),
            spans.get(i * 2 + 1).copied().unwrap_or(1),
        );
        if (sr != r || sc != c) && r >= sr && i64::from(r) - i64::from(sr) < i64::from(rs) && c >= sc && i64::from(c) - i64::from(sc) < i64::from(cs) {
            return vec![sr, sc];
        }
    }
    Vec::new()
}

/// The decision part of `TableData.mergeCells`: the clamped spans and the top-left cell's new
/// text (`None` when it keeps its own: no covered cell held text).
pub fn table_merge_plan(
    cells: &[Vec<String>],
    r: i32,
    c: i32,
    row_span: i32,
    col_span: i32,
) -> (i32, i32, Option<String>) {
    let row_count = cells.len() as i32;
    let col_count = cells.iter().map(|row| row.len()).max().unwrap_or(0) as i32;
    if r < 0 || c < 0 || r >= row_count || c >= col_count {
        return (1, 1, None);
    }
    let rs = row_span.clamp(1, (row_count - r).max(1));
    let cs = col_span.clamp(1, (col_count - c).max(1));
    if rs == 1 && cs == 1 {
        return (rs, cs, None);
    }
    let mut extra: Vec<String> = Vec::new();
    for rr in r..r + rs {
        for cc in c..c + cs {
            if rr != r || cc != c {
                if let Some(t) = cells.get(rr as usize).and_then(|row| row.get(cc as usize)) {
                    if !is_blank(t) {
                        extra.push(t.clone());
                    }
                }
            }
        }
    }
    let text = if extra.is_empty() {
        None
    } else {
        let cur = cells
            .get(r as usize)
            .and_then(|row| row.get(c as usize))
            .cloned()
            .unwrap_or_default();
        let mut parts = vec![cur];
        parts.extend(extra);
        Some(parts.into_iter().filter(|t| !is_blank(t)).collect::<Vec<_>>().join("\n"))
    };
    (rs, cs, text)
}

/// `TableData.shift` key remapping for the rich-cell map: the new key of each of [keys]
/// (-1 = the entry goes, when its row/column is deleted).
pub fn table_shift_keys(keys: &[i32], row: bool, at: i32, by: i32) -> Vec<i32> {
    keys.iter()
        .map(|&k| {
            let (r, c) = (k >> 16, k & 0xFFFF);
            let i = if row { r } else { c };
            if by < 0 && i == at {
                -1
            } else if i >= at {
                let (nr, nc) = if row { (r.wrapping_add(by), c) } else { (r, c.wrapping_add(by)) };
                (nr << 16) | (nc & 0xFFFF)
            } else {
                k
            }
        })
        .collect()
}

pub fn table_plain(cells: &[Vec<String>]) -> String {
    cells.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n")
}

/// `TableData.richText`: a cell's text from its paragraphs (picture/table paragraphs left out).
pub fn table_rich_text(texts: &[String], blocks: &[bool]) -> String {
    texts
        .iter()
        .enumerate()
        .filter(|(i, _)| !blocks.get(*i).copied().unwrap_or(false))
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------- Docx text / Markdown (DocxPart2.kt)

pub const TEXT_LINE_CUT: i32 = 4_000;

/// `Docx.cutLongLine`: a line as pieces of at most [TEXT_LINE_CUT] characters, each piece after
/// the first marked joined. Returns (text, joined) pieces.
pub fn cut_long_line(line: &str) -> Vec<(String, bool)> {
    let len = utf16_len(line);
    if len <= TEXT_LINE_CUT {
        return vec![(line.to_string(), false)];
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    let mut out = Vec::new();
    let mut at = 0i32;
    while at < len {
        let mut end = (at + TEXT_LINE_CUT).min(len);
        if end < len {
            // Last space before end (Kotlin lastIndexOf(' ', end - 1)); a space before
            // `at` can never pass the 3/4 test below, so search this chunk only.
            let space = (at..end).rev().find(|&i| units[i as usize] == b' ' as u16);
            match space {
                Some(sp) if sp >= at + TEXT_LINE_CUT * 3 / 4 => end = sp + 1,
                _ => {
                    if (0xD800..0xDC00).contains(&units[(end - 1) as usize]) {
                        end -= 1;
                    }
                }
            }
        }
        // Decode just this chunk from the units already collected: slice_utf16 rescans the
        // whole line per chunk, which made a 2 MB single line quadratic (~30 s to open).
        out.push((String::from_utf16_lossy(&units[at as usize..end as usize]), at > 0));
        at = end;
    }
    out
}

/// `Docx.words` over several texts (each counted on its own, as `DocModel.wordCount` does
/// per paragraph plus its table): runs of characters between white space.
pub fn doc_word_count(texts: &[String]) -> i32 {
    let mut total = 0i32;
    for t in texts {
        let mut in_word = false;
        for c in t.chars() {
            let w = !java_ws(c);
            if w && !in_word {
                total += 1;
            }
            in_word = w;
        }
    }
    total
}

/// One paragraph of a text/Markdown file, or of a document being written as Markdown/plain text.
/// [style] is the Kotlin `PStyle` ordinal; [table] empty means no table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextPara {
    pub style: i32,
    pub runs: Vec<Run>,
    pub level: i32,
    pub joined: bool,
    pub has_image: bool,
    pub table: Vec<Vec<String>>,
    pub text_box: Option<String>,
    /// The number a numbered list starts at, on its first item (0: count on as usual).
    pub start: i32,
    /// The alignment of each table column: 0 none, 1 left, 2 centre, 3 right (Markdown `:--`, `:-:`, `--:`).
    pub table_align: Vec<i32>,
}

impl TextPara {
    fn of(style: PStyle, runs: Vec<Run>) -> TextPara {
        TextPara { style: style.index() as i32, runs, ..Default::default() }
    }
    #[cfg(test)]
    fn text(&self) -> String {
        runs_plain(&self.runs)
    }
}

fn md_level(line: &str) -> i32 {
    let mut cols = 0i32;
    for c in line.chars() {
        match c {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => break,
        }
    }
    let level = if cols >= 4 || cols == 0 { cols / 4 } else { cols / 2 };
    level.clamp(0, lists::MAX)
}

/// `Docx.mdInline`: **bold** / __bold__, *italic* / _italic_, ~~strike~~, `code`, [links](url)
/// and footnote references become formatted runs.
pub fn md_inline(s: &str) -> Vec<Run> {
    md_inline_notes(s, 0)
}

/// `md_inline`, where an endnote reference `[^e3]` of endnotes 1..=[endnotes] becomes the endnote's mark (ⁱⁱⁱ).
/// Other `[^e...]` references stay text.
fn md_inline_notes(s: &str, endnotes: i32) -> Vec<Run> {
    let chars: Vec<char> = s.chars().collect();
    let mut out: Vec<Run> = Vec::new();
    let mut sb = String::new();
    let (mut b, mut i, mut st) = (false, false, false);
    let mut k = 0usize;
    macro_rules! flush {
        () => {
            if !sb.is_empty() {
                out.push(Run {
                    text: std::mem::take(&mut sb),
                    b,
                    i,
                    strike: st,
                    link: None,
                    ..Default::default()
                });
            }
        };
    }
    let starts = |k: usize, pat: &str| -> bool {
        let mut j = k;
        for c in pat.chars() {
            if chars.get(j) != Some(&c) {
                return false;
            }
            j += 1;
        }
        true
    };
    // The next "](" and the next ")" at or after each position, found once: looking for them again at every
    // "[" took time in the square of the line length (a line of 30,000 "[" took 6 s; a 1 MB line never ended).
    let n = chars.len();
    let mut next_close = vec![usize::MAX; n + 1];
    let mut next_paren = vec![usize::MAX; n + 1];
    let mut next_bracket = vec![usize::MAX; n + 1];
    // Where each emphasis mark next appears: a mark only opens when the same mark comes again later, so a lone
    // "*" (as in "a*b") stays a letter, as in CommonMark, and does not make the rest of the paragraph italic.
    let mut next_star = vec![usize::MAX; n + 1];
    let mut next_under = vec![usize::MAX; n + 1];
    let mut next_star2 = vec![usize::MAX; n + 1];
    let mut next_under2 = vec![usize::MAX; n + 1];
    let mut next_tilde2 = vec![usize::MAX; n + 1];
    for j in (0..n).rev() {
        let pair = |c: char| chars[j] == c && chars.get(j + 1) == Some(&c);
        next_close[j] = if chars[j] == ']' && chars.get(j + 1) == Some(&'(') { j } else { next_close[j + 1] };
        next_paren[j] = if chars[j] == ')' { j } else { next_paren[j + 1] };
        next_bracket[j] = if chars[j] == ']' { j } else { next_bracket[j + 1] };
        // A single mark: not part of a "**" or "__" pair.
        let single = |c: char| chars[j] == c && chars.get(j + 1) != Some(&c) && (j == 0 || chars[j - 1] != c);
        next_star[j] = if single('*') { j } else { next_star[j + 1] };
        next_under[j] = if single('_') { j } else { next_under[j + 1] };
        next_star2[j] = if pair('*') { j } else { next_star2[j + 1] };
        next_under2[j] = if pair('_') { j } else { next_under2[j + 1] };
        next_tilde2[j] = if pair('~') { j } else { next_tilde2[j + 1] };
    }
    let later = |table: &Vec<usize>, from: usize| from < table.len() && table[from] != usize::MAX;
    while k < chars.len() {
        let c = chars[k];
        if c == '\\' && k + 1 < chars.len() {
            sb.push(chars[k + 1]);
            k += 2;
        } else if (starts(k, "**") || starts(k, "__")) && (b || later(if c == '*' { &next_star2 } else { &next_under2 }, k + 2)) {
            flush!();
            b = !b;
            k += 2;
        } else if starts(k, "~~") && (st || later(&next_tilde2, k + 2)) {
            flush!();
            st = !st;
            k += 2;
        } else if (c == '*' && (i || later(&next_star, k + 1)))
            || (c == '_'
                && (i || later(&next_under, k + 1))
                && ((k == 0 || !is_letter_or_digit(chars[k - 1]))
                    || (k + 1 >= chars.len() || !is_letter_or_digit(chars[k + 1]))))
        {
            flush!();
            i = !i;
            k += 1;
        } else if c == '`' {
            match chars[k + 1..].iter().position(|&x| x == '`') {
                Some(off) => {
                    // Inline code keeps its look as a monospace run, so it is written back with its marks.
                    let e = k + 1 + off;
                    flush!();
                    let code: String = chars[k + 1..e].iter().collect();
                    if !code.is_empty() {
                        out.push(Run { text: code, b, i, strike: st, font: Some("monospace".into()), ..Default::default() });
                    }
                    k = e + 1;
                }
                None => {
                    sb.push(c);
                    k += 1;
                }
            }
        } else if let Some((n, len)) = if c == '[' { endnote_ref(&chars, k).filter(|&(n, _)| n >= 1 && n <= endnotes) } else { None } {
            sb.push_str(&endnotes::sup(n as usize));
            k += len;
        } else if let Some((n, len)) = if c == '[' { footnote_ref(&chars, k) } else { None } {
            sb.push_str(&notes_sup(n));
            k += len;
        } else if c == '[' {
            // The link text ends at the first "]": "[a] text [b](url)" is a link on "b" only.
            let close = Some(next_close[k]).filter(|&c| c != usize::MAX && c == next_bracket[k]);
            let end = close.and_then(|cl| Some(next_paren[cl]).filter(|&e| e != usize::MAX));
            match (close, end) {
                (Some(cl), Some(en)) if cl > k && en > cl => {
                    flush!();
                    let url: String = chars[cl + 2..en].iter().collect();
                    let url = trim_java(&url).to_string();
                    let inner: String = chars[k + 1..cl].iter().collect();
                    for mut r in md_inline_notes(&inner, endnotes) {
                        r.link = if url.is_empty() { None } else { Some(url.clone()) };
                        out.push(r);
                    }
                    k = en + 1;
                }
                _ => {
                    sb.push(c);
                    k += 1;
                }
            }
        } else {
            sb.push(c);
            k += 1;
        }
    }
    flush!();
    runs_norm(out)
}

/// `[^e12]` at [k] (an endnote, as `doc_to_markdown_notes` writes it): the endnote number and its length in characters.
fn endnote_ref(chars: &[char], k: usize) -> Option<(i32, usize)> {
    if chars.get(k) != Some(&'[') || chars.get(k + 1) != Some(&'^') || chars.get(k + 2) != Some(&'e') {
        return None;
    }
    let mut j = k + 3;
    while j < chars.len() && chars[j].is_ascii_digit() {
        j += 1;
    }
    if j == k + 3 || chars.get(j) != Some(&']') {
        return None;
    }
    let n: String = chars[k + 3..j].iter().collect();
    n.parse::<i32>().ok().map(|n| (n, j + 1 - k))
}

/// `[^12]` at [k]: the note number and its length in characters.
fn footnote_ref(chars: &[char], k: usize) -> Option<(i32, usize)> {
    if chars.get(k) != Some(&'[') || chars.get(k + 1) != Some(&'^') {
        return None;
    }
    let mut j = k + 2;
    while j < chars.len() && chars[j].is_ascii_digit() {
        j += 1;
    }
    if j == k + 2 || chars.get(j) != Some(&']') {
        return None;
    }
    let n: String = chars[k + 2..j].iter().collect();
    // Kotlin groupValues[1].toInt() throws on overflow; a huge reference is not one here.
    n.parse::<i32>().ok().map(|n| (n, j + 1 - k))
}

/// The lines of a text file. A line ends at CRLF, LF, a lone CR (old Mac files) or the Unicode line and
/// paragraph separators (U+2028, U+2029), so a file with any of these does not open as one long paragraph.
pub fn text_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match c {
            '\n' | '\u{2028}' | '\u{2029}' => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            '\r' => {
                out.push(&text[start..i]);
                start = i + 1;
                if let Some(&(_, '\n')) = it.peek() {
                    it.next();
                    start += 1;
                }
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

/// `Docx.readText` after decoding: plain text lines (long ones cut, marked joined) or Markdown.
/// Returns the paragraphs and the footnote texts.
pub fn read_text_doc(text: &str, markdown: bool) -> (Vec<TextPara>, Vec<String>) {
    let (paras, footnotes, _) = read_text_doc_notes(text, markdown);
    (paras, footnotes)
}

/// `read_text_doc` with the endnotes too: in Markdown an endnote is a footnote with an `e` label (`[^e1]` in the text,
/// `[^e1]: text` below), as `doc_to_markdown_notes` writes it. A plain text file has no endnotes.
pub fn read_text_doc_notes(text: &str, markdown: bool) -> (Vec<TextPara>, Vec<String>, Vec<String>) {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if !markdown {
        let (paras, footnotes, _) = read_text_lines(text, false, 0);
        return (paras, footnotes, Vec::new());
    }
    // The references become marks only for endnotes that are defined. Which lines are definitions does not depend on the
    // references, so a first guess from the lines is checked against the definitions found, and read again if it differs
    // (an endnote definition inside a code block).
    let guess = text_lines(text).iter().filter_map(|l| endnote_def(trim_java(l))).map(|(n, _)| n).max().unwrap_or(0);
    let (paras, footnotes, endnotes) = read_text_lines(text, true, guess);
    if endnotes.len() as i32 == guess {
        return (paras, footnotes, endnotes);
    }
    read_text_lines(text, true, endnotes.len() as i32)
}

fn read_text_lines(text: &str, markdown: bool, end_count: i32) -> (Vec<TextPara>, Vec<String>, Vec<String>) {
    let lines = text_lines(text);
    if !markdown {
        let paras = lines
            .iter()
            .flat_map(|l| cut_long_line(l))
            .map(|(t, joined)| {
                let mut p = TextPara::of(
                    PStyle::Body,
                    if t.is_empty() { Vec::new() } else { vec![Run::plain(t)] },
                );
                p.joined = joined;
                p
            })
            .collect();
        return (paras, Vec::new(), Vec::new());
    }
    let mut out: Vec<TextPara> = Vec::new();
    let mut defs: HashMap<i32, String> = HashMap::new();
    let mut end_defs: HashMap<i32, String> = HashMap::new();
    let mut k = 0usize;
    while k < lines.len() {
        let l = lines[k];
        let trimmed_start = trim_start_java(l);
        // Front matter (YAML between "---" lines at the very top) is kept as one block, word for word.
        if k == 0 && trim_java(l) == "---" {
            if let Some(end) = (1..lines.len().min(200)).find(|&j| matches!(trim_java(lines[j]), "---" | "...")) {
                out.push(TextPara::of(PStyle::Body, vec![Run::plain(lines[..=end].join("\n"))]));
                k = end + 1;
                continue;
            }
        }
        // Indented code: four spaces or a tab after a blank line, and not inside a list.
        let prev_blank = k == 0 || trim_java(lines[k - 1]).is_empty();
        let in_list = out.last().is_some_and(|q| q.style == PStyle::Bullet.index() as i32 || q.style == PStyle::Number.index() as i32);
        if prev_blank && !in_list && indented_code(l).is_some() && !trim_java(l).is_empty() {
            while k < lines.len() {
                match indented_code(lines[k]) {
                    Some(code) => push_cut(&mut out, TextPara::of(PStyle::Code, if code.is_empty() { Vec::new() } else { vec![Run::plain(code)] })),
                    // A blank line inside the block stays in it when more indented code follows.
                    None if trim_java(lines[k]).is_empty() && lines[k + 1..].iter().find(|x| !trim_java(x).is_empty()).is_some_and(|x| indented_code(x).is_some()) => {
                        out.push(TextPara::of(PStyle::Code, Vec::new()))
                    }
                    None => break,
                }
                k += 1;
            }
            continue;
        }
        if trimmed_start.starts_with("```") || trimmed_start.starts_with("~~~") {
            let fence = &trimmed_start[..3];
            k += 1;
            while k < lines.len() && !trim_start_java(lines[k]).starts_with(fence) {
                push_cut(
                    &mut out,
                    TextPara::of(PStyle::Code, if lines[k].is_empty() { Vec::new() } else { vec![Run::plain(lines[k])] }),
                );
                k += 1;
            }
            k += 1;
            continue;
        }
        if let Some((n, def)) = footnote_def(trim_java(l)) {
            defs.insert(n, def);
            k += 1;
            continue;
        }
        if let Some((n, def)) = endnote_def(trim_java(l)) {
            end_defs.insert(n, def);
            k += 1;
            continue;
        }
        let t = trimmed_start;
        // Pipe table: a header row, a --- separator row, then body rows.
        if t.starts_with('|') && k + 1 < lines.len() && is_table_separator(lines[k + 1]) {
            let cells = |row: &str| -> Vec<String> {
                let row = trim_java(row);
                let row = row.strip_prefix('|').unwrap_or(row);
                let row = row.strip_suffix('|').unwrap_or(row);
                split_unescaped_pipe(row)
                    .iter()
                    .map(|c| trim_java(c).replace("\\|", "|"))
                    .collect()
            };
            let mut rows = vec![cells(l)];
            let table_align: Vec<i32> = cells(lines[k + 1])
                .iter()
                .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
                    (true, true) => 2,
                    (true, false) => 1,
                    (false, true) => 3,
                    _ => 0,
                })
                .collect();
            k += 2;
            while k < lines.len() && trim_start_java(lines[k]).starts_with('|') {
                rows.push(cells(lines[k]));
                k += 1;
            }
            let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            for r in &mut rows {
                r.resize(cols, String::new());
            }
            let table_align = if table_align.iter().any(|&a| a != 0) { table_align } else { Vec::new() };
            out.push(TextPara { table: rows, table_align, ..Default::default() });
            continue;
        }
        k += 1;
        if t.is_empty() {
            continue;
        }
        // Lines the model has no place for (a rule, a link definition) are kept word for word.
        if is_thematic_break(t) || is_link_definition(t) {
            out.push(TextPara::of(PStyle::Body, vec![Run::plain(trim_java(t))]));
            continue;
        }
        let para = |style: PStyle, s: &str| TextPara::of(style, md_inline_notes(s, end_count));
        let heading = |hashes: usize| -> Option<&str> {
            let pat = "#".repeat(hashes) + " ";
            t.strip_prefix(&pat)
        };
        let p = if let Some(s) = heading(6) {
            para(PStyle::H6, s)
        } else if let Some(s) = heading(5) {
            para(PStyle::H5, s)
        } else if let Some(s) = heading(4) {
            para(PStyle::H4, s)
        } else if let Some(s) = t.strip_prefix("### ") {
            para(PStyle::H3, s)
        } else if let Some(s) = t.strip_prefix("## ") {
            para(PStyle::H2, s)
        } else if let Some(s) = t.strip_prefix("# ") {
            para(PStyle::H1, s)
        } else if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
            // A task box ("[ ] ", "[x] ") stays in the text, so it is written back.
            let item = list_item_lines(&t[2..], &lines, &mut k);
            let mut p = para(PStyle::Bullet, &item);
            p.level = md_level(l);
            p
        } else if t.starts_with("> ") || t == ">" {
            // The lines of one quote are one paragraph, with a line break between them.
            let mut q = t.strip_prefix('>').unwrap_or("").strip_prefix(' ').unwrap_or_else(|| t.strip_prefix('>').unwrap_or("")).to_string();
            while k < lines.len() {
                let n = trim_start_java(lines[k]);
                let Some(rest) = n.strip_prefix('>') else { break };
                q.push('\n');
                q.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                k += 1;
            }
            para(PStyle::Quote, &q)
        } else if is_numbered_item(t) {
            let item = list_item_lines(t.split_once(' ').map(|(_, s)| s).unwrap_or(""), &lines, &mut k);
            let mut p = para(PStyle::Number, &item);
            p.level = md_level(l);
            // The first item of a list keeps its number when it is not 1 ("3." starts the list at 3).
            let n: i64 = t.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(1);
            let first = !out.last().is_some_and(|q| {
                let list = q.style == PStyle::Number.index() as i32 || q.style == PStyle::Bullet.index() as i32;
                (q.style == PStyle::Number.index() as i32 && q.level == p.level) || (list && q.level > p.level)
            });
            if first && n != 1 {
                p.start = n.clamp(0, 999_999_999) as i32;
            }
            p
        } else {
            // A paragraph runs on to the next blank line or block: wrapped lines stay one paragraph, with a line
            // break between them (they were separate paragraphs, saved with blank lines between). An underline of
            // "===" or "---" makes it a heading (setext heading).
            let mut body = t.to_string();
            let mut style = PStyle::Body;
            while k < lines.len() {
                if let Some(level) = setext_level(lines[k]) {
                    style = if level == 1 { PStyle::H1 } else { PStyle::H2 };
                    k += 1;
                    break;
                }
                if starts_md_block(lines[k]) {
                    break;
                }
                body.push('\n');
                body.push_str(trim_start_java(lines[k]));
                k += 1;
            }
            para(style, &body)
        };
        push_cut(&mut out, p);
    }
    let footnotes = if defs.is_empty() {
        Vec::new()
    } else {
        let max = defs.keys().max().copied().unwrap_or(0);
        (1..=max).map(|n| defs.get(&n).cloned().unwrap_or_default()).collect()
    };
    let max = end_defs.keys().max().copied().unwrap_or(0);
    let endnotes = (1..=max).map(|n| end_defs.get(&n).cloned().unwrap_or_default()).collect();
    (out, footnotes, endnotes)
}

/// Adds a Markdown paragraph; a body or code paragraph longer than [TEXT_LINE_CUT] is cut into joined pieces,
/// as plain text lines are, so one huge line (minified HTML, a base64 picture) does not become one huge field.
fn push_cut(out: &mut Vec<TextPara>, p: TextPara) {
    let cut = p.table.is_empty() && (p.style == PStyle::Body.index() as i32 || p.style == PStyle::Code.index() as i32);
    if !cut || p.runs.iter().map(|r| utf16_len(&r.text)).sum::<i32>() <= TEXT_LINE_CUT {
        out.push(p);
        return;
    }
    let plain = runs_plain(&p.runs);
    let mut ends = Vec::new();
    let mut at = 0i32;
    for (piece, _) in cut_long_line(&plain) {
        at += utf16_len(&piece);
        ends.push(at);
    }
    let mut pieces: Vec<Vec<Run>> = vec![Vec::new(); ends.len()];
    let (mut piece, mut pos) = (0usize, 0i32);
    for r in &p.runs {
        let mut cur = String::new();
        for c in r.text.chars() {
            while piece + 1 < ends.len() && pos >= ends[piece] {
                if !cur.is_empty() {
                    pieces[piece].push(Run { text: std::mem::take(&mut cur), ..r.clone() });
                }
                piece += 1;
            }
            cur.push(c);
            pos += c.len_utf16() as i32;
        }
        if !cur.is_empty() {
            pieces[piece].push(Run { text: cur, ..r.clone() });
        }
    }
    for (i, runs) in pieces.into_iter().enumerate() {
        out.push(TextPara { runs, joined: i > 0, ..p.clone() });
    }
}

/// Joined pieces of a cut paragraph become one paragraph again (for writing), so formatting that runs across
/// a cut is written once and the file keeps its long line.
fn join_cut(paras: &[TextPara]) -> Vec<TextPara> {
    let mut out: Vec<TextPara> = Vec::with_capacity(paras.len());
    for p in paras {
        match out.last_mut() {
            Some(q) if p.joined && q.style == p.style && q.table.is_empty() && p.table.is_empty() && !q.has_image && !p.has_image => {
                q.runs.extend(p.runs.iter().cloned());
            }
            _ => out.push(p.clone()),
        }
    }
    out
}

/// A list item and the lines that continue it (not blank, not a new block), with a line break between them.
fn list_item_lines(first: &str, lines: &[&str], k: &mut usize) -> String {
    let mut item = first.to_string();
    while *k < lines.len() && !starts_md_block(lines[*k]) && setext_level(lines[*k]).is_none() {
        item.push('\n');
        item.push_str(trim_start_java(lines[*k]));
        *k += 1;
    }
    item
}

/// The code of an indented code line (four spaces or a tab taken off), or None.
fn indented_code(l: &str) -> Option<&str> {
    l.strip_prefix("    ").or_else(|| l.strip_prefix('\t'))
}

/// `***`, `---`, `___` (three or more of one of them, spaces allowed): a horizontal rule.
fn is_thematic_break(t: &str) -> bool {
    let t = trim_java(t);
    let Some(c) = t.chars().next().filter(|c| matches!(c, '*' | '-' | '_')) else { return false };
    t.chars().all(|x| x == c || x == ' ') && t.chars().filter(|&x| x == c).count() >= 3
}

/// `[label]: target`: a link reference definition (never `[^n]:`, a footnote).
fn is_link_definition(t: &str) -> bool {
    let t = trim_java(t);
    let Some(rest) = t.strip_prefix('[').filter(|r| !r.starts_with('^')) else { return false };
    match rest.find("]:") {
        Some(i) => i > 0 && !rest[..i].contains(['[', ']']) && !trim_java(&rest[i + 2..]).is_empty(),
        None => false,
    }
}

/// 1 for a `===` underline, 2 for a `---` underline (setext headings).
fn setext_level(l: &str) -> Option<u8> {
    let t = trim_java(l);
    if t.len() >= 3 && t.chars().all(|c| c == '=') {
        Some(1)
    } else if t.len() >= 3 && t.chars().all(|c| c == '-') {
        Some(2)
    } else {
        None
    }
}

/// True when a line starts a new Markdown block, so it does not run on the paragraph before it.
fn starts_md_block(l: &str) -> bool {
    let t = trim_start_java(l);
    t.is_empty()
        || (t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') && t.len() - t.trim_start_matches('#').len() <= 6)
        || t.starts_with("```")
        || t.starts_with("~~~")
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("+ ")
        || t.starts_with('>')
        || t.starts_with('|')
        || is_numbered_item(t)
        || footnote_def(trim_java(l)).is_some()
        || endnote_def(trim_java(l)).is_some()
        || is_thematic_break(t)
        || is_link_definition(t)
}

/// A plain paragraph that is Markdown syntax the model keeps word for word (front matter, a rule, a link
/// definition): the writer must not escape it.
fn is_md_literal(text: &str) -> bool {
    (text.starts_with("---\n") && (text.ends_with("\n---") || text.ends_with("\n...")))
        || (!text.contains('\n') && (is_thematic_break(text) || is_link_definition(text)))
}

/// The largest Markdown footnote number read as a note; a line with a larger one stays text.
const MAX_MD_NOTE: i32 = 9_999;

/// `^\[\^(\d+)]:\s?(.*)$` on an already-trimmed line.
fn footnote_def(l: &str) -> Option<(i32, String)> {
    let rest = l.strip_prefix("[^")?;
    let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let (num, rest) = rest.split_at(digits);
    let rest = rest.strip_prefix("]:")?;
    let rest = rest.strip_prefix(|c: char| java_ws(c)).unwrap_or(rest);
    // Kotlin toIntOrNull: an overflowing number is not a definition. Notes are kept as a list from 1 to the
    // largest number, so a huge number ([^2000000000]) made that many empty notes and filled the memory.
    num.parse::<i32>().ok().filter(|&n| n <= MAX_MD_NOTE).map(|n| (n, rest.to_string()))
}

/// `^\[\^e(\d+)]:\s?(.*)$` on an already-trimmed line: an endnote's definition.
fn endnote_def(l: &str) -> Option<(i32, String)> {
    footnote_def(&format!("[^{}", l.strip_prefix("[^e")?))
}

/// A table's separator row: cells of `---`, `:--`, `:-:` or `--:` (one dash is enough, as in GitHub's tables).
fn is_table_separator(l: &str) -> bool {
    let t = trim_java(l);
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let cells: Vec<&str> = t.split('|').map(trim_java).collect();
    !cells.is_empty()
        && cells.iter().all(|c| {
            let c = c.strip_prefix(':').unwrap_or(c);
            let c = c.strip_suffix(':').unwrap_or(c);
            !c.is_empty() && c.chars().all(|x| x == '-')
        })
}

fn split_unescaped_pipe(row: &str) -> Vec<String> {
    // Kotlin split(Regex("(?<!\\\\)\\|")): a pipe not preceded by a backslash.
    let chars: Vec<char> = row.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '|' && (i == 0 || chars[i - 1] != '\\') {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// `^\d+[.)] .*`
fn is_numbered_item(t: &str) -> bool {
    let digits: usize = t.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0
        && matches!(t.chars().nth(digits), Some('.') | Some(')'))
        && t.chars().nth(digits + 1) == Some(' ')
}

fn accepted_runs(runs: &[Run]) -> Vec<Run> {
    runs_resolve(runs, true)
}

/// `Docx.toMarkdown` (the model with tracked changes accepted, as the Kotlin code did first).
pub fn doc_to_markdown(paras: &[TextPara], footnotes: &[String]) -> String {
    doc_to_markdown_notes(paras, footnotes, &[])
}

/// `doc_to_markdown` with endnotes: an endnote mark (ⁱⁱ) is written as a footnote reference with an `e` label (`[^e2]`),
/// and the endnotes' definitions (`[^e2]: text`) come after the footnotes'. With no endnotes the text is as before.
pub fn doc_to_markdown_notes(paras: &[TextPara], footnotes: &[String], endnotes: &[String]) -> String {
    let joined = join_cut(paras);
    let paras = joined.as_slice();
    let kept: Vec<usize> = (0..paras.len()).filter(|&i| !paras[i].has_image).collect();
    let styles: Vec<i32> = paras.iter().map(|p| p.style).collect();
    let levels: Vec<i32> = paras.iter().map(|p| p.level).collect();
    let blocks: Vec<bool> = paras
        .iter()
        .map(|p| p.has_image || !p.table.is_empty() || p.text_box.is_some())
        .collect();
    let starts: Vec<i32> = paras.iter().map(|p| p.start).collect();
    let md_nums = doc_list_numbers_from(&styles, &levels, &blocks, &starts);
    let mut sb = String::new();
    for (idx, &pi) in kept.iter().enumerate() {
        let p = &paras[pi];
        let prev = if idx > 0 { Some(&paras[kept[idx - 1]]) } else { None };
        let is_code = p.style == PStyle::Code.index() as i32 && p.table.is_empty();
        let prev_code = prev.is_some_and(|q| {
            q.style == PStyle::Code.index() as i32 && q.table.is_empty()
        });
        if prev_code && !is_code {
            sb.push_str("\n```");
        }
        let is_list = |q: &TextPara| {
            q.table.is_empty()
                && !q.has_image
                && q.text_box.is_none()
                && (q.style == PStyle::Bullet.index() as i32
                    || q.style == PStyle::Number.index() as i32)
        };
        let tight = idx > 0 && ((is_list(p) && prev.is_some_and(is_list)) || (is_code && prev_code));
        if idx > 0 {
            sb.push_str(if tight { "\n" } else { "\n\n" });
        }
        if is_code {
            if !prev_code {
                sb.push_str("```\n");
            }
            sb.push_str(&runs_plain(&accepted_runs(&p.runs)));
            if idx == kept.len() - 1 {
                sb.push_str("\n```");
            }
            continue;
        }
        if !p.table.is_empty() {
            let cell = |x: &str| x.replace('\n', " ").replace('|', "\\|");
            let rows: Vec<String> = p
                .table
                .iter()
                .map(|r| format!("| {} |", r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | ")))
                .collect();
            let cols = p.table.iter().map(|r| r.len()).max().unwrap_or(0);
            let mut all = vec![rows.first().cloned().unwrap_or_default()];
            all.push(format!(
                "|{}",
                (0..cols)
                    .map(|c| match p.table_align.get(c) {
                        Some(1) => " :--- |",
                        Some(2) => " :---: |",
                        Some(3) => " ---: |",
                        _ => " --- |",
                    })
                    .collect::<String>()
            ));
            all.extend(rows.into_iter().skip(1));
            sb.push_str(&all.join("\n"));
            continue;
        }
        let n = if p.style == PStyle::Number.index() as i32 { md_nums[pi] } else { 0 };
        let runs = accepted_runs(&p.runs);
        let plain = runs_plain(&runs);
        let unformatted = runs.iter().all(|r| Run { text: String::new(), ..r.clone() } == Run::default());
        if p.style == PStyle::Body.index() as i32 && unformatted && is_md_literal(&plain) {
            sb.push_str(&plain);
            continue;
        }
        // "[" is escaped only where it could start a link or a footnote mark, so task boxes ("[ ] ") and
        // reference links ("[text][1]") are written back as they were.
        let brackets = plain.contains("](") || plain.contains("[^");
        let mut txt = String::new();
        // Emphasis marks open and close only where the format changes, so two runs next to each other never
        // write "**" by accident (an italic run and an italic code run used to give "**`code`**", read back as bold).
        // The marks nest as ~~ (outermost), ** and * (innermost). A link is written whole with its own marks.
        let mut open: Vec<&'static str> = Vec::new();
        fn shift(txt: &mut String, open: &mut Vec<&'static str>, want: &[&'static str]) {
            let keep = open.iter().zip(want).take_while(|(a, b)| a == b).count();
            while open.len() > keep {
                txt.push_str(open.pop().unwrap_or_default());
            }
            for m in &want[keep..] {
                txt.push_str(m);
                open.push(m);
            }
        }
        let body = |r: &Run| -> String {
            if r.font.as_deref() == Some("monospace") && !r.text.is_empty() && !r.text.contains('\n') {
                // Inline code: in backticks, with no escapes inside (two backticks when the code holds one).
                let tick = if r.text.contains('`') { "``" } else { "`" };
                let pad = if r.text.starts_with('`') || r.text.ends_with('`') { " " } else { "" };
                return format!("{tick}{pad}{}{pad}{tick}", r.text);
            }
            let mut x = String::new();
            for c in r.text.chars() {
                if matches!(c, '\\' | '*' | '_' | '`' | '~') || (c == '[' && brackets) {
                    x.push('\\');
                }
                x.push(c);
            }
            x
        };
        let marks = |r: &Run| -> Vec<&'static str> {
            [(r.strike || r.double_strike, "~~"), (r.b, "**"), (r.i, "*")].iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect()
        };
        for r in &runs {
            let x = body(r);
            if let Some(link) = &r.link {
                shift(&mut txt, &mut open, &[]);
                let mut inner = String::new();
                let mut o = Vec::new();
                shift(&mut inner, &mut o, &marks(r));
                inner.push_str(&x);
                shift(&mut inner, &mut o, &[]);
                txt.push_str(&format!("[{inner}]({link})"));
                continue;
            }
            // White space opens no mark (a mark next to white space reads badly), but it closes those it does not have.
            if is_blank(&x) {
                let want = marks(r);
                let keep: Vec<&'static str> = open.iter().zip(&want).take_while(|(a, b)| a == b).map(|(a, _)| *a).collect();
                shift(&mut txt, &mut open, &keep);
            } else {
                shift(&mut txt, &mut open, &marks(r));
            }
            txt.push_str(&x);
        }
        shift(&mut txt, &mut open, &[]);
        let txt: String = notes_split(&txt, footnotes.len() as i32)
            .into_iter()
            .map(|(t, note)| if note == 0 { t } else { format!("[^{note}]") })
            .collect();
        let txt: String = if endnotes.is_empty() {
            txt
        } else {
            endnotes::split(&txt, endnotes.len()).into_iter().map(|(t, n)| if n == 0 { t } else { format!("[^e{n}]") }).collect()
        };
        let style = PStyle::from_index(p.style.clamp(0, 12) as u8);
        // A line break inside a paragraph: each later line is escaped like a first line (so it does not start a
        // heading, a list or a setext underline) and, in a quote, gets its "> " again.
        let quote = matches!(style, PStyle::Quote);
        let txt = txt
            .split('\n')
            .enumerate()
            .map(|(li, line)| {
                let e = escape_md_lead(line);
                if li == 0 {
                    return e;
                }
                let e = if setext_level(&e).is_some() || trim_java(&e).starts_with('=') { format!("\\{}", e.trim_start()) } else { e };
                if quote { format!("> {e}") } else { e }
            })
            .collect::<Vec<_>>()
            .join("\n");
        sb.push_str(&match style {
            PStyle::Title | PStyle::H1 => format!("# {txt}"),
            PStyle::H2 => format!("## {txt}"),
            PStyle::H3 => format!("### {txt}"),
            PStyle::H4 => format!("#### {txt}"),
            PStyle::H5 => format!("##### {txt}"),
            PStyle::H6 => format!("###### {txt}"),
            PStyle::Subtitle => format!("*{txt}*"),
            PStyle::Bullet => {
                let lead = "    ".repeat(p.level.clamp(0, lists::MAX) as usize);
                format!("{lead}- {}", txt.replace('\n', &format!("\n{lead}  ")))
            }
            PStyle::Number => {
                let lead = "    ".repeat(p.level.clamp(0, lists::MAX) as usize);
                let marker = format!("{n}. ");
                format!("{lead}{marker}{}", txt.replace('\n', &format!("\n{lead}{}", " ".repeat(marker.len()))))
            }
            PStyle::Quote => format!("> {txt}"),
            _ => txt,
        });
    }
    for (i, t) in footnotes.iter().enumerate() {
        sb.push_str(if i == 0 { "\n\n" } else { "\n" });
        sb.push_str(&format!("[^{}]: {t}", i + 1));
    }
    for (i, t) in endnotes.iter().enumerate() {
        sb.push_str(if i == 0 { "\n\n" } else { "\n" });
        sb.push_str(&format!("[^e{}]: {t}", i + 1));
    }
    sb.push('\n');
    sb
}

fn escape_md_lead(x: &str) -> String {
    let lead = x.len() - trim_start_java(x).len();
    let y = &x[lead..];
    if y.chars().next().is_some_and(|c| matches!(c, '#' | '-' | '>' | '+' | '|')) {
        return format!("{}\\{y}", &x[..lead]);
    }
    // ^\d+[.)](\s.*)?$  ->  escape the punctuation
    let digits: usize = y.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && matches!(y.chars().nth(digits), Some('.') | Some(')')) {
        let after = &y[digits + 1..];
        if after.is_empty() || after.chars().next().is_some_and(java_ws) {
            return format!("{}{}\\{}", &x[..lead], &y[..digits], &y[digits..]);
        }
    }
    x.to_string()
}

/// `Docx.toPlain`: table rows become tab-separated lines, images are left out, joined pieces
/// of a cut long line join the line before them again.
pub fn doc_to_plain(paras: &[TextPara], footnotes: &[String]) -> String {
    doc_to_plain_notes(paras, footnotes, &[])
}

/// `doc_to_plain` with endnotes: their texts come at the end, after the footnotes, each after its mark (ⁱ, ⁱⁱ...).
pub fn doc_to_plain_notes(paras: &[TextPara], footnotes: &[String], endnotes: &[String]) -> String {
    let mut flat: Vec<(String, bool)> = Vec::new(); // (text, joined)
    for p in paras {
        if !p.table.is_empty() {
            for row in &p.table {
                flat.push((row.join("\t"), false));
            }
        } else if p.has_image {
            continue;
        } else if let Some(tb) = &p.text_box {
            flat.push((tb.clone(), false));
        } else {
            flat.push((runs_plain(&accepted_runs(&p.runs)), p.joined));
        }
    }
    let mut sb = String::new();
    for (k, (text, joined)) in flat.iter().enumerate() {
        if k > 0 && !joined {
            sb.push('\n');
        }
        sb.push_str(text);
    }
    if !footnotes.is_empty() {
        sb.push_str("\n\n");
        sb.push_str(
            &footnotes
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{} {t}", notes_sup(i as i32 + 1)))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    if !endnotes.is_empty() {
        sb.push_str("\n\n");
        sb.push_str(&endnotes.iter().enumerate().map(|(i, t)| format!("{} {t}", endnotes::sup(i + 1))).collect::<Vec<_>>().join("\n"));
    }
    sb
}

// ---------------------------------------------------------------- Sheet references / names (Xlsx.kt)

/// `colName`: 0-based column index -> letters; a negative index gives "" as the Kotlin loop did.
pub fn col_name_exact(c: i32) -> String {
    if c < 0 {
        return String::new();
    }
    crate::refs::col_name(c as u32)
}
/// `colIndex`: letters -> 0-based index, with the Kotlin arithmetic for any characters.
pub fn col_index_exact(s: &str) -> i32 {
    let mut n: i32 = 0;
    for ch in s.encode_utf16() {
        n = n.wrapping_mul(26).wrapping_add(ch as i32 - 'A' as i32 + 1);
    }
    n.wrapping_sub(1)
}
pub fn ref_name_exact(r: i32, c: i32) -> String {
    format!("{}{}", col_name_exact(c), r as i64 + 1)
}
/// `parseRef`: "B3" -> [row, col] (0-based), or empty. Row 0 gives row -1, as Kotlin did
/// (`parseRangeRef` is the one that rejects it).
pub fn parse_ref_exact(s: &str) -> Vec<i32> {
    let up = s.to_uppercase();
    let b: Vec<char> = up.chars().collect();
    let mut i = 0usize;
    if b.get(i) == Some(&'$') {
        i += 1;
    }
    let ls = i;
    while i < b.len() && b[i].is_ascii_uppercase() {
        i += 1;
    }
    if !(1..=3).contains(&(i - ls)) {
        return Vec::new();
    }
    let letters: String = b[ls..i].iter().collect();
    if b.get(i) == Some(&'$') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if !(1..=7).contains(&(i - ds)) || i != b.len() {
        return Vec::new();
    }
    let digits: String = b[ds..i].iter().collect();
    match digits.parse::<i32>() {
        Ok(row) => vec![row - 1, col_index_exact(&letters)],
        Err(_) => Vec::new(),
    }
}
/// `parseRangeRef`: "A1", "A1:C9" or "$A$1:$C$9" (any corner order) into [r1, c1, r2, c2].
pub fn parse_range_ref(s: &str) -> Vec<i32> {
    let p: Vec<&str> = trim_java(s).split(':').collect();
    if p.len() > 2 {
        return Vec::new();
    }
    let a = parse_ref_exact(trim_java(p[0]));
    if a.is_empty() {
        return Vec::new();
    }
    let b = if p.len() == 2 {
        let b = parse_ref_exact(trim_java(p[1]));
        if b.is_empty() {
            return Vec::new();
        }
        b
    } else {
        a.clone()
    };
    if a[0] < 0 || b[0] < 0 {
        return Vec::new();
    }
    vec![a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

/// Where a Name Box entry points: a range on [sheet] (None = the current sheet).
#[derive(Debug, Clone, PartialEq)]
pub struct GoTo {
    pub sheet: Option<String>,
    pub r1: i32,
    pub c1: i32,
    pub r2: i32,
    pub c2: i32,
}

/// `resolveGoTo`: a cell, a range, either qualified with a sheet, or a named range.
pub fn resolve_go_to(input: &str, name_keys: &[String], name_values: &[String]) -> Option<GoTo> {
    let t = trim_java(input).strip_prefix('=').unwrap_or(trim_java(input));
    if t.is_empty() {
        return None;
    }
    let range = parse_range_ref(t);
    if !range.is_empty() {
        return Some(GoTo { sheet: None, r1: range[0], c1: range[1], r2: range[2], c2: range[3] });
    }
    if let Some(bang) = t.find('!') {
        if bang > 0 {
            let raw_sheet = trim_java(&t[..bang]);
            let sheet = if raw_sheet.len() >= 2 && raw_sheet.starts_with('\'') && raw_sheet.ends_with('\'') {
                raw_sheet[1..raw_sheet.len() - 1].replace("''", "'")
            } else {
                raw_sheet.to_string()
            };
            let range = parse_range_ref(&t[bang + 1..]);
            if range.is_empty() {
                return None;
            }
            return Some(GoTo {
                sheet: Some(sheet),
                r1: range[0],
                c1: range[1],
                r2: range[2],
                c2: range[3],
            });
        }
    }
    let named = name_keys
        .iter()
        .position(|k| eq_ignore_case(k, t))
        .and_then(|i| name_values.get(i))?;
    resolve_go_to(named, &[], &[])
}

/// `Workbook.nameOk` against the other sheets' names.
pub fn sheet_name_ok(name: &str, other_names: &[String]) -> bool {
    !is_blank(name)
        && utf16_len(name) <= 31
        && !name.chars().any(|c| "[]:*?/\\".contains(c))
        && !other_names.iter().any(|n| eq_ignore_case(n, trim_java(name)))
}

/// The name `Workbook.duplicateSheet` gives the copy: "Name (2)", "Name (3)", ... first free.
pub fn duplicate_sheet_name(base: &str, existing: &[String]) -> String {
    let mut k = 2;
    loop {
        let cand = format!("{base} ({k})");
        if !existing.iter().any(|n| eq_ignore_case(n, &cand)) {
            return cand;
        }
        k += 1;
    }
}

/// The most undo steps of a sheet (Excel keeps 100). The limit of 1.5 million kept entries (about 100 MB) still holds, so a
/// large sheet keeps fewer steps.
pub const UNDO_STEPS: usize = 100;

/// `SheetSnap.trim`: how many oldest undo steps to drop (at most [UNDO_STEPS] steps and about
/// 1,500,000 kept entries in all, always keeping the newest step).
pub fn snap_trim_drop(sizes: &[i64]) -> i32 {
    let mut total = sizes.iter().fold(0i64, |a, &b| a.saturating_add(b));
    let mut drop = 0usize;
    while sizes.len() - drop > 1 && (sizes.len() - drop > UNDO_STEPS || total > 1_500_000) {
        total = total.saturating_sub(sizes[drop]);
        drop += 1;
    }
    drop as i32
}

// ---------------------------------------------------------------- Sheet rules (Xlsx.kt)

/// `CondRule.meets`: whether a cell meets a conditional-format condition. [number] is the
/// cell's value when it is a number; [shown] is its shown text.
pub fn cond_meets(op: i32, v1: &str, v2: &str, number: Option<f64>, shown: &str) -> bool {
    const GT: i32 = 0;
    const LT: i32 = 1;
    const GE: i32 = 2;
    const LE: i32 = 3;
    const EQ: i32 = 4;
    const NE: i32 = 5;
    const BETWEEN: i32 = 6;
    const NOT_BETWEEN: i32 = 7;
    const CONTAINS: i32 = 8;
    const BLANK: i32 = 9;
    const NOT_BLANK: i32 = 10;
    if op == BLANK {
        return is_blank(shown);
    }
    if op == NOT_BLANK {
        return !is_blank(shown);
    }
    if shown.is_empty() {
        return false;
    }
    if op == CONTAINS {
        return !v1.is_empty() && contains_ignore_case(shown, v1);
    }
    if v1.starts_with('=') || (op >= BETWEEN && v2.starts_with('=')) {
        return false;
    }
    let a = java_double(trim_java(v1));
    let b = java_double(trim_java(v2));
    match op {
        EQ => match (number, a) {
            (Some(n), Some(a)) => n == a,
            _ => eq_ignore_case(shown, v1),
        },
        NE => match (number, a) {
            (Some(n), Some(a)) => n != a,
            _ => !eq_ignore_case(shown, v1),
        },
        _ => {
            let (Some(n), Some(a)) = (number, a) else { return false };
            match op {
                GT => n > a,
                LT => n < a,
                GE => n >= a,
                LE => n <= a,
                BETWEEN => b.is_some_and(|b| n >= a.min(b) && n <= a.max(b)),
                NOT_BETWEEN => b.is_some_and(|b| n < a.min(b) || n > a.max(b)),
                _ => false,
            }
        }
    }
}

/// `Validation.compare`: whether [n] meets [op] against [a] (and [b]); bounds given as
/// formulas cannot be checked here and pass.
pub fn validation_compare(op: i32, n: f64, a: &str, b: &str) -> bool {
    let Some(x) = java_double(trim_java(a)) else { return true };
    let y = java_double(trim_java(b));
    match op {
        0 => n > x,
        1 => n < x,
        2 => n >= x,
        3 => n <= x,
        4 => n == x,
        5 => n != x,
        6 => y.is_none_or(|y| n >= x.min(y) && n <= x.max(y)),
        7 => y.is_none_or(|y| n < x.min(y) || n > x.max(y)),
        _ => true,
    }
}

/// The decision of `Sheet.refusal`: true when [text] may be entered under a validation of
/// [kind] (0 list, 1 whole, 2 decimal, 3 text length, 4 date, 5 time; the caller calculates 6, a formula). Clearing a cell and formulas pass.
pub fn validation_ok(kind: i32, op: i32, v1: &str, v2: &str, text: &str, choices: &[String]) -> bool {
    let t = trim_java(text);
    if t.is_empty() || t.starts_with('=') {
        return true;
    }
    match kind {
        0 => choices.is_empty() || choices.iter().any(|c| eq_ignore_case(c, t)),
        1 => java_double(t).is_some_and(|n| n == n.floor() && validation_compare(op, n, v1, v2)),
        // Dates and times are numbers here.
        2 | 4 | 5 => java_double(t).is_some_and(|n| validation_compare(op, n, v1, v2)),
        6 | 7 => true,
        _ => validation_compare(op, utf16_len(t) as f64, v1, v2),
    }
}

/// The range a list validation's choices come from (`Sheet.choices`), as [r1, c1, r2, c2]
/// with the row count capped at 1000, or empty when there is no usable range on this sheet.
pub fn choices_range(v1: &str) -> Vec<i32> {
    let ref_ = v1.strip_prefix('=').unwrap_or(v1).replace('$', "");
    if ref_.contains('!') {
        return Vec::new();
    }
    let parts: Vec<&str> = ref_.split(':').collect();
    let a = parse_ref_exact(parts[0]);
    let b = parse_ref_exact(parts.get(1).copied().unwrap_or(parts[0]));
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let (r1, r2) = (a[0].min(b[0]), a[0].max(b[0]));
    vec![r1, a[1].min(b[1]), r2.min(r1 + 999), a[1].max(b[1])]
}

/// The decision of `Sheet.rowVisible`: hidden rows and rows the AutoFilter excludes.
/// [allowed]/[shown] are per filtered column; [color_expected]/[color_actual] per colour column.
#[allow(clippy::too_many_arguments)]
pub fn row_visible_decision(
    hidden: bool,
    has_filter: bool,
    filter_row: i32,
    rows: i32,
    r: i32,
    allowed: &[Vec<String>],
    shown: &[String],
    color_expected: &[i32],
    color_actual: &[i32],
) -> bool {
    if hidden {
        return false;
    }
    if !has_filter {
        return true;
    }
    r <= filter_row
        || r >= rows
        || (allowed
            .iter()
            .enumerate()
            .all(|(i, set)| shown.get(i).is_some_and(|s| set.contains(s)))
            && color_expected
                .iter()
                .enumerate()
                .all(|(i, e)| color_actual.get(i) == Some(e)))
}

/// The part of a chart's range that the chart reads, `[r1, c1, r2, c2]`: a range from a file can name whole columns, or billions
/// of cells. A range of up to 1,000 rows and 100 columns stays as it is, with its empty cells. A larger one stops at the last
/// of the sheet's `rows` and `cols` in use, at the 32,000 points of a series and the 255 series that Excel draws, and at a
/// million cells.
pub fn chart_rect(r1: i32, c1: i32, r2: i32, c2: i32, rows: i32, cols: i32) -> [i32; 4] {
    let end = |a: i32, b: i32, keep: i32, used: i32, most: i32| {
        if b.saturating_sub(a) < keep { b } else { b.min(used.saturating_sub(1)).max(a).min(a.saturating_add(most)) }
    };
    let c2 = end(c1, c2, 100, cols, 255);
    let wide = c2.saturating_sub(c1).saturating_add(1).max(1);
    let r2 = end(r1, r2, 1000, rows, 32_000.min(1_000_000 / wide - 1));
    [r1, c1, r2, c2]
}

/// `Sheet.chartData` over the shown texts and numeric values (NaN = not a number) of the
/// spec's rectangle. Returns (categories, series names, series values).
pub fn chart_data_plan(
    r1: i32,
    c1: i32,
    r2: i32,
    c2: i32,
    header: bool,
    shown: &[Vec<String>],
    values: &[Vec<f64>],
    is_number: &[Vec<bool>],
) -> (Vec<String>, Vec<String>, Vec<Vec<f64>>) {
    let at = |grid: &[Vec<String>], r: i32, c: i32| -> String {
        grid.get((r - r1) as usize)
            .and_then(|row| row.get((c - c1) as usize))
            .cloned()
            .unwrap_or_default()
    };
    // No more rows and columns than the cells that came with it.
    let size = |n: usize, a: i32, b: i32| b.min(a.saturating_add(i32::try_from(n).unwrap_or(i32::MAX)).saturating_sub(1));
    let r2 = size(shown.len().max(values.len()), r1, r2);
    let c2 = size(shown.iter().map(Vec::len).chain(values.iter().map(Vec::len)).max().unwrap_or(0).max(1), c1, c2);
    let first = r1.saturating_add(i32::from(header));
    let multi = c2 > c1;
    let ser_cols: Vec<i32> = if multi { (c1 + 1..=c2).collect() } else { vec![c1] };
    let cats: Vec<String> = (first..=r2)
        .map(|r| if multi { at(shown, r, c1) } else { format!("{}", r - first + 1) })
        .collect();
    let mut names = Vec::new();
    let mut series = Vec::new();
    for (k, &c) in ser_cols.iter().enumerate() {
        let name = if header {
            let s = at(shown, r1, c);
            if is_blank(&s) { format!("Series {}", k + 1) } else { s }
        } else {
            format!("Series {}", k + 1)
        };
        names.push(name);
        series.push(
            (first..=r2)
                .map(|r| {
                    let is_num = is_number
                        .get((r - r1) as usize)
                        .and_then(|row| row.get((c - c1) as usize))
                        .copied()
                        .unwrap_or(false);
                    if is_num {
                        values
                            .get((r - r1) as usize)
                            .and_then(|row| row.get((c - c1) as usize))
                            .copied()
                            .unwrap_or(0.0)
                    } else {
                        0.0
                    }
                })
                .collect(),
        );
    }
    (cats, names, series)
}

// ---------------------------------------------------------------- Sheet find / sort / dedupe (Xlsx.kt)

/// `findCells`: keys of cells whose raw or shown text contains [q], in row/column order, at most [limit].
/// [keys] are cell keys, [raws]/[showns] parallel to them. Capital letters count only with [case]; [whole] asks for whole words.
pub fn find_cells_plan(keys: &[i64], raws: &[String], showns: &[String], q: &str, case: bool, whole: bool, limit: i64) -> Vec<i64> {
    let has = |l: &[String], i: usize| l.get(i).is_some_and(|v| !crate::edit::text::find(v, q, case, whole).is_empty());
    let mut hits: Vec<i64> = keys.iter().enumerate().filter(|(i, _)| has(raws, *i) || has(showns, *i)).map(|(_, &k)| k).collect();
    hits.sort_unstable();
    hits.truncate(usize::try_from(limit).unwrap_or(0));
    hits
}

/// `replaceCells`: each raw text with [q] replaced by [with], literally, by the same rule as [`find_cells_plan`].
/// Parallel to [raws]; unchanged cells come back as they were.
pub fn replace_cells_plan(raws: &[String], q: &str, with: &str, case: bool, whole: bool) -> Vec<String> {
    raws.iter()
        .map(|t| {
            let mut t = t.clone();
            for (a, b) in crate::edit::text::find(&t, q, case, whole).into_iter().rev() {
                t.replace_range(a..b, with);
            }
            t
        })
        .collect()
}

/// The match that the arrows of the Find bar go to from cell ([row], [col]): the next one (step 1), the one before (step -1), or the one
/// in the cell itself and else the next (step 0). It goes round at the ends. An index in [hits] (as [`find_cells_plan`] gives them), or -1.
pub fn next_cell(hits: &[i64], row: i32, col: i32, step: i32) -> i32 {
    let me = (i64::from(row) << 20) | i64::from(col);
    let at = match step {
        s if s < 0 => hits.iter().rposition(|&h| h < me).or(hits.len().checked_sub(1)),
        s => hits.iter().position(|&h| if s == 0 { h >= me } else { h > me }).or(if hits.is_empty() { None } else { Some(0) }),
    };
    at.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

/// `removeDuplicates` decision: (removed, keep) where removed is -1 when a merged range
/// overlaps, else how many rows go; keep lists the source rows that stay, in order.
/// [shown_rows] are the shown texts of rows r1..=r2 over columns c1..=c2; [merges] is
/// flattened [r1, c1, r2, c2] quadruples.
pub fn remove_duplicates_plan(
    shown_rows: &[Vec<String>],
    merges: &[i32],
    r1: i32,
    c1: i32,
    r2: i32,
    c2: i32,
    header: bool,
) -> (i32, Vec<i32>) {
    if r2 <= r1 || shown_rows.is_empty() {
        return (0, Vec::new());
    }
    let overlaps = merges.chunks_exact(4).any(|m| m[0] <= r2 && r1 <= m[2] && m[1] <= c2 && c1 <= m[3]);
    if overlaps {
        return (-1, Vec::new());
    }
    let start = r1.saturating_add(i32::from(header));
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut keep: Vec<i32> = Vec::new();
    // No more rows than came with it.
    let r2 = r2.min(r1.saturating_add(i32::try_from(shown_rows.len()).unwrap_or(i32::MAX)).saturating_sub(1));
    for r in start..=r2 {
        let row = shown_rows.get((r - r1) as usize).cloned().unwrap_or_default();
        if seen.insert(row) {
            keep.push(r);
        }
    }
    let removed = (i64::from(r2) - i64::from(start) + 1).max(0) as i32 - keep.len() as i32;
    (removed, keep)
}

/// One cell value for sorting: a number, a blank, or other (its shown text).
#[derive(Debug, Clone, PartialEq)]
pub struct SortValue {
    pub number: Option<f64>,
    pub blank: bool,
    pub text: String,
}

fn kotlin_double_cmp(a: f64, b: f64) -> std::cmp::Ordering {
    // Java Double.compareTo: NaN is greater than everything and equal to itself; -0.0 < 0.0.
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
    }
}

/// `sortRowsBy` order: the source rows start..=end in sorted order, or empty when a merged
/// range overlaps the data. [values] is per row (start..=end), per key column. Numbers come
/// before text, text compares case-insensitively, blanks last in both directions.
pub fn sort_rows_order(
    values: &[Vec<SortValue>],
    ascending: &[bool],
    merges: &[i32],
    start: i32,
    end: i32,
) -> Vec<i32> {
    if merges.chunks_exact(4).any(|m| m[2] >= start && m[0] <= end) {
        return Vec::new();
    }
    // A row with no values has nothing to sort by.
    let end = end.min(start.saturating_add(i32::try_from(values.len()).unwrap_or(i32::MAX)).saturating_sub(1));
    let mut order: Vec<i32> = (start..=end).collect();
    order.sort_by(|&a, &b| {
        let va = &values[(a - start) as usize];
        let vb = &values[(b - start) as usize];
        for (&asc, (x, y)) in ascending.iter().zip(va.iter().zip(vb)) {
            if x.blank != y.blank {
                return if x.blank {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                };
            }
            let o = match (x.number, y.number) {
                (Some(m), Some(n)) => kotlin_double_cmp(m, n),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => x.text.to_lowercase().cmp(&y.text.to_lowercase()),
            };
            if o != std::cmp::Ordering::Equal {
                return if asc { o } else { o.reverse() };
            }
        }
        std::cmp::Ordering::Equal
    });
    order
}

/// `splitDelimited`: splits on [delim], honouring double-quoted parts.
pub fn split_delimited_exact(text: &str, delim: char) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if quoted && ch == '"' && i + 1 < chars.len() && chars[i + 1] == '"' {
            cell.push('"');
            i += 1;
        } else if quoted && ch == '"' {
            quoted = false;
        } else if !quoted && ch == '"' && is_blank(&cell) {
            cell.clear();
            quoted = true;
        } else if !quoted && ch == delim {
            out.push(std::mem::take(&mut cell));
        } else {
            cell.push(ch);
        }
        i += 1;
    }
    out.push(cell);
    out
}

/// One cell to write: row, column, value (absolute, or relative where the caller says so).
#[derive(Debug, Clone, PartialEq)]
pub struct CellWrite {
    pub r: i32,
    pub c: i32,
    pub value: String,
}

/// `textToColumns` plan over the raw texts of rows r1..=r2 in one column: writes relative
/// to (r1, c), and the widest split in columns. Formula cells and merged rows are left alone.
pub fn text_to_columns_plan(
    raws: &[String],
    merged: &[bool],
    delim: char,
) -> (Vec<CellWrite>, i32) {
    let mut widest = 1i32;
    let mut writes = Vec::new();
    for (i, raw) in raws.iter().enumerate() {
        if raw.is_empty() || raw.starts_with('=') || merged.get(i).copied().unwrap_or(false) {
            continue;
        }
        let parts: Vec<String> = split_delimited_exact(raw, delim)
            .iter()
            .map(|p| trim_java(p).to_string())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        widest = widest.max(parts.len() as i32);
        for (j, p) in parts.into_iter().enumerate() {
            writes.push(CellWrite { r: i as i32, c: j as i32, value: p });
        }
    }
    (writes, widest)
}

const FILL_SERIES: [&[&str]; 4] = [
    &["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
    &[
        "January", "February", "March", "April", "May", "June", "July", "August", "September",
        "October", "November", "December",
    ],
    &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    &["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
];

/// `fillSeries`: the series [seeds] start, extended to [n] entries (the Kotlin rules, which
/// differ from `sheet_tools::fill_series`: no dates, a month/weekday cycle steps by one,
/// the first seed repeats when nothing else fits).
pub fn fill_series_exact(seeds: &[String], n: i32) -> Vec<String> {
    if seeds.is_empty() || n <= 0 {
        return Vec::new();
    }
    // No more than a sheet has rows.
    let n = n.min(1_048_576) as usize;
    let first = &seeds[0];
    let nums: Vec<Option<f64>> = seeds.iter().map(|s| crate::value::parse_number(s)).collect();
    if nums.len() >= 2 {
        if let (Some(a), Some(b)) = (nums[0], nums[1]) {
            let step = b - a;
            return (0..n).map(|i| crate::numfmt::fmt(a + step * i as f64)).collect();
        }
    }
    for list in FILL_SERIES {
        if let Some(at) = list.iter().position(|v| eq_ignore_case(v, trim_java(first))) {
            let titled = trim_java(first).chars().next().is_some_and(|c| c.is_uppercase());
            return (0..n)
                .map(|i| {
                    let v = list[(at + i) % list.len()];
                    if titled { v.to_string() } else { v.to_lowercase() }
                })
                .collect();
        }
    }
    if let Some((prefix, digits)) = trailing_digits(trim_java(first)) {
        if let Ok(start) = digits.parse::<i64>() {
            let second = seeds.get(1).and_then(|s| trailing_digits(trim_java(s)));
            let step = match second {
                Some((p2, d2)) if p2 == prefix => d2.parse::<i64>().unwrap_or(start + 1) - start,
                _ => 1,
            };
            return (0..n)
                .map(|i| {
                    let v = start + step * i as i64;
                    if v < 0 {
                        // Kotlin padStart on "-3" leaves it; the padding counts the sign.
                        let s = v.to_string();
                        format!("{prefix}{s:0>width$}", width = digits.len())
                    } else {
                        format!("{prefix}{v:0width$}", width = digits.len())
                    }
                })
                .collect();
        }
    }
    vec![first.clone(); n]
}

/// `^(.*?)(\d+)$`: the shortest prefix and the trailing digit run (all of it).
fn trailing_digits(s: &str) -> Option<(&str, &str)> {
    let digits = s.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    Some(s.split_at(s.len() - digits))
}

/// `fillDown`/`fillRight` plan over the raw grid of the range: writes relative to its
/// top-left. A formula seed is copied with its references moved.
pub fn fill_plan(grid: &[Vec<String>], down: bool) -> Vec<CellWrite> {
    let rows = grid.len() as i32;
    let cols = grid.first().map(|r| r.len()).unwrap_or(0) as i32;
    let len = if down { rows } else { cols };
    if len < 2 {
        return Vec::new();
    }
    let raw_at = |line: i32, i: i32| -> String {
        let (r, c) = if down { (i, line) } else { (line, i) };
        grid.get(r as usize)
            .and_then(|row| row.get(c as usize))
            .cloned()
            .unwrap_or_default()
    };
    let mut writes = Vec::new();
    for line in 0..if down { cols } else { rows } {
        let seeds = if !raw_at(line, 1).is_empty()
            && !raw_at(line, 0).starts_with('=')
            && !raw_at(line, 1).starts_with('=')
        {
            vec![raw_at(line, 0), raw_at(line, 1)]
        } else {
            vec![raw_at(line, 0)]
        };
        if seeds[0].is_empty() {
            continue;
        }
        let values = fill_series_exact(&seeds, len);
        for i in seeds.len() as i32..len {
            let (r, c) = if down { (i, line) } else { (line, i) };
            let v = if seeds[0].starts_with('=') {
                crate::refs::offset(&seeds[0], if down { i as i64 } else { 0 }, if down { 0 } else { i as i64 })
            } else {
                values[i as usize].clone()
            };
            writes.push(CellWrite { r, c, value: v });
        }
    }
    writes
}

// ---------------------------------------------------------------- SheetClip (Xlsx.kt)

fn tsv_cell(v: &str) -> String {
    if v.chars().any(|c| matches!(c, '\t' | '\n' | '"')) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// The tab-separated text `SheetClip.copy` gives other apps, from the shown grid.
pub fn clip_text(shown: &[Vec<String>]) -> String {
    shown
        .iter()
        .map(|row| row.iter().map(|c| tsv_cell(c)).collect::<Vec<_>>().join("\t"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `SheetClip.parse`: tab-separated text as rows of cells; quoted cells may hold tabs,
/// line breaks and doubled quotes. A final line break is ignored.
pub fn clip_parse(text: &str) -> Vec<Vec<String>> {
    let t = text.replace("\r\n", "\n");
    let t = t.strip_suffix('\n').unwrap_or(&t);
    if t.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = t.chars().collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if quoted && ch == '"' && i + 1 < chars.len() && chars[i + 1] == '"' {
            cell.push('"');
            i += 1;
        } else if quoted && ch == '"' {
            quoted = false;
        } else if !quoted && ch == '"' && is_blank(&cell) {
            cell.clear();
            quoted = true;
        } else if !quoted && ch == '\t' {
            row.push(std::mem::take(&mut cell));
        } else if !quoted && ch == '\n' {
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else {
            cell.push(ch);
        }
        i += 1;
    }
    row.push(cell);
    rows.push(row);
    rows
}

/// `SheetClip.paste` (mode 0), `pasteValues` (1) and `pasteTransposed` (2) plans: absolute
/// writes at ([r], [c]) and the pasted size (rows, columns). [own_text]/[own_raw] are the
/// block copied here, when the clipboard still holds it; its formulas move with the paste.
#[allow(clippy::too_many_arguments)]
pub fn clip_paste_plan(
    text: &str,
    own_text: Option<&str>,
    own_raw: &[Vec<String>],
    own_r0: i32,
    own_c0: i32,
    r: i32,
    c: i32,
    mode: i32,
) -> (Vec<CellWrite>, i32, i32) {
    let (writes, h, w) = clip_paste_all(text, own_text, own_raw, own_r0, own_c0, r, c, mode);
    // Cells past the edge of the sheet have no place.
    (writes.into_iter().filter(|w| (0..1_048_576).contains(&w.r) && (0..16_384).contains(&w.c)).collect(), h, w)
}

#[allow(clippy::too_many_arguments)]
fn clip_paste_all(
    text: &str,
    own_text: Option<&str>,
    own_raw: &[Vec<String>],
    own_r0: i32,
    own_c0: i32,
    r: i32,
    c: i32,
    mode: i32,
) -> (Vec<CellWrite>, i32, i32) {
    let own = own_text.is_some_and(|t| t == text);
    let mut writes = Vec::new();
    match mode {
        2 if own => {
            let h = own_raw.len() as i32;
            let w = own_raw.iter().map(|row| row.len()).max().unwrap_or(0) as i32;
            for i in 0..h {
                for j in 0..w {
                    let v = own_raw[i as usize].get(j as usize).cloned().unwrap_or_default();
                    let nv = if v.starts_with('=') {
                        crate::refs::offset(&v, i64::from(r) + i64::from(j) - i64::from(own_r0) - i64::from(i), i64::from(c) + i64::from(i) - i64::from(own_c0) - i64::from(j))
                    } else {
                        v
                    };
                    writes.push(CellWrite { r: r.saturating_add(j), c: c.saturating_add(i), value: nv });
                }
            }
            (writes, w, h)
        }
        2 => {
            let cells = clip_parse(text);
            let w = cells.iter().map(|row| row.len()).max().unwrap_or(0) as i32;
            for (i, row) in cells.iter().enumerate() {
                for j in 0..w {
                    writes.push(CellWrite {
                        r: r.saturating_add(j),
                        c: c.saturating_add(i as i32),
                        value: row.get(j as usize).cloned().unwrap_or_default(),
                    });
                }
            }
            let h = cells.len() as i32;
            (writes, w, h)
        }
        1 => {
            let cells = clip_parse(if own { own_text.unwrap_or(text) } else { text });
            paste_cells(&cells, r, c, &mut writes)
        }
        _ => {
            if own {
                let cells: Vec<Vec<String>> = own_raw
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|v| {
                                if v.starts_with('=') {
                                    crate::refs::offset(v, i64::from(r) - i64::from(own_r0), i64::from(c) - i64::from(own_c0))
                                } else {
                                    v.clone()
                                }
                            })
                            .collect()
                    })
                    .collect();
                paste_cells(&cells, r, c, &mut writes)
            } else {
                paste_cells(&clip_parse(text), r, c, &mut writes)
            }
        }
    }
}

fn paste_cells(
    cells: &[Vec<String>],
    r: i32,
    c: i32,
    writes: &mut Vec<CellWrite>,
) -> (Vec<CellWrite>, i32, i32) {
    for (i, row) in cells.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            writes.push(CellWrite { r: r.saturating_add(i as i32), c: c.saturating_add(j as i32), value: v.clone() });
        }
    }
    let size = (
        cells.len() as i32,
        cells.iter().map(|row| row.len()).max().unwrap_or(0) as i32,
    );
    (std::mem::take(writes), size.0, size.1)
}

// ---------------------------------------------------------------- Slides model ops (Pptx.kt)

/// `Effects.fromPptx`: PowerPoint presetID -> effect (0 fade, 1 appear, 2 fly in, 3 zoom, 4 wipe).
pub fn effect_from_pptx(id: Option<i32>) -> i32 {
    match id {
        Some(1) => 1,
        Some(2) | Some(42) | Some(47) => 2,
        Some(21) | Some(23) | Some(53) => 3,
        Some(22) => 4,
        _ => 0,
    }
}
/// `Effects.fromOdf`: an ODF entrance preset name -> effect.
pub fn effect_from_odf(id: Option<&str>) -> i32 {
    match id.map(|s| s.strip_prefix("ooo-entrance-").unwrap_or(s)) {
        Some("appear") => 1,
        Some("fly-in") | Some("fly-in-slow") | Some("ascend") | Some("rise-up") => 2,
        Some("zoom") | Some("grow-and-turn") | Some("fade-in-and-zoom") => 3,
        Some("wipe") | Some("venetian-blinds") => 4,
        _ => 0,
    }
}

/// `SlideLayouts.textFor`: the text for a layout box ([which]: 0 title, 1 subtitle, 2 body,
/// 3 second body, 4/5 headings, 6 picture) from [texts], with the old three-text fallbacks.
pub fn slide_layout_text_for(layout: i32, which: i32, texts: &[String]) -> String {
    if let Some(t) = texts.get(which as usize) {
        if which >= 0 {
            return t.clone();
        }
    }
    let body: Vec<&str> = texts
        .get(2)
        .map(|s| s.lines().filter(|l| !is_blank(l)).collect())
        .unwrap_or_default();
    match which {
        3 => body.iter().skip((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n"),
        2 => {
            if layout == 5 || layout == 6 {
                body.iter().take((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n")
            } else {
                texts.get(2).cloned().unwrap_or_default()
            }
        }
        4 | 5 => texts.get(1).cloned().unwrap_or_default(),
        6 => "Picture".to_string(),
        _ => String::new(),
    }
}

/// One shape of an outline deck (`outlineToDeck`): fractions of the slide, an optional fill,
/// and its text lines (text, size, bold, colour, bullet).
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fill: Option<i32>,
    pub center: bool,
    pub lines: Vec<(String, f32, bool, i32, bool)>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineSlide {
    pub bg: i32,
    pub notes: String,
    pub shapes: Vec<OutlineShape>,
}

/// `outlineToDeck`: editable outline slides in a theme (bg, title, body, accent colours)
/// become a deck: a title slide first when it has no body, content slides after.
pub fn outline_to_deck_plan(
    titles: &[String],
    bodies: &[String],
    notes: &[String],
    theme: (i32, i32, i32, i32),
) -> Vec<OutlineSlide> {
    let (bg, title_c, body_c, accent) = theme;
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let body: Vec<&str> = bodies
                .get(i)
                .map(|s| s.lines().filter(|l| !is_blank(l)).collect())
                .unwrap_or_default();
            let shape = |x, y, w, h, fill, center, lines| OutlineShape {
                x,
                y,
                w,
                h,
                fill,
                center,
                lines,
            };
            let shapes = if i == 0 && body.is_empty() {
                vec![
                    shape(
                        0.08,
                        0.33,
                        0.84,
                        0.26,
                        None,
                        true,
                        vec![(
                            if is_blank(title) { "Title".to_string() } else { title.clone() },
                            54.0,
                            true,
                            title_c,
                            false,
                        )],
                    ),
                    shape(0.42, 0.62, 0.16, 0.014, Some(accent), false, Vec::new()),
                ]
            } else {
                vec![
                    shape(
                        0.06,
                        0.07,
                        0.88,
                        0.2,
                        None,
                        false,
                        vec![(
                            if is_blank(title) { "Untitled".to_string() } else { title.clone() },
                            38.0,
                            true,
                            title_c,
                            false,
                        )],
                    ),
                    shape(0.06, 0.285, 0.12, 0.014, Some(accent), false, Vec::new()),
                    shape(
                        0.06,
                        0.33,
                        0.88,
                        0.6,
                        None,
                        false,
                        body.iter()
                            .map(|l| (trim_java(l).to_string(), 24.0, false, body_c, true))
                            .collect(),
                    ),
                ]
            };
            OutlineSlide {
                bg,
                notes: notes.get(i).cloned().unwrap_or_default(),
                shapes,
            }
        })
        .collect()
}

// ---------------------------------------------------------------- RustDoc stand-ins

/// The decision part of `RustDoc.model`: which read paragraphs the model keeps, and which
/// kept paragraphs lose their page break to a kept stand-in. [kept] says the paragraph was
/// made (a picture the platform cannot read was not); stand-ins are decided here. [trim_end]
/// drops empty paragraphs at the end when some paragraph was left out.
pub fn rust_doc_plan(
    stand_in: &[bool],
    has_image: &[bool],
    kept: &[bool],
    page_break: &[bool],
    text_empty: &[bool],
    is_block: &[bool],
    break_block: &[bool],
    trim_end: bool,
) -> (Vec<bool>, Vec<bool>) {
    let n = stand_in.len();
    let mut keep: Vec<bool> = (0..n).map(|k| !stand_in[k] && kept.get(k).copied().unwrap_or(false)).collect();
    let mut clear_break = vec![false; n];
    for k in 0..n {
        if !stand_in[k] {
            continue;
        }
        let mut j = k + 1;
        let mut shown = false;
        while j < n && has_image.get(j).copied().unwrap_or(false) && !stand_in[j] {
            if keep[j] {
                shown = true;
            }
            j += 1;
        }
        if shown {
            continue;
        }
        keep[k] = true;
        if page_break.get(k).copied().unwrap_or(false) {
            for q in j..n {
                // Only paragraphs already made at this point count: non-stand-ins that were
                // kept (later stand-ins are not made yet), without picture or table
                // ([break_block]; a text box does not block this, as in the Kotlin code).
                if stand_in[q] || !keep[q] {
                    continue;
                }
                if !break_block.get(q).copied().unwrap_or(false) {
                    clear_break[q] = true;
                    break;
                }
            }
        }
    }
    if trim_end && keep.iter().filter(|&&k| k).count() < n {
        let mut kept_idx: Vec<usize> = (0..n).filter(|&k| keep[k]).collect();
        while kept_idx.len() > 1 {
            let Some(&last) = kept_idx.last() else { break };
            if text_empty.get(last).copied().unwrap_or(false)
                && !is_block.get(last).copied().unwrap_or(false)
            {
                keep[last] = false;
                kept_idx.pop();
            } else {
                break;
            }
        }
    }
    (keep, clear_break)
}

/// `TableData.addCol` width rule: when there is a width per column, the new column gets the
/// average width. Returns the new widths, or None when widths are not per-column.
pub fn table_col_width_insert(widths: &[f32], at: i32, col_count: i32) -> Option<Vec<f32>> {
    if widths.len() as i32 != col_count || widths.is_empty() {
        return None;
    }
    let avg = widths.iter().sum::<f32>() / widths.len() as f32;
    let mut out = widths.to_vec();
    out.insert(at.clamp(0, widths.len() as i32) as usize, avg);
    Some(out)
}

/// `DocModel.addCaption` numbering: captions of this kind already in the document, plus one.
pub fn caption_number(style_ids: &[Option<String>], texts: &[String], kind: &str) -> i32 {
    let prefix = format!("{kind} ");
    style_ids
        .iter()
        .zip(texts)
        .filter(|(id, t)| id.as_deref() == Some("Caption") && t.starts_with(&prefix))
        .count() as i32
        + 1
}

/// `DocModel.customStyles`: the user's style names from the style ids, sorted.
pub fn custom_style_names(ids: &[String]) -> Vec<String> {
    let mut names: Vec<String> = ids
        .iter()
        .filter_map(|id| id.strip_prefix("VofficeCustom:").map(|n| n.to_string()))
        .collect();
    // Kotlin sorted() compares UTF-16 units.
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names
}

/// `Sheet.setHidden`: the hidden rows/columns list after hiding or showing a..=b
/// (kept sorted, without repeats, when hiding).
pub fn hidden_update(list: &[i32], a: i32, b: i32, hide: bool) -> Vec<i32> {
    let (lo, hi) = (a.min(b), a.max(b));
    if hide {
        // Inside the sheet; a set, because a look through the list for each of 100,000 rows took minutes.
        let mut out: std::collections::BTreeSet<i32> = list.iter().copied().collect();
        out.extend(lo.max(0)..=hi.min(1_048_575));
        out.into_iter().collect()
    } else {
        list.iter().copied().filter(|i| *i < lo || *i > hi).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, b: bool) -> Run {
        Run { text: text.to_string(), b, ..Default::default() }
    }

    #[test]
    fn table_fractions_huge_widths_stay_finite() {
        let f = table_fractions(&[1e38, 1e38], 2);
        assert!(f.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!((f.iter().sum::<f32>() - 1.0).abs() < 0.001);
        let f = table_fractions(&[f32::NAN, -1.0, f32::INFINITY], 3);
        assert!(f.iter().all(|v| v.is_finite() && *v >= 0.0));
    }

    #[test]
    fn dedupe_name_case_insensitive() {
        let taken = vec!["report.docx".to_string()];
        assert_eq!(dedupe_name("Report.docx", &[]), "Report.docx");
        assert_eq!(dedupe_name("report.docx", &taken), "report (1).docx");
        assert_eq!(dedupe_name("README", &["readme".to_string()]), "README (1)");
        assert_eq!(dedupe_name(".hidden", &[".hidden".to_string()]), ".hidden (1)");
    }

    #[test]
    fn runs_edit_keeps_formatting() {
        let runs = vec![run("hello ", false), run("world", true)];
        assert_eq!(runs_plain(&runs_edit(&runs, "hello brave world", None)), "hello brave world");
        let edited = runs_edit(&runs, "hello WORLD", None);
        assert_eq!(edited.len(), 2);
        assert!(edited[1].b);
        // Typing at the end of a bold word stays bold.
        let typed = runs_edit(&runs, "hello world!", None);
        assert!(typed[1].b && typed[1].text == "world!");
    }

    #[test]
    fn runs_edit_tracked_marks_changes() {
        let runs = vec![run("the cat sat", false)];
        let (out, cursor) = runs_edit_tracked(&runs, "the dog sat", None, 7);
        assert_eq!(runs_plain(&out), "the catdog sat");
        assert_eq!(out.iter().find(|r| r.text == "cat").unwrap().rev, 2);
        assert_eq!(out.iter().find(|r| r.text == "dog").unwrap().rev, 1);
        assert_eq!(cursor, 10);
        // Backspace: cursor goes before the deleted text.
        let (out, cursor) = runs_edit_tracked(&runs, "the cat sa", None, 11);
        assert_eq!(runs_plain(&out), "the cat sat");
        assert_eq!(cursor, 10);
    }

    #[test]
    fn find_literal_ascii_fold_whole_words() {
        assert_eq!(find_in_text("Cat cat CAT scatter", "cat", false, true), vec![(0, 3), (4, 7), (8, 11)]);
        assert_eq!(find_in_text("Cat cat", "cat", true, false), vec![(4, 7)]);
        // Regex case folding is ASCII only: K (Kelvin) does not match k.
        assert!(find_in_text("\u{212A}", "k", false, false).is_empty());
        // Positions count UTF-16 units: an emoji before a match moves it by two.
        assert_eq!(find_in_text("😀 cat 😀 cat", "cat", false, true), vec![(3, 6), (10, 13)]);
        let (texts, n) = find_replace_texts(&["aA a".to_string()], "a", "b", false, false);
        assert_eq!((texts, n), (vec!["bb b".to_string()], 3));
    }

    #[test]
    fn text_case_modes() {
        assert_eq!(text_case_apply("hello WORLD. bye NOW", 0), "Hello world. Bye now");
        assert_eq!(text_case_apply("don't STOP", 3), "Don't Stop");
        assert_eq!(text_case_apply("AbC", 4), "aBc");
        assert_eq!(text_case_apply("ß İ", 2), "ß İ");
        assert_eq!(text_case_word_at("hi there you", 5), vec![3, 8]);
    }

    #[test]
    fn lists_and_notes() {
        assert_eq!(doc_list_number(1, 28), "ab.");
        assert_eq!(doc_list_number(2, 14), "xiv.");
        assert_eq!(doc_list_bullet(4), "◦");
        // Bullet, numbered, numbered, deeper numbered, back up.
        let nums = doc_list_numbers(&[7, 8, 8, 8, 8], &[0, 0, 0, 1, 0], &[false; 5]);
        assert_eq!(nums, vec![0, 1, 2, 1, 3]);
        assert_eq!(notes_sup(12), "¹²");
        assert_eq!(notes_number("¹²"), 12);
        assert_eq!(
            notes_split("a¹ b³", 2),
            vec![("a".to_string(), 0), ("¹".to_string(), 1), (" b³".to_string(), 0)]
        );
        assert_eq!(bookmark_clean(" 1 my mark! "), "_1_my_mark_");
    }

    #[test]
    fn table_ops() {
        let rows = vec![
            vec!["Name".to_string(), "Qty".to_string()],
            vec!["b".to_string(), "10".to_string()],
            vec!["a".to_string(), "2".to_string()],
        ];
        assert_eq!(table_sort_order(&rows, 1, true, true), vec![0, 2, 1]);
        assert_eq!(table_transpose(&rows)[0], vec!["Name", "b", "a"]);
        assert_eq!(table_fractions(&[1.0, 3.0], 2), vec![0.25, 0.75]);
        let (rs, cs, text) = table_merge_plan(&rows, 1, 0, 2, 2);
        assert_eq!((rs, cs), (2, 2));
        assert_eq!(text.as_deref(), Some("b\n10\na\n2"));
        assert_eq!(table_covered_by(&[(1 << 16) | 0], &[2, 2], 2, 1), vec![1, 0]);
        assert_eq!(table_shift_keys(&[0, 1 << 16, 2 << 16], true, 1, -1), vec![0, -1, 1 << 16]);
    }

    #[test]
    fn markdown_round_trip() {
        let (paras, notes) = read_text_doc("# Title\n\nHello **bold** and [a link](https://x.y).\n\n- one\n- two\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\nNote[^1].\n\n[^1]: the note\n", true);
        assert_eq!(notes, vec!["the note"]);
        assert_eq!(paras[0].style, PStyle::H1.index() as i32);
        assert!(paras[1].runs.iter().any(|r| r.b && r.text == "bold"));
        assert!(paras[1].runs.iter().any(|r| r.link.as_deref() == Some("https://x.y")));
        assert_eq!(paras[4].table, vec![vec!["A", "B"], vec!["1", "2"]]);
        let md = doc_to_markdown(&paras, &notes);
        assert!(md.contains("# Title"), "{md}");
        assert!(md.contains("**bold**"), "{md}");
        assert!(md.contains("[^1]: the note"), "{md}");
        let (again, _) = read_text_doc(&md, true);
        assert_eq!(again.len(), paras.len());
    }

    #[test]
    fn markdown_escapes_literals() {
        let paras = vec![TextPara::of(PStyle::Body, vec![Run::plain("2*3 and #tag")])];
        let md = doc_to_markdown(&paras, &[]);
        assert_eq!(md, "2\\*3 and #tag\n");
        let (back, _) = read_text_doc(&md, true);
        assert_eq!(back[0].text(), "2*3 and #tag");
    }

    #[test]
    fn plain_text_cut_and_join() {
        let long = "word ".repeat(1000);
        let (paras, _) = read_text_doc(&format!("{long}\nshort"), false);
        assert!(paras.len() > 2);
        assert!(paras[1].joined);
        let plain = doc_to_plain(&paras, &[]);
        assert_eq!(plain, format!("{long}\nshort"));
        assert_eq!(doc_word_count(&["one two".to_string(), "three".to_string()]), 3);
    }

    #[test]
    fn sheet_refs_and_goto() {
        assert_eq!(col_name_exact(27), "AB");
        assert_eq!(col_index_exact("AB"), 27);
        assert_eq!(parse_ref_exact("$b$3"), vec![2, 1]);
        assert_eq!(parse_ref_exact("A0"), vec![-1, 0]);
        assert_eq!(parse_range_ref("C9:A1"), vec![0, 0, 8, 2]);
        assert!(parse_range_ref("A0").is_empty());
        let go = resolve_go_to("'My data'!$B$12:$D$20", &[], &[]).unwrap();
        assert_eq!(go.sheet.as_deref(), Some("My data"));
        assert_eq!((go.r1, go.c1, go.r2, go.c2), (11, 1, 19, 3));
        let go = resolve_go_to(
            "Rate",
            &["rate".to_string()],
            &["Data!B2".to_string()],
        )
        .unwrap();
        assert_eq!(go.sheet.as_deref(), Some("Data"));
        assert!(sheet_name_ok("Data", &["Sheet1".to_string()]));
        assert!(!sheet_name_ok("a/b", &[]));
        assert_eq!(duplicate_sheet_name("Data", &["Data".to_string(), "data (2)".to_string()]), "Data (3)");
    }

    #[test]
    fn sheet_rules() {
        assert!(cond_meets(0, "5", "", Some(7.0), "7"));
        assert!(!cond_meets(0, "5", "", None, "x"));
        assert!(cond_meets(8, "cat", "", None, "Scatter"));
        assert!(cond_meets(9, "", "", None, " "));
        assert!(validation_compare(6, 5.0, "1", "10"));
        assert!(validation_compare(6, 5.0, "=A1", "10")); // formula bound passes
        assert!(!validation_ok(1, 6, "1", "10", "5.5", &[]));
        assert!(validation_ok(0, 6, "", "", "yes", &["Yes".to_string()]));
        assert_eq!(choices_range("=$F$1:$F$3"), vec![0, 5, 2, 5]);
        assert!(choices_range("=Other!$F$1:$F$3").is_empty());
    }

    #[test]
    fn sheet_sort_dedupe_fill_clip() {
        let shown = vec![
            vec!["a".to_string()],
            vec!["b".to_string()],
            vec!["a".to_string()],
        ];
        assert_eq!(remove_duplicates_plan(&shown, &[], 0, 0, 2, 0, false), (1, vec![0, 1]));
        assert_eq!(remove_duplicates_plan(&shown, &[0, 0, 2, 0], 0, 0, 2, 0, false).0, -1);
        let values = vec![
            vec![SortValue { number: None, blank: false, text: "b".to_string() }],
            vec![SortValue { number: Some(2.0), blank: false, text: "2".to_string() }],
            vec![SortValue { number: None, blank: true, text: String::new() }],
        ];
        assert_eq!(sort_rows_order(&values, &[true], &[], 0, 2), vec![1, 0, 2]);
        assert_eq!(sort_rows_order(&values, &[false], &[], 0, 2), vec![0, 1, 2]);
        assert_eq!(
            split_delimited_exact("a,\"b,c\",d", ','),
            vec!["a", "b,c", "d"]
        );
        assert_eq!(
            fill_series_exact(&["Jan".to_string()], 3),
            vec!["Jan", "Feb", "Mar"]
        );
        assert_eq!(
            fill_series_exact(&["item 007".to_string()], 3),
            vec!["item 007", "item 008", "item 009"]
        );
        assert_eq!(fill_series_exact(&["2".to_string(), "5".to_string()], 4), vec!["2", "5", "8", "11"]);
        assert_eq!(clip_parse("a\t\"b\tc\"\n1\t2\n"), vec![vec!["a", "b\tc"], vec!["1", "2"]]);
        assert_eq!(clip_text(&[vec!["a\tb".to_string()]]), "\"a\tb\"");
    }

    #[test]
    fn slide_ops() {
        assert_eq!(effect_from_pptx(Some(10)), 0);
        assert_eq!(effect_from_pptx(Some(53)), 3);
        assert_eq!(effect_from_odf(Some("ooo-entrance-fly-in")), 2);
        let texts = vec!["T".to_string(), "S".to_string(), "a\nb\nc".to_string()];
        assert_eq!(slide_layout_text_for(5, 3, &texts), "c");
        // The body box itself gets the whole body text (the Kotlin quirk: only the
        // second box, whose text is missing, is filled from the split).
        assert_eq!(slide_layout_text_for(5, 2, &texts), "a\nb\nc");
        assert_eq!(slide_layout_text_for(8, 6, &texts), "Picture");
        let deck = outline_to_deck_plan(
            &["Hello".to_string(), "".to_string()],
            &["".to_string(), "one\ntwo".to_string()],
            &["n".to_string(), "".to_string()],
            (1, 2, 3, 4),
        );
        assert_eq!(deck[0].shapes[0].lines[0].0, "Hello");
        assert!(deck[0].shapes[0].center);
        assert_eq!(deck[1].shapes[0].lines[0].0, "Untitled");
        assert_eq!(deck[1].shapes[2].lines.len(), 2);
    }

    #[test]
    fn rust_doc_stand_in_plan() {
        // Stand-in, unreadable picture, text: stand-in kept, text loses its page break.
        let (keep, clear) = rust_doc_plan(
            &[true, false, false],
            &[false, true, false],
            &[false, false, true],
            &[true, false, true],
            &[true, false, false],
            &[false, true, false],
            &[false, true, false],
            false,
        );
        assert_eq!(keep, vec![true, false, true]);
        assert_eq!(clear, vec![false, false, true]);
        // Readable picture: stand-in dropped.
        let (keep, _) = rust_doc_plan(
            &[true, false],
            &[false, true],
            &[false, true],
            &[false, false],
            &[true, false],
            &[false, true],
            &[false, true],
            false,
        );
        assert_eq!(keep, vec![false, true]);
    }
}

#[cfg(test)]
mod undo_steps {
    use super::*;

    #[test]
    fn undo_keeps_100_steps_within_the_memory_limit() {
        assert_eq!(snap_trim_drop(&[10; 100]), 0);
        assert_eq!(snap_trim_drop(&[10; 130]), 30);
        // Big steps: the memory limit drops more, but the newest step always stays.
        assert_eq!(snap_trim_drop(&[1_000_000; 5]), 4);
        assert_eq!(snap_trim_drop(&[2_000_000]), 0);
    }
}
