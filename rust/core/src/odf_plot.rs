//! The look of a chart of an OpenDocument file (`office:chart`), for the drawer of all charts.

use crate::plot::{Axis, Cells, Group, Ink, Kind, Labels, Legend, Letters, Mark, Plot, Series, Stroke, Words};
use crate::slides::style::{odf_len_pt, odf_share};
use crate::xml::Node;
use std::collections::HashMap;

/// The colours that LibreOffice gives to series.
const COLORS: [u32; 12] = [0xFF00_4586, 0xFFFF_420E, 0xFFFF_D320, 0xFF57_9D1C, 0xFF7E_0021, 0xFF83_CAFF, 0xFF31_4004, 0xFFAE_CF00, 0xFF4B_1F6F, 0xFFFF_950E, 0xFFC5_000B, 0xFF00_84D1];

const MAX_CELLS: usize = 32_000;

/// One colour for each gradient ("gradient:name"), pattern of lines ("hatch:name") and picture ("bitmap:name") that styles
/// name: the parts of a chart are drawn with plain colours, and this one is nearest to what the file shows.
pub(crate) type Means = HashMap<String, u32>;

fn mix(a: u32, b: u32, share: f32) -> u32 {
    [16, 8, 0].iter().fold(0xFF, |o, s| o << 8 | (((a >> s) & 255) as f32 * (1.0 - share) + ((b >> s) & 255) as f32 * share).round() as u32)
}

pub(crate) fn means_of(roots: &[&Node], picture: &dyn Fn(&str) -> Option<u32>) -> Means {
    use crate::slides::style::Fill;
    let mut out = Means::new();
    let steps = |stops: &[(f32, u32)]| {
        let mut sum = [0f32; 3];
        for w in stops.windows(2) {
            let part = (w[1].0 - w[0].0).max(0.0) / 2.0;
            for (k, s) in [16, 8, 0].iter().enumerate() {
                sum[k] += part * (((w[0].1 >> s) & 255) + ((w[1].1 >> s) & 255)) as f32;
            }
        }
        sum.iter().fold(0xFF, |o, v| o << 8 | (v.round() as u32).min(255))
    };
    for root in roots {
        let mut put = |kind: &str, n: &Node, c: Option<u32>| {
            if let (Some(name), Some(c)) = (n.attr("draw:name"), c) {
                out.insert(format!("{kind}:{name}"), c);
            }
        };
        for g in root.all("draw:gradient") {
            put("gradient", g, match crate::slides::style::gradient_from_odf(crate::slides::odp::mixed_xml(g).as_bytes()) {
                Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => Some(steps(&stops)),
                Some(Fill::Solid(c)) => Some(c),
                _ => None,
            });
        }
        for h in root.all("draw:hatch") {
            // Lines of about a hair's width: they cover more when they are close together.
            let far = h.attr("draw:distance").and_then(odf_len_pt).unwrap_or(4.0).max(0.5);
            let ways = match h.attr("draw:style") { Some("double") => 2.0, Some("triple") => 3.0, _ => 1.0 };
            put("hatch", h, hex(h.attr("draw:color")).map(|c| mix(0xFFFF_FFFF, c, (ways * 0.75 / far).clamp(0.05, 0.9))));
        }
        for o in root.all("draw:opacity") {
            // The middle of the steps, from 0 to 255.
            let end = |a: &str| o.attr(a).and_then(odf_share).unwrap_or(1.0).clamp(0.0, 1.0);
            put("opacity", o, Some(((end("draw:start") + end("draw:end")) * 127.5).round() as u32));
        }
        for i in root.all("draw:fill-image") {
            put("bitmap", i, i.attr("xlink:href").and_then(picture));
        }
    }
    out
}

/// The styles of the chart and the cells of its own table.
struct Book<'a> {
    means: &'a Means,
    styles: HashMap<&'a str, &'a Node>,
    formats: HashMap<String, &'a Node>,
    rows: Vec<Vec<(String, Option<String>)>>,
    /// The first cell in `rows` for the cells of a sheet.
    from: HashMap<String, (usize, usize)>,
}

fn words(n: &Node) -> String {
    n.all("text:p").iter().map(|p| crate::slides::odp::words_of(p)).collect::<Vec<_>>().join("\n")
}

fn hex(v: Option<&str>) -> Option<u32> {
    let v = v?.strip_prefix('#').filter(|v| v.len() == 6)?;
    u32::from_str_radix(v, 16).ok().map(|c| 0xFF00_0000 | c)
}

fn share(v: Option<&str>) -> Option<f32> {
    v.and_then(odf_share)
}

fn num(v: Option<&str>) -> Option<f64> {
    v?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A cell name such as "$B$12" as (row, column) from 0.
fn cell(t: &str) -> Option<(usize, usize)> {
    let t = t.rsplit('.').next()?.replace('$', "");
    let split = t.find(|c: char| c.is_ascii_digit())?;
    let col = t[..split].bytes().try_fold(0usize, |a, c| c.is_ascii_alphabetic().then(|| a * 26 + usize::from(c.to_ascii_uppercase() - b'A') + 1))?;
    let row = t[split..].parse::<usize>().ok()?;
    (col > 0 && row > 0 && col < 20_000).then(|| (row - 1, col - 1))
}

/// The ranges of a list, which has spaces between them; the name of a sheet can have spaces in its quotes.
fn ranges(t: &str) -> Vec<&str> {
    let mut quoted = false;
    t.split(|c: char| {
        quoted ^= c == '\'';
        c == ' ' && !quoted
    })
    .filter(|p| !p.is_empty())
    .collect()
}

/// The text or the number of a cell.
fn value(t: &str, v: &Option<String>, number: bool) -> Option<String> {
    let v = if number { v.clone().or_else(|| t.trim().parse::<f64>().ok().map(|_| t.trim().to_string())) } else { Some(t.to_string()) };
    v.filter(|v| v != "NaN")
}

/// "Sheet1.$B$2:.$B$5" as "Sheet1!$B$2:$B$5".
fn reference(t: &str) -> Option<String> {
    let parts = ranges(t);
    if parts.len() > 1 {
        // Ranges that follow each other in one row or column are one range; there is no reference to other lists.
        let ends = |p: &str| p.split_once(':').map_or_else(|| Some((cell(p)?, cell(p)?)), |(a, b)| Some((cell(a)?, cell(b)?)));
        for w in parts.windows(2) {
            let (a, b) = (ends(w[0])?.1, ends(w[1])?.0);
            if (b.0, b.1) != (a.0 + 1, a.1) && (b.0, b.1) != (a.0, a.1 + 1) {
                return None;
            }
        }
        let (first, last) = (parts[0], parts[parts.len() - 1]);
        return reference(&format!("{}:{}", first.split_once(':').map_or(first, |f| f.0), last.split_once(':').map_or(last, |l| l.1)));
    }
    let t = parts.first()?.trim_start_matches('$');
    // The dot after the name of the sheet; the name can stand in quotes.
    let cut = if t.starts_with('\'') { t[1..].find("'.").map(|i| i + 2) } else { t.find('.') }?;
    let (name, rest) = (t[..cut].trim_start_matches('$'), &t[cut + 1..]);
    let (a, b) = rest.split_once(':').map_or((rest, None), |(a, b)| (a, Some(b)));
    let b = b.map(|b| b.rsplit('.').next().unwrap_or(b));
    Some(match b {
        Some(b) => format!("{name}!{a}:{b}"),
        None => format!("{name}!{a}"),
    })
}

impl<'a> Book<'a> {
    fn style(&self, n: &Node) -> Option<&'a Node> {
        self.styles.get(n.attr("chart:style-name")?).copied()
    }

    fn prop(&self, n: &Node, el: &str, a: &str) -> Option<&'a str> {
        self.style(n)?.child(el)?.attr(a)
    }

    fn chart(&self, n: &Node, a: &str) -> Option<&'a str> {
        self.prop(n, "style:chart-properties", a)
    }

    fn drawn(&self, n: &Node, a: &str) -> Option<&'a str> {
        self.prop(n, "style:graphic-properties", a)
    }

    fn fill(&self, n: &Node) -> Ink<u32> {
        let named = |kind: &str, a: &str| self.drawn(n, a).and_then(|v| self.means.get(&format!("{kind}:{v}"))).copied();
        let a = named("opacity", "draw:opacity-name").or_else(|| share(self.drawn(n, "draw:opacity")).map(|a| (a.clamp(0.0, 1.0) * 255.0).round() as u32)).unwrap_or(255);
        let c = match self.drawn(n, "draw:fill") {
            Some("gradient") => named("gradient", "draw:fill-gradient-name"),
            Some("hatch") => named("hatch", "draw:fill-hatch-name"),
            Some("bitmap") => named("bitmap", "draw:fill-image-name"),
            _ => None,
        }
        .or_else(|| hex(self.drawn(n, "draw:fill-color")));
        match (self.drawn(n, "draw:fill"), c) {
            (Some("none"), _) => Ink::None,
            (_, Some(c)) => Ink::Own((c & 0xFF_FFFF) | a << 24),
            _ => Ink::Usual,
        }
    }

    fn stroke(&self, n: &Node) -> Ink<Stroke> {
        let kind = self.drawn(n, "draw:stroke");
        if kind == Some("none") {
            return Ink::None;
        }
        let (color, width) = (hex(self.drawn(n, "svg:stroke-color")), self.drawn(n, "svg:stroke-width").and_then(odf_len_pt));
        if color.is_none() && width.is_none() && kind.is_none() {
            return Ink::Usual;
        }
        let dash = if kind == Some("dash") { vec![4.0, 3.0] } else { Vec::new() };
        // A line without a width is as thin as can be seen.
        Ink::Own(Stroke { color: color.unwrap_or(0xFF00_0000), width: width.filter(|w| *w > 0.0).unwrap_or(0.5).clamp(0.1, 100.0), dash })
    }

    fn letters(&self, n: &Node) -> Letters {
        let t = |a: &str| self.prop(n, "style:text-properties", a);
        Letters {
            size: t("fo:font-size").and_then(odf_len_pt).unwrap_or(0.0).clamp(0.0, 1000.0),
            bold: t("fo:font-weight").map(|w| w == "bold" || w.parse::<i32>().is_ok_and(|v| v >= 600)),
            italic: matches!(t("fo:font-style"), Some("italic" | "oblique")),
            color: hex(t("fo:color")),
            font: t("fo:font-family").or_else(|| t("style:font-name")).map(|f| f.split(',').next().unwrap_or(f).trim().trim_matches(|c| c == '\'' || c == '"').to_string()).filter(|f| !f.is_empty()),
            turn: num(self.chart(n, "style:rotation-angle")).filter(|v| *v != 0.0).map(|v| if v > 180.0 { 360.0 - v } else { -v } as f32),
        }
    }

    fn format(&self, n: &Node) -> String {
        let Some(name) = self.style(n).and_then(|s| s.attr("style:data-style-name")) else { return String::new() };
        if self.chart(n, "chart:link-data-style-to-source") == Some("true") {
            return String::new();
        }
        self.formats.get(name).map_or(String::new(), |d| crate::odf_numfmt::code_of(d, &self.formats)).replace("General", "")
    }

    /// The cells of an address with the values that the file keeps for them.
    fn cells(&self, address: Option<&str>, number: bool) -> Cells {
        let Some(address) = address.filter(|a| !a.trim().is_empty()) else { return Cells::default() };
        let local = address.contains("local-table");
        let mut values = Vec::new();
        // The table of the chart says for its cells which ones of the sheet they come from.
        if let Some(&(row, col)) = self.from.get(address.trim()).filter(|_| !local) {
            let count: usize = ranges(address).iter().filter_map(|p| {
                let (a, b) = p.split_once(':').unwrap_or((p, p));
                let (a, b) = (cell(a)?, cell(b)?);
                Some((a.0.abs_diff(b.0) + 1).saturating_mul(a.1.abs_diff(b.1) + 1))
            }).sum();
            let across = row + count > self.rows.len();
            values.extend((0..count.min(MAX_CELLS)).map_while(|k| self.rows.get(if across { row } else { row + k })?.get(if across { col + k } else { col })).map(|(t, v)| value(t, v, number)));
        }
        for part in ranges(address).into_iter().filter(|_| local) {
            let (a, b) = part.split_once(':').unwrap_or((part, part));
            let (Some(a), Some(b)) = (cell(a), cell(b)) else { continue };
            for r in a.0.min(b.0)..=a.0.max(b.0) {
                for c in a.1.min(b.1)..=a.1.max(b.1) {
                    if values.len() >= MAX_CELLS || r >= self.rows.len() {
                        break;
                    }
                    let v = self.rows.get(r).and_then(|r| r.get(c));
                    values.push(v.and_then(|(t, v)| value(t, v, number)));
                }
            }
        }
        Cells { cells: if local { None } else { reference(address) }, values, format: String::new(), number }
    }

    fn title(&self, n: Option<&Node>, size: (f32, f32)) -> Option<Words> {
        let n = n?;
        let text = words(n);
        let at = |a: &str, side: f32| n.attr(a).and_then(odf_len_pt).filter(|_| side > 0.0).map(|v| v / side);
        (!text.trim().is_empty()).then(|| Words { text, letters: self.letters(n), at: at("svg:x", size.0).zip(at("svg:y", size.1)) })
    }

    fn axis(&self, n: Option<&Node>, size: (f32, f32)) -> Axis {
        let Some(n) = n else { return Axis { hidden: true, ..Axis::default() } };
        let c = |a: &str| self.chart(n, a);
        let yes = |a: &str| c(a) == Some("true");
        let grid = n.kids("chart:grid").find(|g| g.attr("chart:class") != Some("minor"));
        Axis {
            min: num(c("chart:minimum")),
            max: num(c("chart:maximum")),
            step: num(c("chart:interval-major")).filter(|v| *v > 0.0),
            log: yes("chart:logarithmic").then_some(10.0),
            reversed: yes("chart:reverse-direction"),
            hidden: c("chart:visible") == Some("false"),
            no_text: c("chart:display-label") != Some("true"),
            grid: grid.map(|g| self.stroke(g)),
            line: self.stroke(n),
            ticks: u8::from(yes("chart:tick-marks-major-outer")) | u8::from(yes("chart:tick-marks-major-inner")) << 1,
            letters: self.letters(n),
            format: self.format(n),
            title: self.title(n.child("chart:title"), size),
            on_place: false,
        }
    }

    fn labels(&self, n: &Node) -> Option<Labels> {
        let c = |a: &str| self.chart(n, a);
        let number = c("chart:data-label-number").unwrap_or("none");
        let out = Labels {
            value: matches!(number, "value" | "value-and-percentage"),
            percent: matches!(number, "percentage" | "value-and-percentage"),
            category: c("chart:data-label-text") == Some("true"),
            series: c("loext:data-label-series") == Some("true") || c("chart:data-label-series") == Some("true"),
            at: match c("chart:label-position") {
                Some("center") => "ctr",
                Some("inside") => "inEnd",
                Some("near-origin") => "inBase",
                Some("outside") => "outEnd",
                Some("top") => "t",
                Some("bottom") => "b",
                Some("left") => "l",
                Some("right") => "r",
                _ => "",
            }
            .into(),
            format: self.format(n),
            letters: self.letters(n),
        };
        (out.value || out.percent || out.category || out.series).then_some(out)
    }

    fn mark(&self, n: &Node) -> Mark {
        match self.chart(n, "chart:symbol-type") {
            Some("none") => Mark::None,
            Some("named-symbol") => match self.chart(n, "chart:symbol-name").unwrap_or("") {
                "square" => Mark::Square,
                "diamond" => Mark::Diamond,
                "circle" => Mark::Circle,
                "x" | "asterisk" | "star" => Mark::Cross,
                "plus" => Mark::Plus,
                "horizontal-bar" | "vertical-bar" => Mark::Dash,
                _ => Mark::Triangle,
            },
            _ => Mark::Usual,
        }
    }
}

fn kind_of(class: Option<&str>, across: bool) -> Option<Kind> {
    Some(match class?.rsplit(':').next()? {
        "bar" if across => Kind::Bar,
        "bar" => Kind::Column,
        "line" => Kind::Line,
        "area" => Kind::Area,
        "circle" => Kind::Pie,
        "ring" => Kind::Doughnut,
        "scatter" => Kind::Scatter,
        "bubble" => Kind::Bubble,
        "radar" | "filled-radar" => Kind::Radar,
        "stock" => Kind::Stock,
        _ => return None,
    })
}

/// The chart of a chart document. None: there is none in it, or it says no cells for its series.
pub(crate) fn read(root: &Node, means: &Means) -> Option<Plot> {
    let chart = root.all("chart:chart").into_iter().next()?;
    let area = chart.child("chart:plot-area")?;
    let mut book = Book {
        means,
        styles: root.all("style:style").into_iter().filter_map(|s| Some((s.attr("style:name")?, s))).collect(),
        formats: ["number", "date", "time", "percentage", "currency", "boolean", "text"]
            .iter()
            .flat_map(|k| root.all(&format!("number:{k}-style")))
            .filter_map(|s| Some((s.attr("style:name")?.to_string(), s)))
            .collect(),
        rows: Vec::new(),
        from: HashMap::new(),
    };
    for r in chart.children.iter().filter(|c| c.name == "table:table").flat_map(|t| t.all("table:table-row")).take(MAX_CELLS) {
        let mut row = Vec::new();
        for c in r.children.iter().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell") {
            let n = c.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
            if let Some(d) = c.child("draw:g").and_then(|g| g.child("svg:desc")).map(|d| d.text.trim()).filter(|d| !d.is_empty()) {
                book.from.entry(d.to_string()).or_insert((book.rows.len(), row.len()));
            }
            for _ in 0..n {
                row.push((words(c), c.attr("office:value").map(str::to_string)));
            }
        }
        book.rows.push(row);
    }
    let len = |n: &Node, a: &str| n.attr(a).and_then(odf_len_pt).unwrap_or(0.0);
    let size = (len(chart, "svg:width"), len(chart, "svg:height"));
    let across = book.chart(area, "chart:vertical") == Some("true");
    let main = kind_of(chart.attr("chart:class"), across)?;
    let axis = |d: &str, second: bool| {
        area.kids("chart:axis").filter(|a| a.attr("chart:dimension") == Some(d)).find(|a| a.attr("chart:name").is_some_and(|n| n.starts_with("secondary")) == second)
    };
    let x = axis("x", false);
    let cats = book.cells(area.all("chart:categories").first().and_then(|c| c.attr("table:cell-range-address")), false);
    let part = |n: &Node| {
        let (w, h) = (len(n, "svg:width"), len(n, "svg:height"));
        let b = [len(n, "svg:x") / size.0, len(n, "svg:y") / size.1, w / size.0, h / size.1];
        (w > 0.0 && h > 0.0 && size.0 > 0.0 && size.1 > 0.0 && b.iter().all(|v| (-0.5..=1.5).contains(v))).then_some(b)
    };
    let place = area.children.iter().find(|c| c.name.ends_with("coordinate-region")).and_then(part).map(|b| (b, true)).or_else(|| part(area).map(|b| (b, false)));
    let y = axis("y", false);
    let mut out = Plot {
        title: book.title(chart.child("chart:title"), size),
        cat: book.axis(x, size),
        val: book.axis(y, size),
        val2: book.axis(axis("y", true), size),
        back: book.fill(chart),
        frame: book.stroke(chart),
        area_back: area.child("chart:wall").map_or(Ink::Usual, |w| book.fill(w)),
        letters: Some(book.letters(chart)).map(|l| Letters { size: if l.size > 0.0 { l.size } else { 10.0 }, ..l }).unwrap_or_default(),
        accents: COLORS.to_vec(),
        place,
        ..Plot::default()
    };
    out.cat.on_place = matches!(main, Kind::Scatter | Kind::Bubble | Kind::Area);
    let stack = if book.chart(area, "chart:percentage") == Some("true") { 2 } else { u8::from(book.chart(area, "chart:stacked") == Some("true")) };
    // The values of a pie go clockwise when their axis goes backward.
    let pie = matches!(main, Kind::Pie | Kind::Doughnut);
    let ccw = pie && !out.val.reversed;
    out.val.reversed &= !pie;
    let filled = chart.attr("chart:class") == Some("chart:filled-radar");
    let mut shared: Option<Cells> = None;
    let mut groups: Vec<Group> = Vec::new();
    for (i, s) in area.kids("chart:series").enumerate().take(250) {
        let own = kind_of(s.attr("chart:class"), across);
        // A ring is written with circles in it.
        let kind = match (main, own) {
            (Kind::Doughnut | Kind::Stock, _) | (_, None) => main,
            (_, Some(k)) => k,
        };
        let second = s.attr("chart:attached-axis").is_some_and(|a| a.starts_with("secondary"));
        let domains: Vec<Cells> = s.kids("chart:domain").map(|d| book.cells(d.attr("table:cell-range-address"), true)).collect();
        let vals = book.cells(s.attr("chart:values-cell-range-address"), true);
        let (mut xs, mut ys, mut sizes) = (Cells::default(), vals.clone(), Cells::default());
        match kind {
            Kind::Scatter => {
                if let Some(d) = domains.into_iter().next() {
                    shared = Some(d);
                }
                xs = shared.clone().unwrap_or_default();
            }
            Kind::Bubble => {
                let mut d = domains.into_iter();
                ys = d.next().unwrap_or_default();
                if let Some(d) = d.next() {
                    shared = Some(d);
                }
                xs = shared.clone().unwrap_or_default();
                sizes = vals;
            }
            _ => {}
        }
        let mut points = Vec::new();
        let mut at = 0usize;
        for p in s.kids("chart:data-point") {
            let n = p.attr("chart:repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
            if let Ink::Own(c) = book.fill(p) {
                points.extend((at..(at + n).min(MAX_CELLS)).map(|k| (k, c)));
            }
            at = at.saturating_add(n);
        }
        let lines = matches!(kind, Kind::Line | Kind::Scatter | Kind::Radar);
        let line = book.stroke(s);
        let mut fill = book.fill(s);
        if lines && !filled {
            fill = Ink::Usual;
        }
        let color = match &line {
            Ink::Own(s) => Some(s.color),
            _ => None,
        };
        let series = Series {
            name: match s.attr("loext:label-string") {
                Some(t) if s.attr("chart:label-cell-address").is_none() => Cells { values: vec![Some(t.to_string())], ..Cells::default() },
                _ => book.cells(s.attr("chart:label-cell-address"), false),
            },
            cats: cats.clone(),
            vals: ys,
            xs,
            sizes,
            order: i,
            fill,
            mark: if lines { book.mark(s) } else { Mark::Usual },
            mark_size: book.chart(s, "chart:symbol-width").and_then(odf_len_pt).unwrap_or(0.0).clamp(0.0, 100.0),
            mark_fill: hex(book.drawn(s, "draw:fill-color")).or(color).map_or(Ink::Usual, Ink::Own),
            smooth: book.chart(s, "chart:interpolation").or_else(|| book.chart(area, "chart:interpolation")).is_some_and(|v| v != "none"),
            points,
            explode: num(book.chart(s, "chart:pie-offset")).unwrap_or(0.0).clamp(0.0, 400.0) as f32,
            labels: book.labels(s),
            trend: s.child("chart:regression-curve").map(|r| book.stroke(r)),
            line,
        };
        let gap = |a: &str, or: f32| y.and_then(|y| num(book.chart(y, a))).map_or(or, |v| v as f32);
        match groups.last_mut().filter(|g| g.kind == kind && g.second == second) {
            Some(g) => g.series.push(series),
            None => groups.push(Group {
                kind,
                stack: if matches!(kind, Kind::Column | Kind::Bar | Kind::Area | Kind::Line) { stack } else { 0 },
                gap: gap("chart:gap-width", 100.0).clamp(0.0, 600.0),
                overlap: gap("chart:overlap", if stack > 0 { 100.0 } else { 0.0 }).clamp(-100.0, 100.0),
                hole: 50.0,
                angle: (90.0 - num(book.chart(area, "chart:angle-offset")).unwrap_or(90.0) as f32).rem_euclid(360.0),
                ccw,
                vary: matches!(kind, Kind::Pie | Kind::Doughnut),
                second,
                filled,
                series: vec![series],
            }),
        }
    }
    // Marks of a line show only when the file asks for them.
    for s in groups.iter_mut().filter(|g| matches!(g.kind, Kind::Line | Kind::Radar)).flat_map(|g| &mut g.series) {
        if s.mark == Mark::Usual && s.mark_size == 0.0 {
            s.mark = Mark::None;
        }
    }
    if groups.iter().flat_map(|g| &g.series).all(|s| s.vals.values.is_empty() && s.vals.cells.is_none()) {
        return None;
    }
    out.groups = groups;
    out.legend = chart.child("chart:legend").map(|l| {
        let at = |a: &str, side: f32| l.attr(a).and_then(odf_len_pt).filter(|_| side > 0.0).map(|v| v / side);
        let own = at("svg:x", size.0).zip(at("svg:y", size.1)).zip(at("svg:width", size.0).or_else(|| at("chartooo:width", size.0)).zip(at("svg:height", size.1).or_else(|| at("chartooo:height", size.1))));
        Legend {
            side: match l.attr("chart:legend-position") {
                Some("start") => "l",
                Some("top") => "t",
                Some("bottom") => "b",
                Some("top-end") => "tr",
                _ => "r",
            }
            .into(),
            letters: book.letters(l),
            over: false,
            gone: Vec::new(),
            place: own.filter(|_| book.chart(l, "chart:auto-position") == Some("false")).map(|((x, y), (w, h))| [x, y, w, h]),
        }
    });
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &str = r##"<office:document-content><office:automatic-styles>
<number:percentage-style style:name="N1"><number:number number:decimal-places="0" number:min-integer-digits="1"/><number:text>%</number:text></number:percentage-style>
<style:style style:name="a" style:family="chart"><style:chart-properties chart:vertical="true" chart:stacked="true"/></style:style>
<style:style style:name="y" style:family="chart" style:data-style-name="N1"><style:chart-properties chart:display-label="true" chart:maximum="9" chart:gap-width="80" style:rotation-angle="45"/></style:style>
<style:style style:name="s" style:family="chart"><style:chart-properties chart:data-label-number="value" chart:label-position="inside"/><style:graphic-properties draw:fill-color="#ff0000" draw:opacity="50%"/></style:style>
</office:automatic-styles><office:body><office:chart><chart:chart svg:width="100pt" svg:height="50pt" chart:class="chart:bar"><chart:title><text:p>Sales</text:p></chart:title><chart:legend chart:legend-position="bottom"/>
<chart:plot-area chart:style-name="a" svg:x="10pt" svg:y="5pt" svg:width="50pt" svg:height="25pt"><chart:axis chart:dimension="x" chart:name="primary-x"><chart:categories table:cell-range-address="local-table.$A$2:.$A$3"/></chart:axis><chart:axis chart:dimension="y" chart:name="primary-y" chart:style-name="y"><chart:grid chart:class="major"/></chart:axis>
<chart:series chart:style-name="s" chart:values-cell-range-address="local-table.$B$2:.$B$3" chart:label-cell-address="local-table.$B$1"/><chart:series chart:class="chart:line" chart:attached-axis="secondary-y" chart:values-cell-range-address="'My sheet'.$C$2:.$C$3"/></chart:plot-area>
<table:table><table:table-row><table:table-cell><text:p/></table:table-cell><table:table-cell><text:p>One</text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell office:value="3"><text:p>3,0</text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell office:value="NaN"><text:p/></table:table-cell></table:table-row></table:table></chart:chart></office:chart></office:body></office:document-content>"##;

    #[test]
    fn a_chart_has_its_kinds_values_and_looks() {
        let p = read(&crate::xml::parse(CHART.as_bytes()).unwrap(), &Means::new()).unwrap();
        assert_eq!(p.groups.iter().map(|g| (g.kind, g.stack, g.second)).collect::<Vec<_>>(), [(Kind::Bar, 1, false), (Kind::Line, 1, true)]);
        let s = &p.groups[0].series[0];
        assert_eq!((s.name.texts(), s.cats.texts()), (vec!["One".to_string()], vec!["a".to_string(), "b".into()]));
        assert_eq!(s.vals.values, [Some("3".to_string()), None]);
        assert_eq!((s.fill.clone(), s.labels.as_ref().unwrap().at.as_str()), (Ink::Own(0x80FF_0000), "inEnd"));
        assert_eq!(p.groups[1].series[0].vals.cells.as_deref(), Some("'My sheet'!$C$2:$C$3"));
        assert_eq!((p.val.max, p.val.format.as_str(), p.val.letters.turn, p.groups[0].gap), (Some(9.0), "0%", Some(-45.0), 80.0));
        assert_eq!(p.place, Some(([0.1, 0.1, 0.5, 0.5], false)));
        assert_eq!((p.title.unwrap().text.as_str(), p.legend.unwrap().side.as_str()), ("Sales", "b"));
    }
}
