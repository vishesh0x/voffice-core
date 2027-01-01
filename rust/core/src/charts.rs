//! The charts of a sheet as they are in an xlsx file. A chart that did not change goes back into the file with its own colours,
//! labels and axes; only its cell references and its stored values follow the sheet. A chart that Voffice cannot build itself
//! (a scatter chart, or one with cells of other sheets) is kept in the same way.

use crate::doc::object::Link;
use crate::plot::{Kind, Plot};
use crate::refs::{parse_ref, ref_name};
use crate::sheet::{ChartData, ChartSpec, Place, Sheet};
use crate::Value;
use crate::xml::{self, esc, Node};
use std::sync::Arc;

/// The chart part of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPart {
    pub xml: String,
    /// What the part links to: `{rel:2}` in its text stands for the third of these.
    pub(crate) links: Arc<Vec<Link>>,
    /// The cells and the title that the part is for: with other ones, a new part is made.
    key: (u8, u8, [u32; 4], bool, String),
    /// How the part looks.
    plot: Option<Arc<Plot>>,
}

/// A chart that has no [`ChartSpec`]: it stays in the file, and it is drawn when its kind can be drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptChart {
    pub place: Place,
    /// As [`ChartSpec::kind`], or none for a kind that is not drawn.
    pub kind: Option<u8>,
    pub title: String,
    /// As [`ChartSpec::stack`].
    pub stack: u8,
    pub colors: Vec<u32>,
    pub xml: Arc<String>,
    pub(crate) links: Arc<Vec<Link>>,
    pub plot: Option<Arc<Plot>>,
}

type Area = (Option<String>, [u32; 4]);

/// "'My data'!$B$2:$B$9" as the sheet's name and (r1, c1, r2, c2).
fn area(f: &str) -> Option<Area> {
    let (sheet, cells) = match f.trim().rsplit_once('!') {
        Some((s, c)) => {
            let s = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).map_or_else(|| s.to_string(), |s| s.replace("''", "'"));
            (Some(s), c)
        }
        None => (None, f.trim()),
    };
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    let ((r1, c1), (r2, c2)) = (parse_ref(&a.replace('$', ""))?, parse_ref(&b.replace('$', ""))?);
    Some((sheet, [r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)]))
}

fn plain(t: &str) -> String {
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The text of a part with its links as numbers. `link` gives what a relationship of the part leads to. Without all of them, only
/// a part that can stand alone counts.
fn linked(xml: &[u8], link: &dyn Fn(&str) -> Option<Link>) -> Option<(String, Vec<Link>)> {
    let t = std::str::from_utf8(xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml)).ok().filter(|t| t.len() <= 4_000_000)?;
    let (mut out, mut links, mut rest) = (String::with_capacity(t.len()), Vec::new(), t);
    while let Some(i) = rest.find(" r:") {
        let (head, tail) = rest.split_at(i + 3);
        out += head;
        rest = tail;
        let Some((k, v)) = tail.split_once("=\"") else { continue };
        if !matches!(k, "id" | "embed" | "link" | "pict") {
            continue;
        }
        let (id, after) = v.split_once('"')?;
        let Some(l) = link(id) else { return alone(xml).map(|t| (t, Vec::new())) };
        out += &format!("{k}=\"{{rel:{}}}\"", links.len());
        links.push(l);
        rest = after;
    }
    Some((out + rest, links))
}

/// The text of a part that can stand alone: without links to other parts of the first file.
fn alone(xml: &[u8]) -> Option<String> {
    if xml.len() > 4_000_000 {
        return None;
    }
    let mut t = std::str::from_utf8(xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml)).ok()?.to_string();
    for (from, to) in [("<c:externalData", "</c:externalData>"), ("<c:userShapes", "/>")] {
        if let Some(a) = t.find(from) {
            let b = a + t.get(a..)?.find(to)? + to.len();
            t.replace_range(a..b, "");
        }
    }
    [" r:id=", " r:embed=", " r:link=", " r:pict="].iter().all(|w| !t.contains(w)).then_some(t)
}

/// The prefix of the chart elements ("c:"; empty in the files of some programs).
fn prefix(t: &str) -> &str {
    let end = t.find("chartSpace").unwrap_or(0);
    let from = t.get(..end).and_then(|s| s.rfind('<')).map_or(end, |i| i + 1);
    t.get(from..end).unwrap_or("")
}

/// Runs `f` on each cell reference. It gives the new reference, and new stored values when it has them.
fn each_ref(t: &str, mut f: impl FnMut(&str, Option<&str>) -> (String, Option<String>)) -> String {
    let p = prefix(t);
    let (open, close) = (format!("<{p}f>"), format!("</{p}f>"));
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(a) = rest.find(&open) {
        let from = a + open.len();
        let Some(n) = rest.get(from..).and_then(|s| s.find(&close)) else { break };
        let old = plain(&rest[from..from + n]);
        let after = &rest[from + n + close.len()..];
        let gap = after.len() - after.trim_start().len();
        let cache = ["numCache", "strCache"].iter().find_map(|k| {
            let body = after.get(gap..)?.strip_prefix(&format!("<{p}{k}>"))?;
            let end = format!("</{p}{k}>");
            Some((*k, after.get(gap..gap + p.len() + k.len() + 2 + body.find(&end)? + end.len())?))
        });
        let (new, values) = f(&old, cache.map(|c| c.0));
        out += &rest[..from];
        out += &esc(&new);
        out += &close;
        match (cache, values) {
            (Some((k, old)), Some(v)) => {
                out += &after[..gap];
                // The number format of the values stays.
                let code = old.find(&format!("<{p}formatCode>")).and_then(|a| Some(&old[a..old.find(&format!("</{p}formatCode>"))? + p.len() + 13])).unwrap_or("");
                out += &format!("<{p}{k}>{code}{v}</{p}{k}>");
                rest = &after[gap + old.len()..];
            }
            _ => rest = after,
        }
    }
    out + rest
}

/// Stored values: how many there are, and each that is not empty.
fn points(p: &str, values: &[Option<String>]) -> String {
    let mut s = format!("<{p}ptCount val=\"{}\"/>", values.len());
    for (i, v) in values.iter().enumerate() {
        if let Some(v) = v {
            s += &format!("<{p}pt idx=\"{i}\"><{p}v>{}</{p}v></{p}pt>", esc(v));
        }
    }
    s
}

const MOST: u64 = 20_000;

/// The cells of an area, row by row, as numbers or as texts.
fn values_of(sheets: &[Sheet], i: usize, [r1, c1, r2, c2]: [u32; 4], number: bool) -> Option<Vec<Option<String>>> {
    let s = sheets.get(i)?;
    if (u64::from(r2 - r1) + 1) * (u64::from(c2 - c1) + 1) > MOST {
        return None;
    }
    let one = |r: u32, c: u32| match s.value_in(r, c, sheets) {
        Value::Number(n) => Some(if number { n.to_string() } else { s.shown_in(r, c, sheets) }),
        Value::Text(t) if number || t.is_empty() => None,
        _ if number => None,
        _ => Some(s.shown_in(r, c, sheets)),
    };
    Some((r1..=r2).flat_map(|r| (c1..=c2).map(move |c| (r, c))).map(|(r, c)| one(r, c)).collect())
}

/// Stored values for a reference of a new chart part.
pub(crate) fn stored(sheets: &[Sheet], i: usize, at: [u32; 4], number: bool) -> String {
    let Some(v) = values_of(sheets, i, at, number) else { return String::new() };
    if number {
        format!("<c:numCache><c:formatCode>General</c:formatCode>{}</c:numCache>", points("c:", &v))
    } else {
        format!("<c:strCache>{}</c:strCache>", points("c:", &v))
    }
}

fn find_sheet(sheets: &[Sheet], own: usize, name: Option<&str>) -> Option<usize> {
    match name {
        None => Some(own),
        Some(n) => sheets.iter().position(|s| same(&s.name, n)),
    }
}

/// The part with the values that the cells have now.
pub(crate) fn fresh(t: &str, sheets: &[Sheet], own: usize) -> String {
    let p = prefix(t);
    each_ref(t, |f, cache| {
        let v = cache.and_then(|k| {
            let (name, at) = area(f)?;
            values_of(sheets, find_sheet(sheets, own, name.as_deref())?, at, k == "numCache")
        });
        (f.to_string(), v.map(|v| points(p, &v)))
    })
}

/// The part with other cell references.
pub(crate) fn moved(t: &str, mut f: impl FnMut(&str) -> String) -> String {
    each_ref(t, |r, _| (f(r), None))
}

/// The part with another title, or without one.
fn titled(t: &str, title: &str) -> Option<String> {
    let p = prefix(t);
    let from = t.find(&format!("<{p}chart>"))? + p.len() + 7;
    let plot = t.find(&format!("<{p}plotArea"))?;
    let mut head = t.get(from..plot)?.to_string();
    let (open, close) = (format!("<{p}title>"), format!("</{p}title>"));
    let old = head.find(&open).and_then(|a| Some((a, head.find(&close)? + close.len())));
    let auto = |head: &mut String, off: bool| {
        let new = format!("<{p}autoTitleDeleted val=\"{}\"/>", u8::from(off));
        match head.find(&format!("<{p}autoTitleDeleted")) {
            Some(a) => {
                let Some(b) = head.get(a..).and_then(|s| s.find("/>")) else { return };
                head.replace_range(a..a + b + 2, &new);
            }
            None => head.push_str(&new),
        }
    };
    if title.is_empty() {
        if let Some((a, b)) = old {
            head.replace_range(a..b, "");
        }
        auto(&mut head, true);
        return Some(format!("{}{head}{}", &t[..from], &t[plot..]));
    }
    let made = format!(
        "{open}<{p}tx><{p}rich><a:bodyPr xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"/><a:p xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:r><a:t>{}</a:t></a:r></a:p></{p}rich></{p}tx><{p}overlay val=\"0\"/>{close}",
        esc(title)
    );
    match old {
        Some((a, b)) => {
            // The first text gets the words, with its own font and colour; the others get none.
            let part = &head[a..b];
            let mut out = String::new();
            let (mut rest, mut n) = (part, 0);
            while let Some(x) = rest.find("<a:t>") {
                let end = x + rest.get(x..)?.find("</a:t>")?;
                out += &rest[..x + 5];
                if n == 0 {
                    out += &esc(title);
                }
                n += 1;
                rest = &rest[end..];
            }
            out += rest;
            head.replace_range(a..b, if n > 0 { &out } else { &made });
        }
        None => head.insert_str(0, &made),
    }
    auto(&mut head, false);
    Some(format!("{}{head}{}", &t[..from], &t[plot..]))
}

/// The colour of a filled element: its own, or one of the theme (`theme` as in the cell styles: lt1, dk1, lt2, dk2, accents).
fn fill(n: &Node, theme: &[u32]) -> Option<u32> {
    color(n.children.iter().find(|c| c.name.ends_with("solidFill"))?.children.first()?, theme)
}

/// The colour of an a:srgbClr, a:schemeClr or a:sysClr.
fn color(f: &Node, theme: &[u32]) -> Option<u32> {
    if f.name.ends_with("sysClr") {
        return u32::from_str_radix(f.attr("lastClr").unwrap_or(if f.attr("val") == Some("window") { "FFFFFF" } else { "000000" }), 16).ok().map(|c| 0xFF00_0000 | c);
    }
    let v = f.attr("val")?;
    if f.name.ends_with("srgbClr") {
        return u32::from_str_radix(v, 16).ok().map(|c| 0xFF00_0000 | c);
    }
    let i = match v {
        "lt1" | "bg1" => 0,
        "dk1" | "tx1" => 1,
        "lt2" | "bg2" => 2,
        "dk2" | "tx2" => 3,
        "hlink" => 10,
        "folHlink" => 11,
        _ => v.strip_prefix("accent")?.parse::<usize>().ok()? + 3,
    };
    // Without a theme, the colours of Office.
    const OFFICE: [u32; 6] = [0xFF44_72C4, 0xFFED_7D31, 0xFFA5_A5A5, 0xFFFF_C000, 0xFF5B_9BD5, 0xFF70_AD47];
    let usual = || match i { 0 => Some(0xFFFF_FFFF), 1 => Some(0xFF00_0000), 2 => Some(0xFFE7_E6E6), 3 => Some(0xFF44_546A), _ => OFFICE.get(i - 4).copied() };
    let mut c = theme.get(i).copied().or_else(usual)?;
    for m in &f.children {
        let v = m.attr("val").and_then(|v| v.parse::<i32>().ok());
        c = match m.name.rsplit(':').next() {
            Some("lumMod") => crate::slides::theme::adjust(c, v, None, None, None, None),
            Some("lumOff") => crate::slides::theme::adjust(c, None, v, None, None, None),
            Some("tint") => crate::slides::theme::adjust(c, None, None, v, None, None),
            Some("shade") => crate::slides::theme::adjust(c, None, None, None, v, None),
            _ => c,
        };
    }
    Some(c)
}

/// What a chart part says: a chart that Voffice can build again, or one to keep.
pub(crate) fn read(bytes: &[u8], doc: &Node, sheet: &str, theme: &[u32], place: Place, link: &dyn Fn(&str) -> Option<Link>) -> Option<Result<ChartSpec, KeptChart>> {
    if !doc.name.ends_with("chartSpace") {
        return None;
    }
    let has = |t: &str| !doc.all_local(t).is_empty();
    let kind = if has("pieChart") {
        Some(2)
    } else if has("doughnutChart") {
        Some(5)
    } else if has("lineChart") {
        Some(1)
    } else if has("areaChart") {
        Some(4)
    } else {
        doc.all_local("barChart").first().map(|b| if b.all_local("barDir").first().and_then(|d| d.attr_local("val")) == Some("bar") { 3 } else { 0 })
    };
    let stack = match doc.all_local("grouping").first().and_then(|g| g.attr_local("val")) {
        Some("stacked") => 1,
        Some("percentStacked") => 2,
        _ => 0,
    };
    let title = doc.all_local("title").first().map(|t| t.all_local("t").iter().map(|t| t.text.as_str()).collect::<String>()).unwrap_or_default();
    let sers = doc.all_local("ser");
    let kid = |n: &Node, t: &str| n.children.iter().find(|c| c.name.rsplit(':').next() == Some(t)).cloned();
    let round = matches!(kind, Some(2 | 5));
    let paint = |n: &Node| {
        let sp = kid(n, "spPr")?;
        fill(&sp, theme).or_else(|| fill(&kid(&sp, "ln")?, theme))
    };
    let mut colors: Vec<u32> = if round {
        let mut l = Vec::new();
        for d in sers.first().map(|s| s.all_local("dPt")).unwrap_or_default() {
            if let (Some(i), Some(c)) = (kid(d, "idx").and_then(|i| i.attr_local("val")?.parse::<usize>().ok()).filter(|i| *i < 500), paint(d)) {
                l.resize(l.len().max(i + 1), 0);
                l[i] = c;
            }
        }
        l
    } else {
        sers.iter().map(|s| paint(s).unwrap_or(0)).collect()
    };
    if colors.iter().all(|c| *c == 0) {
        colors.clear();
    }
    let part = linked(bytes, link);
    let plot = crate::plot::read(doc, &|n| color(n, theme), theme.iter().skip(4).take(6).copied().collect()).map(Arc::new);
    let f_of = |s: &Node, tag: &str| s.all_local(tag).first().and_then(|n| n.all_local("f").first().map(|f| f.text.clone())).and_then(|f| area(&f));
    let own = |a: &Area| a.0.as_ref().is_none_or(|n| sheet.is_empty() || same(n, sheet));
    let vals: Vec<Option<Area>> = sers.iter().map(|s| f_of(s, "val")).collect();
    let cat = sers.first().and_then(|s| f_of(s, "cat"));
    let spec = kind.and_then(|kind| {
        let l: Vec<&Area> = vals.iter().flatten().collect();
        let first = l.first()?;
        if !l.iter().all(|a| own(a)) || !cat.iter().all(own) {
            return None;
        }
        let header = sers.first().and_then(|s| kid(s, "tx")).is_some_and(|t| !t.all_local("f").is_empty());
        let r1 = if header { first.1[0].saturating_sub(1) } else { first.1[0] };
        Some(ChartSpec {
            kind,
            r1,
            c1: cat.as_ref().map_or(first.1[1], |c| c.1[1]),
            r2: first.1[2],
            c2: l.last()?.1[1],
            header,
            title: title.clone(),
            stack,
            place: Some(place),
            colors: colors.clone(),
            part: None,
        })
    });
    match spec {
        Some(mut s) => {
            s.part = part.map(|(xml, links)| Arc::new(ChartPart { xml, links: Arc::new(links), key: s.key(), plot }));
            Some(Ok(s))
        }
        None => {
            let (xml, links) = part?;
            Some(Err(KeptChart { place, kind, title, stack, colors, xml: Arc::new(xml), links: Arc::new(links), plot }))
        }
    }
}

/// A chart of another kind of file, by its look and its cells. It gets a chart part, for a save as .xlsx.
pub(crate) fn of_plot(plot: Plot, sheet: &str, place: Place) -> Option<Result<ChartSpec, KeptChart>> {
    let xml = crate::plot_xml::write(&plot)?;
    let doc = xml::parse(xml.as_bytes()).ok()?;
    let plot = Some(Arc::new(plot));
    Some(match read(xml.as_bytes(), &doc, sheet, &[], place, &|_| None)? {
        Ok(mut s) => {
            s.part = s.part.map(|p| Arc::new(ChartPart { plot, ..(*p).clone() }));
            Ok(s)
        }
        Err(k) => Err(KeptChart { plot, ..k }),
    })
}

impl Sheet {
    /// How many charts float over the sheet: first those of `charts`, then those of `kept_charts`.
    pub fn chart_count(&self) -> usize {
        self.charts.len() + self.kept_charts.len()
    }

    /// The references of the charts, of the print area and of the names of the sheet to the sheet `old` go to `new`.
    pub fn charts_rename(&mut self, old: &str, new: &str) {
        let f = |f: &str| crate::refs::rename_sheet_refs(f, old, new);
        for c in &mut self.charts {
            let was = c.clone();
            c.follow(&was, f);
        }
        for (_, n) in self.print.names.iter_mut().chain(&mut self.own_names) {
            *n = f(n);
        }
        for k in &mut self.kept_charts {
            k.follow(f);
        }
        self.parts.rename(old, new);
    }
}

impl ChartSpec {
    fn key(&self) -> (u8, u8, [u32; 4], bool, String) {
        (self.kind, self.stack, [self.r1, self.c1, self.r2, self.c2], self.header, self.title.clone())
    }

    /// The part of the file, when the chart is still the one of the part.
    pub(crate) fn own_part(&self) -> Option<&ChartPart> {
        self.part.as_deref().filter(|p| p.key == self.key())
    }

    /// The look that the file gave, while the chart is still the one of the file.
    pub(crate) fn own_plot(&self) -> Option<&Plot> {
        self.own_part()?.plot.as_deref()
    }

    /// Another title. The part of the file keeps the rest of the chart.
    pub(crate) fn retitle(&mut self, title: &str) {
        let part = self.own_part().and_then(|p| titled(&p.xml, title));
        let plot = self.own_part().and_then(|p| p.plot.as_deref().cloned()).map(|mut p| {
            p.title = (!title.is_empty()).then(|| crate::plot::Words { text: title.into(), ..p.title.take().unwrap_or_default() });
            Arc::new(p)
        });
        let links = self.own_part().map(|p| p.links.clone()).unwrap_or_default();
        self.title = title.to_string();
        if let Some(xml) = part {
            self.part = Some(Arc::new(ChartPart { xml, links, key: self.key(), plot }));
        }
    }

    /// The cells moved: `f` moves the references of the part too. `was`: the chart before the move.
    pub(crate) fn follow(&mut self, was: &ChartSpec, mut f: impl FnMut(&str) -> String) {
        if let Some(p) = was.own_part() {
            self.part = Some(Arc::new(ChartPart { xml: moved(&p.xml, &mut f), links: p.links.clone(), key: self.key(), plot: moved_plot(&p.plot, &mut f) }));
        }
    }

    /// How the chart looks now, with the values of the cells.
    pub fn plot(&self, sheets: &[Sheet], own: usize) -> Plot {
        if let Some(p) = self.own_part().and_then(|p| p.plot.as_ref()) {
            return live(p, sheets, own);
        }
        let Some(s) = sheets.get(own) else { return Plot::default() };
        let shown = |r: u32, c: u32| s.shown_in(r, c, sheets);
        let first = self.r1 + u32::from(self.header);
        let multi = self.c2 > self.c1;
        let last = self.r2.min(first.saturating_add(2000)).min(s.rows());
        let cats: Vec<String> = (first..=last).map(|r| if multi { shown(r, self.c1) } else { (r - first + 1).to_string() }).collect();
        let cols = if multi { self.c1 + 1..=self.c2.min(self.c1 + 60) } else { self.c1..=self.c1 };
        let series: Vec<(String, Vec<f64>)> = cols
            .enumerate()
            .map(|(k, c)| {
                let name = Some(shown(self.r1, c)).filter(|n| self.header && !n.trim().is_empty()).unwrap_or_else(|| format!("Series {}", k + 1));
                (name, (first..=last).map(|r| if let Value::Number(n) = s.value_in(r, c, sheets) { n } else { f64::NAN }).collect())
            })
            .collect();
        let kind = match self.kind { 1 => Kind::Line, 2 => Kind::Pie, 3 => Kind::Bar, 4 => Kind::Area, 5 => Kind::Doughnut, _ => Kind::Column };
        Plot::simple(kind, self.stack, &self.title, &cats, &series, &self.colors)
    }
}

fn live(p: &Plot, sheets: &[Sheet], own: usize) -> Plot {
    p.live(&|f, number| {
        let (name, at) = area(f)?;
        values_of(sheets, find_sheet(sheets, own, name.as_deref())?, at, number)
    })
}

fn moved_plot(p: &Option<Arc<Plot>>, f: &mut dyn FnMut(&str) -> String) -> Option<Arc<Plot>> {
    let mut p = p.as_deref()?.clone();
    p.moved(f);
    Some(Arc::new(p))
}

impl KeptChart {
    /// Its cells moved.
    pub(crate) fn follow(&mut self, mut f: impl FnMut(&str) -> String) {
        self.xml = Arc::new(moved(&self.xml, &mut f));
        self.plot = moved_plot(&self.plot, &mut f);
    }

    /// How the chart looks now. None: its kind is not drawn.
    pub fn plot(&self, sheets: &[Sheet], own: usize) -> Option<Plot> {
        self.plot.as_ref().filter(|p| !p.groups.is_empty()).map(|p| live(p, sheets, own))
    }

    /// The names and numbers that the chart shows now. Empty for a kind that is not drawn.
    pub fn data(&self, sheets: &[Sheet], own: usize) -> ChartData {
        let mut out = ChartData { categories: Vec::new(), series: Vec::new() };
        let Some(doc) = self.kind.and_then(|_| xml::parse_lenient(self.xml.as_bytes()).ok()) else { return out };
        let read = |s: &Node, tag: &str, number: bool| {
            let n = s.all_local(tag).first().copied()?.clone();
            let cells = n.all_local("f").first().and_then(|f| area(&f.text)).and_then(|(name, at)| values_of(sheets, find_sheet(sheets, own, name.as_deref())?, at, number));
            // Cells that are not here (another file) have the values that the file keeps.
            Some(cells.unwrap_or_else(|| n.all_local("v").iter().map(|v| Some(v.text.clone())).collect()))
        };
        for (k, s) in doc.all_local("ser").into_iter().enumerate().take(60) {
            if out.categories.is_empty() {
                out.categories = read(s, "cat", false).unwrap_or_default().into_iter().map(Option::unwrap_or_default).collect();
            }
            let name = read(s, "tx", false).and_then(|v| v.into_iter().flatten().next()).unwrap_or_else(|| format!("Series {}", k + 1));
            let v: Vec<f64> = read(s, "val", true).unwrap_or_default().into_iter().map(|v| v.and_then(|v| v.parse().ok()).unwrap_or(f64::NAN)).collect();
            while out.categories.len() < v.len() {
                out.categories.push((out.categories.len() + 1).to_string());
            }
            out.series.push((name, v));
        }
        out
    }

    /// The cells that the chart reads, for a tip ("Data!B2:B9").
    pub fn cells(&self) -> Vec<String> {
        let mut l = Vec::new();
        each_ref(&self.xml, |f, _| {
            if let Some((s, [r1, c1, r2, c2])) = area(f) {
                l.push(format!("{}{}:{}", s.map(|s| s + "!").unwrap_or_default(), ref_name(r1, c1), ref_name(r2, c2)));
            }
            (f.to_string(), None)
        });
        l
    }
}
