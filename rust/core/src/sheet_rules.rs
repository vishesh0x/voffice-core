//! Conditional formats and data validations of .xlsx files: what they say, whether a cell meets them, and how they go back.
//! A rule that nobody changed goes back as the file had it, with all that the apps do not show.

use crate::cell_look::Palette;
use crate::formula_text;
use crate::refs::{parse_ref, ref_name};
use crate::sheet::{Border, CondRule, Sheet, Validation};
use crate::value::Value;
use crate::xlsx::border_style_of;
use crate::xml::{esc, Node};
use std::collections::HashMap;
use std::sync::Arc;

const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const XM: &str = "http://schemas.microsoft.com/office/excel/2006/main";

/// What the file says about a rule. Empty for a rule that was made here.
#[derive(Clone, Debug, Default)]
pub struct RuleFile(Option<Arc<Own>>);

/// It does not count in a comparison: two rules that say the same are equal.
impl PartialEq for RuleFile {
    fn eq(&self, _: &RuleFile) -> bool {
        true
    }
}

impl RuleFile {
    /// Whether both are parts of one rule of the file.
    fn same(&self, o: &RuleFile) -> bool {
        matches!((&self.0, &o.0), (Some(a), Some(b)) if a.group == b.group)
    }
}

#[derive(Clone, Debug, Default)]
struct Own {
    /// Rules with one number are one rule of the file over several ranges.
    group: u32,
    /// The element in the main list, and the one in the list for newer programs.
    main: Option<Node>,
    ext: Option<Node>,
    dxf: Option<Node>,
    looks: More,
    limits: Vec<Limit>,
    flags: Flags,
    /// The rule as the reader made it: with a difference, somebody changed it.
    cond: Option<CondRule>,
    check: Option<Validation>,
}

/// What a differential format changes besides the fill, the text colour and bold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct More {
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub border: [Border; 4],
}

/// One limit of bars, colours or icons.
#[derive(Clone, Debug, Default, PartialEq)]
struct Limit {
    kind: String,
    value: String,
    /// The limit itself belongs to the next step (">=").
    with: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Flags {
    stop: bool,
    /// Only the bar or the icon shows and not the number.
    alone: bool,
    /// The icons go the other way.
    reverse: bool,
    /// The average itself counts too.
    equal: bool,
    deviations: i32,
}

fn xml(n: &Node) -> String {
    let mut s = String::new();
    n.to_xml(&mut s);
    s
}

fn yes(n: &Node, k: &str) -> bool {
    matches!(n.attr(k), Some("1" | "true"))
}

fn no(n: &Node, k: &str) -> bool {
    matches!(n.attr(k), Some("0" | "false"))
}

fn local(n: &Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

/// The element with only what the main schema has.
fn plain(n: &Node) -> Node {
    let mut n = n.clone();
    n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
    n.children.retain(|c| !c.name.contains(':') && c.name != "extLst");
    n.children = n.children.iter().map(plain).collect();
    n
}

/// An element of the list for newer programs with only the names that the writer declares there.
fn newer(n: &Node) -> Node {
    let mut n = n.clone();
    n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
    n.children.retain(|c| !c.name.contains(':') || c.name.starts_with("x14:") || c.name.starts_with("xm:"));
    n.children = n.children.iter().map(newer).collect();
    n
}

/// An element of the list for newer programs in the form of the main list.
fn main_form(n: &Node) -> Node {
    let mut n = n.clone();
    n.name = match local(&n) {
        "f" if n.name.starts_with("xm:") => "formula".into(),
        l => l.to_string(),
    };
    n.children = n.children.iter().map(main_form).collect();
    // The limits have their value in an element here.
    if n.name == "cfvo" {
        if let Some(t) = n.child("formula").map(|f| f.text.clone()) {
            n.set_attr("val", Some(&t));
            n.children.clear();
        }
    }
    n
}

type Area = [u32; 4];

fn areas(s: &str) -> Vec<Area> {
    s.split_whitespace()
        .filter_map(|p| {
            let (a, b) = p.split_once(':').unwrap_or((p, p));
            let (a, b) = (parse_ref(a)?, parse_ref(b)?);
            Some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
        })
        .collect()
}

fn area_name(a: Area) -> String {
    let (x, y) = (ref_name(a[0], a[1]), ref_name(a[2], a[3]));
    if x == y { x } else { format!("{x}:{y}") }
}

/// The cell that the formulas of a rule are written for.
fn corner(a: &[Area]) -> (u32, u32) {
    (a.iter().map(|a| a[0]).min().unwrap_or(0), a.iter().map(|a| a[1]).min().unwrap_or(0))
}

/// An operand of a rule: a number or a quoted text is the constant; another expression keeps a leading "=".
pub(crate) fn operand(f: &str) -> String {
    let f = f.trim();
    if let Some(q) = f.strip_prefix('"').and_then(|q| q.strip_suffix('"')) {
        q.replace("\"\"", "\"")
    } else if f.parse::<f64>().is_ok() {
        f.to_string()
    } else {
        format!("={}", formula_text::from_xlsx(f))
    }
}

/// The formula for an operand (the reverse of [`operand`]).
fn formula(v: &str) -> String {
    if let Some(e) = v.strip_prefix('=') {
        formula_text::to_xlsx(e)
    } else if v.trim().parse::<f64>().is_ok() {
        v.trim().to_string()
    } else {
        format!("\"{}\"", v.replace('"', "\"\""))
    }
}

fn moved(v: &str, dr: u32, dc: u32) -> String {
    if v.starts_with('=') && (dr, dc) != (0, 0) { crate::refs::offset(v, i64::from(dr), i64::from(dc)) } else { v.to_string() }
}

impl RuleFile {
    /// Changes the formulas as `fix` does it with the text of a cell ("=...").
    fn edit(&mut self, fix: &dyn Fn(&str) -> String) {
        fn walk(n: &mut Node, fix: &dyn Fn(&str) -> String) {
            let one = |t: &str| fix(&format!("={t}")).trim_start_matches('=').to_string();
            if matches!(n.name.as_str(), "formula" | "formula1" | "formula2" | "xm:f") && n.children.is_empty() {
                n.text = one(&n.text);
            }
            if n.name == "cfvo" && n.attr("type") == Some("formula") {
                let v = n.attr("val").map(one);
                n.set_attr("val", v.as_deref());
            }
            n.children.iter_mut().for_each(|c| walk(c, fix));
        }
        let Some(o) = &mut self.0 else { return };
        let o = Arc::make_mut(o);
        for n in [&mut o.main, &mut o.ext].into_iter().flatten() {
            walk(n, fix);
        }
        for l in o.limits.iter_mut().filter(|l| l.kind == "formula") {
            l.value = fix(&format!("={}", l.value)).trim_start_matches('=').to_string();
        }
        let (c, v) = (o.cond.iter_mut().flat_map(|c| [&mut c.v1, &mut c.v2]), o.check.iter_mut().flat_map(|c| [&mut c.v1, &mut c.v2]));
        for t in c.chain(v).filter(|t| t.starts_with('=')) {
            *t = fix(t);
        }
    }
}

fn fix_both(a: &mut String, b: &mut String, own: &mut RuleFile, fix: &dyn Fn(&str) -> String) {
    for v in [a, b] {
        if v.starts_with('=') {
            *v = fix(v);
        }
    }
    own.edit(fix);
}

impl CondRule {
    /// Changes the formulas of the rule.
    pub(crate) fn fix(&mut self, fix: &dyn Fn(&str) -> String) {
        fix_both(&mut self.v1, &mut self.v2, &mut self.own, fix);
    }

    /// The part of the file for this rule, while nobody changed the rule. The place does not count.
    fn as_read(&self) -> Option<&Own> {
        let o = self.own.0.as_deref()?;
        let c = o.cond.as_ref()?;
        let same = CondRule { r1: c.r1, c1: c.c1, r2: c.r2, c2: c.c2, v1: c.v1.clone(), v2: c.v2.clone(), own: RuleFile::default(), ..self.clone() } == *c;
        // The formulas of a rule over several ranges are moved to each range.
        let near = |a: &str, b: &str| a == b || a.starts_with('=') && b.starts_with('=');
        (same && near(&self.v1, &c.v1) && near(&self.v2, &c.v2)).then_some(o)
    }

    /// More that the rule changes in a cell.
    pub fn more(&self) -> More {
        self.as_read().map(|o| o.looks).unwrap_or_default()
    }

    /// No rule after this one counts for a cell that meets it.
    pub fn stops(&self) -> bool {
        self.as_read().is_some_and(|o| o.flags.stop)
    }

    /// Only the bar or the icon shows, without the number.
    pub fn alone(&self) -> bool {
        self.as_read().is_some_and(|o| o.flags.alone)
    }
}

impl Validation {
    pub(crate) fn fix(&mut self, fix: &dyn Fn(&str) -> String) {
        fix_both(&mut self.v1, &mut self.v2, &mut self.own, fix);
    }

    fn as_read(&self) -> Option<&Own> {
        let o = self.own.0.as_deref()?;
        let c = o.check.as_ref()?;
        let same = Validation { r1: c.r1, c1: c.c1, r2: c.r2, c2: c.c2, v1: c.v1.clone(), v2: c.v2.clone(), own: RuleFile::default(), ..self.clone() } == *c;
        let near = |a: &str, b: &str| a == b || a.starts_with('=') && b.starts_with('=');
        (same && near(&self.v1, &c.v1) && near(&self.v2, &c.v2)).then_some(o)
    }

    /// The hint that shows at the cell: title and text.
    pub fn hint(&self) -> Option<(&str, &str)> {
        let n = self.as_read()?;
        let n = n.main.as_ref().or(n.ext.as_ref())?;
        let (a, b) = (n.attr("promptTitle").unwrap_or(""), n.attr("prompt").unwrap_or(""));
        (yes(n, "showInputMessage") && !(a.is_empty() && b.is_empty())).then_some((a, b))
    }

    /// What the file says about the rule besides the checks, such as "prompt" or "errorStyle".
    pub fn said(&self, k: &str) -> Option<&str> {
        self.as_read().and_then(|o| o.main.as_ref().or(o.ext.as_ref())).and_then(|n| n.attr(k))
    }

    /// Changes the texts of the rule: "promptTitle", "prompt", "errorTitle", "error", "errorStyle", "allowBlank",
    /// "showInputMessage", "showErrorMessage" and "showDropDown". An empty value takes it away.
    pub fn say(&mut self, k: &str, v: &str) {
        const KEPT: [&str; 7] = ["promptTitle", "prompt", "errorStyle", "showInputMessage", "showErrorMessage", "showDropDown", "imeMode"];
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1 << 31);
        let old: Vec<(&str, Option<String>)> = KEPT.iter().map(|k| (*k, self.said(k).map(str::to_string))).collect();
        let read = self.as_read().is_some();
        match k {
            "error" => self.error = v.into(),
            "errorTitle" => self.error_title = v.into(),
            "allowBlank" => self.allow_blank = !v.is_empty(),
            _ => {}
        }
        let Ok(mut n) = crate::xml::parse(check_text(self).as_bytes()) else { return };
        if read {
            old.iter().for_each(|(k, v)| n.set_attr(k, v.as_deref()));
        }
        if KEPT.contains(&k) {
            n.set_attr(k, Some(v).filter(|v| !v.is_empty()));
        }
        n.set_attr("sqref", None);
        self.own = RuleFile::default();
        let check = Some(self.clone());
        let group = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.own = RuleFile(Some(Arc::new(Own { group, main: Some(n), check, ..Default::default() })));
    }

    /// Whether a value that breaks the rule may go into the cell after a question.
    pub fn only_warns(&self) -> bool {
        self.as_read().and_then(|o| o.main.as_ref().or(o.ext.as_ref())).is_some_and(|n| !yes(n, "showErrorMessage") || matches!(n.attr("errorStyle"), Some("warning" | "information")))
    }
}

// -------------------------------------------------------------------- reading

/// Reads the conditional formats and the validations of a worksheet. `dxfs`: the differential formats of the file.
pub(crate) fn read(doc: &Node, dxfs: &[Node], colors: &Palette, sh: &mut Sheet) {
    let mut found: Vec<(i64, CondRule)> = Vec::new();
    let mut group = 0;
    let news: Vec<(Vec<Area>, &Node)> = doc
        .all("x14:conditionalFormatting")
        .into_iter()
        .flat_map(|c| {
            let at = c.child("xm:sqref").map(|s| areas(&s.text)).unwrap_or_default();
            c.kids("x14:cfRule").map(move |r| (at.clone(), r)).collect::<Vec<_>>()
        })
        .collect();
    let mut used: Vec<&str> = Vec::new();
    let mut add = |at: &[Area], rule: &Node, dxf: Option<Node>, main: Option<Node>, ext: Option<Node>| {
        let Some(mut base) = cond(rule, dxf.as_ref(), colors) else { return };
        group += 1;
        let limits = rule.children.iter().filter(|c| matches!(c.name.as_str(), "dataBar" | "colorScale" | "iconSet")).flat_map(|c| c.kids("cfvo"));
        let shape = rule.child("dataBar").or(rule.child("iconSet"));
        let own = Own {
            group,
            limits: limits.map(|l| Limit { kind: l.attr("type").unwrap_or("").into(), value: l.attr("val").unwrap_or("").into(), with: !no(l, "gte") }).collect(),
            flags: Flags {
                stop: yes(rule, "stopIfTrue"),
                alone: shape.is_some_and(|s| no(s, "showValue")),
                reverse: shape.is_some_and(|s| yes(s, "reverse")),
                equal: yes(rule, "equalAverage"),
                deviations: rule.attr("stdDev").and_then(|v| v.parse().ok()).unwrap_or(0),
            },
            looks: dxf.as_ref().map(|d| more(d, colors)).unwrap_or_default(),
            main,
            ext,
            dxf,
            cond: Some(base.clone()),
            check: None,
        };
        base.own = RuleFile(Some(Arc::new(own)));
        let prio = rule.attr("priority").and_then(|p| p.parse().ok()).unwrap_or(i64::MAX);
        let c = corner(at);
        found.extend(at.iter().map(|a| {
            let (dr, dc) = (a[0] - c.0, a[1] - c.1);
            (prio, CondRule { r1: a[0], c1: a[1], r2: a[2], c2: a[3], v1: moved(&base.v1, dr, dc), v2: moved(&base.v2, dr, dc), ..base.clone() })
        }));
    };
    for cf in doc.all("conditionalFormatting") {
        let at = areas(cf.attr("sqref").unwrap_or(""));
        for rule in cf.kids("cfRule") {
            let id = rule.all("x14:id").first().map(|i| i.text.trim());
            let ext = id.and_then(|id| news.iter().find(|n| n.1.attr("id") == Some(id))).map(|n| newer(n.1));
            used.extend(id);
            let dxf = rule.attr("dxfId").and_then(|d| d.trim().parse::<usize>().ok()).and_then(|d| dxfs.get(d)).map(plain);
            let mut main = plain(rule);
            for k in ["dxfId", "priority"] {
                main.set_attr(k, None);
            }
            add(&at, &{ let mut r = main.clone(); r.set_attr("priority", rule.attr("priority")); r }, dxf, Some(main), ext);
        }
    }
    // Rules that only newer programs know, as those that look at another sheet or have icons of several sets.
    for (at, n) in &news {
        if n.attr("id").is_none_or(|id| !used.contains(&id)) && n.attr("type").is_some() {
            let rule = main_form(n);
            add(at, &rule, rule.child("dxf").cloned(), None, Some(newer(n)));
        }
    }
    found.sort_by_key(|f| f.0);
    sh.cond = found.into_iter().map(|f| f.1).collect();

    let olds = doc.all("dataValidation").into_iter().map(|v| (areas(v.attr("sqref").unwrap_or("")), plain(v), None));
    let news = doc.all("x14:dataValidation").into_iter().map(|v| {
        let mut m = v.clone();
        let at = m.child("xm:sqref").map(|s| areas(&s.text)).unwrap_or_default();
        for f in &mut m.children {
            f.text = f.child("xm:f").map(|x| x.text.clone()).unwrap_or_default();
        }
        (at, main_form(&m), Some(newer(v)))
    });
    let all: Vec<_> = olds.chain(news).collect();
    for (at, node, ext) in all {
        group += 1;
        let base = check(&node);
        let main = ext.is_none().then(|| {
            let mut n = node;
            n.set_attr("sqref", None);
            n
        });
        let own = RuleFile(Some(Arc::new(Own { group, main, ext, check: Some(base.clone()), ..Default::default() })));
        let c = corner(&at);
        sh.validations.extend(at.iter().map(|a| {
            let (dr, dc) = (a[0] - c.0, a[1] - c.1);
            Validation { r1: a[0], c1: a[1], r2: a[2], c2: a[3], v1: moved(&base.v1, dr, dc), v2: moved(&base.v2, dr, dc), own: own.clone(), ..base.clone() }
        }));
    }
}

fn on(n: Option<&Node>) -> bool {
    n.is_some_and(|b| !matches!(b.attr("val"), Some("0" | "false" | "none")))
}

fn more(d: &Node, colors: &Palette) -> More {
    let font = d.child("font");
    let has = |k: &str| on(font.and_then(|f| f.child(k)));
    let border = d.child("border");
    let side = |k: &str| {
        let Some(e) = border.and_then(|b| b.child(k)) else { return Border::default() };
        match border_style_of(e.attr("style")) {
            0 => Border::default(),
            style => Border { style, color: e.child("color").map_or(0, |c| colors.color(c)) },
        }
    };
    More { italic: has("i"), underline: has("u"), strike: has("strike"), border: [side("left"), side("right"), side("top"), side("bottom")] }
}

/// Fill, text colour and bold of a differential format.
pub(crate) fn dxf_basics(d: &Node, colors: &Palette) -> (u32, u32, bool) {
    // The colour of a plain fill is bgColor here (Excel), though some writers use fgColor.
    let pf = d.child("fill").and_then(|f| f.child("patternFill"));
    let fill = pf.and_then(|p| p.child("bgColor").or(p.child("fgColor"))).map_or(0, |c| colors.color(c));
    let font = d.child("font");
    (fill, font.and_then(|f| f.child("color")).map_or(0, |c| colors.color(c)), on(font.and_then(|f| f.child("b"))))
}

const OPS: [&str; 8] = ["greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual", "equal", "notEqual", "between", "notBetween"];

/// A rule of the main list; its place is not in it yet.
fn cond(rule: &Node, dxf: Option<&Node>, colors: &Palette) -> Option<CondRule> {
    let color = |c: &Node| colors.color(c);
    let fs: Vec<String> = rule.kids("formula").map(|f| operand(&f.text)).collect();
    let first = |i: usize| fs.get(i).cloned().unwrap_or_default();
    let text = |k: &str| rule.attr(k).unwrap_or("").to_string();
    let (fill, ink, bold) = dxf.map(|d| dxf_basics(d, colors)).unwrap_or_default();
    let base = CondRule { fill, color: ink, bold, ..Default::default() };
    // A bound of a bar: empty when it follows the cells.
    let bound = |n: Option<&Node>| n.filter(|n| matches!(n.attr("type"), Some("num" | "percent" | "percentile" | "formula"))).and_then(|n| n.attr("val")).unwrap_or("").to_string();
    let other = |op: u8, v1: String| CondRule { kind: 6, op, v1, ..base.clone() };
    Some(match rule.attr("type")? {
        "cellIs" => CondRule { op: OPS.iter().position(|o| Some(*o) == rule.attr("operator"))? as u8, v1: first(0), v2: first(1), ..base },
        "containsText" => CondRule { op: 8, v1: text("text"), ..base },
        "containsBlanks" => CondRule { op: 9, ..base },
        "notContainsBlanks" => CondRule { op: 10, ..base },
        // LibreOffice saves the rules for empty cells as formulas: LEN(TRIM(A10))=0.
        "expression" if fs.len() == 1 && fs[0].starts_with("=LEN(TRIM(") && fs[0].ends_with("))=0") => CondRule { op: 9, ..base },
        "expression" if fs.len() == 1 && fs[0].starts_with("=LEN(TRIM(") && fs[0].ends_with("))>0") => CondRule { op: 10, ..base },
        "expression" if !fs.is_empty() => {
            // A constant can stand there too: 1 is always true.
            let f = first(0);
            CondRule { kind: 5, v1: if f.starts_with('=') { f } else { format!("={}", formula(&f)) }, ..base }
        }
        "duplicateValues" => other(0, String::new()),
        "uniqueValues" => other(1, String::new()),
        "notContainsText" => other(2, text("text")),
        "beginsWith" => other(3, text("text")),
        "endsWith" => other(4, text("text")),
        "containsErrors" => other(5, String::new()),
        "notContainsErrors" => other(6, String::new()),
        "timePeriod" => other(7, text("timePeriod")),
        "dataBar" => {
            let bar = rule.child("dataBar")?;
            let l: Vec<&Node> = bar.kids("cfvo").collect();
            let fill = bar.child("color").or(bar.child("fillColor")).map_or(0, color);
            CondRule { kind: 1, v1: bound(l.first().copied()), v2: bound(l.get(1).copied()), fill, ..Default::default() }
        }
        "colorScale" => {
            let scale = rule.child("colorScale")?;
            let c: Vec<u32> = scale.kids("color").map(color).collect();
            match c[..] {
                [a, b] => CondRule { kind: 2, fill: a, color3: b, ..Default::default() },
                [a, b, z, ..] => CondRule { kind: 2, fill: a, color2: b, color3: z, v1: scale.kids("cfvo").nth(1).and_then(|n| n.attr("val")).unwrap_or("50").into(), ..Default::default() },
                _ => return None,
            }
        }
        "iconSet" => {
            let set = rule.child("iconSet")?;
            let op = match set.attr("iconSet").unwrap_or("3TrafficLights1") {
                n if n.contains("Flag") => 2,
                n if n.contains("Arrow") || n.contains("Triangle") => 0,
                _ => 1, // lights, symbols, signs, ... are circles
            };
            // One limit for each icon, the first one mostly 0; empty for equal steps.
            let rest: Vec<&str> = set.kids("cfvo").skip(1).map(|n| n.attr("val").unwrap_or("0")).collect();
            let usual = matches!(rest[..], ["33", "67"] | ["25", "50", "75"] | ["20", "40", "60", "80"]);
            CondRule { kind: 3, op, v1: if usual { String::new() } else { rest.join(",") }, ..Default::default() }
        }
        "top10" => CondRule { kind: 4, op: u8::from(yes(rule, "bottom")), v1: rule.attr("rank").unwrap_or("10").into(), v2: if yes(rule, "percent") { "%".into() } else { String::new() }, ..base },
        "aboveAverage" => CondRule { kind: 4, op: if no(rule, "aboveAverage") { 3 } else { 2 }, ..base },
        // A kind that comes later stays in the file and shows nothing.
        _ => other(255, String::new()),
    })
}

const CHECKS: [&str; 8] = ["list", "whole", "decimal", "textLength", "date", "time", "custom", "none"];

fn check(n: &Node) -> Validation {
    let kind = CHECKS.iter().position(|k| Some(*k) == n.attr("type")).unwrap_or(7) as u8;
    let f = |k: &str| n.child(k).map(|f| f.text.trim().to_string()).unwrap_or_default();
    let (f1, f2) = (f("formula1"), f("formula2"));
    let op = if matches!(kind, 0 | 6 | 7) { 0 } else { OPS.iter().position(|o| *o == n.attr("operator").unwrap_or("between")).unwrap_or(6) as u8 };
    let (mut v1, mut items) = (String::new(), Vec::new());
    match kind {
        0 => match f1.strip_prefix('"').and_then(|q| q.strip_suffix('"')) {
            Some(q) => items = q.replace("\"\"", "\"").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            None => v1 = format!("={}", formula_text::from_xlsx(&f1)),
        },
        6 => v1 = format!("={}", formula_text::from_xlsx(&f1)),
        7 => {}
        _ => v1 = operand(&f1),
    }
    Validation {
        kind,
        op,
        v1,
        v2: if op >= 6 { operand(&f2) } else { String::new() },
        items,
        allow_blank: yes(n, "allowBlank"),
        error_title: n.attr("errorTitle").unwrap_or("").to_string(),
        error: n.attr("error").unwrap_or("").to_string(),
        ..Default::default()
    }
}

// -------------------------------------------------------------------- does a cell meet a rule

/// What the rules of a sheet need of all their cells, kept between two cells and until something changes.
#[derive(Default)]
pub(crate) struct Facts {
    numbers: HashMap<(usize, usize), Arc<Vec<f64>>>,
    counts: HashMap<(usize, usize), Arc<HashMap<String, u32>>>,
    values: HashMap<(usize, String, u32, u32), Value>,
}

/// A value as the rules for equal values compare it.
fn key(v: &Value) -> Option<String> {
    match v {
        Value::Text(t) if t.is_empty() => None,
        Value::Text(t) => Some(format!("t{}", t.to_lowercase())),
        Value::Number(n) => Some(format!("n{n}")),
        v => Some(format!("o{}", v.display())),
    }
}

/// The cells of rule `k` and of the other ranges of the same rule of the file.
fn cells<'a>(s: &'a Sheet, k: usize) -> impl Iterator<Item = (u32, u32)> + 'a {
    let rule = &s.cond[k];
    let (rows, cols) = (s.rows(), s.cols());
    s.cond.iter().enumerate().filter(move |(i, c)| *i == k || c.own.same(&rule.own)).flat_map(move |(_, c)| (c.r1..=c.r2.min(rows)).flat_map(move |r| (c.c1..=c.c2.min(cols)).map(move |c| (r, c))))
}

impl Facts {
    pub fn clear(&mut self) {
        self.numbers.clear();
        self.counts.clear();
        self.values.clear();
    }

    /// The numbers of the cells of a rule, the lowest first.
    pub fn numbers(&mut self, i: usize, k: usize, book: &[Sheet]) -> Arc<Vec<f64>> {
        self.numbers
            .entry((i, k))
            .or_insert_with(|| {
                let s = &book[i];
                let mut v: Vec<f64> = cells(s, k).filter_map(|(r, c)| if let Value::Number(n) = s.value_in(r, c, book) { Some(n).filter(|n| n.is_finite()) } else { None }).collect();
                v.sort_by(f64::total_cmp);
                Arc::new(v)
            })
            .clone()
    }

    fn count(&mut self, i: usize, k: usize, book: &[Sheet], v: &Value) -> u32 {
        let all = self.counts.entry((i, k)).or_insert_with(|| {
            let s = &book[i];
            let mut m = HashMap::new();
            for (r, c) in cells(s, k) {
                if let Some(t) = key(&s.value_in(r, c, book)) {
                    *m.entry(t).or_insert(0) += 1;
                }
            }
            Arc::new(m)
        });
        key(v).and_then(|t| all.get(&t).copied()).unwrap_or(0)
    }

    /// The value of a formula that is written for the first cell of a range, in another cell of it.
    fn calc(&mut self, i: usize, f: &str, first: (u32, u32), (r, c): (u32, u32), book: &[Sheet]) -> Value {
        let f = crate::refs::offset(f, i64::from(r) - i64::from(first.0), i64::from(c) - i64::from(first.1));
        let at = (i, f, r, c);
        if let Some(v) = self.values.get(&at) {
            return v.clone();
        }
        let v = book[i].calc(&at.1, r, c, Some(book));
        if self.values.len() > 100_000 {
            self.values.clear();
        }
        self.values.insert(at, v.clone());
        v
    }

    /// Whether the cell meets a rule that gives it a format. `v` is its value and `shown` its text.
    pub fn meets(&mut self, i: usize, k: usize, (r, c): (u32, u32), v: &Value, shown: &str, book: &[Sheet]) -> bool {
        let rule = &book[i].cond[k];
        let first = (rule.r1, rule.c1);
        let number = if let Value::Number(n) = v { Some(*n).filter(|n| n.is_finite()) } else { None };
        match rule.kind {
            0 => {
                let mut limit = |t: &str| match t.starts_with('=') {
                    true => match self.calc(i, t, first, (r, c), book) {
                        Value::Number(n) => Some(n.to_string()),
                        Value::Text(t) => Some(t),
                        Value::Bool(b) => Some(if b { "TRUE".into() } else { "FALSE".into() }),
                        Value::Error(_) => None,
                    },
                    false => Some(t.to_string()),
                };
                let (Some(a), Some(b)) = (limit(&rule.v1), limit(&rule.v2)) else { return false };
                // An empty cell counts as 0 for a comparison with a number, as in Excel.
                if shown.is_empty() && rule.op <= 7 && matches!(v, Value::Text(_)) {
                    return a.trim().parse::<f64>().is_ok() && crate::core_more::cond_meets(i32::from(rule.op), &a, &b, Some(0.0), "0");
                }
                let whole = if number.is_some() && rule.op <= 7 { v.display() } else { shown.to_string() };
                crate::core_more::cond_meets(i32::from(rule.op), &a, &b, number, &whole)
            }
            4 => {
                let Some(n) = number else { return false };
                let vals = self.numbers(i, k, book);
                if vals.is_empty() {
                    return false;
                }
                let flags = rule.as_read().map(|o| o.flags).unwrap_or_default();
                let len = vals.len() as f64;
                let avg = vals.iter().sum::<f64>() / len;
                let step = if flags.deviations > 0 && len > 1.0 { (vals.iter().map(|x| (x - avg).powi(2)).sum::<f64>() / (len - 1.0)).sqrt() * f64::from(flags.deviations) } else { 0.0 };
                let count = rule.v1.trim().trim_end_matches('%').parse::<f64>().unwrap_or(10.0);
                // A part of the cells is cut down to whole cells, and is one cell at least.
                let k = if rule.v2 == "%" { (count / 100.0 * len).floor() } else { count };
                let k = (k.max(1.0) as usize).min(vals.len());
                match rule.op {
                    2 => n > avg + step || flags.equal && n == avg + step,
                    3 => n < avg - step || flags.equal && n == avg - step,
                    1 => n <= vals[k - 1],
                    _ => n >= vals[vals.len() - k],
                }
            }
            5 => match self.calc(i, &rule.v1, first, (r, c), book) {
                Value::Bool(b) => b,
                Value::Number(n) => n != 0.0,
                _ => false,
            },
            6 => {
                let (text, own) = (shown.to_lowercase(), rule.v1.to_lowercase());
                match rule.op {
                    0 => self.count(i, k, book, v) > 1,
                    1 => self.count(i, k, book, v) == 1,
                    2 => !text.contains(&own),
                    3 => !own.is_empty() && text.starts_with(&own),
                    4 => !own.is_empty() && text.ends_with(&own),
                    5 => matches!(v, Value::Error(_)),
                    6 => !matches!(v, Value::Error(_)),
                    7 => number.is_some_and(|n| in_period(&rule.v1, n.floor(), crate::funcs::base::today_serial())),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The value of a limit of bars, colours and icons; None when the rule has none of its own at that place.
    pub fn limit(&mut self, i: usize, k: usize, at: usize, book: &[Sheet]) -> Option<(f64, bool)> {
        let rule = &book[i].cond[k];
        let l = rule.as_read()?.limits.get(at)?.clone();
        let vals = self.numbers(i, k, book);
        let (lo, hi) = (*vals.first()?, *vals.last()?);
        let own = |f: &mut Facts| match l.value.trim().parse::<f64>() {
            Ok(n) => Some(n),
            Err(_) => match f.calc(i, &format!("={}", formula_text::from_xlsx(&l.value)), (rule.r1, rule.c1), (rule.r1, rule.c1), book) {
                Value::Number(n) => Some(n),
                _ => None,
            },
        };
        let v = match l.kind.as_str() {
            "min" => lo,
            "max" => hi,
            "autoMin" => lo.min(0.0),
            "autoMax" => hi.max(0.0),
            "percent" => lo + (hi - lo) * own(self)? / 100.0,
            "percentile" => crate::sheet_analysis::percentile(&vals, own(self)?.clamp(0.0, 100.0))?,
            _ => own(self)?,
        };
        Some((v, l.with))
    }
}

impl CondRule {
    pub(crate) fn limits(&self) -> usize {
        self.as_read().map_or(0, |o| o.limits.len())
    }
    pub(crate) fn turned(&self) -> bool {
        self.as_read().is_some_and(|o| o.flags.reverse)
    }
}

/// Whether day `n` is in a period that is named from today.
fn in_period(period: &str, n: f64, today: f64) -> bool {
    // Weeks start on Sunday. Day 1 of the calendar of a sheet counts as a Sunday.
    let week = |d: f64| ((d - 1.0) / 7.0).floor();
    let month = |d: f64| {
        let (y, m, _) = crate::funcs::ymd(d as i64);
        y * 12 + m
    };
    match period {
        "today" => n == today,
        "yesterday" => n == today - 1.0,
        "tomorrow" => n == today + 1.0,
        "last7Days" => n > today - 7.0 && n <= today,
        "thisWeek" => week(n) == week(today),
        "lastWeek" => week(n) == week(today) - 1.0,
        "nextWeek" => week(n) == week(today) + 1.0,
        "thisMonth" => month(n) == month(today),
        "lastMonth" => month(n) == month(today) - 1,
        "nextMonth" => month(n) == month(today) + 1,
        _ => false,
    }
}

// -------------------------------------------------------------------- writing

/// The differential format of a rule; None for one without a format.
pub(crate) fn dxf(rule: &CondRule) -> Option<String> {
    match rule.as_read() {
        Some(o) => o.main.as_ref().and(o.dxf.as_ref()).map(xml),
        None => matches!(rule.kind, 0 | 4..=6).then(|| plain_dxf(rule.fill, rule.color, rule.bold)),
    }
}

pub(crate) fn plain_dxf(fill: u32, color: u32, bold: bool) -> String {
    let mut s = String::from("<dxf>");
    if bold || color != 0 {
        s += &format!("<font>{}{}</font>", if bold { "<b/>" } else { "" }, if color != 0 { format!("<color rgb=\"{color:08X}\"/>") } else { String::new() });
    }
    if fill != 0 {
        s += &format!("<fill><patternFill patternType=\"solid\"><bgColor rgb=\"{fill:08X}\"/></patternFill></fill>");
    }
    s + "</dxf>"
}

/// The elements of the main list, and those of the list for newer programs.
pub(crate) struct Written {
    pub conds: String,
    pub checks: String,
    pub ext: String,
}

/// Writes the rules of a sheet. `dxfs`: the number of the differential format of each conditional format.
pub(crate) fn write(s: &Sheet, dxfs: &[Option<usize>]) -> Written {
    let mut out = Written { conds: String::new(), checks: String::new(), ext: String::new() };
    let mut done: Vec<u32> = Vec::new();
    let mut news = String::new();
    for (i, cr) in s.cond.iter().enumerate() {
        let dxf = dxfs.get(i).copied().flatten().map(|d| format!(" dxfId=\"{d}\"")).unwrap_or_default();
        let head = format!("<cfRule{dxf} priority=\"{}\"", i + 1);
        let Some(o) = cr.as_read() else {
            out.conds += &format!("<conditionalFormatting sqref=\"{}\">{head}{}</cfRule></conditionalFormatting>", area_name([cr.r1, cr.c1, cr.r2, cr.c2]), body(cr));
            continue;
        };
        if done.contains(&o.group) {
            continue;
        }
        done.push(o.group);
        let at: Vec<String> = s.cond.iter().filter(|c| c.as_read().is_some_and(|x| x.group == o.group)).map(|c| area_name([c.r1, c.c1, c.r2, c.c2])).collect();
        let at = at.join(" ");
        if let Some(m) = &o.main {
            let mut x = xml(m).replacen("<cfRule", &head, 1);
            if let Some(id) = o.ext.as_ref().and_then(|e| e.attr("id")) {
                let link = format!("<extLst><ext xmlns:x14=\"{X14}\" uri=\"{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}\"><x14:id>{}</x14:id></ext></extLst>", esc(id));
                x = match x.strip_suffix("</cfRule>") {
                    Some(a) => format!("{a}{link}</cfRule>"),
                    None => format!("{}>{link}</cfRule>", x.trim_end_matches("/>")),
                };
            }
            out.conds += &format!("<conditionalFormatting sqref=\"{at}\">{x}</conditionalFormatting>");
        }
        if let Some(e) = &o.ext {
            let mut e = e.clone();
            if o.main.is_none() {
                e.set_attr("priority", Some(&(i + 1).to_string()));
            }
            news += &format!("<x14:conditionalFormatting xmlns:xm=\"{XM}\">{}<xm:sqref>{at}</xm:sqref></x14:conditionalFormatting>", xml(&e));
        }
    }
    if !news.is_empty() {
        out.ext += &format!("<ext xmlns:x14=\"{X14}\" uri=\"{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}\"><x14:conditionalFormattings>{news}</x14:conditionalFormattings></ext>");
    }

    let (mut list, mut news) = (Vec::new(), Vec::new());
    done.clear();
    for v in &s.validations {
        let Some(o) = v.as_read() else {
            list.push(check_text(v));
            continue;
        };
        if done.contains(&o.group) {
            continue;
        }
        done.push(o.group);
        let at: Vec<String> = s.validations.iter().filter(|c| c.as_read().is_some_and(|x| x.group == o.group)).map(|c| area_name([c.r1, c.c1, c.r2, c.c2])).collect();
        let at = at.join(" ");
        if let Some(m) = &o.main {
            let mut m = m.clone();
            m.set_attr("sqref", Some(&at));
            list.push(xml(&m));
        }
        if let Some(e) = &o.ext {
            let mut e = e.clone();
            if let Some(s) = e.child_mut("xm:sqref") {
                s.text = at;
            }
            news.push(xml(&e));
        }
    }
    if !list.is_empty() {
        out.checks = format!("<dataValidations count=\"{}\">{}</dataValidations>", list.len(), list.concat());
    }
    if !news.is_empty() {
        out.ext += &format!("<ext xmlns:x14=\"{X14}\" uri=\"{{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}}\"><x14:dataValidations xmlns:xm=\"{XM}\" count=\"{}\">{}</x14:dataValidations></ext>", news.len(), news.concat());
    }
    out
}

/// The rest of the start tag and the content of a rule that was made or changed here.
fn body(cr: &CondRule) -> String {
    let tl = ref_name(cr.r1, cr.c1);
    let quoted = |t: &str| esc(&format!("\"{}\"", t.replace('"', "\"\"")));
    let color = |c: u32, usual: u32| format!("<color rgb=\"{:08X}\"/>", if c != 0 { c } else { usual });
    match cr.kind {
        1 => {
            // Empty bounds follow the cells.
            let cfvo = |v: &str, auto: &str| {
                if v.trim().is_empty() {
                    format!("<cfvo type=\"{auto}\"/>")
                } else {
                    format!("<cfvo type=\"num\" val=\"{}\"/>", esc(v.trim()))
                }
            };
            format!(" type=\"dataBar\"><dataBar>{}{}{}</dataBar>", cfvo(&cr.v1, "min"), cfvo(&cr.v2, "max"), color(cr.fill, 0xFF63_8EC6))
        }
        2 => {
            let three = cr.color2 != 0 || !cr.v1.trim().is_empty();
            let mid = if cr.v1.trim().is_empty() { "50" } else { cr.v1.trim() };
            let (a, b) = if three { (format!("<cfvo type=\"percentile\" val=\"{}\"/>", esc(mid)), color(cr.color2, 0xFFFF_EB84)) } else { Default::default() };
            format!(" type=\"colorScale\"><colorScale><cfvo type=\"min\"/>{a}<cfvo type=\"max\"/>{}{b}{}</colorScale>", color(cr.fill, 0xFFF8_696B), color(cr.color3, 0xFF63_BE7B))
        }
        3 => {
            let own: Vec<&str> = cr.v1.split(',').map(str::trim).filter(|v| !v.is_empty()).collect();
            let own = if own.is_empty() { vec!["33", "67"] } else { own };
            // The set must have one icon more than there are limits.
            let n = (own.len() + 1).clamp(3, 5);
            let name = match (cr.op, n) {
                (0, n) => format!("{n}Arrows"),
                (2, 3) => "3Flags".into(),
                (_, 3) => "3TrafficLights1".into(),
                (_, 4) => "4TrafficLights".into(),
                _ => "5Quarters".into(),
            };
            let limits: String = own.iter().take(n - 1).map(|t| format!("<cfvo type=\"percent\" val=\"{}\"/>", esc(t))).collect();
            let filler = "<cfvo type=\"percent\" val=\"100\"/>".repeat((n - 1).saturating_sub(own.len()));
            format!(" type=\"iconSet\"><iconSet iconSet=\"{name}\"><cfvo type=\"percent\" val=\"0\"/>{limits}{filler}</iconSet>")
        }
        4 => match cr.op {
            2 => " type=\"aboveAverage\" aboveAverage=\"1\">".into(),
            3 => " type=\"aboveAverage\" aboveAverage=\"0\">".into(),
            op => {
                let rank = if cr.v1.trim().is_empty() { "10" } else { cr.v1.trim() };
                format!(" type=\"top10\" rank=\"{}\"{} bottom=\"{}\">", esc(rank), if cr.v2.trim() == "%" { " percent=\"1\"" } else { "" }, u8::from(op == 1))
            }
        },
        5 => format!(" type=\"expression\"><formula>{}</formula>", esc(&formula_text::to_xlsx(cr.v1.trim_start_matches('=')))),
        6 => {
            let n = cr.v1.chars().count();
            match cr.op {
                0 => " type=\"duplicateValues\">".into(),
                1 => " type=\"uniqueValues\">".into(),
                2 => format!(" type=\"notContainsText\" operator=\"notContains\" text=\"{}\"><formula>ISERROR(SEARCH({},{tl}))</formula>", esc(&cr.v1), quoted(&cr.v1)),
                3 => format!(" type=\"beginsWith\" operator=\"beginsWith\" text=\"{}\"><formula>LEFT({tl},{n})={}</formula>", esc(&cr.v1), quoted(&cr.v1)),
                4 => format!(" type=\"endsWith\" operator=\"endsWith\" text=\"{}\"><formula>RIGHT({tl},{n})={}</formula>", esc(&cr.v1), quoted(&cr.v1)),
                6 => format!(" type=\"notContainsErrors\"><formula>NOT(ISERROR({tl}))</formula>"),
                7 => format!(" type=\"timePeriod\" timePeriod=\"{}\"><formula>{}</formula>", esc(&cr.v1), esc(&period_formula(&cr.v1, &tl))),
                _ => format!(" type=\"containsErrors\"><formula>ISERROR({tl})</formula>"),
            }
        }
        _ => match cr.op {
            0..=7 => {
                let mut x = format!(" type=\"cellIs\" operator=\"{}\"><formula>{}</formula>", OPS[cr.op as usize], esc(&formula(&cr.v1)));
                if cr.op >= 6 {
                    x += &format!("<formula>{}</formula>", esc(&formula(&cr.v2)));
                }
                x
            }
            8 => format!(" type=\"containsText\" operator=\"containsText\" text=\"{}\"><formula>NOT(ISERROR(SEARCH({},{tl})))</formula>", esc(&cr.v1), quoted(&cr.v1)),
            9 => format!(" type=\"containsBlanks\"><formula>LEN(TRIM({tl}))=0</formula>"),
            _ => format!(" type=\"notContainsBlanks\"><formula>LEN(TRIM({tl}))&gt;0</formula>"),
        },
    }
}

/// The formula that says the same as a period, for programs that calculate it.
fn period_formula(p: &str, a: &str) -> String {
    match p {
        "yesterday" => format!("FLOOR({a},1)=TODAY()-1"),
        "tomorrow" => format!("FLOOR({a},1)=TODAY()+1"),
        "last7Days" => format!("AND(TODAY()-FLOOR({a},1)<=6,FLOOR({a},1)<=TODAY())"),
        "thisWeek" => format!("AND(TODAY()-ROUNDDOWN({a},0)<=WEEKDAY(TODAY())-1,ROUNDDOWN({a},0)-TODAY()<=7-WEEKDAY(TODAY()))"),
        "lastWeek" => format!("AND(TODAY()-ROUNDDOWN({a},0)>=(WEEKDAY(TODAY())),TODAY()-ROUNDDOWN({a},0)<(WEEKDAY(TODAY())+7))"),
        "nextWeek" => format!("AND(ROUNDDOWN({a},0)-TODAY()>(7-WEEKDAY(TODAY())),ROUNDDOWN({a},0)-TODAY()<(15-WEEKDAY(TODAY())))"),
        "thisMonth" => format!("AND(MONTH({a})=MONTH(TODAY()),YEAR({a})=YEAR(TODAY()))"),
        "lastMonth" => format!("AND(MONTH({a})=MONTH(EDATE(TODAY(),0-1)),YEAR({a})=YEAR(EDATE(TODAY(),0-1)))"),
        "nextMonth" => format!("AND(MONTH({a})=MONTH(EDATE(TODAY(),0+1)),YEAR({a})=YEAR(EDATE(TODAY(),0+1)))"),
        _ => format!("FLOOR({a},1)=TODAY()"),
    }
}

fn check_text(v: &Validation) -> String {
    let mut s = format!("<dataValidation type=\"{}\"", CHECKS[(v.kind as usize).min(7)]);
    let compares = !matches!(v.kind, 0 | 6 | 7);
    if compares {
        s += &format!(" operator=\"{}\"", OPS[(v.op as usize).min(7)]);
    }
    s += &format!(" allowBlank=\"{}\" showErrorMessage=\"1\"", u8::from(v.allow_blank));
    for (k, t) in [("errorTitle", &v.error_title), ("error", &v.error)] {
        if !t.is_empty() {
            s += &format!(" {k}=\"{}\"", esc(t));
        }
    }
    s += &format!(" sqref=\"{}\">", area_name([v.r1, v.c1, v.r2, v.c2]));
    let f1 = match (v.kind, v.v1.strip_prefix('=')) {
        (0, None) => format!("\"{}\"", v.items.join(",").replace('"', "\"\"")),
        (7, _) => String::new(),
        _ => formula(&v.v1),
    };
    if !f1.is_empty() {
        s += &format!("<formula1>{}</formula1>", esc(&f1));
    }
    if compares && v.op >= 6 {
        s += &format!("<formula2>{}</formula2>", esc(&formula(&v.v2)));
    }
    s + "</dataValidation>"
}
