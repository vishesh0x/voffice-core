//! Small pure-logic modules ported from Kotlin (`shared/.../core/`), so every platform shares one implementation:
//! smart batch-scan gating, book gutter split, business-card parsing, scan file names, PDF text reflow,
//! page-character selection geometry, OCR script choice and scan quality. Behaviour matches the Kotlin originals,
//! including quirks; the Kotlin classes are now thin wrappers over these functions via UniFFI.
//! No regex crate (the core keeps its dependency list small): the matchers below are hand-written equivalents.

use crate::pdf::OcrLine;

// ---------- BatchGate: smart batch scanning ----------

pub const BATCH_MOVED: f64 = 0.08;
pub const BATCH_CHANGED: f32 = 0.05;
pub const BATCH_GRID: usize = 8;

/// Mean absolute difference of two frame "looks"; 1.0 when they cannot be compared.
pub fn batch_difference(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
}

/// Mean brightness (0..1) of GRID x GRID cells of a Y plane, sparsely sampled.
pub fn batch_look(y: &[u8], w: i32, h: i32, row_stride: i32) -> Vec<f32> {
    let (w, h) = (w.max(0) as usize, h.max(0) as usize);
    let mut sum = vec![0f32; BATCH_GRID * BATCH_GRID];
    let mut n = vec![0usize; BATCH_GRID * BATCH_GRID];
    // A frame that is not all there has no look.
    if w == 0 || h == 0 || y.is_empty() {
        return sum;
    }
    let (w, h) = (w.min(1 << 16), h.min(1 << 16));
    let step = (w.min(h) / 96).max(w.max(h) / 4096).max(1);
    let mut yy = 0;
    while yy < h {
        let cy = yy * BATCH_GRID / h;
        let mut xx = 0;
        while xx < w {
            let i = yy as i64 * row_stride as i64 + xx as i64;
            if i >= 0 && (i as usize) < y.len() {
                let c = cy * BATCH_GRID + xx * BATCH_GRID / w;
                sum[c] += y[i as usize] as f32 / 255.0;
                n[c] += 1;
            }
            xx += step;
        }
        yy += step;
    }
    (0..BATCH_GRID * BATCH_GRID).map(|i| if n[i] == 0 { 0.0 } else { sum[i] / n[i] as f32 }).collect()
}

/// True when Auto may count towards the next shot: the page moved to a new place or its content changed.
/// `shot_quad`/`quad` are flat corner lists (x0,y0,x1,y1,...) in 0..1 frame coordinates.
pub fn batch_gate_frame(shot_quad: &[f32], shot_look: &[f32], quad: &[f32], look: &[f32]) -> bool {
    let corners = (shot_quad.len() / 2).min(quad.len() / 2);
    if corners == 0 {
        return true;
    }
    let moved: f64 = (0..corners)
        .map(|i| {
            let dx = (shot_quad[i * 2] - quad[i * 2]) as f64;
            let dy = (shot_quad[i * 2 + 1] - quad[i * 2 + 1]) as f64;
            (dx * dx + dy * dy).sqrt()
        })
        .sum::<f64>()
        / corners as f64;
    moved > BATCH_MOVED || (!shot_look.is_empty() && batch_difference(shot_look, look) > BATCH_CHANGED)
}

// ---------- BookSplit: gutter of an open book ----------

/// Where to split (0..1) from mean column brightness: the darkest smoothed column in the middle fifth,
/// when it is clearly darker than the pages around it; otherwise the middle.
pub fn book_gutter(columns: &[f32]) -> f32 {
    let n = columns.len();
    if n < 10 {
        return 0.5;
    }
    let r = (n / 100).max(1);
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let (mut s, mut c) = (0f32, 0usize);
            for j in i.saturating_sub(r)..=(i + r).min(n - 1) {
                s += columns[j];
                c += 1;
            }
            s / c as f32
        })
        .collect();
    let from = (n as f32 * 0.4) as usize;
    let to = ((n as f32 * 0.6) as usize).max(from + 1).min(n);
    let mut best = from;
    for i in from..to {
        if smooth[i] < smooth[best] {
            best = i;
        }
    }
    let mut around: Vec<f32> = smooth[..from].iter().chain(&smooth[to..]).copied().collect();
    around.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let typical = around[around.len() / 2];
    if typical - smooth[best] > 0.04 * typical {
        (best as f32 + 0.5) / n as f32
    } else {
        0.5
    }
}

/// The two halves of a page quad (TL,TR,BR,BL flat) cut at `t` across the top and bottom edges:
/// returns 16 numbers, left quad then right quad.
pub fn book_halves(corners: &[f32], t: f32) -> Vec<f32> {
    if corners.len() < 8 {
        return Vec::new();
    }
    let p = |i: usize| (corners[i * 2], corners[i * 2 + 1]);
    let (tl, tr, br, bl) = (p(0), p(1), p(2), p(3));
    let lerp = |a: (f32, f32), b: (f32, f32)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let top = lerp(tl, tr);
    let bottom = lerp(bl, br);
    [tl, top, bottom, bl, top, tr, br, bottom].iter().flat_map(|q| [q.0, q.1]).collect()
}

// ---------- ScanNames: file names from what the page says ----------

const NAME_MAX_LEN: usize = 48;

/// Characters a file name cannot hold or that read as noise are dropped; runs of spaces become one.
/// Mirrors the Kotlin regexes: `[\\/:*?"<>|\p{Cntrl}]` then `[^\p{L}\p{M}\p{N} &.,'()\-]`, whitespace collapsed.
pub fn scan_name_clean(s: &str) -> String {
    let kept: String = s
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else if c.is_alphanumeric() || is_mark(c) || " &.,'()-".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let collapsed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_matches(|c| matches!(c, '.' | ',' | '-' | ' ')).to_string()
}

fn shorten(s: &str) -> String {
    if s.chars().count() <= NAME_MAX_LEN {
        return s.to_string();
    }
    let cut: String = s.chars().take(NAME_MAX_LEN).collect();
    match cut.rfind(' ') {
        Some(sp) if sp > NAME_MAX_LEN / 2 => cut[..sp].trim().to_string(),
        _ => cut.trim().to_string(),
    }
}

/// A title from the recognised lines: among the first wordy lines, the one in the largest type.
pub fn scan_name_suggest(lines: &[OcrLine]) -> Option<String> {
    let mut best: Option<(String, i32)> = None;
    for l in lines.iter().take(12) {
        let t = scan_name_clean(&l.text);
        let letters = t.chars().filter(|c| c.is_alphabetic()).count();
        let digits = t.chars().filter(|c| c.is_numeric()).count();
        if letters < 3 || digits > letters || t.split(' ').count() > 8 {
            continue;
        }
        let height = l.b - l.t;
        if best.as_ref().map_or(true, |(_, h)| height > *h) {
            best = Some((t, height));
        }
    }
    best.map(|(t, _)| shorten(&t))
}

// ---------- BusinessCard: contact details from a scanned card ----------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardContact {
    pub name: Option<String>,
    pub company: Option<String>,
    pub title: Option<String>,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    pub website: Option<String>,
}

const COMPANY_WORDS: &[&str] = &[
    "ltd", "limited", "inc", "llc", "llp", "pvt", "gmbh", "corp", "corporation", "company", "technologies",
    "solutions", "services", "group", "studio", "labs", "industries", "associates", "enterprises", "consulting",
    "bank", "university", "hospital", "agency",
];
const JOB_WORDS: &[&str] = &[
    "manager", "director", "engineer", "ceo", "cto", "cfo", "coo", "founder", "co-founder", "officer", "designer",
    "developer", "consultant", "head", "lead", "president", "partner", "executive", "analyst", "architect",
    "advocate", "doctor", "professor", "sales", "marketing", "owner", "proprietor", "specialist", "associate",
    "intern", "accountant",
];
const TLDS: &[&str] = &[
    "com", "net", "org", "in", "io", "co", "app", "dev", "biz", "info", "me", "ai", "uk", "us", "de", "fr", "eu",
    "au", "ca", "edu", "gov",
];

/// Word-boundary, case-insensitive search for any of `words` (plus the dotted forms "co."/"dr." the Kotlin regex had).
fn contains_word(text: &str, words: &[&str], dotted: &[&str]) -> bool {
    let lower = text.to_lowercase();
    let bytes: Vec<char> = lower.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    for w in words.iter().chain(dotted) {
        let needle: Vec<char> = w.chars().collect();
        if needle.len() > bytes.len() {
            continue;
        }
        for i in 0..=bytes.len() - needle.len() {
            if bytes[i..i + needle.len()] == needle[..]
                && (i == 0 || !is_word(bytes[i - 1]))
                && (i + needle.len() >= bytes.len() || !is_word(bytes[i + needle.len()]))
            {
                return true;
            }
        }
    }
    false
}

fn find_emails(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '|' | ',' | ';')) {
        let token = token.trim_matches(|c| matches!(c, '.' | ':' | '"'));
        if let Some((local, domain)) = token.split_once('@') {
            let ok_local = !local.is_empty()
                && local.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c));
            let ok_domain = domain.contains('.')
                && domain.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
                && domain.rsplit('.').next().map_or(false, |t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()));
            if ok_local && ok_domain {
                out.push(token.to_string());
            }
        }
    }
    out
}

fn find_website(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let token = raw.trim_matches(|c| matches!(c, '(' | ')' | '<' | '>' | '|' | ','));
        let lower = token.to_lowercase();
        let host_part = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or(&lower);
        let has_scheme = host_part.len() != lower.len();
        let host = host_part.split('/').next().unwrap_or("");
        let labels: Vec<&str> = host.split('.').collect();
        let valid_host = labels.len() >= 2
            && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        if !valid_host {
            continue;
        }
        let is_www = host.starts_with("www.");
        let tld_ok = labels.last().map_or(false, |t| TLDS.contains(t) || (is_www && t.len() >= 2));
        if has_scheme || is_www || tld_ok {
            return Some(token.trim_end_matches(['.', ',']).to_string());
        }
    }
    None
}

fn find_phones(text: &str) -> Vec<String> {
    // Kotlin: \+?\(?\d[\d\s().-]{6,}\d, then keep 7..=15 digits.
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start_ok = chars[i].is_ascii_digit()
            || ((chars[i] == '+' || chars[i] == '(')
                && chars.get(i + 1).map_or(false, |c| c.is_ascii_digit() || *c == '('));
        if !start_ok {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len()
            && (chars[j].is_ascii_digit() || chars[j].is_whitespace() || matches!(chars[j], '(' | ')' | '.' | '-' | '+'))
        {
            j += 1;
        }
        let mut end = j;
        while end > i && !chars[end - 1].is_ascii_digit() {
            end -= 1;
        }
        if end > i + 7 {
            let candidate: String = chars[i..end].iter().collect::<String>().trim().to_string();
            let digits = candidate.chars().filter(|c| c.is_ascii_digit()).count();
            if (7..=15).contains(&digits) {
                out.push(candidate);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn strip_emails(text: &str) -> String {
    let mut s = text.to_string();
    for e in find_emails(text) {
        s = s.replace(&e, " ");
    }
    s
}

fn distinct(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// Reads the lines of a card; the name is the line in the largest type that looks like a person's name.
pub fn business_card_parse(lines: &[OcrLine]) -> CardContact {
    let emails = distinct(lines.iter().flat_map(|l| find_emails(&l.text)).collect());
    let website = lines.iter().find_map(|l| find_website(&strip_emails(&l.text)));
    let phones = distinct(
        lines
            .iter()
            .filter(|l| !contains_word(&l.text, &["fax"], &[]))
            .flat_map(|l| find_phones(&strip_emails(&l.text)))
            .collect(),
    )
    .into_iter()
    .take(3)
    .collect();
    let plain: Vec<&OcrLine> = lines
        .iter()
        .filter(|l| {
            find_emails(&l.text).is_empty()
                && find_website(&l.text).is_none()
                && l.text.chars().filter(|c| c.is_numeric()).count() < 3
        })
        .collect();
    let company = plain
        .iter()
        .find(|l| contains_word(&l.text, COMPANY_WORDS, &["co."]))
        .map(|l| l.text.trim().to_string());
    let name = plain
        .iter()
        .filter(|l| {
            let trimmed = l.text.trim();
            let words: Vec<&str> = trimmed.split_whitespace().collect();
            Some(trimmed) != company.as_deref()
                && (2..=4).contains(&words.len())
                && words.iter().all(|w| {
                    w.trim_end_matches(['.', ','])
                        .chars()
                        .all(|c| c.is_alphabetic() || matches!(c, '\'' | '-' | '.'))
                })
                && !contains_word(&l.text, COMPANY_WORDS, &["co."])
                && !contains_word(&l.text, JOB_WORDS, &["dr."])
        })
        .max_by_key(|l| i64::from(l.b) - i64::from(l.t))
        .map(|l| l.text.trim().to_string());
    let title = plain
        .iter()
        .find(|l| {
            let trimmed = l.text.trim();
            Some(trimmed) != name.as_deref()
                && Some(trimmed) != company.as_deref()
                && contains_word(&l.text, JOB_WORDS, &["dr."])
        })
        .map(|l| l.text.trim().to_string());
    CardContact { name, company, title, phones, emails, website }
}

// ---------- Reflow: PDF page text as paragraphs ----------

pub fn reflow_paragraphs(page_text: &str) -> Vec<String> {
    let lines: Vec<&str> = page_text.lines().map(|l| l.trim()).collect();
    let full = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
        }
        cur.clear();
    };
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            flush(&mut cur, &mut out);
            continue;
        }
        if cur.is_empty() {
            cur.push_str(line);
        } else {
            let prev: Vec<char> = cur.chars().collect();
            if cur.ends_with('-')
                && prev.len() > 1
                && prev[prev.len() - 2].is_alphabetic()
                && line.chars().next().map_or(false, |c| c.is_lowercase())
            {
                cur.pop();
                cur.push_str(line);
            } else {
                cur.push(' ');
                cur.push_str(line);
            }
        }
        let next = lines.get(i + 1).copied().unwrap_or("");
        let ends_sentence = line.chars().last().map_or(false, |c| ".!?:”\"".contains(c));
        let next_lower = next.chars().next().map_or(false, |c| c.is_lowercase());
        if ends_sentence && (line.chars().count() as f64) < full as f64 * 0.7 && !next_lower {
            flush(&mut cur, &mut out);
        } else if !next.is_empty() && starts_list_item(next) {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn starts_list_item(s: &str) -> bool {
    if s.chars().next().map_or(false, |c| "•‣▪–-*".contains(c)) {
        return true;
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    (1..=2).contains(&digits.len())
        && s[digits.len()..].chars().next().map_or(false, |c| c == '.' || c == ')')
        && s[digits.len() + 1..].chars().next().map_or(false, |c| c.is_whitespace())
}

// ---------- PageChars: selection geometry over a page's characters ----------

/// Combining-mark ranges (the common Mn/Mc blocks) — Rust has no Unicode category tables without a crate;
/// this covers Latin, Greek, Cyrillic, Hebrew, Arabic and Indic marks, which is what word selection meets.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x0900..=0x0902 | 0x093A | 0x093C | 0x0941..=0x0948 | 0x094D | 0x0951..=0x0957 | 0x0962..=0x0963
        | 0x0981 | 0x09BC | 0x09C1..=0x09C4 | 0x09CD | 0x09E2..=0x09E3
        | 0x0A01..=0x0A02 | 0x0A3C | 0x0A41..=0x0A42 | 0x0A47..=0x0A48 | 0x0A4B..=0x0A4D | 0x0A51
        | 0x0A70..=0x0A71 | 0x0A75 | 0x0A81..=0x0A82 | 0x0ABC | 0x0AC1..=0x0AC5 | 0x0AC7..=0x0AC8 | 0x0ACD
        | 0x0AE2..=0x0AE3 | 0x0B01 | 0x0B3C | 0x0B3F | 0x0B41..=0x0B44 | 0x0B4D | 0x0B56 | 0x0B62..=0x0B63
        | 0x0B82 | 0x0BC0 | 0x0BCD | 0x0C3E..=0x0C40 | 0x0C46..=0x0C48 | 0x0C4A..=0x0C4D | 0x0C55..=0x0C56
        | 0x0C62..=0x0C63 | 0x0C81 | 0x0CBC | 0x0CBF | 0x0CC6 | 0x0CCC..=0x0CCD | 0x0CE2..=0x0CE3
        | 0x0D01 | 0x0D41..=0x0D44 | 0x0D4D | 0x0D62..=0x0D63 | 0x0DCA | 0x0DD2..=0x0DD4 | 0x0DD6
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F)
}

fn box_at(flat: &[f32], i: usize) -> Option<[f32; 4]> {
    let k = i * 4;
    if k + 3 >= flat.len() || flat[k] < 0.0 {
        None
    } else {
        Some([flat[k], flat[k + 1], flat[k + 2], flat[k + 3]])
    }
}

/// Index of the character whose box is nearest to (x, y); -1 when the page has no text.
/// Vertical distance counts double, as in the Kotlin original.
pub fn page_chars_nearest(cps: &[i32], flat: &[f32], x: f32, y: f32) -> i32 {
    let (mut best, mut best_d) = (-1i32, f32::MAX);
    for i in 0..cps.len() {
        let Some(b) = box_at(flat, i) else { continue };
        let dx = if x < b[0] { b[0] - x } else if x > b[2] { x - b[2] } else { 0.0 };
        let dy = (if y < b[1] { b[1] - y } else if y > b[3] { y - b[3] } else { 0.0 }) * 2.0;
        let d = (dx * dx + dy * dy).sqrt();
        if d < best_d {
            best_d = d;
            best = i as i32;
        }
    }
    best
}

fn is_word_char(cps: &[i32], flat: &[f32], i: usize) -> bool {
    if box_at(flat, i).is_none() {
        return false;
    }
    match char::from_u32(cps[i] as u32) {
        Some(c) => c.is_alphanumeric() || is_mark(c) || matches!(c, '\'' | '’' | '-'),
        None => false,
    }
}

/// The word around character `i` as [start, end] inclusive; [i, i] when not part of a word; empty when out of range.
pub fn page_chars_word_at(cps: &[i32], flat: &[f32], i: i32) -> Vec<i32> {
    if i < 0 || i as usize >= cps.len() {
        return Vec::new();
    }
    let i = i as usize;
    if !is_word_char(cps, flat, i) {
        return vec![i as i32, i as i32];
    }
    let (mut a, mut b) = (i, i);
    while a > 0 && is_word_char(cps, flat, a - 1) {
        a -= 1;
    }
    while b + 1 < cps.len() && is_word_char(cps, flat, b + 1) {
        b += 1;
    }
    vec![a as i32, b as i32]
}

/// One box per line of the range [from, to] inclusive, flat (l,t,r,b)*; split at line breaks and at
/// "went back to the left on a lower line", as the Rust search does.
pub fn page_chars_line_boxes(cps: &[i32], flat: &[f32], from: i32, to: i32) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    let mut cur: Option<[f32; 4]> = None;
    for i in from.max(0) as usize..cps.len().min((i64::from(to) + 1).max(0) as usize) {
        if cps[i] == '\n' as i32 {
            if let Some(c) = cur.take() {
                out.extend(c);
            }
            continue;
        }
        let Some(b) = box_at(flat, i) else { continue };
        cur = Some(match cur {
            None => b,
            Some(c) if b[0] < c[0] - (c[3] - c[1]) * 3.0 && b[1] >= c[3] => {
                out.extend(c);
                b
            }
            Some(c) => [c[0].min(b[0]), c[1].min(b[1]), c[2].max(b[2]), c[3].max(b[3])],
        });
    }
    if let Some(c) = cur {
        out.extend(c);
    }
    out
}

// ---------- OcrScript / ScanQuality ----------

/// Script name (LATIN/DEVANAGARI/CHINESE/JAPANESE/KOREAN) for a device language tag.
pub fn ocr_script_for_language(lang: &str) -> String {
    let base = lang.to_lowercase();
    let base = base.split(['-', '_']).next().unwrap_or("");
    match base {
        "hi" | "mr" | "ne" | "sa" | "kok" | "mai" | "bho" | "doi" | "brx" => "DEVANAGARI",
        "zh" => "CHINESE",
        "ja" => "JAPANESE",
        "ko" => "KOREAN",
        _ => "LATIN",
    }
    .to_string()
}

/// ScanQuality index with the Kotlin fallback: out-of-range means HIGH (1).
pub fn scan_quality_index(i: i32) -> i32 {
    if (0..=2).contains(&i) {
        i
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, y: i32, h: i32) -> OcrLine {
        OcrLine { text: text.into(), l: 0, t: y, r: 300, b: y + h }
    }

    #[test]
    fn batch_gate_same_page_not_twice() {
        let quad = [0.1, 0.1, 0.9, 0.1, 0.9, 0.9, 0.1, 0.9];
        let look = vec![0.8f32; 64];
        let shaken: Vec<f32> = quad.iter().enumerate().map(|(i, v)| if i % 2 == 0 { v + 0.01 } else { v - 0.01 }).collect();
        assert!(!batch_gate_frame(&quad, &look, &shaken, &vec![0.81; 64]));
        let turned: Vec<f32> = (0..64).map(|i| if i < 32 { 0.6 } else { 0.8 }).collect();
        assert!(batch_gate_frame(&quad, &look, &quad, &turned));
        let moved: Vec<f32> = quad.iter().enumerate().map(|(i, v)| if i % 2 == 0 { v + 0.15 } else { *v }).collect();
        assert!(batch_gate_frame(&quad, &look, &moved, &look));
        // look(): left bright, right dark
        let (w, h) = (320usize, 240usize);
        let plane: Vec<u8> = (0..w * h).map(|i| if i % w < w / 2 { 230 } else { 20 }).collect();
        let l = batch_look(&plane, w as i32, h as i32, w as i32);
        assert!((l[0] - 230.0 / 255.0).abs() < 0.01 && (l[7] - 20.0 / 255.0).abs() < 0.01);
        assert_eq!(batch_difference(&l, &l), 0.0);
    }

    #[test]
    fn book_gutter_and_halves() {
        let cols: Vec<f32> = (0..400).map(|i| if (212..=222).contains(&i) { 0.55 } else if i % 37 == 0 { 0.7 } else { 0.9 }).collect();
        assert!((book_gutter(&cols) - 217.5 / 400.0).abs() < 0.01);
        assert_eq!(book_gutter(&vec![0.9; 300]), 0.5);
        let halves = book_halves(&[0.1, 0.1, 0.9, 0.2, 0.9, 0.8, 0.1, 0.9], 0.5);
        assert_eq!(halves.len(), 16);
        assert!((halves[2] - 0.5).abs() < 1e-5 && (halves[3] - 0.15).abs() < 1e-5);
        assert_eq!(&halves[2..4], &halves[8..10]);
    }

    #[test]
    fn business_card_typical() {
        let lines = vec![
            line("Northwind Technologies Pvt Ltd", 0, 24),
            line("Asha Verma", 34, 40),
            line("Senior Product Manager", 84, 20),
            line("Mob: +91 98765 43210", 114, 20),
            line("Fax: +91 11 2345 6789", 144, 20),
            line("asha.verma@northwind.example", 174, 20),
            line("www.northwind.example", 204, 20),
        ];
        let c = business_card_parse(&lines);
        assert_eq!(c.name.as_deref(), Some("Asha Verma"));
        assert_eq!(c.company.as_deref(), Some("Northwind Technologies Pvt Ltd"));
        assert_eq!(c.title.as_deref(), Some("Senior Product Manager"));
        assert_eq!(c.phones, vec!["+91 98765 43210"]);
        assert_eq!(c.emails, vec!["asha.verma@northwind.example"]);
        assert_eq!(c.website.as_deref(), Some("www.northwind.example"));
        let c2 = business_card_parse(&[line("JOHN O'NEILL", 0, 36), line("(555) 123-4567  |  555.987.6543", 46, 20), line("john@example.com", 76, 20)]);
        assert_eq!(c2.name.as_deref(), Some("JOHN O'NEILL"));
        assert_eq!(c2.company, None);
        assert_eq!(c2.phones.len(), 2);
        assert_eq!(business_card_parse(&[line("1234", 0, 20), line("~~", 30, 20)]), CardContact::default());
    }

    #[test]
    fn scan_names() {
        let lines = vec![
            line("ACME Corp, 12 Main St", 0, 20),
            line("TAX INVOICE", 40, 48),
            line("No. 2024-0012", 100, 20),
            line("Item description", 140, 20),
        ];
        assert_eq!(scan_name_suggest(&lines).as_deref(), Some("TAX INVOICE"));
        assert_eq!(scan_name_clean("Report: Q3 / final?"), "Report Q3 final");
        assert_eq!(scan_name_clean("  किराया   समझौता — "), "किराया समझौता");
        assert_eq!(scan_name_suggest(&[]), None);
        let long = scan_name_suggest(&[line("Annual General Meeting Minutes Of The Residents Association", 0, 40)]).unwrap();
        assert!(long.chars().count() <= 48 && !long.ends_with(' '), "{long}");
    }

    #[test]
    fn reflow_joins_and_lists() {
        let page = "The quick brown fox jumps over the lazy dog and runs\naway into the forest where an exam-\nple of reflow is found.\nSecond paragraph starts here and goes on for a while\nuntil it ends.\n\nThird after a blank line.";
        assert_eq!(
            reflow_paragraphs(page),
            vec![
                "The quick brown fox jumps over the lazy dog and runs away into the forest where an example of reflow is found.",
                "Second paragraph starts here and goes on for a while until it ends.",
                "Third after a blank line.",
            ]
        );
        let list = "Bring these items to the office on the first day:\n• Photo ID\n• Bank details\n1. Sign the form\n2. Return it";
        assert_eq!(
            reflow_paragraphs(list),
            vec!["Bring these items to the office on the first day:", "• Photo ID", "• Bank details", "1. Sign the form", "2. Return it"]
        );
        assert!(reflow_paragraphs("  \n ").is_empty());
    }

    #[test]
    fn page_chars_selection() {
        // "Hello world\nnext", each letter 0.02 wide, as in PageCharsTest.kt
        let text = "Hello world\nnext";
        let cps: Vec<i32> = text.chars().map(|c| c as i32).collect();
        let (mut flat, mut x, mut top) = (Vec::new(), 0.1f32, 0.1f32);
        for c in text.chars() {
            match c {
                ' ' => { flat.extend([-1.0; 4]); x += 0.01; }
                '\n' => { flat.extend([-1.0; 4]); x = 0.1; top = 0.2; }
                _ => { flat.extend([x, top, x + 0.02, top + 0.03]); x += 0.02; }
            }
        }
        assert_eq!(page_chars_nearest(&cps, &flat, 0.11, 0.11), 0);
        assert_eq!(page_chars_word_at(&cps, &flat, 0), vec![0, 4]);
        assert_eq!(page_chars_word_at(&cps, &flat, 7), vec![6, 10]);
        assert_eq!(page_chars_word_at(&cps, &flat, 5), vec![5, 5]);
        let boxes = page_chars_line_boxes(&cps, &flat, 6, cps.len() as i32 - 1);
        assert_eq!(boxes.len(), 8);
        assert!((boxes[0] - 0.21).abs() < 0.005 && (boxes[2] - 0.31).abs() < 0.005);
        assert_eq!(page_chars_nearest(&[], &[], 0.5, 0.5), -1);
    }

    #[test]
    fn script_and_quality() {
        assert_eq!(ocr_script_for_language("hi"), "DEVANAGARI");
        assert_eq!(ocr_script_for_language("mr-IN"), "DEVANAGARI");
        assert_eq!(ocr_script_for_language("zh_TW"), "CHINESE");
        assert_eq!(ocr_script_for_language("KO"), "KOREAN");
        assert_eq!(ocr_script_for_language("ta"), "LATIN");
        assert_eq!(scan_quality_index(0), 0);
        assert_eq!(scan_quality_index(9), 1);
        assert_eq!(scan_quality_index(-1), 1);
    }
}
