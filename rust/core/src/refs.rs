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

/// Rows and columns of a sheet: a whole column goes from row 0 to `ROWS` - 1.
const ROWS: u32 = 1_048_576;
const COLS: u32 = 16_384;

/// What the scanner finds in a formula.
enum Token {
    /// "B2" or "B2:C9".
    Cells(Found, Option<Found>),
    /// "A:C" as (`$`, column) twice.
    Cols([(bool, u32); 2]),
    /// "2:5" as (`$`, row) twice.
    Rows([(bool, u32); 2]),
}

/// "A:C", "$A:$C", "2:5" or "$2:$5" at `i`, and where it ends.
fn parse_whole(s: &[u8], i: usize) -> Option<(Token, usize)> {
    let part = |mut i: usize, letters: bool| -> Option<((bool, u32), usize)> {
        let abs = s.get(i) == Some(&b'$');
        i += usize::from(abs);
        let from = i;
        while i < s.len() && if letters { s[i].is_ascii_alphabetic() } else { s[i].is_ascii_digit() } {
            i += 1;
        }
        let t = std::str::from_utf8(&s[from..i]).ok()?;
        if letters {
            (1..=3).contains(&t.len()).then(|| ((abs, col_index(t)), i)).filter(|((_, c), _)| *c < COLS)
        } else {
            t.parse::<u32>().ok().filter(|n| (1..=ROWS).contains(n)).map(|n| ((abs, n - 1), i))
        }
    };
    let first = *s.get(i + usize::from(s.get(i) == Some(&b'$')))?;
    let letters = first.is_ascii_alphabetic();
    let (a, e) = part(i, letters)?;
    if s.get(e) != Some(&b':') {
        return None;
    }
    let (b, e) = part(e + 1, letters)?;
    // "A:A1", "1:1.5" and names such as "A:Ab_c" are something else.
    if s.get(e).is_some_and(|&c| is_word(c) || c == b'(' || c == b'!') {
        return None;
    }
    Some((if letters { Token::Cols([a, b]) } else { Token::Rows([a, b]) }, e))
}

/// Goes through a formula and gives each reference to `f` with the name of its sheet (None: the formula's own sheet).
/// `f` returns the new text, or None to keep the old one. Text in "quotes", names of sheets in 'quotes', functions,
/// names, and what is in [brackets] (tables, other workbooks) stay as they are, also when they look like a cell ("Q1").
fn walk(formula: &str, mut f: impl FnMut(Option<&str>, &Token) -> Option<String>) -> String {
    let s = formula.as_bytes();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    // The sheet that the reference at `i` belongs to.
    let mut sheet: Option<String> = None;
    while i < s.len() {
        let ch = s[i];
        if ch == b'"' {
            let e = formula[i + 1..].find('"').map(|k| i + 1 + k + 1).unwrap_or(s.len());
            out.push_str(&formula[i..e]);
            i = e;
            sheet = None;
            continue;
        }
        if ch == b'\'' {
            // A quote inside the name is written twice.
            let mut e = i + 1;
            while e < s.len() && (s[e] != b'\'' || s.get(e + 1) == Some(&b'\'')) {
                e += if s[e] == b'\'' { 2 } else { 1 };
            }
            let end = (e + 1).min(s.len());
            out.push_str(&formula[i..end]);
            sheet = None;
            if s.get(end) == Some(&b'!') {
                sheet = Some(formula[i + 1..e.min(s.len())].replace("''", "'"));
                out.push('!');
                i = end + 1;
            } else {
                i = end;
            }
            continue;
        }
        if ch == b'[' {
            let mut deep = 0;
            let mut e = i;
            while e < s.len() {
                match s[e] {
                    b'[' => deep += 1,
                    b']' => deep -= 1,
                    _ => {}
                }
                e += 1;
                if deep == 0 {
                    break;
                }
            }
            // "[1]Sales!B2" is in another workbook: its sheet name goes with the brackets.
            while e < s.len() && is_word(s[e]) {
                e += 1;
            }
            out.push_str(&formula[i..e]);
            i = e;
            sheet = None;
            if s.get(e) == Some(&b'!') {
                sheet = Some("[]".into());
                out.push('!');
                i = e + 1;
            }
            continue;
        }
        let start = i == 0 || !is_word(s[i - 1]);
        if start && (ch == b'$' || ch.is_ascii_alphanumeric() || ch == b'_' || ch >= 0x80) {
            let whole = parse_whole(s, i);
            let token = whole.or_else(|| {
                let a = if ch == b'$' || ch.is_ascii_alphabetic() { parse_at(s, i)? } else { return None };
                let b = if s.get(a.end) == Some(&b':') { parse_at(s, a.end + 1) } else { None };
                let end = b.as_ref().map(|b| b.end).unwrap_or(a.end);
                (ends_ref(s, end) && s.get(end) != Some(&b'!')).then_some((Token::Cells(a, b), end))
            });
            if let Some((t, end)) = token {
                match f(sheet.as_deref(), &t) {
                    Some(new) => out.push_str(&new),
                    None => out.push_str(&formula[i..end]),
                }
                sheet = None;
                i = end;
                continue;
            }
            let mut e = i;
            while e < s.len() && is_word(s[e]) {
                e += 1;
            }
            out.push_str(&formula[i..e]);
            sheet = None;
            if s.get(e) == Some(&b'!') {
                sheet = Some(formula[i..e].to_string());
                out.push('!');
                e += 1;
            }
            i = e;
            continue;
        }
        sheet = None;
        let w = formula[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&formula[i..i + w]);
        i += w;
    }
    out
}

fn cols_text(c: [(bool, u32); 2], a: u32, b: u32) -> String {
    let d = |on: bool| if on { "$" } else { "" };
    format!("{}{}:{}{}", d(c[0].0), col_name(a), d(c[1].0), col_name(b))
}

fn rows_text(r: [(bool, u32); 2], a: u32, b: u32) -> String {
    let d = |on: bool| if on { "$" } else { "" };
    format!("{}{}:{}{}", d(r[0].0), a + 1, d(r[1].0), b + 1)
}

fn rewrite(t: &Token, f: &mut impl FnMut(u32, u32, u32, u32) -> Option<[u32; 4]>) -> String {
    let gone = || "#REF!".to_string();
    match t {
        Token::Cells(a, None) => f(a.row, a.col, a.row, a.col).map_or_else(gone, |r| ref_text(a, r[0], r[1])),
        Token::Cells(a, Some(b)) => f(a.row, a.col, b.row, b.col).map_or_else(gone, |r| format!("{}:{}", ref_text(a, r[0], r[1]), ref_text(b, r[2], r[3]))),
        Token::Cols(c) => f(0, c[0].1, ROWS - 1, c[1].1).map_or_else(gone, |r| cols_text(*c, r[1], r[3])),
        Token::Rows(r) => f(r[0].1, 0, r[1].1, COLS - 1).map_or_else(gone, |n| rows_text(*r, n[0], n[2])),
    }
}

/// Rewrites the references of a formula to its own sheet: `f` gets (r1, c1, r2, c2) of each reference or range (a single cell has
/// r1 == r2, c1 == c2; a whole column has all rows, a whole row all columns) and returns the new ones, or None for #REF!.
/// A reference to another sheet ("Sales!B2") stays: see [`rewrite_sheet_refs`].
pub fn rewrite_refs(formula: &str, mut f: impl FnMut(u32, u32, u32, u32) -> Option<[u32; 4]>) -> String {
    walk(formula, |sheet, t| sheet.is_none().then(|| rewrite(t, &mut f)))
}

/// Like [`rewrite_refs`], for the references that name the sheet `name` ("Sales!B2", 'Q1 2026'!A:A), in any case.
pub fn rewrite_sheet_refs(formula: &str, name: &str, mut f: impl FnMut(u32, u32, u32, u32) -> Option<[u32; 4]>) -> String {
    let low = name.to_lowercase();
    walk(formula, |sheet, t| sheet.is_some_and(|s| s.to_lowercase() == low).then(|| rewrite(t, &mut f)))
}

/// Moves the relative row part of every reference by `d` rows (a formula moved with its row); `$`-anchored rows stay.
pub fn offset_rows(formula: &str, d: i64) -> String {
    offset(formula, d, 0)
}

/// Moves every relative reference by `dr` rows and `dc` columns, as when a formula is copied; `$`-anchored parts stay, and a
/// reference moved off the sheet becomes #REF!. Used for Excel's shared formulas.
pub fn offset(formula: &str, dr: i64, dc: i64) -> String {
    // (The sheet has 1,048,576 rows and 16,384 columns.)
    let mv = |abs: bool, v: u32, d: i64, most: u32| -> Option<u32> {
        if abs { Some(v) } else { u32::try_from(i64::from(v).saturating_add(d)).ok().filter(|n| *n < most) }
    };
    let (row, col) = (|abs, v| mv(abs, v, dr, 1_048_576), |abs, v| mv(abs, v, dc, 16_384));
    let one = |a: &Found| match (row(a.row_abs, a.row), col(a.col_abs, a.col)) {
        (Some(r), Some(c)) => ref_text(a, r, c),
        _ => "#REF!".to_string(),
    };
    walk(formula, |_, t| {
        Some(match t {
            Token::Cells(a, None) => one(a),
            Token::Cells(a, Some(b)) => format!("{}:{}", one(a), one(b)),
            Token::Cols(c) => match (col(c[0].0, c[0].1), col(c[1].0, c[1].1)) {
                (Some(a), Some(b)) => cols_text(*c, a, b),
                _ => "#REF!".into(),
            },
            Token::Rows(r) => match (row(r[0].0, r[0].1), row(r[1].0, r[1].1)) {
                (Some(a), Some(b)) => rows_text(*r, a, b),
                _ => "#REF!".into(),
            },
        })
    })
}

/// The parts of a reference that go with the cell: (rows, columns).
fn loose(t: &Token) -> (bool, bool) {
    match t {
        Token::Cells(a, b) => (!a.row_abs || b.as_ref().is_some_and(|b| !b.row_abs), !a.col_abs || b.as_ref().is_some_and(|b| !b.col_abs)),
        Token::Cols(c) => (false, !c[0].0 || !c[1].0),
        Token::Rows(r) => (!r[0].0 || !r[1].0, false),
    }
}

/// Whether a name of the workbook holds a reference without "$". Such a reference is a distance: the file has it as it is for cell A1.
pub fn goes_with_cell(formula: &str) -> bool {
    let mut any = false;
    walk(formula, |_, t| {
        let l = loose(t);
        any |= l.0 || l.1;
        None
    });
    any
}

/// The formula of a name as the cell (`row`, `col`) has it. The references without "$" are for cell A1 in the file, and go round
/// the edge of the sheet: "XFD1" is the cell at the left. "!B2" is B2 of the sheet of the cell.
pub fn name_at(formula: &str, row: u32, col: u32) -> String {
    let own;
    let formula = if formula.contains('!') {
        own = own_sheet(formula);
        own.as_str()
    } else {
        formula
    };
    if (row, col) == (0, 0) || !goes_with_cell(formula) {
        return formula.to_string();
    }
    let go = |abs: bool, v: u32, d: u32, n: u32| if abs { v } else { ((u64::from(v) + u64::from(d)) % u64::from(n)) as u32 };
    let one = |a: &Found| (go(a.row_abs, a.row, row, ROWS), go(a.col_abs, a.col, col, COLS));
    let order = |a: u32, b: u32| (a.min(b), a.max(b));
    walk(formula, |_, t| {
        Some(match t {
            Token::Cells(a, None) => {
                let (r, c) = one(a);
                ref_text(a, r, c)
            }
            Token::Cells(a, Some(b)) => {
                let ((r1, c1), (r2, c2)) = (one(a), one(b));
                let ((r1, r2), (c1, c2)) = (order(r1, r2), order(c1, c2));
                format!("{}:{}", ref_text(a, r1, c1), ref_text(b, r2, c2))
            }
            Token::Cols(c) => {
                let (a, b) = order(go(c[0].0, c[0].1, col, COLS), go(c[1].0, c[1].1, col, COLS));
                cols_text(*c, a, b)
            }
            Token::Rows(r) => {
                let (a, b) = order(go(r[0].0, r[0].1, row, ROWS), go(r[1].0, r[1].1, row, ROWS));
                rows_text(*r, a, b)
            }
        })
    })
}

/// A cell from which no reference of a name goes over the edge of the sheet, and the content of the name for that cell.
pub(crate) fn based(formula: &str) -> (u32, u32, String) {
    let (mut row, mut col) = (0, 0);
    let mut see = |r: Option<u32>, c: Option<u32>| {
        // More than half the sheet away is a distance to the left or up.
        row = row.max(r.filter(|r| *r > ROWS / 2).map_or(0, |r| ROWS - r));
        col = col.max(c.filter(|c| *c > COLS / 2).map_or(0, |c| COLS - c));
    };
    walk(formula, |_, t| {
        match t {
            Token::Cells(a, b) => [Some(a), b.as_ref()].into_iter().flatten().for_each(|a| see((!a.row_abs).then_some(a.row), (!a.col_abs).then_some(a.col))),
            Token::Cols(c) => c.iter().for_each(|c| see(None, (!c.0).then_some(c.1))),
            Token::Rows(r) => r.iter().for_each(|r| see((!r.0).then_some(r.1), None)),
        }
        None
    });
    (row, col, name_at(formula, row, col))
}

/// The content of a name that was written for the cell (`row`, `col`), as a file has it for cell A1.
pub(crate) fn unbased(formula: &str, row: u32, col: u32) -> String {
    name_at(formula, (ROWS - row % ROWS) % ROWS, (COLS - col % COLS) % COLS)
}

/// "!B2" is "B2": the "!" with no sheet before it goes.
fn own_sheet(f: &str) -> String {
    let mut out = String::with_capacity(f.len());
    let (mut quote, mut last) = (None, ' ');
    for ch in f.chars() {
        match quote {
            Some(q) => quote = (ch != q).then_some(q),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '!' && !(last.is_alphanumeric() || matches!(last, '\'' | '_' | '.' | ']' | '?' | '\\')) => continue,
            None => {}
        }
        out.push(ch);
        last = ch;
    }
    out
}

/// Every reference with "$": what a person types as the content of a name is a place and no distance.
pub fn fixed(formula: &str) -> String {
    let at = |a: &Found| format!("${}${}", col_name(a.col), a.row + 1);
    walk(formula, |_, t| {
        Some(match t {
            Token::Cells(a, None) => at(a),
            Token::Cells(a, Some(b)) => format!("{}:{}", at(a), at(b)),
            Token::Cols(c) => cols_text([(true, c[0].1), (true, c[1].1)], c[0].1, c[1].1),
            Token::Rows(r) => rows_text([(true, r[0].1), (true, r[1].1)], r[0].1, r[1].1),
        })
    })
}

/// Like [`rewrite_sheet_refs`], for the content of a name when rows (`by_row`) or columns come or go: a distance stays.
pub fn rewrite_name_refs(formula: &str, name: &str, by_row: bool, mut f: impl FnMut(u32, u32, u32, u32) -> Option<[u32; 4]>) -> String {
    let low = name.to_lowercase();
    walk(formula, |sheet, t| {
        let l = loose(t);
        (sheet.is_some_and(|s| s.to_lowercase() == low) && !(if by_row { l.0 } else { l.1 })).then(|| rewrite(t, &mut f))
    })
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
