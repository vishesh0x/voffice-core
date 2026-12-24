//! Help while a formula is typed: the functions whose names start with the word at the cursor (autocomplete), and the function
//! whose arguments the cursor is in, with the number of the argument (tooltip). Positions count UTF-16 units, as text fields on
//! Android, the JVM and the Mac do.

use crate::funcs;

/// One function: its name, its signature (optional arguments in [brackets]) and one short sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionHelp {
    pub name: String,
    pub syntax: String,
    pub summary: String,
}

fn help(e: &(&str, &str, &str)) -> FunctionHelp {
    FunctionHelp { name: e.0.to_string(), syntax: e.1.to_string(), summary: e.2.to_string() }
}

/// Every function the engine knows, sorted by name.
pub fn functions() -> Vec<FunctionHelp> {
    funcs::catalog().iter().map(help).collect()
}

/// The help of one function (any case), if the engine has it.
pub fn function(name: &str) -> Option<FunctionHelp> {
    let up = name.to_ascii_uppercase();
    let up = up.strip_prefix("_XLFN.").or_else(|| up.strip_prefix("_XLWS.")).unwrap_or(&up).to_string();
    funcs::catalog().iter().find(|e| e.0 == up).map(help)
}

/// Autocomplete for the word that ends at the cursor.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestions {
    /// Where the typed word starts: an accepted suggestion replaces the text from here to the cursor with `NAME(`.
    pub start: u32,
    pub items: Vec<FunctionHelp>,
}

/// The function whose arguments hold the cursor, and which argument (from 0).
#[derive(Debug, Clone, PartialEq)]
pub struct CallTip {
    pub function: FunctionHelp,
    pub argument: u32,
}

fn word_char(c: u16) -> bool {
    matches!(c, 0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A | 0x2E | 0x5F)
}

/// What the text before the cursor leaves open: the calls (name, argument number) from outside in, and whether the cursor is in
/// a string or a quoted sheet name.
fn scan(t: &[u16]) -> (Vec<(Option<String>, u32)>, bool) {
    let mut stack: Vec<(Option<String>, u32)> = Vec::new();
    let mut i = 0;
    let mut quoted = false;
    while i < t.len() {
        let c = t[i];
        if c == b'"' as u16 || c == b'\'' as u16 {
            // A string ("" inside it is a quote) or a sheet name ('' inside it is a quote).
            let q = c;
            i += 1;
            quoted = true;
            while i < t.len() {
                if t[i] == q {
                    if i + 1 < t.len() && t[i + 1] == q {
                        i += 2;
                        continue;
                    }
                    quoted = false;
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        match c {
            0x28 => {
                // "(": a call when a name is just before it, else a group.
                let mut s = i;
                while s > 0 && word_char(t[s - 1]) {
                    s -= 1;
                }
                let name = String::from_utf16_lossy(&t[s..i]);
                let call = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
                stack.push((if call { Some(name.to_ascii_uppercase()) } else { None }, 0));
            }
            0x7B => stack.push((None, 0)), // "{" array constant
            0x29 | 0x7D => {
                stack.pop();
            }
            0x2C | 0x3B => {
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (stack, quoted)
}

fn units(formula: &str, cursor: u32) -> Option<Vec<u16>> {
    let t: Vec<u16> = formula.encode_utf16().collect();
    let cur = (cursor as usize).min(t.len());
    if t.first() != Some(&(b'=' as u16)) {
        return None;
    }
    Some(t[..cur].to_vec())
}

const OFTEN: [&str; 40] = [
    "SUM", "AVERAGE", "COUNT", "IF", "MAX", "MIN", "ROUND", "SUMIF", "COUNTIF", "COUNTA", "VLOOKUP", "XLOOKUP", "INDEX", "MATCH", "SUMIFS", "COUNTIFS", "AVERAGEIF", "IFERROR", "AND", "OR", "NOT",
    "TODAY", "NOW", "DATE", "LEFT", "RIGHT", "MID", "LEN", "TRIM", "CONCAT", "TEXT", "FILTER", "SORT", "UNIQUE", "ABS", "SUMPRODUCT", "MEDIAN", "MONTH", "YEAR", "HLOOKUP",
];

/// The functions whose names start with the word just before the cursor (at most `limit`), when the cursor ends a word that can be
/// a function name. Nothing inside strings, quoted sheet names, after "!" (a reference) or when the text is not a formula.
pub fn suggestions(formula: &str, cursor: u32, limit: u32) -> Option<Suggestions> {
    let t = units(formula, cursor)?;
    let (_, quoted) = scan(&t);
    if quoted {
        return None;
    }
    let mut s = t.len();
    while s > 0 && word_char(t[s - 1]) {
        s -= 1;
    }
    if s == t.len() || !(t[s] as u8 as char).is_ascii_alphabetic() && t[s] != b'_' as u16 {
        return None;
    }
    if s > 0 && matches!(t[s - 1], 0x21 | 0x24 | 0x3A) {
        return None; // Sheet!A, $A or A1:B
    }
    let word = String::from_utf16_lossy(&t[s..]).to_ascii_uppercase();
    let catalog = funcs::catalog();
    let mut items: Vec<FunctionHelp> = catalog.iter().filter(|e| e.0.starts_with(&word)).map(help).collect();
    // A name typed in full (or nothing else fits) still shows, so its signature can be read; shorter names come first.
    // The functions that people use most come before the others.
    let often = |n: &str| OFTEN.iter().position(|o| *o == n).unwrap_or(OFTEN.len());
    items.sort_by(|a, b| often(&a.name).cmp(&often(&b.name)).then(a.name.len().cmp(&b.name.len())).then(a.name.cmp(&b.name)));
    items.truncate(limit as usize);
    if items.is_empty() {
        return None;
    }
    Some(Suggestions { start: s as u32, items })
}

/// The innermost function call whose argument list holds the cursor, with the argument the cursor is in.
pub fn call_tip(formula: &str, cursor: u32) -> Option<CallTip> {
    let t = units(formula, cursor)?;
    let (stack, quoted) = scan(&t);
    let _ = quoted;
    stack.iter().rev().find_map(|(name, arg)| {
        let name = name.as_ref()?;
        function(name).map(|f| CallTip { function: f, argument: *arg })
    })
}

/// A reference in a formula: which text it is (bytes), the sheet that it names, and its cells [row, column, row, column].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefAt {
    pub from: usize,
    pub to: usize,
    pub sheet: Option<String>,
    pub cells: [u32; 4],
}

/// The length of a cell reference ("$A$1") at the start of `t`.
fn cell_len(t: &[u8]) -> Option<usize> {
    let mut i = usize::from(t.first() == Some(&b'$'));
    let a = i;
    while i < t.len() && t[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == a || i - a > 3 {
        return None;
    }
    i += usize::from(t.get(i) == Some(&b'$'));
    let d = i;
    while i < t.len() && t[i].is_ascii_digit() {
        i += 1;
    }
    let more = t.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'(' | b'.' | b'!') || *c >= 0x80);
    (i > d && !more).then_some(i)
}

/// The cell references of a formula in the order of the text, for colours and for a mouse that changes them.
pub fn references(formula: &str) -> Vec<RefAt> {
    let t = formula.as_bytes();
    let mut out = Vec::new();
    if t.first() != Some(&b'=') {
        return out;
    }
    let mut i = 1;
    // The sheet name that stands just before the place: (where it starts, the name).
    let mut sheet: Option<(usize, String)> = None;
    while i < t.len() {
        match t[i] {
            q @ (b'"' | b'\'') => {
                let start = i;
                i += 1;
                while i < t.len() && (t[i] != q || t.get(i + 1) == Some(&q)) {
                    i += if t[i] == q { 2 } else { 1 };
                }
                i = (i + 1).min(t.len());
                if q == b'\'' && t.get(i) == Some(&b'!') {
                    let name = formula.get(start + 1..i - 1).unwrap_or_default().replace("''", "'");
                    sheet = Some((start, name));
                    i += 1;
                    continue;
                }
            }
            c if c == b'$' || c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80 => {
                if let Some(n) = cell_len(&t[i..]) {
                    let mut end = i + n;
                    let a = formula.get(i..end).and_then(crate::refs::parse_ref);
                    let mut b = a;
                    if t.get(end) == Some(&b':') {
                        if let Some(m) = cell_len(&t[end + 1..]) {
                            b = formula.get(end + 1..end + 1 + m).and_then(crate::refs::parse_ref);
                            end += 1 + m;
                        }
                    }
                    if let (Some(a), Some(b)) = (a, b) {
                        let (from, name) = sheet.take().map_or((i, None), |s| (s.0, Some(s.1)));
                        out.push(RefAt { from, to: end, sheet: name, cells: [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)] });
                    }
                    i = end;
                } else {
                    let start = i;
                    while i < t.len() && (matches!(t[i], b'$' | b'_' | b'.') || t[i].is_ascii_alphanumeric() || t[i] >= 0x80) {
                        i += 1;
                    }
                    if t.get(i) == Some(&b'!') {
                        sheet = Some((start, formula.get(start..i).unwrap_or_default().to_string()));
                        i += 1;
                        continue;
                    }
                }
            }
            _ => i += 1,
        }
        sheet = None;
    }
    out
}

/// Whether a reference can stand at a place (in bytes) of a formula: after "=", a bracket, a comma or an operator.
pub fn takes_ref(formula: &str, at: usize) -> bool {
    let Some(before) = formula.get(..at).filter(|b| b.starts_with('=')) else { return false };
    let t: Vec<u16> = before.encode_utf16().collect();
    if scan(&t).1 {
        return false;
    }
    let next = formula.get(at..).and_then(|a| a.chars().next());
    before.trim_end().ends_with(['=', '(', ',', ';', '+', '-', '*', '/', '^', '&', '<', '>', ':']) && !next.is_some_and(|c| c.is_alphanumeric() || c == '$')
}

/// F4: the reference at a place (in bytes) goes from A1 to $A$1, A$1, $A1 and back. Returns the new formula and the new place.
pub fn relock(formula: &str, at: usize) -> Option<(String, usize)> {
    let r = references(formula).into_iter().find(|r| r.from <= at && at <= r.to)?;
    let text = formula.get(r.from..r.to)?;
    let (name, cells) = text.rfind('!').map_or(("", text), |i| text.split_at(i + 1));
    let one = |c: &str| {
        let (col, row) = c.split_at(c.trim_start_matches('$').find(['$', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']).map_or(c.len(), |i| i + c.len() - c.trim_start_matches('$').len()));
        let (a, b) = (col.starts_with('$'), row.starts_with('$'));
        let (a, b) = match (a, b) {
            (false, false) => (true, true),
            (true, true) => (false, true),
            (false, true) => (true, false),
            (true, false) => (false, false),
        };
        let mark = |on| if on { "$" } else { "" };
        format!("{}{}{}{}", mark(a), col.trim_start_matches('$'), mark(b), row.trim_start_matches('$'))
    };
    let new = cells.split(':').map(one).collect::<Vec<_>>().join(":");
    let end = r.from + name.len() + new.len();
    Some((format!("{}{name}{new}{}", formula.get(..r.from)?, formula.get(r.to..)?), end))
}

/// The formula with the closing brackets that the user left out at its end.
pub fn closed(formula: &str) -> String {
    let t: Vec<u16> = formula.encode_utf16().collect();
    if t.first() != Some(&(b'=' as u16)) {
        return formula.to_string();
    }
    let (open, quoted) = scan(&t);
    if quoted || formula.contains('{') {
        return formula.to_string();
    }
    format!("{formula}{}", ")".repeat(open.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_references_and_their_places() {
        let f = "=SUM(A1:$B$3)+'My ''s'!C4*Sheet2!D5&\"A1\"+LOG10(E6)+TAX2024X";
        let l = references(f);
        let t: Vec<(&str, Option<&str>, [u32; 4])> = l.iter().map(|r| (&f[r.from..r.to], r.sheet.as_deref(), r.cells)).collect();
        assert_eq!(t, [("A1:$B$3", None, [0, 0, 2, 1]), ("'My ''s'!C4", Some("My 's"), [3, 2, 3, 2]), ("Sheet2!D5", Some("Sheet2"), [4, 3, 4, 3]), ("E6", None, [5, 4, 5, 4])]);
        assert!(references("A1").is_empty());
        assert!(references("='open").is_empty());
    }

    #[test]
    fn knows_where_a_reference_fits_and_closes_brackets() {
        assert!(takes_ref("=", 1) && takes_ref("=SUM(", 5) && takes_ref("=A1+", 4) && takes_ref("=IF(A1, ", 8));
        assert!(!takes_ref("=A1", 3) && !takes_ref("=\"a+", 4) && !takes_ref("x+", 2) && !takes_ref("=1+A1", 3));
        assert_eq!(closed("=SUM(A1:A3"), "=SUM(A1:A3)");
        assert_eq!(closed("=IF(A1>2,SUM(B1"), "=IF(A1>2,SUM(B1))");
        assert_eq!(closed("(text"), "(text");
        assert_eq!(relock("=A1+B2", 3), Some(("=$A$1+B2".into(), 5)));
        assert_eq!(relock("=$A$1:$B$2", 5), Some(("=A$1:B$2".into(), 8)));
        assert_eq!(relock("=S!A$1", 5), Some(("=S!$A1".into(), 6)));
        assert_eq!(relock("=S!$A1", 5), Some(("=S!A1".into(), 5)));
        assert_eq!(relock("=1+2", 2), None);
    }

    #[test]
    fn catalog_has_every_group() {
        let all = functions();
        assert!(all.len() > 450, "{}", all.len());
        for n in ["SUM", "VLOOKUP", "XLOOKUP", "NORM.DIST", "TEXTSPLIT", "PMT", "DSUM", "BESSELJ", "LAMBDA", "IF"] {
            assert!(all.iter().any(|f| f.name == n), "{n}");
        }
        assert!(all.windows(2).all(|w| w[0].name < w[1].name));
    }

    #[test]
    fn suggests_names() {
        let s = suggestions("=SU", 3, 5).unwrap();
        assert_eq!(s.start, 1);
        assert_eq!(s.items[0].name, "SUM");
        let s = suggestions("=IF(A1>2,vlo", 12, 5).unwrap();
        assert_eq!(s.start, 9);
        assert_eq!(s.items[0].name, "VLOOKUP");
        assert_eq!(suggestions("=av", 3, 5).unwrap().items[0].name, "AVERAGE");
        assert!(suggestions("=\"SU", 4, 5).is_none());
        assert!(suggestions("=Sheet1!A", 9, 5).is_none());
        assert!(suggestions("SU", 2, 5).is_none());
        assert!(suggestions("=1+", 3, 5).is_none());
        assert!(suggestions("=QQQ", 4, 5).is_none());
    }

    #[test]
    fn tips_follow_the_cursor() {
        let f = "=IF(SUM(A1:A3)>2,VLOOKUP(B1,C1:D9,2),\"x,y\")";
        let at = |s: &str| f.find(s).unwrap() as u32;
        let t = call_tip(f, at("A1:A3")).unwrap();
        assert_eq!((t.function.name.as_str(), t.argument), ("SUM", 0));
        let t = call_tip(f, at(">2")).unwrap();
        assert_eq!((t.function.name.as_str(), t.argument), ("IF", 0));
        let t = call_tip(f, at("2)")).unwrap();
        assert_eq!((t.function.name.as_str(), t.argument), ("VLOOKUP", 2));
        let t = call_tip(f, at("y")).unwrap();
        assert_eq!((t.function.name.as_str(), t.argument), ("IF", 2));
        assert!(call_tip("=1+2", 3).is_none());
        let t = call_tip("=SUM({1,2},", 11).unwrap();
        assert_eq!(t.argument, 1);
        let t = call_tip("=_xlfn.XLOOKUP(1,", 17).unwrap();
        assert_eq!((t.function.name.as_str(), t.argument), ("XLOOKUP", 1));
    }
}
