//! "Update fields": what the fields of a text document say now. The dates, the pages, the references, the numbers of figures and
//! the calculations in tables. A field that this does not know, or that has no answer, stays as it is.

use super::{endnotes, lists, notes, Code, Doc, PStyle, Para, Run};
use crate::edit::{place::cell_paras, word::set_cell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod calc;

/// What only the app knows.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The time on the clock of the user, as a day number with the time as its fraction (as in sheets).
    pub now: f64,
    /// The name of the file, without its folder.
    pub file: String,
    /// The page of each paragraph of the document, and how many pages there are. Empty and 0: not known.
    pub pages: Vec<u32>,
    pub count: u32,
    /// The date and the time as the user writes them, for a field that does not say how.
    pub short_date: String,
    pub short_time: String,
    /// The names of the months, and of the days from Monday, in the language of the app. Empty: English.
    pub months: Vec<String>,
    pub days: Vec<String>,
    /// Their short forms. Empty: the first three letters.
    pub short_months: Vec<String>,
    pub short_days: Vec<String>,
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Whether the document has a field that `update` knows.
pub fn any(ps: &[Para]) -> bool {
    const KNOWN: [&str; 13] = ["DATE", "TIME", "PAGE", "NUMPAGES", "FILENAME", "REF", "PAGEREF", "SEQ", "NUMWORDS", "NUMCHARS", "TOC", "INDEX", "SECTIONPAGES"];
    ps.iter().any(|p| {
        p.runs.iter().any(|r| r.field.is_some() || r.code.as_ref().is_some_and(|c| c.instr.trim_start().starts_with('=') || KNOWN.contains(&c.name().as_str())))
            || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, ps)| any(ps)))
    })
}

/// Whether a date or a time in it is new each time the file opens.
pub fn any_date(ps: &[Para]) -> bool {
    ps.iter().any(|p| p.runs.iter().any(|r| r.code.as_ref().is_some_and(|c| matches!(c.name().as_str(), "DATE" | "TIME"))) || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, ps)| any_date(ps))))
}

/// Which fields are to change.
#[derive(Clone, Debug, PartialEq)]
pub enum Which {
    All,
    /// The dates and the times.
    Dates,
    /// Those with these addresses ([`address`]).
    These(HashSet<usize>),
}

/// What tells the field of a run from the others in the document.
pub fn address(r: &Run) -> Option<usize> {
    r.code.as_ref().map(|c| Arc::as_ptr(c) as usize).or_else(|| r.field.as_ref().map(|f| Arc::as_ptr(f) as usize))
}

/// The paragraphs with new fields, and the addresses of the fields that changed, in the document as it was.
pub fn update(doc: &Doc, facts: &Facts, which: &Which) -> (Vec<Para>, HashSet<usize>) {
    let dates = *which == Which::Dates;
    let mut ps = doc.paras.clone();
    let mut changed = HashSet::new();
    let mut renamed = HashMap::new();
    // More than once: a reference or a calculation can use a number that comes after it.
    for _ in 0..if dates { 1 } else { 8 } {
        let before = changed.len();
        let old = ps.clone();
        let mut w = Walk { facts, which, dates, renamed: &mut renamed, known: Known::of(&ps), counts: HashMap::new(), heads: [0; 10], changed: &mut changed, words: (0, 0) };
        if !dates {
            w.words = size(&ps);
        }
        w.paras(&mut ps, None, None);
        if changed.len() == before && ps == old {
            break;
        }
    }
    (ps, changed)
}

/// The words, and the letters without spaces.
fn size(ps: &[Para]) -> (usize, usize) {
    let mut n = (0, 0);
    let mut add = |t: &str| {
        let t: String = t.chars().filter(|c| !notes::is_sup(*c) && !endnotes::is_mark_char(*c) && *c != notes::JOIN).collect();
        n.0 += t.split_whitespace().count();
        n.1 += t.chars().filter(|c| !c.is_whitespace()).count();
    };
    for p in ps {
        add(&p.text());
        p.table.iter().flat_map(|t| t.rows.iter().flatten()).for_each(|c| add(c));
    }
    n
}

type Id = *const Code;

/// What the fields point at.
#[derive(Default)]
struct Known {
    /// The text in each bookmark, and its paragraph of the document. No text: it goes over more than one paragraph.
    marks: HashMap<String, (Option<String>, usize)>,
    /// Fields with other fields in them, or in more than one paragraph.
    parted: HashSet<Id>,
}

impl Known {
    fn of(ps: &[Para]) -> Known {
        let mut k = Known::default();
        let (mut place, mut n) = (HashMap::new(), 0);
        k.add(ps, None, &mut n, &mut place);
        k
    }

    fn add(&mut self, ps: &[Para], top: Option<usize>, n: &mut usize, place: &mut HashMap<String, usize>) {
        let mut codes: HashMap<Id, usize> = HashMap::new();
        for (i, p) in ps.iter().enumerate() {
            let top = top.unwrap_or(i);
            *n += 1;
            for r in p.runs.iter().filter(|r| r.rev != 2) {
                for m in r.marks.iter().flat_map(|m| m.iter()) {
                    let new = *place.entry(m.clone()).or_insert(*n) != *n;
                    let e = self.marks.entry(m.clone()).or_insert((Some(String::new()), top));
                    e.0 = e.0.take().filter(|_| !new).map(|t| t + &r.text);
                }
                if let Some(c) = &r.code {
                    if *codes.entry(Arc::as_ptr(c)).or_insert(i) != i {
                        self.parted.insert(Arc::as_ptr(c));
                    }
                    let mut up = c.parent.as_ref();
                    while let Some(c) = up {
                        self.parted.insert(Arc::as_ptr(c));
                        up = c.parent.as_ref();
                    }
                }
            }
            for (_, ps) in p.table.iter().flat_map(|t| &t.rich) {
                self.add(ps, Some(top), n, place);
            }
        }
    }

    fn text(&self, name: &str) -> Option<&str> {
        let m = self.marks.get(name).or_else(|| self.marks.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|x| x.1))?;
        m.0.as_deref()
    }
}

/// The cell that a field stands in: the texts of its table, the row and the column.
type Cell<'a> = (&'a [Vec<String>], usize, usize);

struct Walk<'a> {
    facts: &'a Facts,
    which: &'a Which,
    dates: bool,
    /// The address at the start of an OpenDocument field that has changed: its value stands in it, so it is another one.
    renamed: &'a mut HashMap<usize, usize>,
    known: Known,
    /// The last number of each series, and the headings that it has seen.
    counts: HashMap<String, (i64, [usize; 10])>,
    heads: [usize; 10],
    changed: &'a mut HashSet<usize>,
    words: (usize, usize),
}

impl Walk<'_> {
    fn paras(&mut self, ps: &mut [Para], top: Option<usize>, cell: Option<Cell>) {
        for (i, p) in ps.iter_mut().enumerate() {
            let top = top.unwrap_or(i);
            let level = match p.style {
                PStyle::H1 => 1,
                PStyle::H2 => 2,
                PStyle::H3 => 3,
                _ => 0,
            };
            if level > 0 {
                self.heads[level..].iter_mut().for_each(|h| *h += 1);
            }
            self.para(p, top, cell);
            let Some(mut t) = p.table.take() else { continue };
            for r in 0..t.rows.len() {
                for c in 0..t.rows[r].len() {
                    let Some(k) = t.rich.iter().position(|(at, _)| *at == (r as u32, c as u32)) else { continue };
                    if !any(&t.rich[k].1) {
                        continue;
                    }
                    let old = cell_paras(&t, r, c);
                    let mut new = old.clone();
                    self.paras(&mut new, Some(top), Some((&t.rows, r, c)));
                    if new != old {
                        set_cell(&mut t, r, c, new);
                    }
                }
            }
            p.table = Some(t);
        }
    }

    fn para(&mut self, p: &mut Para, top: usize, cell: Option<Cell>) {
        let mut i = 0;
        while i < p.runs.len() {
            let r = &p.runs[i];
            let n = match &r.code {
                Some(c) => p.runs[i..].iter().take_while(|x| x.code.as_ref().is_some_and(|d| Arc::ptr_eq(c, d))).count(),
                None => 1,
            };
            let (from, to) = (i, i + n);
            i = to;
            let plain = |r: &Run| r.rev == 0 && r.object.is_none() && r.art.is_none() && r.math.is_none();
            if r.code.is_none() && r.field.is_none() || !p.runs[from..to].iter().all(plain) {
                continue;
            }
            let id = address(r).map_or(0, |a| self.renamed.get(&a).copied().unwrap_or(a));
            let old: String = p.runs[from..to].iter().map(|r| r.text.as_str()).collect();
            let new = match (&r.code, &r.field) {
                (Some(c), _) => self.word(&c.clone(), &old, top, cell),
                (_, Some(f)) if f.text == old => self.odf(&f.xml.clone(), top),
                _ => None,
            };
            let Some(new) = new.filter(|t| !t.is_empty() && *t != old) else { continue };
            if matches!(self.which, Which::These(l) if !l.contains(&id)) {
                continue;
            }
            self.changed.insert(id);
            if let Some(f) = &p.runs[from].field {
                // The value of an OpenDocument field stands in its XML too.
                let xml = f.xml.rfind("</").and_then(|b| f.xml[..b].rfind('>').map(|a| format!("{}{}{}", &f.xml[..=a], crate::xml::esc(&new), &f.xml[b..])));
                p.runs[from].field = xml.map(|xml| Arc::new(super::Equation { text: new.clone(), xml }));
                if let Some(a) = address(&p.runs[from]) {
                    self.renamed.insert(a, id);
                }
            }
            p.runs[from].text = new;
            p.runs.drain(from + 1..to);
            i = from + 1;
        }
    }

    /// The new text of a field of a Word file.
    fn word(&mut self, code: &Arc<Code>, old: &str, top: usize, cell: Option<Cell>) -> Option<String> {
        let begin = code.xml.split("<w:instrText").next().unwrap_or("");
        if self.known.parted.contains(&Arc::as_ptr(code)) || ["1", "true", "on"].iter().any(|v| begin.contains(&format!("w:fldLock=\"{v}\""))) {
            return None;
        }
        let w = super::docx::words(&code.instr);
        let name = w.first()?.to_uppercase();
        if self.dates && !matches!(name.as_str(), "DATE" | "TIME") {
            return None;
        }
        let has = |s: &str| w.iter().any(|x| x.eq_ignore_ascii_case(s));
        let after = |s: &str| w.iter().position(|x| x.eq_ignore_ascii_case(s)).and_then(|i| w.get(i + 1)).map(String::as_str);
        let first = w.get(1).filter(|x| !x.starts_with('\\')).map(String::as_str);
        let number = |n: f64| Some(styled(Is::Number(n), &w));
        let text = |t: &str| Some(styled(Is::Text(t), &w));
        if code.instr.trim_start().starts_with('=') {
            let all = code.instr.trim_start()[1..].split('\\').next().unwrap_or("");
            let (v, shape) = calc::value(all, cell, &|n| self.known.text(n).map(str::to_string))?;
            return match after("\\#") {
                Some(pic) => Some(calc::picture(v, pic).trim().to_string()),
                None if has("\\*") && names_number(&w) => number(v),
                None => Some(shape.text(v, old)),
            };
        }
        match name.as_str() {
            "DATE" | "TIME" => {
                // The calendars of Hijri, Saka and Um-al-Qura.
                if has("\\h") || has("\\s") || has("\\u") {
                    return None;
                }
                match after("\\@") {
                    Some(pic) => self.date(pic, old),
                    None => Some(if name == "DATE" { &self.facts.short_date } else { &self.facts.short_time }.clone()),
                }
            }
            "PAGE" => number(f64::from(*self.facts.pages.get(top)?)),
            "NUMPAGES" if self.facts.count > 0 => number(f64::from(self.facts.count)),
            "NUMWORDS" => number(self.words.0 as f64),
            "NUMCHARS" => number(self.words.1 as f64),
            "FILENAME" if !has("\\p") => text(&self.facts.file),
            "PAGEREF" if !has("\\p") => {
                let at = self.known.marks.get(first?)?.1;
                number(f64::from(*self.facts.pages.get(at)?))
            }
            "REF" if !["\\n", "\\r", "\\w", "\\p", "\\f", "\\d"].iter().any(|s| has(s)) => text(self.known.text(first?)?),
            "SEQ" => self.series(&w, first?).and_then(|n| number(n as f64)),
            // `{ name }`: a reference without its word.
            _ if w.len() == 1 || w[1].starts_with('\\') => text(self.known.text(&w[0])?),
            _ => None,
        }
    }

    /// The next number of a series (figures, tables).
    fn series(&mut self, w: &[String], id: &str) -> Option<i64> {
        // `SEQ name bookmark` is the number at a bookmark.
        if w.get(2).is_some_and(|x| !x.starts_with('\\')) {
            return None;
        }
        let at = |s: &str| w.iter().position(|x| x.eq_ignore_ascii_case(s));
        let of = |s: &str| at(s).and_then(|i| w.get(i + 1)).and_then(|v| v.parse::<i64>().ok());
        let heads = self.heads;
        let e = self.counts.entry(id.to_lowercase()).or_insert((0, heads));
        if let Some(l) = of("\\s").filter(|l| (1..10).contains(l)) {
            if e.1[l as usize] != heads[l as usize] {
                e.0 = 0;
            }
        }
        e.1 = heads;
        if let Some(n) = of("\\r") {
            e.0 = n;
        } else if at("\\c").is_none() {
            e.0 += 1;
        }
        Some(e.0).filter(|_| at("\\h").is_none())
    }

    /// The new text of a field of an OpenDocument file. Dates stay: their format is not in the field.
    fn odf(&mut self, xml: &str, top: usize) -> Option<String> {
        let n = crate::xml::parse(format!("<x xmlns:text=\"t\" xmlns:style=\"s\" xmlns:office=\"o\">{xml}</x>").as_bytes()).ok()?.children.into_iter().next()?;
        if self.dates || n.attr("text:fixed") == Some("true") {
            return None;
        }
        match n.name.as_str() {
            "text:page-number" if n.attr("text:select-page").is_none_or(|s| s == "current") && n.attr("text:page-adjust").is_none_or(|a| a == "0") => Some(self.facts.pages.get(top)?.to_string()),
            "text:page-count" if self.facts.count > 0 => Some(self.facts.count.to_string()),
            "text:file-name" if matches!(n.attr("text:display"), Some("name-and-extension")) => Some(self.facts.file.clone()),
            "text:file-name" if matches!(n.attr("text:display"), Some("name")) => Some(self.facts.file.rsplit_once('.').map_or(&*self.facts.file, |f| f.0).to_string()),
            "text:word-count" => Some(self.words.0.to_string()),
            "text:sequence" => {
                let name = n.attr("text:name")?;
                let f = n.attr("text:formula").unwrap_or("").rsplit(':').next().unwrap_or("").replace(' ', "");
                let e = self.counts.entry(name.to_lowercase()).or_insert((0, [0; 10]));
                e.0 = if f.is_empty() || f == format!("{name}+1") { e.0 + 1 } else if f == name { e.0 } else { f.parse().ok()? };
                // Another kind of number than digits is a style of the file that the field does not show.
                n.text.trim().parse::<i64>().is_ok().then(|| e.0.to_string())
            }
            _ => None,
        }
    }

    /// The time now as a picture such as `d MMMM yyyy` says it, in the language that the old text has.
    fn date(&self, pic: &str, old: &str) -> Option<String> {
        type Names = Vec<(String, String)>;
        let own = |own: &[String], short: &[String], en: &[&str]| -> Names {
            let full: Vec<String> = if own.len() == en.len() { own.to_vec() } else { en.iter().map(|s| s.to_string()).collect() };
            let three = |t: &String| t.chars().take(3).collect();
            let short = if own.len() == en.len() && short.len() == en.len() { short.to_vec() } else { full.iter().map(three).collect() };
            full.into_iter().zip(short).collect()
        };
        let app = (own(&self.facts.months, &self.facts.short_months, &MONTHS), own(&self.facts.days, &self.facts.short_days, &DAYS));
        let english = (own(&[], &[], &MONTHS), own(&[], &[], &DAYS));
        let named = {
            let mut out = false;
            pictures(pic, |c, n, _| out |= matches!(c, 'M' | 'd') && n > 2);
            out
        };
        let names = if named {
            let old: Vec<String> = old.split(|c: char| !c.is_alphabetic()).filter(|t| t.chars().count() > 2).map(str::to_lowercase).collect();
            let in_this = |l: &(Names, Names)| old.iter().all(|t| l.0.iter().chain(&l.1).any(|(n, s)| n.to_lowercase() == *t || s.trim_end_matches('.').to_lowercase() == *t));
            if in_this(&app) {
                app
            } else if in_this(&english) {
                english
            } else {
                return None;
            }
        } else {
            english
        };
        let secs = (self.facts.now * 86400.0).round() as i64;
        let (day, s) = (secs.div_euclid(86400), secs.rem_euclid(86400));
        // Day 25569 is 1 January 1970, a Thursday.
        let (y, m, d) = crate::numfmt::civil(day - 25569);
        let week = (day - 25569 + 3).rem_euclid(7) as usize;
        let mut out = String::new();
        pictures(pic, |c, n, lit| {
            let two = |v: i64| if n > 1 { format!("{v:02}") } else { v.to_string() };
            out.push_str(&match (c, n) {
                ('d' | 'D', 1 | 2) => two(d),
                ('d' | 'D', 3) => names.1[week].1.clone(),
                ('d' | 'D', _) => names.1[week].0.clone(),
                ('M', 1 | 2) => two(m),
                ('M', 3) => names.0[m as usize - 1].1.clone(),
                ('M', _) => names.0[m as usize - 1].0.clone(),
                ('y' | 'Y', 1 | 2) => format!("{:02}", y.rem_euclid(100)),
                ('y' | 'Y', _) => y.to_string(),
                ('h', _) => two((s / 3600 + 11) % 12 + 1),
                ('H', _) => two(s / 3600),
                ('m', _) => two(s / 60 % 60),
                ('s' | 'S', _) => two(s % 60),
                ('a', _) => if s < 43200 { "AM" } else { "PM" }.to_string(),
                _ => lit.to_string(),
            });
        });
        Some(out)
    }
}

/// The parts of a picture of a date: the letter and how many of it, 'a' for AM/PM, and ' ' for other text.
fn pictures(pic: &str, mut f: impl FnMut(char, usize, &str)) {
    let mut rest = pic;
    while let Some(c) = rest.chars().next() {
        if rest.get(..5).is_some_and(|t| t.eq_ignore_ascii_case("am/pm")) {
            f('a', 1, "");
            rest = &rest[5..];
        } else if c == '\\' {
            let n = rest[1..].chars().next().map_or(0, char::len_utf8);
            f(' ', 1, &rest[1..1 + n]);
            rest = &rest[1 + n..];
        } else if c == '\'' {
            let end = rest[1..].find('\'').map_or(rest.len(), |e| e + 1);
            f(' ', 1, &rest[1..end]);
            rest = rest.get(end + 1..).unwrap_or("");
        } else {
            let n = rest.chars().take_while(|x| *x == c).count();
            let (lit, next) = rest.split_at(n * c.len_utf8());
            f(if "dDMyYhHmsS".contains(c) { c } else { ' ' }, n, lit);
            rest = next;
        }
    }
}

enum Is<'a> {
    Number(f64),
    Text(&'a str),
}

/// The formats after `\*`, without those that only keep the look of the old text.
fn formats(w: &[String]) -> impl Iterator<Item = &str> {
    w.windows(2).filter(|x| x[0] == "\\*").map(|x| x[1].as_str()).filter(|f| !f.eq_ignore_ascii_case("mergeformat") && !f.eq_ignore_ascii_case("charformat"))
}

/// Whether a format makes another kind of number.
fn names_number(w: &[String]) -> bool {
    formats(w).any(|f| matches!(f.to_lowercase().as_str(), "arabic" | "roman" | "alphabetic" | "ordinal" | "ordtext" | "cardtext" | "hex" | "dollartext"))
}

/// A number or a text with the formats of the field (`\* ROMAN`, `\* Upper`).
fn styled(v: Is, w: &[String]) -> String {
    let mut out = match v {
        Is::Text(t) => t.to_string(),
        Is::Number(v) => {
            let n = v.round() as i64;
            let kind = formats(w).find(|f| names_number(&["\\*".to_string(), f.to_string()])).unwrap_or("");
            let upper = kind.starts_with(char::is_uppercase);
            let up = |t: String| if upper { t.to_uppercase() } else { t };
            match kind.to_lowercase().as_str() {
                "roman" if (1..32768).contains(&n) => up(lists::roman(n as i32)),
                "alphabetic" if (1..780).contains(&n) => up(char::from(b'a' + ((n - 1) % 26) as u8).to_string().repeat((n as usize - 1) / 26 + 1)),
                "ordinal" => format!("{n}{}", ending(n)),
                "cardtext" if (0..1_000_000).contains(&n) => spelled(n),
                "ordtext" if (0..1_000_000).contains(&n) => spelled_order(n),
                "hex" if n >= 0 => format!("{n:X}"),
                "dollartext" if (0.0..1_000_000.0).contains(&v) => {
                    let cents = (v * 100.0).round() as i64;
                    format!("{} and {:02}/100", spelled(cents / 100), cents % 100)
                }
                _ => n.to_string(),
            }
        }
    };
    for f in formats(w) {
        let first = |t: &str| t.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(t.chars().skip(1)).collect());
        out = match f.to_lowercase().as_str() {
            "upper" => out.to_uppercase(),
            "lower" => out.to_lowercase(),
            "firstcap" => first(&out),
            "caps" => out.split_inclusive([' ', '-']).map(first).collect(),
            _ => out,
        };
    }
    out
}

fn ending(n: i64) -> &'static str {
    match (n.abs() % 100, n.abs() % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

/// A number under a million in English words.
fn spelled(n: i64) -> String {
    const LOW: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let more = |t: String, rest: i64, by: &str| if rest == 0 { t } else { format!("{t}{by}{}", spelled(rest)) };
    match n {
        0..=19 => LOW[n as usize].into(),
        20..=99 => more(TENS[n as usize / 10].into(), n % 10, "-"),
        100..=999 => more(format!("{} hundred", spelled(n / 100)), n % 100, " "),
        _ => more(format!("{} thousand", spelled(n / 1000)), n % 1000, " "),
    }
}

fn spelled_order(n: i64) -> String {
    let t = spelled(n);
    let cut = t.rfind([' ', '-']).map_or(0, |i| i + 1);
    let (head, last) = t.split_at(cut);
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l => l.strip_suffix('y').map_or_else(|| format!("{l}th"), |s| format!("{s}ieth")),
    };
    format!("{head}{last}")
}
