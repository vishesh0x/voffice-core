//! The charts of an Excel 97 to 2003 workbook (.xls). They become the chart part that an .xlsx file has, and are read from there.

use crate::escher::{i32_at, u16_at};
use crate::sheet::{Place, Sheet};
use crate::xls_formula::Links;
use crate::xls_look::Looks;
use crate::xml::esc;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

#[derive(Clone, Default)]
struct Line {
    /// None: the program picks it.
    color: Option<u32>,
    /// As LINEFORMAT: 0 solid, 5 none.
    style: u16,
    width: i16,
}

#[derive(Clone, Default)]
struct Look {
    line: Option<Line>,
    /// The colour of the fill; Some(None) is no fill, and the program picks it when `auto_fill` is set.
    fill: Option<Option<u32>>,
    auto_fill: bool,
    /// Kind (0 none), size in points, colour of its line and of its inside.
    marker: Option<(u16, u32, u32, u32, bool)>,
    explode: u16,
    labels: Option<u16>,
    smooth: bool,
}

#[derive(Default)]
struct Source {
    formula: Option<String>,
    code: Option<String>,
    points: BTreeMap<u16, Value>,
}

enum Value {
    Number(f64),
    Text(String),
}

#[derive(Default)]
struct Series {
    /// Name, values, categories, sizes of bubbles.
    parts: [Source; 4],
    name: String,
    /// The number of its group.
    group: u16,
    /// A trend line or error bars of another series.
    extra: bool,
    looks: BTreeMap<u16, Look>,
}

#[derive(Default)]
struct Group {
    number: u16,
    second: bool,
    varied: bool,
    /// The record that says the kind, and its data.
    kind: i32,
    data: Vec<u8>,
    look: Look,
    solid: bool,
}

#[derive(Default)]
struct Axis {
    second: bool,
    kind: u16,
    /// Minimum, maximum, main step; and the flags.
    range: Option<([Option<f64>; 3], u16)>,
    /// Flags of a category axis, and how many categories each label is for.
    cats: (u16, u16),
    grid: Option<Line>,
    line: Option<Line>,
    /// Main marks, small marks, place of the labels.
    ticks: Option<(u8, u8, u8)>,
    font: Option<usize>,
    code: Option<String>,
}

#[derive(Default)]
struct Words {
    text: String,
    /// What it stands at: 1 the chart, 2 the values, 3 the categories.
    at: u16,
    font: Option<usize>,
    second: bool,
}

/// One chart while its records are read.
#[derive(Default)]
pub(crate) struct Chart {
    series: Vec<Series>,
    groups: Vec<Group>,
    axes: Vec<Axis>,
    words: Vec<Words>,
    legend: Option<u8>,
    legend_font: Option<usize>,
    /// The fill and the line of the whole chart, and of the plot.
    frames: [Look; 2],
    /// The records whose blocks are open, and the last record.
    open: Vec<i32>,
    last: i32,
    /// The part of the series that cached values are for.
    cache: usize,
    second: bool,
    /// The point that the open DATAFORMAT is for.
    point: u16,
    line_of: u16,
    plot_frame: bool,
}

fn rgb(b: &[u8], o: usize) -> Option<u32> {
    let c = b.get(o..o + 3)?;
    Some(0xFF00_0000 | u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]))
}

fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?)).filter(|v| v.is_finite())
}

impl Chart {
    pub fn record(&mut self, op: i32, b: &[u8], links: &Links, codes: &HashMap<i32, String>) {
        let _ = self.take(op, b, links, codes);
        self.last = op;
    }

    /// The look that LINEFORMAT, AREAFORMAT and the like speak of now.
    fn look(&mut self) -> Option<&mut Look> {
        let has = |o: &[i32], k: i32| o.contains(&k);
        if has(&self.open, 0x1003) {
            return Some(self.series.last_mut()?.looks.entry(self.point).or_default());
        }
        if has(&self.open, 0x1014) && !has(&self.open, 0x1015) && !has(&self.open, 0x1025) {
            return Some(&mut self.groups.last_mut()?.look);
        }
        // The frame of the chart, and the one after the PLOTAREA record.
        (self.open.last() == Some(&0x1032) && !has(&self.open, 0x1025) && !has(&self.open, 0x1015)).then(|| &mut self.frames[usize::from(self.plot_frame)])
    }

    fn take(&mut self, op: i32, b: &[u8], links: &Links, codes: &HashMap<i32, String>) -> Option<()> {
        match op {
            0x1033 => {
                if self.last == 0x1032 {
                    self.plot_frame = self.open.contains(&0x1041);
                }
                self.open.push(self.last);
            }
            0x1034 => {
                self.open.pop();
            }
            0x1003 => self.series.push(Series::default()),
            0x1045 => self.series.last_mut()?.group = u16_at(b, 0)?,
            0x104A => self.series.last_mut()?.extra = true,
            0x1051 => {
                let (part, how) = (usize::from(*b.first()?), *b.get(1)?);
                let n = usize::from(u16_at(b, 6)?);
                if !self.open.contains(&0x1003) || part > 3 {
                    return None;
                }
                let s = &mut self.series.last_mut()?.parts[part];
                if how == 2 {
                    s.formula = links.formula(b.get(8..)?, n, (0, 0));
                }
                if u16_at(b, 2)? & 1 != 0 {
                    let id = i32::from(u16_at(b, 4)?);
                    s.code = codes.get(&id).cloned().or_else(|| crate::xlsx::num_code(id, None).1);
                }
            }
            0x100D => {
                let t = crate::xls_formula::text(b, 3, usize::from(*b.get(2)?))?.0;
                if self.open.contains(&0x1025) {
                    self.words.last_mut()?.text = t;
                } else {
                    self.series.last_mut()?.name = t;
                }
            }
            0x1006 => self.point = u16_at(b, 0)?,
            0x1007 => {
                let auto = u16_at(b, 8)? & 1 != 0;
                let l = Line { color: rgb(b, 0).filter(|_| !auto), style: u16_at(b, 4)?, width: u16_at(b, 6)? as i16 };
                if self.last == 0x1021 {
                    let a = self.axes.last_mut()?;
                    match self.line_of {
                        0 => a.line = Some(l),
                        1 => a.grid = Some(l),
                        _ => {}
                    }
                } else {
                    self.look()?.line = Some(l);
                }
            }
            0x1021 => self.line_of = u16_at(b, 0)?,
            0x100A => {
                let (kind, auto) = (u16_at(b, 8)?, u16_at(b, 10)? & 1 != 0);
                let (front, back) = (rgb(b, 0)?, rgb(b, 4)?);
                let l = self.look()?;
                l.fill = Some((kind != 0).then(|| crate::xls_look::blend(kind.min(255) as u8, front, back)));
                l.auto_fill = auto;
            }
            // GELFRAME: the fill as in drawings; Excel 2007 and later put the exact colour here.
            0x1066 => {
                let mut p = crate::escher::Props::default();
                for r in crate::escher::records(b, 0, b.len()).iter().filter(|r| matches!(r.kind, 0xF00B | 0xF122)) {
                    p.read(b, r);
                }
                let one = |k: u16| p.get(k).filter(|c| *c >> 24 == 0).and_then(|c| rgb(&c.to_le_bytes(), 0));
                let (kind, front) = (p.get(0x180).unwrap_or(0), one(0x181)?);
                let mix = |a: u32, b: u32| 0xFF00_0000 | [16, 8, 0].iter().map(|s| ((a >> s & 255) + (b >> s & 255)) / 2 << s).sum::<u32>();
                let l = self.look()?;
                if l.fill != Some(None) {
                    l.fill = Some(Some(if kind >= 4 { one(0x183).map_or(front, |b| mix(front, b)) } else { front }));
                    l.auto_fill = false;
                }
            }
            0x1009 => {
                let auto = u16_at(b, 10)? & 1 != 0;
                let m = (u16_at(b, 8)?, u32::try_from(i32_at(b, 16)?).ok()? / 20, rgb(b, 0)?, rgb(b, 4)?, auto);
                self.look()?.marker = Some(m);
            }
            0x100B => self.look()?.explode = u16_at(b, 0)?,
            0x100C => self.look()?.labels = Some(u16_at(b, 0)?),
            0x105D => self.look()?.smooth = u16_at(b, 0)? & 1 != 0,
            0x1014 => self.groups.push(Group { second: self.second, varied: u16_at(b, 16)? & 1 != 0, number: u16_at(b, 18)?, ..Default::default() }),
            0x1017..=0x101B | 0x103E..=0x1040 => {
                let g = self.groups.last_mut()?;
                (g.kind, g.data) = (op, b.to_vec());
            }
            0x103A => self.groups.last_mut()?.solid = true,
            0x1015 => self.legend = Some(*b.get(16)?),
            0x1041 => self.second = u16_at(b, 0)? == 1,
            0x101D => self.axes.push(Axis { second: self.second, kind: u16_at(b, 0)?, ..Default::default() }),
            0x101F => {
                let flags = u16_at(b, 40)?;
                let v = |k: usize| f64_at(b, k * 8).filter(|_| flags & 1 << k == 0);
                self.axes.last_mut()?.range = Some(([v(0), v(1), v(2)], flags));
            }
            0x1020 => self.axes.last_mut()?.cats = (u16_at(b, 6)?, u16_at(b, 2)?),
            0x101E => self.axes.last_mut()?.ticks = Some((*b.first()?, *b.get(1)?, *b.get(2)?)),
            0x104E if self.open.last() == Some(&0x101D) => {
                let id = i32::from(u16_at(b, 0)?);
                self.axes.last_mut()?.code = codes.get(&id).cloned().or_else(|| crate::xlsx::num_code(id, None).1);
            }
            0x1025 => self.words.push(Words { second: self.second, ..Default::default() }),
            0x1027 => self.words.last_mut()?.at = u16_at(b, 0)?,
            0x1026 => {
                let f = Some(usize::from(u16_at(b, 0)?));
                match self.open.last()? {
                    0x101D => self.axes.last_mut()?.font = f,
                    0x1025 if self.open.contains(&0x1015) => self.legend_font = f,
                    0x1025 => self.words.last_mut()?.font = f,
                    _ => {}
                }
            }
            // The values that the chart had when the file was saved.
            0x1065 => self.cache = usize::from(u16_at(b, 0)?).min(3),
            0x0203 | 0x0204 => {
                let (point, series) = (u16_at(b, 0)?, usize::from(u16_at(b, 2)?));
                let v = if op == 0x0203 { Value::Number(f64_at(b, 6)?) } else { Value::Text(crate::xls_formula::text(b, 8, usize::from(u16_at(b, 6)?))?.0) };
                let own = self.series.iter_mut().filter(|s| !s.extra).nth(series)?;
                own.parts[self.cache].points.insert(point, v);
            }
            _ => {}
        }
        Some(())
    }

    /// Puts the chart on a sheet.
    pub fn put(&self, s: &mut Sheet, place: Place, looks: &Looks) {
        let Some(xml) = self.xml(looks) else { return };
        let Ok(doc) = crate::xml::parse(xml.as_bytes()) else { return };
        match crate::charts::read(xml.as_bytes(), &doc, &s.name, &[], place, &|_| None) {
            Some(Ok(c)) => s.charts.push(c),
            Some(Err(k)) => s.kept_charts.push(k),
            None => {}
        }
    }

    fn xml(&self, looks: &Looks) -> Option<String> {
        let mut x = String::from("<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/><c:chart>");
        let title = self.words.iter().find(|w| w.at == 1);
        // A chart of one series with no other title shows the name of the series.
        if let Some(t) = title {
            x += &words(t, looks, false);
        }
        let _ = write!(x, "<c:autoTitleDeleted val=\"{}\"/><c:plotArea><c:layout/>", u8::from(title.is_none()));
        let mut order = 0;
        let mut any = false;
        let round = self.groups.iter().all(|g| g.kind == 0x1019);
        for g in &self.groups {
            let list: Vec<(usize, &Series)> = self.series.iter().filter(|s| !s.extra).enumerate().filter(|(_, s)| s.group == g.number).collect();
            if list.is_empty() || g.kind == 0 {
                continue;
            }
            any = true;
            self.group(&mut x, g, &list, looks, &mut order);
        }
        if !any {
            return None;
        }
        if !round {
            for second in [false, true] {
                if self.groups.iter().any(|g| g.second == second && self.series.iter().any(|s| !s.extra && s.group == g.number)) {
                    self.axes(&mut x, second, looks);
                }
            }
        }
        if self.groups.iter().any(|g| g.kind == 0x103F) {
            x += "<c:serAx><c:axId val=\"5\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:serAx>";
        }
        x += &shape(&self.frames[1], None);
        x += "</c:plotArea>";
        if let Some(at) = self.legend {
            let at = match at {
                0 => "b",
                1 => "tr",
                2 => "t",
                4 => "l",
                _ => "r",
            };
            let _ = write!(x, "<c:legend><c:legendPos val=\"{at}\"/><c:overlay val=\"0\"/>{}</c:legend>", font(self.legend_font, looks));
        }
        x += "<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>";
        x += &shape(&self.frames[0], None);
        Some(x + "</c:chartSpace>")
    }

    fn group(&self, x: &mut String, g: &Group, list: &[(usize, &Series)], looks: &Looks, order: &mut usize) {
        let flags = |o: usize| u16_at(&g.data, o).unwrap_or(0);
        let solid = if g.solid { "3D" } else { "" };
        let grouping = |f: u16, usual: &str| format!("<c:grouping val=\"{}\"/>", if f & 2 != 0 { "percentStacked" } else if f & 1 != 0 { "stacked" } else { usual });
        let mut after = String::new();
        let mut areas = true;
        let name = match g.kind {
            0x1017 => {
                let f = flags(4);
                let _ = write!(x, "<c:bar{solid}Chart><c:barDir val=\"{}\"/>{}", if f & 1 != 0 { "bar" } else { "col" }, grouping(f >> 1, "clustered"));
                let _ = write!(after, "<c:gapWidth val=\"{}\"/>", flags(2).min(500));
                if !g.solid {
                    let _ = write!(after, "<c:overlap val=\"{}\"/>", if f & 6 != 0 { 100 } else { -i32::from(flags(0) as i16).clamp(-100, 100) });
                }
                format!("bar{solid}Chart")
            }
            0x1018 => {
                areas = false;
                let _ = write!(x, "<c:lineChart>{}", grouping(flags(0), "standard"));
                after += "<c:marker val=\"1\"/>";
                "lineChart".to_string()
            }
            0x1019 => {
                let hole = flags(2);
                if hole > 0 {
                    let _ = write!(after, "<c:firstSliceAng val=\"{}\"/><c:holeSize val=\"{}\"/>", flags(0).min(360), hole.clamp(10, 90));
                    *x += "<c:doughnutChart>";
                    "doughnutChart".to_string()
                } else {
                    if !g.solid {
                        let _ = write!(after, "<c:firstSliceAng val=\"{}\"/>", flags(0).min(360));
                    }
                    let _ = write!(x, "<c:pie{solid}Chart>");
                    format!("pie{solid}Chart")
                }
            }
            0x101A => {
                let _ = write!(x, "<c:area{solid}Chart>{}", grouping(flags(0), "standard"));
                format!("area{solid}Chart")
            }
            0x101B if flags(4) & 1 != 0 => {
                *x += "<c:bubbleChart>";
                let _ = write!(after, "<c:bubbleScale val=\"{}\"/>", flags(0).min(300));
                "bubbleChart".to_string()
            }
            0x101B => {
                areas = false;
                *x += "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/>";
                "scatterChart".to_string()
            }
            0x103F => {
                *x += "<c:surfaceChart>";
                "surfaceChart".to_string()
            }
            k => {
                areas = k == 0x1040;
                let _ = write!(x, "<c:radarChart><c:radarStyle val=\"{}\"/>", if areas { "filled" } else { "marker" });
                "radarChart".to_string()
            }
        };
        let pie = g.kind == 0x1019;
        let _ = write!(x, "<c:varyColors val=\"{}\"/>", u8::from(g.varied));
        for (i, s) in list {
            let _ = write!(x, "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{order}\"/>");
            *order += 1;
            let mut title = Source { formula: s.parts[0].formula.clone(), ..Default::default() };
            if !s.name.is_empty() {
                title.points.insert(0, Value::Text(s.name.clone()));
            }
            if title.formula.is_some() {
                let _ = write!(x, "<c:tx>{}</c:tx>", data(&title, true));
            } else if !s.name.is_empty() {
                let _ = write!(x, "<c:tx><c:v>{}</c:v></c:tx>", esc(&s.name));
            }
            let own = s.looks.get(&0xFFFF);
            let mut look = own.cloned().unwrap_or_else(|| g.look.clone());
            look.line = look.line.or_else(|| g.look.line.clone());
            look.marker = look.marker.or(g.look.marker);
            look.explode = look.explode.max(g.look.explode);
            // The colours that the program picks: from place 24 of the palette on for areas, and from place 32 on for lines.
            let auto = |i: usize| looks.color(if areas { 24 + i % 40 } else { 32 + i % 24 });
            if areas && (look.fill.is_none() || look.auto_fill) {
                look.fill = Some(Some(auto(*i)));
            }
            if !(pie && g.varied) {
                *x += &shape(&look, (!areas).then(|| auto(*i)));
            }
            if matches!(g.kind, 0x1018 | 0x101B | 0x103E) && areas == (g.kind == 0x1040) {
                let (kind, size, line, inside, automatic) = look.marker.unwrap_or((10, 5, 0, 0, true));
                const KINDS: [&str; 10] = ["none", "square", "diamond", "triangle", "x", "star", "dash", "dash", "circle", "plus"];
                const USUAL: [&str; 9] = ["diamond", "square", "triangle", "x", "star", "circle", "plus", "dash", "dash"];
                let kind = if automatic || kind > 9 { USUAL[i % 9] } else { KINDS[usize::from(kind)] };
                let (line, inside) = if automatic { (auto(*i), auto(*i)) } else { (line, inside) };
                let _ = write!(x, "<c:marker><c:symbol val=\"{kind}\"/>");
                if kind != "none" {
                    let _ = write!(x, "<c:size val=\"{}\"/><c:spPr><a:solidFill>{}</a:solidFill><a:ln w=\"9525\"><a:solidFill>{}</a:solidFill></a:ln></c:spPr>", size.clamp(2, 72), color(inside), color(line));
                }
                *x += "</c:marker>";
            }
            // Points with a look of their own; the parts of a pie have a colour each.
            let count = s.parts[1].points.len().min(2_000);
            for p in 0..if pie && g.varied { count as u16 } else { 0 } {
                let mut l = s.looks.get(&p).cloned().unwrap_or_default();
                if l.fill.is_none() || l.auto_fill {
                    l.fill = Some(Some(auto(usize::from(p))));
                }
                l.line = l.line.or_else(|| look.line.clone());
                let _ = write!(x, "<c:dPt><c:idx val=\"{p}\"/><c:bubble3D val=\"0\"/>{}{}</c:dPt>", explosion(l.explode.max(look.explode)), shape(&l, None));
            }
            if !(pie && g.varied) {
                for (p, l) in s.looks.iter().filter(|(p, l)| **p != 0xFFFF && (l.fill.is_some() || l.line.is_some())).take(2_000) {
                    let mut l = l.clone();
                    if areas && (l.fill.is_none() || l.auto_fill) {
                        l.fill.clone_from(&look.fill);
                    }
                    let _ = write!(x, "<c:dPt><c:idx val=\"{p}\"/><c:bubble3D val=\"0\"/>{}</c:dPt>", shape(&l, (!areas).then(|| auto(*i))));
                }
            } else if look.explode > 0 && count == 0 {
                *x += &explosion(look.explode);
            }
            if let Some(f) = look.labels.or(g.look.labels).filter(|f| f & 0x77 != 0) {
                let on = |b: u16| u8::from(f & b != 0);
                let _ = write!(
                    x,
                    "<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"{}\"/><c:showSerName val=\"{}\"/><c:showPercent val=\"{}\"/><c:showBubbleSize val=\"{}\"/></c:dLbls>",
                    on(1),
                    on(0x14),
                    on(0x40),
                    on(6),
                    on(0x20)
                );
            }
            let xy = matches!(g.kind, 0x101B);
            let (cat, val) = if xy { ("c:xVal", "c:yVal") } else { ("c:cat", "c:val") };
            let cats = &s.parts[2];
            if cats.formula.is_some() || !cats.points.is_empty() {
                let text = cats.points.values().any(|v| matches!(v, Value::Text(_))) || cats.points.is_empty() && !xy;
                let _ = write!(x, "<{cat}>{}</{cat}>", data(cats, text));
            }
            let _ = write!(x, "<{val}>{}</{val}>", data(&s.parts[1], false));
            if name == "bubbleChart" {
                let _ = write!(x, "<c:bubbleSize>{}</c:bubbleSize>", data(&s.parts[3], false));
            }
            if matches!(g.kind, 0x1018 | 0x101B) && name != "bubbleChart" {
                let _ = write!(x, "<c:smooth val=\"{}\"/>", u8::from(look.smooth));
            }
            *x += "</c:ser>";
        }
        *x += &after;
        if !pie {
            let (a, b) = if g.second { (3, 4) } else { (1, 2) };
            let _ = write!(x, "<c:axId val=\"{a}\"/><c:axId val=\"{b}\"/>{}", if g.kind == 0x103F { "<c:axId val=\"5\"/>" } else { "" });
        }
        let _ = write!(x, "</c:{name}>");
    }

    fn axes(&self, x: &mut String, second: bool, looks: &Looks) {
        let group = self.groups.iter().find(|g| g.second == second);
        let lying = group.is_some_and(|g| g.kind == 0x1017 && u16_at(&g.data, 4).unwrap_or(0) & 1 != 0);
        let xy = group.is_some_and(|g| g.kind == 0x101B);
        let first = if second { 3 } else { 1 };
        for kind in [0u16, 1] {
            let axis = self.axes.iter().find(|a| a.second == second && a.kind == kind);
            let tag = if kind == 1 || xy { "valAx" } else { "catAx" };
            let _ = write!(x, "<c:{tag}><c:axId val=\"{}\"/><c:scaling>", first + kind);
            let (range, flags) = axis.and_then(|a| a.range).unwrap_or(([None; 3], 0x11F));
            let turned = if tag == "valAx" { flags & 0x40 != 0 } else { axis.is_some_and(|a| a.cats.0 & 4 != 0) };
            if flags & 0x20 != 0 && tag == "valAx" {
                *x += "<c:logBase val=\"10\"/>";
            }
            let _ = write!(x, "<c:orientation val=\"{}\"/>", if turned { "maxMin" } else { "minMax" });
            let log = |v: f64| if flags & 0x20 != 0 { 10f64.powf(v) } else { v };
            for (name, v) in [("max", range[1]), ("min", range[0])] {
                if let Some(v) = v {
                    let _ = write!(x, "<c:{name} val=\"{}\"/>", crate::numfmt::fmt(log(v)));
                }
            }
            let _ = write!(x, "</c:scaling><c:delete val=\"{}\"/>", u8::from(axis.is_none()));
            let at = match (kind == 1, lying, second) {
                (true, false, false) | (false, true, false) => "l",
                (true, false, true) | (false, true, true) => "r",
                (_, _, false) => "b",
                (_, _, true) => "t",
            };
            let _ = write!(x, "<c:axPos val=\"{at}\"/>");
            if let Some(g) = axis.and_then(|a| a.grid.as_ref()) {
                let _ = write!(x, "<c:majorGridlines><c:spPr>{}</c:spPr></c:majorGridlines>", line(g, 0xFF00_0000));
            }
            if let Some(w) = self.words.iter().find(|w| w.at == 3 - kind && w.second == second && !w.text.is_empty()) {
                *x += &words(w, looks, kind == 1 && !lying || kind == 0 && lying);
            }
            if let Some(c) = axis.and_then(|a| a.code.as_ref()) {
                let _ = write!(x, "<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>", esc(c));
            }
            let (big, small, labels) = axis.and_then(|a| a.ticks).unwrap_or((2, 0, 3));
            let mark = |m: u8| ["none", "in", "out", "cross"][usize::from(m & 3)];
            let labels = ["none", "low", "high", "nextTo"][usize::from(labels & 3)];
            let _ = write!(x, "<c:majorTickMark val=\"{}\"/><c:minorTickMark val=\"{}\"/><c:tickLblPos val=\"{labels}\"/>", mark(big), mark(small));
            if let Some(l) = axis.and_then(|a| a.line.as_ref()) {
                let _ = write!(x, "<c:spPr>{}</c:spPr>", line(l, 0xFF00_0000));
            }
            *x += &font(axis.and_then(|a| a.font), looks);
            let _ = write!(x, "<c:crossAx val=\"{}\"/><c:crosses val=\"{}\"/>", first + 1 - kind, if second && kind == 1 { "max" } else { "autoZero" });
            if kind == 1 {
                let between = self.axes.iter().find(|a| a.second == second && a.kind == 0).is_none_or(|a| a.cats.0 & 1 != 0) && !xy;
                let _ = write!(x, "<c:crossBetween val=\"{}\"/>", if between { "between" } else { "midCat" });
                if let Some(v) = range[2].filter(|v| *v > 0.0 && flags & 0x20 == 0) {
                    let _ = write!(x, "<c:majorUnit val=\"{}\"/>", crate::numfmt::fmt(v));
                }
            } else if let Some(n) = axis.map(|a| a.cats.1).filter(|n| *n > 1 && !xy) {
                let _ = write!(x, "<c:tickLblSkip val=\"{n}\"/>");
            }
            let _ = write!(x, "</c:{tag}>");
        }
    }
}

fn explosion(n: u16) -> String {
    if n > 0 { format!("<c:explosion val=\"{}\"/>", n.min(400)) } else { String::new() }
}

fn color(c: u32) -> String {
    format!("<a:srgbClr val=\"{:06X}\"/>", c & 0xFF_FFFF)
}

/// A line; `usual` is its colour when the program picks it.
fn line(l: &Line, usual: u32) -> String {
    if l.style == 5 {
        return "<a:ln><a:noFill/></a:ln>".into();
    }
    let width = match l.width {
        0 => 9_525,
        1 => 19_050,
        2 => 28_575,
        _ => 3_175,
    };
    let dash = ["", "dash", "sysDot", "dashDot", "lgDashDotDot"].get(usize::from(l.style)).filter(|d| !d.is_empty()).map(|d| format!("<a:prstDash val=\"{d}\"/>")).unwrap_or_default();
    format!("<a:ln w=\"{width}\"><a:solidFill>{}</a:solidFill>{dash}</a:ln>", color(l.color.unwrap_or(usual)))
}

/// The spPr of a look. `auto`: the colour of a line that the program picks.
fn shape(l: &Look, auto: Option<u32>) -> String {
    let mut s = String::from("<c:spPr>");
    if auto.is_none() {
        match l.fill {
            Some(Some(c)) if !l.auto_fill || c & 0xFF_FFFF != 0 => s += &format!("<a:solidFill>{}</a:solidFill>", color(c)),
            Some(None) => s += "<a:noFill/>",
            _ => {}
        }
    }
    match (&l.line, auto) {
        (Some(k), _) => s += &line(k, auto.unwrap_or(0xFF00_0000)),
        (None, Some(c)) => s += &line(&Line { width: 0, ..Default::default() }, c),
        (None, None) => {}
    }
    s + "</c:spPr>"
}

fn font(f: Option<usize>, looks: &Looks) -> String {
    let Some(f) = f else { return String::new() };
    format!("<c:txPr><a:bodyPr/><a:p><a:pPr>{}</a:pPr></a:p></c:txPr>", letters("defRPr", f, looks))
}

fn letters(tag: &str, f: usize, looks: &Looks) -> String {
    let f = looks.text_font(f);
    let mut s = format!("<a:{tag} sz=\"{}\" b=\"{}\" i=\"{}\">", u32::from(f.size.max(2)) * 50, u8::from(f.bold), u8::from(f.italic));
    if f.color != 0 {
        s += &format!("<a:solidFill>{}</a:solidFill>", color(f.color));
    }
    if let Some(n) = f.font {
        s += &format!("<a:latin typeface=\"{}\"/>", esc(&n));
    }
    s + &format!("</a:{tag}>")
}

fn words(w: &Words, looks: &Looks, turned: bool) -> String {
    let font = w.font.map(|f| letters("rPr", f, looks)).unwrap_or_default();
    if w.text.is_empty() {
        // The program makes the words.
        return format!("<c:title><c:overlay val=\"0\"/>{}</c:title>", self::font(w.font, looks));
    }
    let runs: Vec<String> = w.text.split(['\n', '\r']).map(|t| format!("<a:p><a:r>{font}<a:t>{}</a:t></a:r></a:p>", esc(t))).collect();
    format!("<c:title><c:tx><c:rich><a:bodyPr{}/>{}</c:rich></c:tx><c:overlay val=\"0\"/></c:title>", if turned { " rot=\"-5400000\" vert=\"horz\"" } else { "" }, runs.join(""))
}

/// The place of the chart of a sheet that is only a chart: its page, which lies on its side when the file does not say more.
pub(crate) fn whole_page(s: &mut Sheet, lies: bool) -> Place {
    s.only_chart = true;
    let mut p = crate::sheet_print::PageSetup::of(s);
    if !lies {
        p.size = (p.size.0.max(p.size.1), p.size.0.min(p.size.1));
        p.said = true;
    }
    p.fit = Some((1, 1));
    p.put(s);
    let size = |a: f64, b: f64, c: f64| ((a - b - c).max(72.0) * 12_700.0) as i64;
    let (w, h) = p.size;
    Place { cx: size(w, p.margins[0], p.margins[1]) - 25_400, cy: size(h, p.margins[2], p.margins[3]), ..Default::default() }
}

/// The data of a series: where it is, and the values that the file has.
fn data(s: &Source, text: bool) -> String {
    let mut p = String::new();
    if !text {
        let _ = write!(p, "<c:formatCode>{}</c:formatCode>", esc(s.code.as_deref().unwrap_or("General")));
    }
    let _ = write!(p, "<c:ptCount val=\"{}\"/>", s.points.keys().last().map_or(0, |k| u32::from(*k) + 1));
    for (k, v) in &s.points {
        let v = match v {
            Value::Number(n) => crate::numfmt::fmt_full(*n),
            Value::Text(t) => esc(t),
        };
        let _ = write!(p, "<c:pt idx=\"{k}\"><c:v>{v}</c:v></c:pt>");
    }
    let kind = if text { "str" } else { "num" };
    match &s.formula {
        Some(f) => format!("<c:{kind}Ref><c:f>{}</c:f><c:{kind}Cache>{p}</c:{kind}Cache></c:{kind}Ref>", esc(f)),
        None => format!("<c:{kind}Lit>{p}</c:{kind}Lit>"),
    }
}
