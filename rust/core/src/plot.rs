//! How a chart of an Office file looks: its kinds, series, colours, axes, title and legend. The readers of Word, Excel and
//! PowerPoint files make it from the chart part, and each platform draws it. In a workbook the values come from the cells
//! ([`Plot::live`]); in the others from the values that the file keeps.

use crate::xml::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Bubble,
    Radar,
    /// Lines from the highest to the lowest value of each place.
    Stock,
}

/// Cells and the values that the file keeps for them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cells {
    /// "Sheet1!$B$2:$B$9"
    pub cells: Option<String>,
    pub values: Vec<Option<String>>,
    /// The number format of the values.
    pub format: String,
    pub number: bool,
}

impl Cells {
    pub fn numbers(&self) -> Vec<f64> {
        self.values.iter().map(|v| v.as_deref().and_then(|v| v.trim().parse().ok()).unwrap_or(f64::NAN)).collect()
    }

    /// The values as they show.
    pub fn texts(&self) -> Vec<String> {
        self.values
            .iter()
            .map(|v| match v {
                None => String::new(),
                Some(v) => match v.trim().parse::<f64>() {
                    Ok(n) if self.number => shown(n, &self.format),
                    _ => v.clone(),
                },
            })
            .collect()
    }
}

/// A number in a format of Excel.
pub fn shown(v: f64, format: &str) -> String {
    if format.is_empty() || format.eq_ignore_ascii_case("general") {
        crate::numfmt::fmt((v * 1e9).round() / 1e9)
    } else {
        crate::numfmt::fmt_custom(v, format)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stroke {
    pub color: u32,
    pub width: f32,
    /// Lines and gaps, counted in widths.
    pub dash: Vec<f32>,
}

/// What a file says of a line or an area: nothing, that there is none, or its look.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Ink<T> {
    #[default]
    Usual,
    None,
    Own(T),
}

impl<T: Clone> Ink<T> {
    pub fn or(&self, usual: Option<T>) -> Option<T> {
        match self {
            Ink::Usual => usual,
            Ink::None => None,
            Ink::Own(v) => Some(v.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Letters {
    /// Points; 0 when the file does not say.
    pub size: f32,
    pub bold: Option<bool>,
    pub italic: bool,
    pub color: Option<u32>,
    pub font: Option<String>,
    /// Degrees, clockwise.
    pub turn: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mark {
    /// The kind of the chart says it.
    #[default]
    Usual,
    None,
    Circle,
    Square,
    Diamond,
    Triangle,
    Cross,
    Plus,
    Dash,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Labels {
    pub value: bool,
    pub percent: bool,
    pub category: bool,
    pub series: bool,
    /// ctr, inEnd, inBase, outEnd, t, b, l, r; empty for the usual place.
    pub at: String,
    pub format: String,
    pub letters: Letters,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Series {
    pub name: Cells,
    pub cats: Cells,
    pub vals: Cells,
    /// The x of a scatter chart, and the sizes of bubbles.
    pub xs: Cells,
    pub sizes: Cells,
    /// The number that its colour counts from.
    pub order: usize,
    pub fill: Ink<u32>,
    pub line: Ink<Stroke>,
    pub mark: Mark,
    pub mark_size: f32,
    pub mark_fill: Ink<u32>,
    pub smooth: bool,
    /// Points with a colour of their own.
    pub points: Vec<(usize, u32)>,
    pub explode: f32,
    pub labels: Option<Labels>,
    /// A straight line through the values.
    pub trend: Option<Ink<Stroke>>,
}

/// Series that are drawn in one way. A chart can have more than one group (columns with a line).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Group {
    pub kind: Kind,
    /// 0 beside each other, 1 on each other, 2 as parts of 100 %.
    pub stack: u8,
    /// The space between places, and how far bars go over each other, in per cent of a bar.
    pub gap: f32,
    pub overlap: f32,
    /// The hole of a ring and the first angle of a pie.
    pub hole: f32,
    pub angle: f32,
    /// The parts of a pie go counter-clockwise.
    pub ccw: bool,
    /// Each point has a colour of its own.
    pub vary: bool,
    /// The values count on the second axis, at the other side.
    pub second: bool,
    /// A radar with areas.
    pub filled: bool,
    pub series: Vec<Series>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Axis {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub log: Option<f64>,
    pub reversed: bool,
    pub hidden: bool,
    /// The text along the axis: none, or "low" and "high" for a place at the edge.
    pub no_text: bool,
    pub grid: Option<Ink<Stroke>>,
    pub line: Ink<Stroke>,
    /// Small lines at the marks: 0 none, 1 out of the plot, 2 into it, 3 both.
    pub ticks: u8,
    pub letters: Letters,
    pub format: String,
    pub title: Option<Words>,
    /// The other axis crosses in the middle of a place and not between two.
    pub on_place: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Words {
    pub text: String,
    pub letters: Letters,
    /// The corner as a share of the chart, when it was moved by hand.
    pub at: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Legend {
    /// r, l, t, b or tr
    pub side: String,
    pub letters: Letters,
    pub over: bool,
    /// Series that it leaves out.
    pub gone: Vec<usize>,
    pub place: Option<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plot {
    pub groups: Vec<Group>,
    pub title: Option<Words>,
    pub legend: Option<Legend>,
    /// Categories (or the x of a scatter chart), values, and the values at the other side.
    pub cat: Axis,
    pub val: Axis,
    pub val2: Axis,
    pub back: Ink<u32>,
    pub frame: Ink<Stroke>,
    pub area_back: Ink<u32>,
    pub letters: Letters,
    /// The colours that series without their own count from.
    pub accents: Vec<u32>,
    /// The place of the plot, as shares of the chart, and whether it is the box inside the axes.
    pub place: Option<([f32; 4], bool)>,
    /// The kinds that are not drawn (a surface).
    pub unknown: bool,
}

fn local(n: &Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

fn kid<'a>(n: &'a Node, t: &str) -> Option<&'a Node> {
    n.children.iter().find(|c| local(c) == t)
}

fn val<'a>(n: &'a Node, t: &str) -> Option<&'a str> {
    kid(n, t)?.attr_local("val")
}

fn num(n: &Node, t: &str) -> Option<f64> {
    val(n, t)?.trim_end_matches('%').parse().ok()
}

/// A setting that is on when its element has no value.
fn flag(n: &Node, t: &str) -> bool {
    kid(n, t).is_some_and(|c| !matches!(c.attr_local("val"), Some("0" | "false")))
}

struct Reader<'a> {
    /// The colour of an element such as a:srgbClr or a:schemeClr.
    color: &'a dyn Fn(&Node) -> Option<u32>,
}

impl Reader<'_> {
    fn one(&self, c: &Node) -> Option<u32> {
        let v = (self.color)(c)? & 0x00FF_FFFF;
        let alpha = num(c, "alpha").map_or(255.0, |a| a / 100_000.0 * 255.0);
        Some((alpha.clamp(0.0, 255.0).round() as u32) << 24 | v)
    }

    fn fill(&self, n: Option<&Node>) -> Ink<u32> {
        let Some(n) = n else { return Ink::Usual };
        if kid(n, "noFill").is_some() {
            return Ink::None;
        }
        let c = kid(n, "solidFill")
            .and_then(|f| f.children.first())
            .or_else(|| kid(n, "gradFill").and_then(|g| kid(g, "gsLst")).and_then(|l| l.children.get(l.children.len() / 2)).and_then(|s| s.children.first()))
            .or_else(|| kid(n, "pattFill").and_then(|p| kid(p, "fgClr")).and_then(|f| f.children.first()));
        c.and_then(|c| self.one(c)).map_or(Ink::Usual, Ink::Own)
    }

    fn stroke(&self, sp: Option<&Node>) -> Ink<Stroke> {
        let Some(ln) = sp.and_then(|s| kid(s, "ln")) else { return Ink::Usual };
        let width = ln.attr_local("w").and_then(|w| w.parse::<f32>().ok()).map_or(0.0, |w| (w / 12_700.0).clamp(0.0, 100.0));
        let dash = match val(ln, "prstDash") {
            Some("dash" | "sysDash") => vec![3.0, 2.0],
            Some("lgDash") => vec![8.0, 3.0],
            Some("dot" | "sysDot") => vec![1.0, 1.5],
            Some("dashDot" | "sysDashDot" | "lgDashDot") => vec![4.0, 2.0, 1.0, 2.0],
            _ => Vec::new(),
        };
        match self.fill(Some(ln)) {
            Ink::None => Ink::None,
            Ink::Own(color) => Ink::Own(Stroke { color, width, dash }),
            // A width alone: the colour is the usual one (0).
            Ink::Usual if width > 0.0 => Ink::Own(Stroke { color: 0, width, dash }),
            Ink::Usual => Ink::Usual,
        }
    }

    /// The letters of a c:txPr or a c:rich.
    fn letters(&self, n: Option<&Node>) -> Letters {
        let Some(n) = n else { return Letters::default() };
        let mut out = Letters { turn: kid(n, "bodyPr").and_then(|b| b.attr_local("rot")).and_then(|r| r.parse::<f32>().ok()).map(|r| r / 60_000.0).filter(|r| r.abs() <= 360.0), ..Letters::default() };
        let prs = n.all_local("defRPr").into_iter().chain(n.all_local("rPr"));
        for p in prs {
            if let Some(s) = p.attr_local("sz").and_then(|s| s.parse::<f32>().ok()) {
                out.size = (s / 100.0).clamp(1.0, 400.0);
            }
            if let Some(b) = p.attr_local("b") {
                out.bold = Some(matches!(b, "1" | "true"));
            }
            out.italic |= matches!(p.attr_local("i"), Some("1" | "true"));
            if let Ink::Own(c) = self.fill(Some(p)) {
                out.color = Some(c);
            }
            if let Some(f) = kid(p, "latin").and_then(|l| l.attr_local("typeface")).filter(|f| !f.starts_with('+') && !f.is_empty()) {
                out.font = Some(f.into());
            }
        }
        out
    }

    fn labels(&self, n: Option<&Node>) -> Option<Labels> {
        let n = n.filter(|n| !flag(n, "delete"))?;
        let l = Labels {
            value: flag(n, "showVal"),
            percent: flag(n, "showPercent"),
            category: flag(n, "showCatName"),
            series: flag(n, "showSerName"),
            at: val(n, "dLblPos").unwrap_or("").into(),
            format: kid(n, "numFmt").filter(|f| !matches!(f.attr_local("sourceLinked"), Some("1" | "true"))).and_then(|f| f.attr_local("formatCode")).unwrap_or("").into(),
            letters: self.letters(kid(n, "txPr")),
        };
        (l.value || l.percent || l.category || l.series).then_some(l)
    }

    fn series(&self, s: &Node, of_group: &Option<Labels>) -> Series {
        let sp = kid(s, "spPr");
        let marker = kid(s, "marker");
        Series {
            name: cells(kid(s, "tx")),
            cats: cells(kid(s, "cat")),
            vals: cells(kid(s, "val").or_else(|| kid(s, "yVal"))),
            xs: cells(kid(s, "xVal")),
            sizes: cells(kid(s, "bubbleSize")),
            order: num(s, "idx").map_or(0, |v| v.max(0.0) as usize),
            fill: self.fill(sp),
            line: self.stroke(sp),
            mark: match marker.and_then(|m| val(m, "symbol")) {
                Some("none") => Mark::None,
                Some("circle" | "dot") => Mark::Circle,
                Some("square") => Mark::Square,
                Some("diamond") => Mark::Diamond,
                Some("triangle") => Mark::Triangle,
                Some("x" | "star") => Mark::Cross,
                Some("plus") => Mark::Plus,
                Some("dash") => Mark::Dash,
                _ => Mark::Usual,
            },
            mark_size: marker.and_then(|m| num(m, "size")).map_or(0.0, |v| v as f32),
            mark_fill: self.fill(marker.and_then(|m| kid(m, "spPr"))),
            smooth: flag(s, "smooth"),
            points: s
                .children
                .iter()
                .filter(|c| local(c) == "dPt")
                .filter_map(|d| Some((num(d, "idx")? as usize, if let Ink::Own(c) = self.fill(kid(d, "spPr")) { c } else { return None })))
                .collect(),
            explode: num(s, "explosion").unwrap_or(0.0) as f32,
            labels: match kid(s, "dLbls") {
                Some(l) => self.labels(Some(l)),
                None => of_group.clone(),
            },
            trend: kid(s, "trendline").filter(|t| val(t, "trendlineType") == Some("linear")).map(|t| self.stroke(kid(t, "spPr"))),
        }
    }

    fn axis(&self, a: &Node) -> Axis {
        let sc = kid(a, "scaling");
        let n = |t: &str| sc.and_then(|s| num(s, t));
        Axis {
            min: n("min"),
            max: n("max"),
            step: num(a, "majorUnit").filter(|v| *v > 0.0),
            log: n("logBase").filter(|b| *b > 1.0),
            reversed: sc.and_then(|s| val(s, "orientation")) == Some("maxMin"),
            hidden: flag(a, "delete"),
            no_text: val(a, "tickLblPos") == Some("none"),
            grid: kid(a, "majorGridlines").map(|g| usual_rule(self.stroke(kid(g, "spPr")))),
            line: usual_rule(self.stroke(kid(a, "spPr"))),
            ticks: match val(a, "majorTickMark") {
                Some("none") => 0,
                Some("in") => 2,
                Some("cross") => 3,
                _ => 1,
            },
            letters: self.letters(kid(a, "txPr")),
            format: kid(a, "numFmt").filter(|f| !matches!(f.attr_local("sourceLinked"), Some("1" | "true"))).and_then(|f| f.attr_local("formatCode")).unwrap_or("").into(),
            title: kid(a, "title").and_then(|t| self.title(t)),
            on_place: false,
        }
    }

    fn title(&self, t: &Node) -> Option<Words> {
        let tx = kid(t, "tx");
        let rich = tx.and_then(|x| kid(x, "rich"));
        let text = match rich {
            Some(r) => r.children.iter().filter(|p| local(p) == "p").map(|p| p.all_local("t").iter().map(|t| t.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n"),
            None => cells(tx).values.into_iter().flatten().collect::<Vec<_>>().join(" "),
        };
        Some(Words { text, letters: self.letters(rich.or_else(|| kid(t, "txPr"))), at: layout(t).map(|(p, _)| (p[0], p[1])) })
    }
}

/// Office draws the lines of a chart gray when the file says nothing about them.
fn usual_rule(s: Ink<Stroke>) -> Ink<Stroke> {
    const GRAY: u32 = 0xFF86_8686;
    match s {
        Ink::Usual => Ink::Own(Stroke { color: GRAY, width: 0.75, dash: Vec::new() }),
        Ink::Own(s) if s.color == 0 => Ink::Own(Stroke { color: GRAY, ..s }),
        s => s,
    }
}

/// c:layout with places set by hand, as x, y, width and height; and whether it is the box inside the axes.
fn layout(n: &Node) -> Option<([f32; 4], bool)> {
    let m = kid(kid(n, "layout")?, "manualLayout")?;
    let g = |t: &str| num(m, t).map(|v| v.clamp(-1.0, 1.0) as f32);
    Some(([g("x")?, g("y")?, g("w").unwrap_or(0.0), g("h").unwrap_or(0.0)], val(m, "layoutTarget") == Some("inner")))
}

/// The cells and the stored values of c:cat, c:val, c:tx and so on.
fn cells(n: Option<&Node>) -> Cells {
    let Some(n) = n else { return Cells::default() };
    let cells = n.all_local("f").first().map(|f| f.text.trim().to_string()).filter(|f| !f.is_empty());
    // Categories in levels: the first level is the one beside the axis.
    let holder = n.all_local("lvl").first().copied().unwrap_or(n);
    let pts = holder.all_local("pt");
    let number = !n.all_local("numCache").is_empty() || !n.all_local("numLit").is_empty() || !n.all_local("numRef").is_empty();
    if pts.is_empty() {
        // A name can stand there as it is.
        let v = kid(n, "v").map(|v| v.text.clone());
        return Cells { cells, values: v.into_iter().map(Some).collect(), ..Cells::default() };
    }
    let count = n.all_local("ptCount").first().and_then(|c| c.attr_local("val")?.parse::<usize>().ok()).unwrap_or(0).min(32_000);
    let mut values: Vec<Option<String>> = vec![None; count];
    for p in pts {
        let i = p.attr_local("idx").and_then(|i| i.parse::<usize>().ok()).unwrap_or(values.len());
        if i >= 32_000 {
            continue;
        }
        if values.len() <= i {
            values.resize(i + 1, None);
        }
        values[i] = kid(p, "v").map(|v| v.text.clone());
    }
    Cells { cells, values, format: n.all_local("formatCode").first().map_or(String::new(), |f| f.text.clone()), number }
}

/// The chart of a chart part (its root element, with any prefixes). `color` gives the colour of an element such as
/// a:schemeClr, and `accents` are the colours of the theme for series.
pub fn read(root: &Node, color: &dyn Fn(&Node) -> Option<u32>, accents: Vec<u32>) -> Option<Plot> {
    let r = Reader { color };
    let chart = kid(root, "chart")?;
    let area = kid(chart, "plotArea")?;
    let mut out = Plot { accents, letters: r.letters(kid(root, "txPr")), back: r.fill(kid(root, "spPr")), frame: r.stroke(kid(root, "spPr")), area_back: r.fill(kid(area, "spPr")), place: layout(area).filter(|p| p.0[2] > 0.0 && p.0[3] > 0.0), ..Plot::default() };
    // The axes by their number; a second value axis is one that crosses at the far side.
    let axes: Vec<(&str, &Node)> = area.children.iter().filter(|c| matches!(local(c), "catAx" | "valAx" | "dateAx" | "serAx")).filter_map(|a| Some((val(a, "axId")?, a))).collect();
    let mut first: Option<(Option<&str>, Option<&str>)> = None;
    for g in area.children.iter().filter(|c| local(c).ends_with("Chart")) {
        let kind = match local(g) {
            "barChart" | "bar3DChart" => if val(g, "barDir") == Some("bar") { Kind::Bar } else { Kind::Column },
            "lineChart" | "line3DChart" => Kind::Line,
            "areaChart" | "area3DChart" => Kind::Area,
            "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie,
            "doughnutChart" => Kind::Doughnut,
            "scatterChart" => Kind::Scatter,
            "bubbleChart" => Kind::Bubble,
            "radarChart" => Kind::Radar,
            "stockChart" => Kind::Stock,
            _ => {
                out.unknown = true;
                continue;
            }
        };
        let ids: Vec<&str> = g.children.iter().filter(|c| local(c) == "axId").filter_map(|a| a.attr_local("val")).collect();
        let find = |i: usize| ids.get(i).and_then(|id| axes.iter().find(|a| a.0 == *id)).map(|a| a.1);
        // The value axis of the group, wherever it stands in the list.
        let (a, b) = (find(0), find(1));
        let (cat, value) = if a.is_some_and(|a| local(a) == "valAx") && b.is_some_and(|b| local(b) != "valAx") { (b, a) } else { (a, b) };
        // In a scatter chart both are value axes: the one at the bottom or the top is the x.
        let flat = |n: Option<&Node>| n.and_then(|n| val(n, "axPos")).is_some_and(|p| matches!(p, "b" | "t"));
        let (cat, value) = if matches!(kind, Kind::Scatter | Kind::Bubble) && flat(value) && !flat(cat) { (value, cat) } else { (cat, value) };
        let id = |n: Option<&Node>| n.and_then(|n| ids.iter().find(|i| Some(**i) == val(n, "axId")).copied());
        let second = match &first {
            None => {
                first = Some((id(cat), id(value)));
                out.cat = cat.map(|a| r.axis(a)).unwrap_or_default();
                out.val = value.map(|a| r.axis(a)).unwrap_or_default();
                out.cat.on_place = matches!(kind, Kind::Scatter | Kind::Bubble) || value.and_then(|v| val(v, "crossBetween")) == Some("midCat");
                false
            }
            Some((_, v)) if *v != id(value) && value.is_some() => {
                out.val2 = value.map(|a| r.axis(a)).unwrap_or_default();
                true
            }
            _ => false,
        };
        let labels = r.labels(kid(g, "dLbls"));
        let stack = match val(g, "grouping") {
            Some("stacked") => 1,
            Some("percentStacked") => 2,
            _ => 0,
        };
        let lines = matches!(val(g, "scatterStyle"), Some("lineMarker" | "smoothMarker" | "line" | "smooth") | None);
        let mut series: Vec<Series> = g.children.iter().filter(|c| local(c) == "ser").take(250).map(|s| r.series(s, &labels)).collect();
        for s in &mut series {
            if kind == Kind::Line && s.mark == Mark::Usual && !flag(g, "marker") {
                s.mark = Mark::None;
            }
            if kind == Kind::Scatter && !lines && s.line == Ink::Usual {
                s.line = Ink::None;
            }
            if kind == Kind::Radar && s.mark == Mark::Usual && val(g, "radarStyle") != Some("marker") {
                s.mark = Mark::None;
            }
        }
        out.groups.push(Group {
            kind,
            stack,
            gap: num(g, "gapWidth").unwrap_or(150.0).clamp(0.0, 500.0) as f32,
            overlap: num(g, "overlap").unwrap_or(if stack > 0 { 100.0 } else { 0.0 }).clamp(-100.0, 100.0) as f32,
            hole: num(g, "holeSize").unwrap_or(50.0).clamp(1.0, 90.0) as f32,
            ccw: false,
            angle: num(g, "firstSliceAng").unwrap_or(0.0) as f32,
            vary: kid(g, "varyColors").is_some_and(|_| flag(g, "varyColors")) || matches!(kind, Kind::Pie | Kind::Doughnut) && kid(g, "varyColors").is_none(),
            second,
            filled: val(g, "radarStyle") == Some("filled"),
            series,
        });
    }
    if out.groups.iter().all(|g| g.series.is_empty()) && !out.unknown {
        return None;
    }
    let only = out.groups.iter().map(|g| g.series.len()).sum::<usize>() == 1;
    out.title = match kid(chart, "title") {
        Some(t) => r.title(t).map(|mut w| {
            if w.text.trim().is_empty() && kid(t, "tx").is_none() {
                // The title that Office makes itself: the name of the only series, else these words.
                w.text = out.groups.iter().flat_map(|g| &g.series).next().filter(|_| only).and_then(|s| s.name.values.first().cloned().flatten()).unwrap_or_else(|| "Chart Title".into());
            }
            w
        }),
        // Without a word on it, a chart with one series has the name of the series.
        None if only && !flag(chart, "autoTitleDeleted") && kid(chart, "autoTitleDeleted").is_some() => out.groups.iter().flat_map(|g| &g.series).next().and_then(|s| s.name.values.first().cloned().flatten()).map(|text| Words { text, ..Words::default() }),
        None => None,
    };
    out.legend = kid(chart, "legend").map(|l| Legend {
        side: val(l, "legendPos").unwrap_or("r").into(),
        letters: r.letters(kid(l, "txPr")),
        over: flag(l, "overlay"),
        gone: l.children.iter().filter(|c| local(c) == "legendEntry" && flag(c, "delete")).filter_map(|e| num(e, "idx")).map(|v| v as usize).collect(),
        place: layout(l).map(|p| p.0),
    });
    Some(out)
}

impl Plot {
    fn all_cells(&mut self) -> impl Iterator<Item = &mut Cells> {
        self.groups.iter_mut().flat_map(|g| &mut g.series).flat_map(|s| [&mut s.name, &mut s.cats, &mut s.vals, &mut s.xs, &mut s.sizes])
    }

    /// The chart with the values that `f` gives for cells. The second value of `f` asks for numbers.
    pub fn live(&self, f: &dyn Fn(&str, bool) -> Option<Vec<Option<String>>>) -> Plot {
        let mut out = self.clone();
        for s in out.groups.iter_mut().flat_map(|g| &mut g.series) {
            for (c, number) in [(&mut s.name, false), (&mut s.cats, false), (&mut s.vals, true), (&mut s.xs, true), (&mut s.sizes, true)] {
                if let Some(v) = c.cells.as_deref().and_then(|a| f(a, number)) {
                    (c.values, c.number) = (v, number);
                }
            }
        }
        out
    }

    /// Other references for the same cells (rows were put in, a sheet has a new name).
    pub fn moved(&mut self, f: &mut dyn FnMut(&str) -> String) {
        for c in self.all_cells() {
            if let Some(a) = &mut c.cells {
                *a = f(a);
            }
        }
    }

    /// A chart of plain values with the usual look.
    pub fn simple(kind: Kind, stack: u8, title: &str, cats: &[String], series: &[(String, Vec<f64>)], colors: &[u32]) -> Plot {
        let round = matches!(kind, Kind::Pie | Kind::Doughnut);
        let text = |v: &[String]| Cells { values: v.iter().cloned().map(Some).collect(), ..Cells::default() };
        let own = |i: usize| colors.get(i).copied().filter(|c| *c != 0);
        let list = series
            .iter()
            .enumerate()
            .map(|(i, (name, v))| Series {
                name: text(std::slice::from_ref(name)),
                cats: text(cats),
                vals: Cells { values: v.iter().map(|v| v.is_finite().then(|| v.to_string())).collect(), number: true, ..Cells::default() },
                order: i,
                fill: own(i).filter(|_| !round).map_or(Ink::Usual, Ink::Own),
                line: own(i).filter(|_| kind == Kind::Line).map_or(Ink::Usual, |color| Ink::Own(Stroke { color, width: 2.25, dash: Vec::new() })),
                points: if round { (0..v.len()).filter_map(|k| Some((k, own(k)?))).collect() } else { Vec::new() },
                ..Series::default()
            })
            .collect();
        Plot {
            groups: vec![Group { kind, stack, gap: 60.0, overlap: if stack > 0 { 100.0 } else { 0.0 }, hole: 55.0, vary: round, series: list, ..Group::default() }],
            title: (!title.trim().is_empty()).then(|| Words { text: title.into(), ..Words::default() }),
            legend: (series.len() > 1 || round).then(|| Legend { side: "b".into(), ..Legend::default() }),
            // The first bar is at the top.
            cat: Axis { reversed: kind == Kind::Bar, ..Axis::default() },
            val: Axis { grid: Some(Ink::Usual), ..Axis::default() },
            ..Plot::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const CHART: &str = r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:autoTitleDeleted val="0"/><c:plotArea><c:layout/>
<c:barChart><c:barDir val="col"/><c:grouping val="stacked"/><c:ser><c:idx val="0"/><c:tx><c:strRef><c:f>S!$B$1</c:f><c:strCache><c:pt idx="0"><c:v>Sales</c:v></c:pt></c:strCache></c:strRef></c:tx>
<c:spPr><a:solidFill><a:srgbClr val="FF0000"><a:alpha val="50000"/></a:srgbClr></a:solidFill></c:spPr><c:cat><c:strRef><c:f>S!$A$2:$A$3</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>a</c:v></c:pt><c:pt idx="1"><c:v>b</c:v></c:pt></c:strCache></c:strRef></c:cat>
<c:val><c:numRef><c:f>S!$B$2:$B$3</c:f><c:numCache><c:formatCode>0%</c:formatCode><c:ptCount val="2"/><c:pt idx="1"><c:v>0.5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>
<c:lineChart><c:ser><c:idx val="1"/><c:val><c:numLit><c:pt idx="0"><c:v>7</c:v></c:pt></c:numLit></c:val></c:ser><c:axId val="1"/><c:axId val="3"/></c:lineChart>
<c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:max val="1"/></c:scaling></c:valAx><c:valAx><c:axId val="3"/></c:valAx></c:plotArea><c:legend><c:legendPos val="t"/></c:legend></c:chart></c:chartSpace>"#;

    fn plot() -> Plot {
        let hex = |n: &Node| u32::from_str_radix(n.attr("val")?, 16).ok();
        read(&xml::parse(CHART.as_bytes()).unwrap(), &hex, vec![1, 2]).unwrap()
    }

    #[test]
    fn a_chart_with_columns_and_a_line_has_two_groups_and_two_value_axes() {
        let p = plot();
        assert_eq!(p.groups.iter().map(|g| (g.kind, g.second, g.stack)).collect::<Vec<_>>(), [(Kind::Column, false, 1), (Kind::Line, true, 0)]);
        assert_eq!((p.val.max, p.legend.as_ref().unwrap().side.as_str()), (Some(1.0), "t"));
        let s = &p.groups[0].series[0];
        assert_eq!((s.name.texts(), s.cats.texts(), s.fill.clone()), (vec!["Sales".to_string()], vec!["a".into(), "b".into()], Ink::Own(0x80FF_0000)));
        assert!(s.vals.numbers()[0].is_nan() && s.vals.numbers()[1] == 0.5);
        assert_eq!(s.vals.texts()[1], "50%");
    }

    #[test]
    fn live_values_come_from_the_cells() {
        let mut p = plot();
        p.moved(&mut |r| r.replace("S!", "T!"));
        let q = p.live(&|r, n| (r == "T!$B$2:$B$3" && n).then(|| vec![Some("3".into()), None]));
        assert_eq!(q.groups[0].series[0].vals.numbers()[0], 3.0);
        assert_eq!(q.groups[0].series[0].cats.texts(), ["a", "b"]);
    }
}
