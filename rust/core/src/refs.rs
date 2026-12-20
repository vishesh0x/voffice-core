//! Cell references: "A1", "$B$7", column letters.

/// 0-based column index -> letters (0 -> "A", 26 -> "AA").
pub fn col_name(c: u32) -> String {
    let mut n = c as u64 + 1;
    let mut out = Vec::new();
    while n > 0 {
        let r = ((n - 1) % 26) as u8;
        out.push(b'A' + r);
        n = (n - 1) / 26;
    }
    out.reverse();
    out.into_iter().map(char::from).collect()
}

/// Column letters -> 0-based index. Letters must be A-Z (case-insensitive); other characters are ignored like the Kotlin version never produces them.
pub fn col_index(s: &str) -> u32 {
    let mut n: u32 = 0;
    for ch in s.chars() {
        let up = ch.to_ascii_uppercase();
        n = n.wrapping_mul(26).wrapping_add((up as u32).wrapping_sub('A' as u32) + 1);
    }
    n.wrapping_sub(1)
}

/// "B3" -> (row 2, col 1). Accepts optional `$` before letters and digits, 1-3 letters, 1-7 digits. Row 0 ("A0") is rejected.
pub fn parse_ref(s: &str) -> Option<(u32, u32)> {
    let up = s.to_uppercase();
    let b = up.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'$' {
        i += 1;
    }
    let ls = i;
    while i < b.len() && b[i].is_ascii_uppercase() {
        i += 1;
    }
    let letters = i - ls;
    if !(1..=3).contains(&letters) {
        return None;
    }
    let col = col_index(&up[ls..i]);
    if i < b.len() && b[i] == b'$' {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let digits = i - ds;
    if !(1..=7).contains(&digits) || i != b.len() {
        return None;
    }
    let row: u32 = up[ds..i].parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((row - 1, col))
}

/// (row 6, col 2) -> "C7".
pub fn ref_name(r: u32, c: u32) -> String {
    format!("{}{}", col_name(c), r + 1)
}

/// A reference found by the scanner: `$` flags, 0-based column and row, and the byte index just after it.
struct Found {
    col_abs: bool,
    col: u32,
    row_abs: bool,
    row: u32,
    end: usize,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'$' || b >= 0x80
}

fn parse_at(s: &[u8], i0: usize) -> Option<Found> {
    let mut i = i0;
    let col_abs = i < s.len() && s[i] == b'$';
    if col_abs {
        i += 1;
    }
    let cs = i;
    while i < s.len() && i - cs < 3 && s[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == cs || (i < s.len() && s[i].is_ascii_alphabetic()) {
        return None;
    }
    let col = col_index(std::str::from_utf8(&s[cs..i]).ok()?);
    let row_abs = i < s.len() && s[i] == b'$';
    if row_abs {
        i += 1;
    }
    let rs = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    if i == rs {
        return None;
    }
    let row: u32 = std::str::from_utf8(&s[rs..i]).ok()?.parse().ok()?;
    if row == 0 {
        return None;
    }
    Some(Found { col_abs, col, row_abs, row: row - 1, end: i })
}

fn ref_text(f: &Found, row: u32, col: u32) -> String {
    format!("{}{}{}{}", if f.col_abs { "$" } else { "" }, col_name(col), if f.row_abs { "$" } else { "" }, row + 1)
}

fn ends_ref(s: &[u8], end: usize) -> bool {
    end >= s.len() || !(s[end].is_ascii_alphanumeric() || s[end] == b'_' || s[end] == b'(')
}

/// Rewrites the cell references of a formula (outside "quoted text"): `f` gets (r1, c1, r2, c2) of each reference or range (a single
/// cell has r1 == r2, c1 == c2) and returns the new ones, or None for #REF!. Names followed by "(" are functions, not references.
/// Same scanner as FormulaRefs.rewrite in the Kotlin engine.
pub fn rewrite_refs(formula: &str, mut f: impl FnMut(u32, u32, u32, u32) -> Option<[u32; 4]>) -> String {
    let s = formula.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let ch = s[i];
        if ch == b'"' {
            let e = formula[i + 1..].find('"').map(|k| i + 1 + k + 1).unwrap_or(s.len());
            out.push_str(&formula[i..e]);
            i = e;
            continue;
        }
        if (i == 0 || !is_word(s[i - 1])) && (ch == b'$' || ch.is_ascii_alphabetic()) {
            if let Some(a) = parse_at(s, i) {
                let b = if a.end < s.len() && s[a.end] == b':' { parse_at(s, a.end + 1) } else { None };
                let end = b.as_ref().map(|b| b.end).unwrap_or(a.end);
                if i > 0 && s[i - 1] == b'!' {
                    // A reference to another sheet ("Sales!B2"): rows and columns inserted here do not move it. Same as Kotlin.
                    out.push_str(&formula[i..end]);
                    i = end;
                    continue;
                }
                if ends_ref(s, end) {
                    let r = match &b { None => f(a.row, a.col, a.row, a.col), Some(b) => f(a.row, a.col, b.row, b.col) };
                    match (r, &b) {
                        (None, _) => out.push_str("#REF!"),
                        (Some(r), None) => out.push_str(&ref_text(&a, r[0], r[1])),
                        (Some(r), Some(b)) => {
                            out.push_str(&ref_text(&a, r[0], r[1]));
                            out.push(':');
                            out.push_str(&ref_text(b, r[2], r[3]));
                        }
                    }
                    i = end;
                    continue;
                }
            }
            let mut e = i;
            while e < s.len() && is_word(s[e]) {
                e += 1;
            }
            out.push_str(&formula[i..e]);
            i = e;
            continue;
        }
        let w = formula[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&formula[i..i + w]);
        i += w;
    }
    out
}

/// Moves the relative row part of every reference by `d` rows (a formula moved with its row); `$`-anchored rows stay.
pub fn offset_rows(formula: &str, d: i64) -> String {
    offset(formula, d, 0)
}

/// Moves every relative reference by `dr` rows and `dc` columns, as when a formula is copied; `$`-anchored parts stay, and a
/// reference moved off the sheet becomes #REF!. Used for Excel's shared formulas.
pub fn offset(formula: &str, dr: i64, dc: i64) -> String {
    let s = formula.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let ch = s[i];
        if ch == b'"' {
            let e = formula[i + 1..].find('"').map(|k| i + 1 + k + 1).unwrap_or(s.len());
            out.push_str(&formula[i..e]);
            i = e;
            continue;
        }
        if (i == 0 || !is_word(s[i - 1])) && (ch == b'$' || ch.is_ascii_alphabetic()) {
            if let Some(a) = parse_at(s, i) {
                if ends_ref(s, a.end) {
                    let row = if a.row_abs { a.row as i64 } else { a.row as i64 + dr };
                    let col = if a.col_abs { a.col as i64 } else { a.col as i64 + dc };
                    if row < 0 || col < 0 { out.push_str("#REF!") } else { out.push_str(&ref_text(&a, row as u32, col as u32)) }
                    i = a.end;
                    continue;
                }
            }
            let mut e = i;
            while e < s.len() && is_word(s[e]) {
                e += 1;
            }
            out.push_str(&formula[i..e]);
            i = e;
            continue;
        }
        let w = formula[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&formula[i..i + w]);
        i += w;
    }
    out
}

/// How a sheet name is written in a formula: bare when it is a plain word that is not also a cell reference, otherwise in single
/// quotes with `'` doubled.
pub fn sheet_ref_name(name: &str) -> String {
    let b = name.as_bytes();
    let plain = !b.is_empty()
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter().all(|&ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'.');
    let letters = b.iter().take_while(|ch| ch.is_ascii_alphabetic()).count();
    let looks_like_ref = (1..=3).contains(&letters) && letters < b.len() && b[letters..].iter().all(|ch| ch.is_ascii_digit());
    if plain && !looks_like_ref { name.to_string() } else { format!("'{}'", name.replace('\'', "''")) }
}

/// `f` with references to sheet `old` (any case, quoted or bare, followed by "!") pointing at `new` instead. Text in "quotes" stays.
pub fn rename_sheet_refs(f: &str, old: &str, new: &str) -> String {
    let ch: Vec<char> = f.chars().collect();
    let low = old.to_lowercase();
    let mut out = String::with_capacity(f.len() + 8);
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c == '"' {
            let j = ch[i + 1..].iter().position(|&x| x == '"').map(|k| i + 1 + k + 1).unwrap_or(ch.len());
            out.extend(&ch[i..j]);
            i = j;
        } else if c == '\'' {
            let mut j = i + 1;
            let mut nm = String::new();
            while j < ch.len() {
                if ch[j] == '\'' {
                    if j + 1 < ch.len() && ch[j + 1] == '\'' {
                        nm.push('\'');
                        j += 2;
                        continue;
                    }
                    break;
                }
                nm.push(ch[j]);
                j += 1;
            }
            let end = (j + 1).min(ch.len());
            if end < ch.len() && ch[end] == '!' && nm.to_lowercase() == low { out.push_str(&sheet_ref_name(new)) } else { out.extend(&ch[i..end]) }
            i = end;
        } else if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < ch.len() && (ch[j].is_alphanumeric() || ch[j] == '_' || ch[j] == '.') {
                j += 1;
            }
            let word: String = ch[i..j].iter().collect();
            if j < ch.len() && ch[j] == '!' && word.to_lowercase() == low { out.push_str(&sheet_ref_name(new)) } else { out.push_str(&word) }
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}
