//! What a condition (SUMIF, COUNTIFS, DSUM...) and a search value (MATCH, VLOOKUP, SEARCH...) find. An Excel file always has
//! wildcards; an OpenDocument file says itself whether a text is a regular expression, a text with wildcards or a plain text,
//! whether it must be the whole cell, and whether "a" = "A".

use super::base::{err, grid, lower};
use super::text_regex::Regex;
use crate::numfmt;
use crate::parser::{Grid, Parser, Val, R};
use std::cell::Cell;
use std::cmp::Ordering;

/// The rules of the workbook for a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Search {
    pub(crate) wild: bool,
    pub(crate) regex: bool,
    /// The text must be the whole cell.
    pub(crate) whole: bool,
    /// "a" = "A" is FALSE.
    pub(crate) case: bool,
    /// An OpenDocument file: TRUE is the number 1, a pattern also looks at numbers, and the text "5" finds the number 5.
    pub(crate) odf: bool,
}

/// The rules of an Excel file and of a new workbook.
impl Default for Search {
    fn default() -> Search {
        Search { wild: true, regex: false, whole: true, case: false, odf: false }
    }
}

thread_local! {
    static RULES: Cell<Search> = const { Cell::new(Search { wild: true, regex: false, whole: true, case: false, odf: false }) };
}

/// The formula that starts now is in a workbook with these rules.
pub(crate) fn set_rules(s: Search) {
    RULES.with(|r| r.set(s));
    numfmt::excel_days(!s.odf);
}
pub(crate) fn rules() -> Search {
    RULES.with(|r| r.get())
}

/// Wildcards: * any run, ? one character, ~ escapes the next one.
struct Wild(Vec<(char, u8)>);

impl Wild {
    fn new(pattern: &str) -> Wild {
        let mut toks = Vec::new();
        let mut p = pattern.chars().flat_map(char::to_lowercase).peekable();
        while let Some(ch) = p.next() {
            match (ch, p.peek()) {
                ('~', Some(_)) => toks.extend(p.next().map(|c| (c, 0))),
                ('*', _) => toks.push(('*', 2)),
                ('?', _) => toks.push(('?', 1)),
                _ => toks.push((ch, 0)),
            }
        }
        Wild(toks)
    }
    fn is(&self, text: &str) -> bool {
        let toks = &self.0;
        let t: Vec<char> = lower(text).chars().collect();
        let (mut ti, mut pi, mut star, mut mark) = (0usize, 0usize, usize::MAX, 0usize);
        while ti < t.len() {
            if pi < toks.len() && (toks[pi].1 == 1 || (toks[pi].1 == 0 && toks[pi].0 == t[ti])) {
                ti += 1;
                pi += 1;
            } else if pi < toks.len() && toks[pi].1 == 2 {
                star = pi;
                pi += 1;
                mark = ti;
            } else if star != usize::MAX {
                pi = star + 1;
                mark += 1;
                ti = mark;
            } else {
                return false;
            }
        }
        while pi < toks.len() && toks[pi].1 == 2 {
            pi += 1;
        }
        pi == toks.len()
    }
}

/// Wildcard match without case.
pub(crate) fn wild(pattern: &str, text: &str) -> bool {
    Wild::new(pattern).is(text)
}

enum Kind {
    /// In lower case; true: a part of the cell is enough.
    Plain(String, bool),
    Wild(Wild),
    Regex(Regex),
}

/// A text to look for, by the rules of the workbook.
pub(crate) struct Pattern {
    kind: Kind,
    /// It has marks of a pattern, so an OpenDocument file also looks at the text of numbers.
    marks: bool,
}

const REGEX_MARKS: [char; 14] = ['.', '*', '+', '?', '[', ']', '(', ')', '{', '}', '^', '$', '|', '\\'];

impl Pattern {
    pub(crate) fn new(text: &str) -> Pattern {
        let r = rules();
        if r.regex && text.contains(REGEX_MARKS) {
            let p = if r.whole { format!("^(?:{text})$") } else { text.to_string() };
            // Parentheses that do not fit in the text would fit with the ones around it.
            if let Some(re) = Regex::new(text, true).and_then(|_| Regex::new(&p, true)) {
                return Pattern { kind: Kind::Regex(re), marks: true };
            }
        }
        if r.wild && !r.regex && text.contains(['*', '?', '~']) {
            let w = if r.whole { Wild::new(text) } else { Wild::new(&format!("*{text}*")) };
            return Pattern { kind: Kind::Wild(w), marks: true };
        }
        Pattern { kind: Kind::Plain(lower(text), !r.whole && !text.is_empty()), marks: false }
    }
    pub(crate) fn is(&self, text: &str) -> bool {
        match &self.kind {
            Kind::Plain(p, false) => {
                if text.is_ascii() && p.is_ascii() {
                    return text.eq_ignore_ascii_case(p);
                }
                lower(text) == *p
            }
            Kind::Plain(p, true) => lower(text).contains(p),
            Kind::Wild(w) => w.is(text),
            Kind::Regex(re) => {
                let t: Vec<char> = text.chars().collect();
                matches!(re.find_at(&t, 0), Ok(Some(_)))
            }
        }
    }
    /// A cell that is no text: only an OpenDocument file looks at it.
    fn is_shown(&self, cell: &Val) -> bool {
        self.marks && rules().odf && self.is(&match cell {
            Val::Err(e) => e.clone(),
            v => Parser::text(v).unwrap_or_default(),
        })
    }
}

/// TRUE is 1 in an OpenDocument file.
fn as_number(v: &Val) -> Option<f64> {
    match v {
        Val::Num(n) => Some(*n),
        Val::Bool(b) if rules().odf => Some(*b as u8 as f64),
        _ => None,
    }
}

/// Ordering inside one type (numbers, text without case, booleans); None when the two cannot be compared.
pub(crate) fn order(a: &Option<Val>, b: &Val) -> Option<Ordering> {
    match (a, b) {
        (Some(Val::Num(x)), Val::Num(y)) => Some(x.partial_cmp(y).unwrap_or(Ordering::Equal)),
        (Some(Val::Text(x)), Val::Text(y)) => Some(lower(x).cmp(&lower(y))),
        (Some(Val::Bool(x)), Val::Bool(y)) => Some(x.cmp(y)),
        (Some(x), y) => Some(as_number(x)?.partial_cmp(&as_number(y)?).unwrap_or(Ordering::Equal)),
        _ => None,
    }
}

/// A value that MATCH, VLOOKUP and HLOOKUP look for.
pub(crate) struct Wanted {
    value: Val,
    number: Option<f64>,
    pattern: Option<Pattern>,
}

impl Wanted {
    /// None: the value is an error.
    pub(crate) fn new(v: &Val) -> R<Wanted> {
        let odf = rules().odf;
        let value = match v {
            Val::Err(c) => return Err(c.clone()),
            // An empty cell: 0, or the empty text in an OpenDocument file.
            Val::Blank if odf => Val::Text(String::new()),
            Val::Blank => Val::Num(0.0),
            v => v.clone(),
        };
        let (number, pattern) = match &value {
            Val::Text(t) => (if odf && !t.trim().is_empty() { super::text::text_to_number(t) } else { None }, Some(Pattern::new(t))),
            v => (as_number(v), None),
        };
        Ok(Wanted { value, number, pattern })
    }
    pub(crate) fn value(&self) -> &Val {
        &self.value
    }
    pub(crate) fn is(&self, cell: &Option<Val>) -> bool {
        match (cell, &self.pattern) {
            (None | Some(Val::Blank), _) => false,
            (Some(Val::Text(t)), Some(p)) => p.is(t),
            (Some(c), Some(p)) => (self.number.is_some() && self.number == as_number(c)) || p.is_shown(c),
            (Some(Val::Bool(a)), None) if matches!(self.value, Val::Bool(_)) => matches!(self.value, Val::Bool(b) if b == *a),
            (Some(c), None) => self.number.is_some() && self.number == as_number(c),
        }
    }
    /// Whether the map of the keys finds the same as [Self::is]: no pattern, and no other kind of value fits.
    pub(crate) fn exact(&self) -> bool {
        let r = rules();
        match &self.value {
            Val::Text(_) => self.number.is_none() && matches!(&self.pattern, Some(Pattern { kind: Kind::Plain(_, false), .. })),
            Val::Num(n) => !r.odf || (*n != 0.0 && *n != 1.0),
            Val::Bool(_) => !r.odf,
            _ => false,
        }
    }
    /// The first of the `n` cells at `start`, `start + step`...
    pub(crate) fn first(&self, cells: &std::sync::Arc<[Option<Val>]>, start: usize, step: usize, n: usize) -> Option<usize> {
        if self.exact() {
            if let Some(hit) = super::keys::first(cells, start, step, n, &self.value) {
                return hit;
            }
        }
        (0..n).find(|i| cells.get(start + i * step).is_some_and(|c| self.is(c)))
    }
}

/// The last value that is not larger than `v`, in a list that goes up, as Excel looks for it: it halves the list again and again,
/// goes past cells of another type, and takes the last one of equal cells side by side. So a list that does not go up also gives
/// what Excel gives.
pub(crate) fn last_not_above(n: usize, v: &Val, at: &dyn Fn(usize) -> Option<Val>) -> Option<usize> {
    let (mut lo, mut hi, mut best) = (0usize, n, None);
    while lo < hi {
        let mid = (lo + hi - 1) / 2;
        let Some((i, o)) = (mid..hi).find_map(|i| Some((i, order(&at(i), v)?))) else {
            hi = mid;
            continue;
        };
        match o {
            Ordering::Greater => hi = mid,
            Ordering::Less => {
                best = Some(i);
                lo = i + 1;
            }
            Ordering::Equal => {
                let same = |k: usize| order(&at(k), v) == Some(Ordering::Equal);
                return Some((i..n).take_while(|k| same(*k)).last().unwrap_or(i));
            }
        }
    }
    best
}

/// A condition: "<5", "a*", 7, TRUE...
pub(crate) struct Crit {
    pub(crate) op: &'static str,
    pub(crate) num: Option<f64>,
    pub(crate) boolean: Option<bool>,
    text: String,
    /// Written with no sign in front.
    bare: bool,
    /// Not a text: a number finds no text that looks the same.
    typed: bool,
    pattern: Pattern,
}

/// `start`: a text with no sign in front only has to be the start of the cell (the database functions of Excel).
pub(crate) fn crit(v: &Val, start: bool) -> R<Crit> {
    let odf = rules().odf;
    let typed = |n: f64| Crit { op: "=", num: Some(n), text: numfmt::fmt(n), boolean: None, bare: true, typed: true, pattern: Pattern { kind: Kind::Plain(String::new(), false), marks: false } };
    Ok(match v {
        Val::Num(n) => typed(*n),
        // An empty cell as a condition is 0.
        Val::Blank => typed(0.0),
        Val::Bool(b) => Crit { boolean: Some(*b), num: None, ..typed(0.0) },
        Val::Err(c) => return Err(c.clone()),
        Val::Grid(g) if g.cells.len() == 1 => crit(&g.get(0, 0), start)?,
        Val::Grid(_) | Val::Lambda(_) => return err("#VALUE!"),
        Val::Text(s) => {
            let op = ["<>", ">=", "<=", "=", ">", "<"].into_iter().find(|o| s.starts_with(o)).unwrap_or("");
            let rest = &s[op.len()..];
            let num = if rest.trim().is_empty() { None } else { super::text::text_to_number(rest) };
            let boolean = match rest.to_uppercase().as_str() {
                "TRUE" => Some(true),
                "FALSE" => Some(false),
                _ => None,
            };
            let bare = op.is_empty();
            let pattern = if start && bare && !odf && num.is_none() && boolean.is_none() && !rest.is_empty() { Pattern::new(&format!("{rest}*")) } else { Pattern::new(rest) };
            Crit { op: if bare { "=" } else { op }, num, text: rest.to_string(), boolean, bare, typed: false, pattern }
        }
    })
}

fn test(op: &str, c: Ordering) -> bool {
    match op {
        "=" => c == Ordering::Equal,
        "<>" => c != Ordering::Equal,
        "<" => c == Ordering::Less,
        ">" => c == Ordering::Greater,
        "<=" => c != Ordering::Greater,
        _ => c != Ordering::Less,
    }
}

impl Crit {
    /// Whether a cell is equal to the condition.
    fn equal(&self, cell: &Val) -> bool {
        if let Some(b) = self.boolean {
            return match cell {
                Val::Bool(x) => *x == b,
                Val::Num(n) if rules().odf => *n == b as u8 as f64,
                Val::Text(t) => !self.typed && self.pattern.is(t),
                _ => false,
            };
        }
        match (cell, self.num) {
            (Val::Text(t), Some(n)) => !self.typed && (self.pattern.is(t) || (!rules().odf && super::text::text_to_number(t) == Some(n))),
            (c, Some(n)) if as_number(c).is_some() => as_number(c) == Some(n),
            (Val::Text(t), None) => self.pattern.is(t),
            (Val::Err(e), None) if e.eq_ignore_ascii_case(&self.text) => true,
            (c, _) => self.pattern.is_shown(c),
        }
    }

    pub(crate) fn meets(&self, cell: &Option<Val>) -> bool {
        let cell = match cell {
            None | Some(Val::Blank) => {
                return match self.op {
                    // "" and "=" find empty cells, "<>" the others.
                    "=" => !self.typed && self.text.is_empty(),
                    "<>" => !self.text.is_empty(),
                    _ => false,
                };
            }
            Some(c) => c,
        };
        if !self.typed && self.text.is_empty() {
            return match (self.op, cell) {
                ("=", Val::Text(t)) => self.bare && t.is_empty(),
                ("=", _) => false,
                ("<>", _) => true,
                (op, Val::Text(t)) => test(op, t.as_str().cmp("")),
                _ => false,
            };
        }
        match self.op {
            "=" => self.equal(cell),
            "<>" => !self.equal(cell),
            op => match (cell, self.num, self.boolean) {
                (Val::Bool(x), _, Some(b)) => test(op, x.cmp(&b)),
                (c, Some(n), _) => as_number(c).is_some_and(|x| test(op, x.partial_cmp(&n).unwrap_or(Ordering::Equal))),
                (Val::Text(t), None, None) => test(op, lower(t).cmp(&lower(&self.text))),
                _ => false,
            },
        }
    }
}

/// Positions of the cells of `shape` that meet every (range, criterion) pair; the ranges must have `shape`'s size.
pub(crate) fn selected(shape: &Grid, pairs: &[(&Val, &Val)]) -> R<Vec<usize>> {
    let mut tests = Vec::new();
    for (r, c) in pairs {
        let g = grid(r)?;
        if g.rows != shape.rows || g.cols != shape.cols {
            return err("#VALUE!");
        }
        tests.push((g, crit(c, false)?));
    }
    Ok((0..shape.cells.len()).filter(|&k| tests.iter().all(|(g, c)| c.meets(&g.cells[k]))).collect())
}

/// The numbers in the picked cells; an error in one of them is the result.
pub(crate) fn picked(vals: &Grid, pick: impl IntoIterator<Item = usize>) -> R<Vec<f64>> {
    let mut out = Vec::new();
    for k in pick {
        match vals.cells.get(k) {
            Some(Some(Val::Num(n))) => out.push(*n),
            Some(Some(Val::Err(e))) => return Err(e.clone()),
            _ => {}
        }
    }
    Ok(out)
}

/// The places of the conditions in the arguments of a function: the first one, and the step to the next.
pub(crate) fn conditions(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "COUNTIF" | "SUMIF" | "AVERAGEIF" => (1, usize::MAX),
        "COUNTIFS" => (1, 2),
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => (2, 2),
        _ => return None,
    })
}
