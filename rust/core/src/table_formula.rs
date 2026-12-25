//! References to Excel tables in formulas: `Sales[Amount]`, `Sales[#Totals]`, `Sales[[#This Row],[Price]:[Tax]]` and, in a cell of
//! the table, `[@Price]`.

/// What stands in the brackets.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Spec {
    pub(crate) all: bool,
    pub(crate) headers: bool,
    pub(crate) data: bool,
    pub(crate) totals: bool,
    /// The row of the formula.
    pub(crate) this: bool,
    /// The first and the last column; None for all.
    pub(crate) cols: Option<(String, String)>,
}

/// The place after the bracket that closes the one at `from`. An apostrophe takes the next letter as it is.
pub(crate) fn close(s: &[char], from: usize) -> Option<usize> {
    let (mut depth, mut i) = (0usize, from);
    while let Some(&c) = s.get(i) {
        match c {
            '\'' => i += 1,
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn name(s: &[char]) -> String {
    let mut out = String::new();
    let mut it = s.iter();
    while let Some(&c) = it.next() {
        match c {
            '\'' => out.extend(it.next()),
            c => out.push(c),
        }
    }
    out
}

impl Spec {
    /// Reads the text between the outer brackets.
    pub(crate) fn read(inner: &[char]) -> Option<Spec> {
        let start = inner.iter().position(|c| !c.is_whitespace()).unwrap_or(inner.len());
        let end = inner.iter().rposition(|c| !c.is_whitespace()).map_or(start, |e| e + 1);
        let mut t = &inner[start..end];
        let mut spec = Spec::default();
        if t.first() == Some(&'@') {
            spec.this = true;
            t = &t[1..];
        }
        match t.first() {
            None => {}
            Some('#') => spec.item(t)?,
            Some('[') => {
                // Parts in brackets of their own, with a comma between, or a colon between two columns.
                let (mut i, mut range) = (0, false);
                while i < t.len() {
                    match t[i] {
                        '[' => {
                            let e = close(t, i)?;
                            let part = &t[i + 1..e - 1];
                            if part.first() == Some(&'#') {
                                spec.item(part)?;
                            } else {
                                let n = name(part);
                                match (&mut spec.cols, range) {
                                    (Some(c), true) => c.1 = n,
                                    (c @ None, false) => *c = Some((n.clone(), n)),
                                    _ => return None,
                                }
                            }
                            range = false;
                            i = e;
                        }
                        ':' => {
                            range = true;
                            i += 1;
                        }
                        ',' | ';' | ' ' => i += 1,
                        _ => return None,
                    }
                }
            }
            Some(_) => spec.cols = Some((name(t), name(t))),
        }
        Some(spec)
    }

    fn item(&mut self, t: &[char]) -> Option<()> {
        let t: String = t.iter().collect();
        match t.trim().to_lowercase().as_str() {
            "#all" => self.all = true,
            "#headers" => self.headers = true,
            "#data" => self.data = true,
            "#totals" => self.totals = true,
            "#this row" => self.this = true,
            _ => return None,
        }
        Some(())
    }

    /// The rows, for a table in rows `top` to `end` with or without a header and a row of totals. `row`: that of the formula,
    /// when it is on the sheet of the table.
    pub(crate) fn rows(&self, top: u32, end: u32, header: bool, totals: bool, row: Option<u32>) -> Result<(u32, u32), &'static str> {
        let (first, last) = (top + u32::from(header), end.saturating_sub(u32::from(totals)));
        if self.this {
            return row.filter(|r| (first..=last).contains(r)).map(|r| (r, r)).ok_or("#VALUE!");
        }
        if self.all {
            return Ok((top, end));
        }
        if (self.headers && !header) || (self.totals && !totals) {
            return Err("#REF!");
        }
        let plain = !self.headers && !self.totals;
        let from = if self.headers { top } else if self.data || plain { first } else { end };
        let to = if self.totals { end } else if self.data || plain { last } else { top };
        if from > to { Err("#REF!") } else { Ok((from, to)) }
    }
}

/// A formula as a file has it: `[#This Row]` in place of `@`, and before `[@Price]` and `[Price]` the name of the table around the
/// cell (`table`).
pub(crate) fn with_table(formula: &str, table: Option<&str>) -> String {
    let s: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 32);
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == '"' || c == '\'' {
            let e = s[i + 1..].iter().position(|x| *x == c).map_or(s.len(), |k| i + k + 2);
            out.extend(&s[i..e]);
            i = e;
            continue;
        }
        let Some(e) = (c == '[').then(|| close(&s, i)).flatten() else {
            out.push(c);
            i += 1;
            continue;
        };
        let alone = |k: Option<&char>| !k.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | ']' | '\'' | '!'));
        let bare = alone(i.checked_sub(1).and_then(|k| s.get(k)));
        let inner: String = s[i + 1..e - 1].iter().collect();
        let name = if bare { table } else { Some("") }.filter(|_| alone(s.get(e)) && (bare || inner.trim().starts_with('@')));
        match (Spec::read(&s[i + 1..e - 1]), name) {
            (Some(_), Some(name)) => {
                out.push_str(name);
                match inner.trim().strip_prefix('@') {
                    Some("") => out.push_str("[#This Row]"),
                    Some(cols) if cols.starts_with('[') => out.push_str(&format!("[[#This Row],{cols}]")),
                    Some(col) => out.push_str(&format!("[[#This Row],[{col}]]")),
                    None => out.push_str(&format!("[{inner}]")),
                }
            }
            _ => out.extend(&s[i..e]),
        }
        i = e;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(t: &str) -> Option<Spec> {
        Spec::read(&t.chars().collect::<Vec<_>>())
    }

    #[test]
    fn brackets_are_read() {
        let cols = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(spec(""), Some(Spec::default()));
        assert_eq!(spec("Unit price"), Some(Spec { cols: cols("Unit price", "Unit price"), ..Spec::default() }));
        assert_eq!(spec("@"), Some(Spec { this: true, ..Spec::default() }));
        assert_eq!(spec("@[A b]:[C]"), Some(Spec { this: true, cols: cols("A b", "C"), ..Spec::default() }));
        assert_eq!(spec("[#Headers],[#Data],[It'#s '[x']]"), Some(Spec { headers: true, data: true, cols: cols("It#s [x]", "It#s [x]"), ..Spec::default() }));
        assert_eq!(spec("[#Nothing]"), None);
        for t in ["[", "[a", "[a]]", "'", "@[", "[a]:[b]:[c],", "#"] {
            let _ = (spec(t), with_table(t, Some("T")));
        }
    }

    #[test]
    fn a_reference_in_a_table_gets_its_name() {
        assert_eq!(with_table("=[@Price]*[@[Unit price]]+SUM([Tax])", Some("Sales")), "=Sales[[#This Row],[Price]]*Sales[[#This Row],[Unit price]]+SUM(Sales[Tax])");
        assert_eq!(with_table("=Sales[@[A]:[B]]+[x]", None), "=Sales[[#This Row],[A]:[B]]+[x]");
        assert_eq!(with_table("=Other[Tax]+\"[@x]\"+[1]Sheet1!A1+'[2]S'!B2", Some("Sales")), "=Other[Tax]+\"[@x]\"+[1]Sheet1!A1+'[2]S'!B2");
    }
}
