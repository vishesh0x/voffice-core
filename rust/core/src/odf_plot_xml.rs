//! Writes a [`Plot`] as the chart document of an OpenDocument file: its kinds, cells and looks. A chart from an .xlsx file, or
//! one that changed, goes into an .ods file in this way.

use crate::odf_numfmt::style_xml;
use crate::plot::{Axis, Cells, Ink, Kind, Labels, Letters, Mark, Plot, Series, Stroke, Words};
use crate::refs::ref_name;
use crate::xml::esc;
use std::fmt::Write;

const SPACES: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\"";

/// The styles of the document.
#[derive(Default)]
struct Styles {
    xml: String,
    count: usize,
}

fn fill(f: &Ink<u32>) -> String {
    match f {
        Ink::Usual => String::new(),
        Ink::None => " draw:fill=\"none\"".into(),
        Ink::Own(c) => {
            let a = c >> 24;
            let seen = if a == 255 { String::new() } else { format!(" draw:opacity=\"{}%\"", (f64::from(a) / 2.55).round()) };
            format!(" draw:fill=\"solid\" draw:fill-color=\"#{:06x}\"{seen}", c & 0xFF_FFFF)
        }
    }
}

fn stroke(s: &Ink<Stroke>) -> String {
    match s {
        Ink::Usual => String::new(),
        Ink::None => " draw:stroke=\"none\"".into(),
        Ink::Own(s) => {
            // LibreOffice looks for the pattern by its name; without one it draws its usual dashes.
            let kind = if s.dash.is_empty() { "solid" } else { "dash" };
            format!(" draw:stroke=\"{kind}\" svg:stroke-color=\"#{:06x}\" svg:stroke-width=\"{:.2}pt\"", s.color & 0xFF_FFFF, s.width)
        }
    }
}

fn letters(l: &Letters) -> String {
    let mut x = String::new();
    if l.size > 0.0 {
        let _ = write!(x, " fo:font-size=\"{}pt\"", l.size);
    }
    if let Some(b) = l.bold {
        x += if b { " fo:font-weight=\"bold\"" } else { " fo:font-weight=\"normal\"" };
    }
    if l.italic {
        x += " fo:font-style=\"italic\"";
    }
    if let Some(c) = l.color {
        let _ = write!(x, " fo:color=\"#{:06x}\"", c & 0xFF_FFFF);
    }
    if let Some(f) = &l.font {
        let _ = write!(x, " fo:font-family=\"{}\"", esc(f));
    }
    x
}

fn turn(l: &Letters) -> String {
    l.turn.map_or(String::new(), |t| format!(" style:rotation-angle=\"{}\"", (-t).rem_euclid(360.0)))
}

impl Styles {
    /// The attribute that names a style with these settings.
    fn of(&mut self, chart: &str, graphic: &str, text: &str, format: &str) -> String {
        if chart.is_empty() && graphic.is_empty() && text.is_empty() && format.is_empty() {
            return String::new();
        }
        self.count += 1;
        let n = self.count;
        let mut data = String::new();
        let mut chart = chart.to_string();
        if !format.is_empty() {
            self.xml += &style_xml(&format!("N{n}"), format);
            data = format!(" style:data-style-name=\"N{n}\"");
            chart += " chart:link-data-style-to-source=\"false\"";
        }
        let part = |tag: &str, x: &str| if x.is_empty() { String::new() } else { format!("<style:{tag}-properties{x}/>") };
        let _ = write!(self.xml, "<style:style style:name=\"ch{n}\" style:family=\"chart\"{data}>{}{}{}</style:style>", part("chart", &chart), part("graphic", graphic), part("text", text));
        format!(" chart:style-name=\"ch{n}\"")
    }

    fn words(&mut self, tag: &str, w: &Words, size: (f32, f32)) -> String {
        let style = self.of(&turn(&w.letters), "", &letters(&w.letters), "");
        let at = w.at.map_or(String::new(), |(x, y)| format!(" svg:x=\"{:.2}pt\" svg:y=\"{:.2}pt\"", x * size.0, y * size.1));
        let ps: String = w.text.split('\n').map(|l| format!("<text:p>{}</text:p>", esc(l))).collect();
        format!("<chart:{tag}{at}{style}>{ps}</chart:{tag}>")
    }

    /// `more`: settings of the axis that belong to the series.
    fn axis(&mut self, a: &Axis, dimension: &str, name: &str, more: &str, cats: &str, size: (f32, f32)) -> String {
        let mut c = format!("{more} chart:display-label=\"{}\" chart:visible=\"{}\"", !a.no_text, !a.hidden);
        for (k, v) in [("minimum", a.min), ("maximum", a.max), ("interval-major", a.step)] {
            if let Some(v) = v {
                let _ = write!(c, " chart:{k}=\"{v}\"");
            }
        }
        for (k, on) in [("logarithmic", a.log.is_some()), ("reverse-direction", a.reversed), ("tick-marks-major-inner", a.ticks & 2 != 0), ("tick-marks-major-outer", a.ticks & 1 != 0)] {
            let _ = write!(c, " chart:{k}=\"{on}\"");
        }
        c += &turn(&a.letters);
        let style = self.of(&c, &stroke(&a.line), &letters(&a.letters), &a.format);
        let title = a.title.as_ref().map(|t| self.words("title", t, size)).unwrap_or_default();
        let grid = a.grid.as_ref().map(|g| format!("<chart:grid{} chart:class=\"major\"/>", self.of("", &stroke(g), "", ""))).unwrap_or_default();
        format!("<chart:axis chart:dimension=\"{dimension}\" chart:name=\"{name}\"{style}>{title}{cats}{grid}</chart:axis>")
    }
}

/// "Sheet1!$B$2:$B$5" as "Sheet1.$B$2:Sheet1.$B$5".
fn address(f: &str) -> Option<String> {
    let (name, cells) = f.trim().rsplit_once('!')?;
    if name.is_empty() || cells.is_empty() || name.contains(['(', '[']) {
        return None;
    }
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    Some(format!("{name}.{a}:{name}.{b}"))
}

/// The table in the document, for a chart whose values are in no cells.
#[derive(Default)]
struct Own {
    cols: Vec<(String, Vec<Option<String>>, bool)>,
}

impl Own {
    fn add(&mut self, name: &str, c: &Cells, number: bool) -> String {
        self.cols.push((name.to_string(), c.values.clone(), number));
        let col = self.cols.len() as u32 - 1;
        format!("local-table.{}:local-table.{}", ref_name(1, col), ref_name(c.values.len().max(1) as u32, col))
    }

    fn cell(v: Option<&str>, number: bool) -> String {
        match v {
            None => "<table:table-cell/>".into(),
            Some(v) if number => format!("<table:table-cell office:value-type=\"float\" office:value=\"{0}\"><text:p>{0}</text:p></table:table-cell>", esc(v.trim())),
            Some(v) => format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(v)),
        }
    }

    fn xml(&self) -> String {
        if self.cols.is_empty() {
            return String::new();
        }
        let head: String = self.cols.iter().map(|c| Self::cell(Some(&c.0), false)).collect();
        let rows = self.cols.iter().map(|c| c.1.len()).max().unwrap_or(0);
        let body: String = (0..rows)
            .map(|r| {
                let row: String = self.cols.iter().map(|c| Self::cell(c.1.get(r).and_then(Option::as_deref).filter(|v| !c.2 || v.trim().parse::<f64>().is_ok()), c.2)).collect();
                format!("<table:table-row>{row}</table:table-row>")
            })
            .collect();
        format!(
            "<table:table table:name=\"local-table\"><table:table-header-columns><table:table-column/></table:table-header-columns><table:table-columns><table:table-column table:number-columns-repeated=\"{}\"/></table:table-columns><table:table-header-rows><table:table-row>{head}</table:table-row></table:table-header-rows><table:table-rows>{body}</table:table-rows></table:table>",
            self.cols.len().saturating_sub(1).max(1)
        )
    }
}

fn class(k: Kind, filled: bool) -> &'static str {
    match k {
        Kind::Column | Kind::Bar => "chart:bar",
        Kind::Line => "chart:line",
        Kind::Area => "chart:area",
        Kind::Pie => "chart:circle",
        Kind::Doughnut => "chart:ring",
        Kind::Scatter => "chart:scatter",
        Kind::Bubble => "chart:bubble",
        Kind::Radar if filled => "chart:filled-radar",
        Kind::Radar => "chart:radar",
        Kind::Stock => "chart:stock",
    }
}

fn label_props(l: &Labels) -> String {
    let number = match (l.value, l.percent) {
        (true, true) => "value-and-percentage",
        (true, false) => "value",
        (false, true) => "percentage",
        _ => "none",
    };
    let at = match l.at.as_str() {
        "ctr" => "center",
        "inEnd" => "inside",
        "inBase" => "near-origin",
        "outEnd" => "outside",
        "t" => "top",
        "b" => "bottom",
        "l" => "left",
        "r" => "right",
        _ => "",
    };
    let at = if at.is_empty() { String::new() } else { format!(" chart:label-position=\"{at}\"") };
    format!(" chart:data-label-number=\"{number}\" chart:data-label-text=\"{}\" loext:data-label-series=\"{}\"{at}", l.category, l.series)
}

fn series_props(s: &Series, kind: Kind) -> String {
    let mut c = s.labels.as_ref().map(label_props).unwrap_or_default();
    if matches!(kind, Kind::Line | Kind::Scatter | Kind::Radar) {
        let name = match s.mark {
            Mark::Usual => "",
            Mark::None => "none",
            Mark::Circle => "circle",
            Mark::Square => "square",
            Mark::Diamond => "diamond",
            Mark::Triangle => "arrow-up",
            Mark::Cross => "x",
            Mark::Plus => "plus",
            Mark::Dash => "horizontal-bar",
        };
        c += &match name {
            "" => " chart:symbol-type=\"automatic\"".to_string(),
            "none" => " chart:symbol-type=\"none\"".into(),
            n => format!(" chart:symbol-type=\"named-symbol\" chart:symbol-name=\"{n}\""),
        };
        if s.mark_size > 0.0 && s.mark != Mark::None {
            let _ = write!(c, " chart:symbol-width=\"{0}pt\" chart:symbol-height=\"{0}pt\"", s.mark_size);
        }
        if s.smooth {
            c += " chart:interpolation=\"cubic-spline\"";
        }
    }
    if s.explode > 0.0 {
        let _ = write!(c, " chart:pie-offset=\"{}\"", s.explode);
    }
    c
}

/// The chart document (its content part) for a frame of this size in points, and the cells that it uses.
pub(crate) fn write(p: &Plot, size: (f32, f32)) -> Option<(String, String)> {
    let first = p.groups.iter().find(|g| !g.series.is_empty())?;
    let mut st = Styles::default();
    let mut own = Own::default();
    let all = || p.groups.iter().flat_map(|g| &g.series);
    // The cells of a sheet can be used only when all values are in cells.
    let sheet = all().all(|s| [&s.vals, &s.xs, &s.sizes].iter().all(|c| c.values.is_empty() && c.cells.is_none() || c.cells.as_deref().is_some_and(|f| address(f).is_some())));
    let mut ranges = Vec::new();
    let mut at = |own: &mut Own, name: &str, c: &Cells, number: bool| -> Option<String> {
        if c.values.is_empty() && c.cells.is_none() {
            return None;
        }
        if !sheet {
            return Some(own.add(name, c, number));
        }
        let a = address(c.cells.as_deref()?)?;
        ranges.push(a.clone());
        Some(a)
    };
    let cats = all().next().and_then(|s| at(&mut own, "", &s.cats, false)).map(|a| format!("<chart:categories table:cell-range-address=\"{}\"/>", esc(&a))).unwrap_or_default();
    if !sheet && own.cols.is_empty() {
        // The first column of the table holds the categories.
        own.cols.push(Default::default());
    }
    let mut body = String::new();
    for g in &p.groups {
        for s in &g.series {
            let name = s.name.values.iter().flatten().next().cloned().unwrap_or_default();
            // The sizes of bubbles are the values of the series, and its values and places are domains.
            let domains: Vec<String> = match g.kind {
                Kind::Scatter => vec![at(&mut own, "", &s.xs, true)],
                Kind::Bubble => vec![at(&mut own, "", &s.vals, true), at(&mut own, "", &s.xs, true)],
                _ => Vec::new(),
            }
            .into_iter()
            .flatten()
            .map(|a| format!("<chart:domain table:cell-range-address=\"{}\"/>", esc(&a)))
            .collect();
            let Some(vals) = at(&mut own, &name, if g.kind == Kind::Bubble { &s.sizes } else { &s.vals }, true) else { continue };
            let label = if !sheet {
                let c = ref_name(0, own.cols.len() as u32 - 1);
                format!(" chart:label-cell-address=\"local-table.{c}:local-table.{c}\"")
            } else if let Some(a) = s.name.cells.as_deref().and_then(address) {
                format!(" chart:label-cell-address=\"{}\"", esc(&a))
            } else if !name.is_empty() {
                format!(" loext:label-string=\"{}\"", esc(&name))
            } else {
                String::new()
            };
            let (l, f) = s.labels.as_ref().map(|l| (letters(&l.letters), l.format.clone())).unwrap_or_default();
            // The colour of marks is the fill of a series with lines.
            let lines = matches!(g.kind, Kind::Line | Kind::Scatter | Kind::Radar) && !g.filled;
            let style = st.of(&series_props(s, g.kind), &(stroke(&s.line) + &fill(if lines { &s.mark_fill } else { &s.fill })), &l, &f);
            let axis = if g.second { "secondary-y" } else { "primary-y" };
            let _ = write!(body, "<chart:series{style} chart:values-cell-range-address=\"{}\"{label} chart:class=\"{}\" chart:attached-axis=\"{axis}\">", esc(&vals), class(if g.kind == Kind::Doughnut { Kind::Pie } else { g.kind }, g.filled));
            body.extend(domains);
            if let Some(t) = &s.trend {
                let _ = write!(body, "<chart:regression-curve{}/>", st.of(" chart:regression-type=\"linear\"", &stroke(t), "", ""));
            }
            let mut next = 0;
            let mut points = s.points.clone();
            points.sort_unstable();
            points.dedup_by_key(|p| p.0);
            for (i, c) in points {
                if i > next {
                    let _ = write!(body, "<chart:data-point chart:repeated=\"{}\"/>", i - next);
                }
                let _ = write!(body, "<chart:data-point{}/>", st.of("", &fill(&Ink::Own(c)), "", ""));
                next = i + 1;
            }
            body += "</chart:series>";
        }
    }
    let gaps = format!(" chart:gap-width=\"{}\" chart:overlap=\"{}\"", first.gap, first.overlap);
    // The parts of a pie go clockwise when the axis goes backward.
    let val = Axis { reversed: if matches!(first.kind, Kind::Pie | Kind::Doughnut) { !first.ccw } else { p.val.reversed }, ..p.val.clone() };
    let mut axes = st.axis(&p.cat, "x", "primary-x", "", &cats, size) + &st.axis(&val, "y", "primary-y", &gaps, "", size);
    if p.groups.iter().any(|g| g.second) {
        axes += &st.axis(&p.val2, "y", "secondary-y", &gaps, "", size);
    }
    let place = p.place.map(|([x, y, w, h], inner)| (format!(" svg:x=\"{:.2}pt\" svg:y=\"{:.2}pt\" svg:width=\"{:.2}pt\" svg:height=\"{:.2}pt\"", x * size.0, y * size.1, w * size.0, h * size.1), inner));
    let (outer, inner) = match place {
        Some((a, true)) => (a.clone(), format!("<chart:coordinate-region{a}/>")),
        Some((a, false)) => (a, String::new()),
        None => Default::default(),
    };
    let stacks = ["", " chart:stacked=\"true\"", " chart:stacked=\"true\" chart:percentage=\"true\""][usize::from(first.stack.min(2))];
    let area = st.of(&format!(" chart:vertical=\"{}\"{stacks} chart:angle-offset=\"{}\" chart:auto-position=\"{}\" chart:include-hidden-cells=\"false\" chart:treat-empty-cells=\"leave-gap\"", first.kind == Kind::Bar, (90.0 - first.angle).rem_euclid(360.0), p.place.is_none()), "", "", "");
    let wall = match &p.area_back {
        Ink::Usual => String::new(),
        f => format!("<chart:wall{}/>", st.of("", &fill(f), "", "")),
    };
    let title = p.title.as_ref().map(|t| st.words("title", t, size)).unwrap_or_default();
    let legend = p.legend.as_ref().map(|l| {
        let side = match l.side.as_str() {
            "l" => "start",
            "t" => "top",
            "b" => "bottom",
            "tr" => "top-end",
            _ => "end",
        };
        let at = l.place.map_or(String::new(), |[x, y, w, h]| format!(" svg:x=\"{:.2}pt\" svg:y=\"{:.2}pt\" svg:width=\"{:.2}pt\" svg:height=\"{:.2}pt\"", x * size.0, y * size.1, w * size.0, h * size.1));
        format!("<chart:legend chart:legend-position=\"{side}\"{at}{}/>", st.of(if l.place.is_some() { " chart:auto-position=\"false\"" } else { "" }, "", &letters(&l.letters), ""))
    });
    let whole = st.of("", &(fill(&p.back) + &stroke(&p.frame)), &letters(&p.letters), "");
    let from = if sheet { " xlink:href=\"..\" xlink:type=\"simple\"" } else { "" };
    ranges.dedup();
    let ranges = esc(&ranges.join(" "));
    let used = if sheet { format!(" table:cell-range-address=\"{ranges}\"") } else { String::new() };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {SPACES} office:version=\"1.3\"><office:automatic-styles>{}</office:automatic-styles><office:body><office:chart>\
<chart:chart svg:width=\"{:.2}pt\" svg:height=\"{:.2}pt\"{from} chart:class=\"{}\"{whole}>{title}{}<chart:plot-area{area}{used}{outer}>{inner}{axes}{body}{wall}</chart:plot-area>{}</chart:chart></office:chart></office:body></office:document-content>",
        st.xml,
        size.0,
        size.1,
        class(first.kind, first.filled),
        legend.unwrap_or_default(),
        own.xml()
    );
    Some((xml, ranges))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{Group, Legend};

    fn cells(f: &str, v: &[&str], number: bool) -> Cells {
        Cells { cells: (!f.is_empty()).then(|| f.into()), values: v.iter().map(|v| Some(v.to_string())).collect(), number, ..Default::default() }
    }

    fn plot(sheet: bool) -> Plot {
        let f = |t: &'static str| if sheet { t } else { "" };
        let stroke = Ink::Own(Stroke { color: 0xFF11_2233, width: 2.0, dash: Vec::new() });
        let s = Series {
            name: cells(f("'My data'!$B$1:$B$1"), &["A & B"], false),
            cats: cells(f("'My data'!$A$2:$A$3"), &["x", "y"], false),
            vals: cells(f("'My data'!$B$2:$B$3"), &["1.5", "-2"], true),
            fill: Ink::Own(0x80FF_0000),
            line: stroke.clone(),
            points: vec![(1, 0xFF00_FF00)],
            labels: Some(Labels { value: true, at: "outEnd".into(), format: "0.00".into(), ..Default::default() }),
            ..Default::default()
        };
        let line = Series { vals: cells(f("'My data'!$C$2:$C$3"), &["3", "4"], true), order: 1, points: Vec::new(), mark: Mark::Diamond, mark_size: 7.0, mark_fill: Ink::Own(0xFF01_0203), fill: Ink::Usual, smooth: true, ..s.clone() };
        let letters = Letters { size: 12.0, bold: Some(true), italic: true, color: Some(0xFF44_5566), font: Some("Arial".into()), turn: None };
        let axis = Axis { min: Some(-3.0), max: Some(4.0), step: Some(0.5), grid: Some(stroke.clone()), line: stroke.clone(), ticks: 1, letters: Letters { turn: Some(45.0), ..letters.clone() }, title: Some(Words { text: "Up".into(), letters: letters.clone(), at: None }), ..Default::default() };
        Plot {
            groups: vec![Group { kind: Kind::Column, stack: 1, gap: 40.0, overlap: 100.0, series: vec![s], ..Default::default() }, Group { kind: Kind::Line, stack: 1, second: true, series: vec![line], ..Default::default() }],
            title: Some(Words { text: "Two\nlines".into(), letters: letters.clone(), at: Some((0.25, 0.5)) }),
            legend: Some(Legend { side: "b".into(), letters: letters.clone(), ..Default::default() }),
            cat: Axis { step: None, ..axis.clone() },
            val: axis.clone(),
            val2: Axis { grid: None, reversed: true, ..axis },
            back: Ink::Own(0xFFFF_FFFF),
            frame: Ink::None,
            area_back: Ink::None,
            letters,
            place: Some(([0.125, 0.25, 0.5, 0.5], true)),
            ..Default::default()
        }
    }

    #[test]
    fn a_chart_document_reads_as_the_same_chart() {
        for sheet in [true, false] {
            let p = plot(sheet);
            let (xml, ranges) = write(&p, (400.0, 200.0)).unwrap();
            let back = crate::odf_plot::read(&crate::xml::parse(xml.as_bytes()).unwrap(), &Default::default()).unwrap();
            assert_eq!(!ranges.is_empty(), sheet);
            assert_eq!((&back.title, &back.cat, &back.val, &back.val2), (&p.title, &p.cat, &p.val, &p.val2));
            assert_eq!((&back.back, &back.frame, &back.area_back, &back.letters, back.place), (&p.back, &p.frame, &p.area_back, &p.letters, p.place));
            assert_eq!(back.legend, p.legend);
            for (a, b) in back.groups.iter().zip(&p.groups) {
                assert_eq!((a.kind, a.stack, a.second), (b.kind, b.stack, b.second));
                let (x, y) = (&a.series[0], &b.series[0]);
                assert_eq!((&x.name.cells, &x.cats.cells, &x.vals.cells), (&y.name.cells, &y.cats.cells, &y.vals.cells));
                if !sheet {
                    assert_eq!((&x.name.values, &x.cats.values, &x.vals.values), (&y.name.values, &y.cats.values, &y.vals.values));
                }
                assert_eq!((&x.fill, &x.line, x.mark, x.mark_size, &x.points, x.smooth), (&y.fill, &y.line, y.mark, y.mark_size, &y.points, y.smooth));
                assert_eq!(x.labels.as_ref().map(|l| (l.value, l.at.clone(), l.format.clone())), y.labels.as_ref().map(|l| (l.value, l.at.clone(), l.format.clone())));
            }
        }
    }
}
