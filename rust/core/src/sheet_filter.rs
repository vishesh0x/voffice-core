//! The filters of a column that are no plain list of texts: dates by year, month or day, comparisons with one or two
//! conditions, the highest and lowest values, the average, and periods. Files have them; the page shows the rows that pass.

use crate::sheet::{AutoFilter, Sheet};
use crate::value::Value;
use crate::xml::{esc, Node};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Is {
    Equal,
    Not,
    More,
    MoreEqual,
    Less,
    LessEqual,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Test {
    /// The shown text is in the list ("" for empty cells), or the date is in one of the parts of time: year, month, day,
    /// hour, minute, second, as far as each one goes.
    In { texts: Vec<String>, dates: Vec<Vec<u32>> },
    /// Conditions of the user; `*` and `?` stand for other letters. `all`: every one must hold, else one is enough.
    Custom { all: bool, list: Vec<(Is, String)> },
    /// The `count` highest or lowest values, or that share of them; `limit` is the value at the edge.
    Top { top: bool, percent: bool, count: f64, limit: f64 },
    /// More or less than a value that comes from the cells or the calendar, and less than the end of a period.
    Period { kind: String, from: Option<f64>, to: Option<f64> },
    /// A kind that is not known here: the rows that the file hides stay hidden, and a save writes it as it was.
    Other(String),
}

fn time_parts(v: f64) -> [u32; 6] {
    let secs = (v.fract() * 86_400.0).round() as i64;
    let (day, secs) = (v.floor() as i64 + secs / 86_400, secs % 86_400);
    let (y, m, d) = crate::funcs::ymd(day);
    [y as u32, m as u32, d as u32, (secs / 3600) as u32, (secs / 60 % 60) as u32, (secs % 60) as u32]
}

/// Whether a list of a filter has the text of a cell. Numbers are equal as numbers, and the case of letters does not count.
pub(crate) fn listed(texts: &[String], shown: &str, value: impl FnOnce() -> Value) -> bool {
    let shown = shown.trim();
    if texts.iter().any(|t| t.trim() == shown) {
        return true;
    }
    let low = shown.to_lowercase();
    if !low.is_empty() && texts.iter().any(|t| t.trim().to_lowercase() == low) {
        return true;
    }
    if !shown.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    let Value::Number(n) = value() else { return false };
    texts.iter().any(|t| t.trim().parse::<f64>().is_ok_and(|x| x == n))
}

impl Test {
    pub fn passes(&self, s: &Sheet, r: u32, c: u32) -> bool {
        match self {
            Test::In { texts, dates } => {
                if listed(texts, &s.shown(r, c), || s.value(r, c)) {
                    return true;
                }
                let Value::Number(n) = s.value(r, c) else { return false };
                !dates.is_empty() && !s.raw(r, c).is_empty() && n >= 0.0 && {
                    let t = time_parts(n);
                    dates.iter().any(|d| d.iter().zip(&t).all(|(a, b)| a == b))
                }
            }
            Test::Custom { all, list } => {
                let v = s.value(r, c);
                let shown = s.shown(r, c);
                let one = |(is, want): &(Is, String)| holds(*is, want, &v, &shown);
                if *all { list.iter().all(one) } else { list.iter().any(one) }
            }
            Test::Top { top, limit, .. } => match s.value(r, c) {
                Value::Number(n) if !s.raw(r, c).is_empty() => if *top { n >= *limit } else { n <= *limit },
                _ => false,
            },
            Test::Period { kind, from, to } => {
                let n = match s.value(r, c) {
                    Value::Number(n) if !s.raw(r, c).is_empty() => n,
                    _ => return false,
                };
                match kind.as_str() {
                    "aboveAverage" => from.is_none_or(|a| n > a),
                    "belowAverage" => from.is_none_or(|a| n < a),
                    k => {
                        let month = time_parts(n.max(0.0))[1];
                        match (k.as_bytes().first(), k.get(1..).and_then(|v| v.parse::<u32>().ok())) {
                            (Some(b'M'), Some(m)) => month == m,
                            (Some(b'Q'), Some(q)) => month.div_ceil(3) == q,
                            _ => from.is_none_or(|a| n >= a) && to.is_none_or(|b| n < b),
                        }
                    }
                }
            }
            Test::Other(_) => true,
        }
    }

    /// Reads the element in a filterColumn. A plain list of texts gives None: `AutoFilter::cols` has these.
    fn read(n: &Node) -> Option<Test> {
        let num = |n: &Node, k: &str| n.attr(k).and_then(|v| v.trim().parse::<f64>().ok());
        let on = |n: &Node, k: &str| matches!(n.attr(k), Some("1" | "true"));
        Some(match n.name.rsplit(':').next()? {
            "filters" => {
                let dates: Vec<Vec<u32>> = n
                    .all_local("dateGroupItem")
                    .iter()
                    .map(|d| ["year", "month", "day", "hour", "minute", "second"].iter().map_while(|k| d.attr(k)?.parse().ok()).collect())
                    .filter(|d: &Vec<u32>| !d.is_empty())
                    .collect();
                if dates.is_empty() {
                    return None;
                }
                Test::In { texts: texts(n), dates }
            }
            "customFilters" => Test::Custom {
                all: on(n, "and"),
                list: n
                    .all_local("customFilter")
                    .iter()
                    .map(|f| {
                        let is = match f.attr("operator") {
                            Some("notEqual") => Is::Not,
                            Some("greaterThan") => Is::More,
                            Some("greaterThanOrEqual") => Is::MoreEqual,
                            Some("lessThan") => Is::Less,
                            Some("lessThanOrEqual") => Is::LessEqual,
                            _ => Is::Equal,
                        };
                        (is, f.attr("val").unwrap_or("").to_string())
                    })
                    .collect(),
            },
            "top10" => Test::Top { top: !matches!(n.attr("top"), Some("0" | "false")), percent: on(n, "percent"), count: num(n, "val")?, limit: num(n, "filterVal").unwrap_or(f64::NAN) },
            "dynamicFilter" => Test::Period { kind: n.attr("type")?.to_string(), from: num(n, "val"), to: num(n, "maxVal") },
            "colorFilter" => return None,
            _ => {
                let mut x = String::new();
                n.to_xml(&mut x);
                Test::Other(x)
            }
        })
    }

    fn xml(&self) -> String {
        match self {
            Test::In { texts, dates } => list_xml(texts, dates),
            Test::Custom { all, list } => {
                let l: String = list
                    .iter()
                    .map(|(is, v)| {
                        let op = match is {
                            Is::Equal => "",
                            Is::Not => " operator=\"notEqual\"",
                            Is::More => " operator=\"greaterThan\"",
                            Is::MoreEqual => " operator=\"greaterThanOrEqual\"",
                            Is::Less => " operator=\"lessThan\"",
                            Is::LessEqual => " operator=\"lessThanOrEqual\"",
                        };
                        format!("<customFilter{op} val=\"{}\"/>", esc(v))
                    })
                    .collect();
                format!("<customFilters{}>{l}</customFilters>", if *all { " and=\"1\"" } else { "" })
            }
            Test::Top { top, percent, count, limit } => format!(
                "<top10{}{} val=\"{count}\"{}/>",
                if *top { "" } else { " top=\"0\"" },
                if *percent { " percent=\"1\"" } else { "" },
                if limit.is_finite() { format!(" filterVal=\"{limit}\"") } else { String::new() }
            ),
            Test::Period { kind, from, to } => {
                let a = |k: &str, v: &Option<f64>| v.map(|v| format!(" {k}=\"{v}\"")).unwrap_or_default();
                format!("<dynamicFilter type=\"{}\"{}{}/>", esc(kind), a("val", from), a("maxVal", to))
            }
            Test::Other(x) => x.clone(),
        }
    }
}

fn holds(is: Is, want: &str, v: &Value, shown: &str) -> bool {
    use std::cmp::Ordering::*;
    let number = want.trim().parse::<f64>().ok();
    if matches!(is, Is::Equal | Is::Not) {
        let same = match (number, v) {
            (Some(w), Value::Number(n)) if !shown.is_empty() => w == *n || shown.trim() == want.trim(),
            // A space stands for an empty cell.
            _ => if want.trim().is_empty() { shown.trim().is_empty() } else { crate::funcs::base::wild(&want.to_lowercase(), &shown.to_lowercase()) },
        };
        return same == (is == Is::Equal);
    }
    let order = match (number, v) {
        (Some(w), Value::Number(n)) if !shown.is_empty() => n.partial_cmp(&w),
        (None, Value::Text(t)) if !t.is_empty() => Some(t.to_lowercase().cmp(&want.to_lowercase())),
        _ => None,
    };
    match (is, order) {
        (Is::More, Some(o)) => o == Greater,
        (Is::MoreEqual, Some(o)) => o != Less,
        (Is::Less, Some(o)) => o == Less,
        (Is::LessEqual, Some(o)) => o != Greater,
        _ => false,
    }
}

fn texts(filters: &Node) -> Vec<String> {
    let mut v: Vec<String> = filters.all_local("filter").iter().filter_map(|v| v.attr("val").map(str::to_string)).collect();
    if matches!(filters.attr("blank"), Some("1" | "true")) {
        v.push(String::new());
    }
    v
}

fn list_xml(texts: &[String], dates: &[Vec<u32>]) -> String {
    const PARTS: [&str; 6] = ["year", "month", "day", "hour", "minute", "second"];
    let mut x = format!("<filters{}>", if texts.iter().any(String::is_empty) { " blank=\"1\"" } else { "" });
    for v in texts.iter().filter(|v| !v.is_empty()) {
        x += &format!("<filter val=\"{}\"/>", esc(v));
    }
    for d in dates {
        let a: String = PARTS.iter().zip(d).map(|(k, v)| format!(" {k}=\"{v}\"")).collect();
        x += &format!("<dateGroupItem{a} dateTimeGrouping=\"{}\"/>", PARTS[d.len().clamp(1, 6) - 1]);
    }
    x + "</filters>"
}

impl AutoFilter {
    /// Whether the filter lets a row show. The rows below its area always do.
    pub fn passes(&self, s: &Sheet, r: u32) -> bool {
        if r <= self.row || self.last.is_some_and(|l| r > l) {
            return true;
        }
        self.cols.iter().all(|(c, allowed)| listed(allowed, &s.shown(r, *c), || s.value(r, *c)))
            && self.more.iter().all(|(c, t)| t.passes(s, r, *c))
            && self.color_cols.iter().all(|&(c, colour, font)| {
                let fmt = s.fmt_of(r, c);
                (if font { fmt.color } else { fmt.fill }) == colour
            })
    }

    /// Whether a column has a filter now.
    pub fn filters(&self, c: u32) -> bool {
        self.cols.iter().any(|x| x.0 == c) || self.color_cols.iter().any(|x| x.0 == c) || self.more.iter().any(|x| x.0 == c)
    }

    /// Whether a column shows a button for its filter.
    pub fn has_button(&self, c: u32) -> bool {
        (self.c1..=self.c2).contains(&c) && !self.no_button.contains(&c)
    }

    /// Takes the filters of a column away.
    pub fn clear(&mut self, c: u32) {
        self.cols.retain(|x| x.0 != c);
        self.color_cols.retain(|x| x.0 != c);
        self.more.retain(|x| x.0 != c);
    }

    /// The area grows with the rows that follow it without a gap, as it does when a filter is set again.
    pub fn grow(&mut self, s: &Sheet) {
        if let Some(l) = &mut self.last {
            while *l + 1 < s.rows() && (self.c1..=self.c2).any(|c| !s.raw(*l + 1, c).is_empty()) {
                *l += 1;
            }
        }
    }

    /// The last row of the area.
    pub(crate) fn end(&self, s: &Sheet) -> u32 {
        self.last.unwrap_or(s.rows().max(self.row + 1) - 1).max(self.row)
    }

    /// Moves with rows or columns that come or go. None: its head row or all its columns are gone.
    pub(crate) fn shifted(mut self, by_row: bool, at: u32, insert: bool) -> Option<AutoFilter> {
        let mv = |v: u32| -> Option<u32> {
            if insert { Some(if v >= at { v + 1 } else { v }) } else if v == at { None } else { Some(if v > at { v - 1 } else { v }) }
        };
        self.sort = String::new();
        if by_row {
            self.row = mv(self.row)?;
            self.last = self.last.map(|l| mv(l).unwrap_or(l.saturating_sub(1)).max(self.row));
            return Some(self);
        }
        self.cols = self.cols.into_iter().filter_map(|(c, v)| Some((mv(c)?, v))).collect();
        self.color_cols = self.color_cols.into_iter().filter_map(|(c, colour, font)| Some((mv(c)?, colour, font))).collect();
        self.more = self.more.into_iter().filter_map(|(c, t)| Some((mv(c)?, t))).collect();
        self.no_button = self.no_button.into_iter().filter_map(mv).collect();
        let one = self.c1 == self.c2;
        self.c1 = mv(self.c1).or((!one).then_some(self.c1))?;
        self.c2 = mv(self.c2).or((!one).then_some(self.c2.saturating_sub(1)))?;
        (self.c1 <= self.c2).then_some(self)
    }

    /// Reads an autoFilter element. `color` gives the colour and "is it the font" of a colorFilter.
    pub(crate) fn read(n: &Node, area: [u32; 4], color: &dyn Fn(&Node) -> Option<(u32, bool)>) -> AutoFilter {
        let [r1, c1, r2, c2] = area;
        let mut f = AutoFilter { row: r1.min(r2), c1: c1.min(c2), c2: c1.max(c2), last: Some(r1.max(r2)), ..Default::default() };
        for col in n.all_local("filterColumn") {
            let Some(c) = col.attr("colId").and_then(|v| v.parse::<u32>().ok()).and_then(|v| f.c1.checked_add(v)) else { continue };
            if matches!(col.attr("hiddenButton"), Some("1" | "true")) || matches!(col.attr("showButton"), Some("0" | "false")) {
                f.no_button.insert(c);
            }
            for x in &col.children {
                match x.name.rsplit(':').next().unwrap_or("") {
                    "colorFilter" => f.color_cols.extend(color(x).map(|(rgb, font)| (c, rgb, font))),
                    "extLst" => {}
                    _ => match Test::read(x) {
                        Some(t) => f.more.push((c, Arc::new(t))),
                        None => f.cols.push((c, texts(x))),
                    },
                }
            }
        }
        // The order that the rows were put in. One by a colour names a format of the old file.
        if let Some(s) = n.all_local("sortState").first().filter(|s| !s.all_local("sortCondition").iter().any(|c| c.attr("dxfId").is_some() || c.attr("iconSet").is_some())) {
            let mut s = (*s).clone();
            s.children.retain(|c| c.name.ends_with("sortCondition"));
            s.attrs.retain(|(k, _)| !k.starts_with("xmlns"));
            s.to_xml(&mut f.sort);
        }
        f
    }

    /// Fills in what a file left out and the cells know: the average, and the value at the edge of the highest ones.
    pub(crate) fn settle(&mut self, s: &Sheet) {
        let (from, to) = (self.row + 1, self.end(s));
        let values = |c: u32| -> Vec<f64> { (from..=to).filter(|r| !s.raw(*r, c).is_empty()).filter_map(|r| if let Value::Number(n) = s.value(r, c) { Some(n) } else { None }).collect() };
        for (c, t) in &mut self.more {
            match t.as_ref() {
                Test::Period { kind, from: None, to } if kind.ends_with("Average") => {
                    let v = values(*c);
                    if !v.is_empty() {
                        let mean = v.iter().sum::<f64>() / v.len() as f64;
                        *t = Arc::new(Test::Period { kind: kind.clone(), from: Some(mean), to: *to });
                    }
                }
                Test::Top { top, percent, count, limit } if !limit.is_finite() => {
                    let mut v = values(*c);
                    v.sort_by(f64::total_cmp);
                    if *top {
                        v.reverse();
                    }
                    let k = if *percent { (v.len() as f64 * count / 100.0).floor() } else { *count }.max(1.0) as usize;
                    if let Some(edge) = v.get(k.min(v.len()).saturating_sub(1)) {
                        *t = Arc::new(Test::Top { top: *top, percent: *percent, count: *count, limit: *edge });
                    }
                }
                _ => {}
            }
        }
    }

    /// The autoFilter element. `dxf` gives the number of the format of each colour filter.
    pub(crate) fn xml(&self, s: &Sheet, dxf: &dyn Fn(usize) -> usize) -> String {
        let name = crate::ref_name;
        let mut x = String::new();
        for c in self.c1..=self.c2 {
            let mut one = String::new();
            for (_, v) in self.cols.iter().filter(|e| e.0 == c) {
                one += &list_xml(v, &[]);
            }
            for (_, t) in self.more.iter().filter(|e| e.0 == c) {
                one += &t.xml();
            }
            for (i, (_, _, font)) in self.color_cols.iter().enumerate().filter(|(_, e)| e.0 == c) {
                one += &format!("<colorFilter dxfId=\"{}\" cellColor=\"{}\"/>", dxf(i), u8::from(!*font));
            }
            let button = if self.no_button.contains(&c) { " hiddenButton=\"1\"" } else { "" };
            if !one.is_empty() || !button.is_empty() {
                x += &format!("<filterColumn colId=\"{}\"{button}>{one}</filterColumn>", c - self.c1);
            }
        }
        format!("<autoFilter ref=\"{}:{}\">{x}{}</autoFilter>", name(self.row, self.c1), name(self.end(s), self.c2), self.sort)
    }

    /// The conditions of the other kinds for an OpenDocument file: field, operator, value, and whether all of a field must hold.
    pub(crate) fn odf(&self) -> Vec<(u32, bool, Vec<(&'static str, String)>)> {
        let mut out = Vec::new();
        for (c, t) in &self.more {
            let (all, list) = match t.as_ref() {
                Test::Custom { all, list } => (*all || list.len() < 2, list.iter().map(|(is, v)| odf_one(*is, v)).collect()),
                Test::Top { top, percent, count, .. } => {
                    let op = match (*top, *percent) {
                        (true, false) => "top values",
                        (false, false) => "bottom values",
                        (true, true) => "top percent",
                        (false, true) => "bottom percent",
                    };
                    (true, vec![(op, count.to_string())])
                }
                Test::Period { kind, from: Some(a), .. } if kind == "aboveAverage" => (true, vec![(">", a.to_string())]),
                Test::Period { kind, from: Some(a), .. } if kind == "belowAverage" => (true, vec![("<", a.to_string())]),
                Test::Period { from: Some(a), to: Some(b), .. } => (true, vec![(">=", a.to_string()), ("<", b.to_string())]),
                _ => continue,
            };
            out.push((*c, all, list));
        }
        out
    }
}

/// An operator of an OpenDocument filter for a condition with `*` at its ends.
fn odf_one(is: Is, v: &str) -> (&'static str, String) {
    let not = is == Is::Not;
    if !matches!(is, Is::Equal | Is::Not) {
        let op = match is {
            Is::More => ">",
            Is::MoreEqual => ">=",
            Is::Less => "<",
            _ => "<=",
        };
        return (op, v.to_string());
    }
    if v.trim().is_empty() {
        return (if not { "!empty" } else { "empty" }, String::new());
    }
    let inner = v.trim_matches('*');
    let plain = !inner.is_empty() && !inner.contains(['*', '?', '~']);
    let op = match (v.starts_with('*'), v.ends_with('*')) {
        (true, true) if plain => if not { "!contains" } else { "contains" },
        (false, true) if plain => if not { "!begins" } else { "begins" },
        (true, false) if plain => if not { "!ends" } else { "ends" },
        _ => return (if not { "!=" } else { "=" }, v.to_string()),
    };
    (op, inner.to_string())
}

/// The condition of an OpenDocument file: the operator and the value. None for one that this module does not have.
pub(crate) fn from_odf(op: &str, v: &str) -> Option<Test> {
    let one = |is: Is, v: String| Some(Test::Custom { all: true, list: vec![(is, v)] });
    let not = if op.starts_with('!') { Is::Not } else { Is::Equal };
    let top = |top: bool, percent: bool| v.trim().parse().ok().map(|count| Test::Top { top, percent, count, limit: f64::NAN });
    // Letters that stand for others in this app stand for themselves in the file.
    let plain = || v.replace('~', "~~").replace('*', "~*").replace('?', "~?");
    match op {
        "!=" => one(Is::Not, plain()),
        "<" => one(Is::Less, v.into()),
        "<=" => one(Is::LessEqual, v.into()),
        ">" => one(Is::More, v.into()),
        ">=" => one(Is::MoreEqual, v.into()),
        "contains" | "!contains" => one(not, format!("*{}*", plain())),
        "begins" | "!begins" => one(not, format!("{}*", plain())),
        "ends" | "!ends" => one(not, format!("*{}", plain())),
        "empty" | "!empty" => one(not, " ".into()),
        "top values" => top(true, false),
        "bottom values" => top(false, false),
        "top percent" => top(true, true),
        "bottom percent" => top(false, true),
        _ => None,
    }
}
