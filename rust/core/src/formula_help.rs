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
    items.sort_by(|a, b| a.name.len().cmp(&b.name.len()).then(a.name.cmp(&b.name)));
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

#[cfg(test)]
mod tests {
    use super::*;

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
