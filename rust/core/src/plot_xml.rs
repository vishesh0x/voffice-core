//! Writes a [`Plot`] as the chart part of an Office file. Charts of .ods sheets get one, so that an .xlsx save has them with
//! their kinds, cells and looks.

use crate::plot::{Axis, Cells, Group, Ink, Kind, Labels, Legend, Letters, Mark, Plot, Series, Stroke, Words};
use crate::xml::esc;
use std::fmt::Write;

const HEAD: &str = "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/>";

fn color(c: u32) -> String {
    let a = c >> 24;
    let alpha = if a == 255 { String::new() } else { format!("<a:alpha val=\"{}\"/>", a * 100_000 / 255) };
    format!("<a:solidFill><a:srgbClr val=\"{:06X}\">{alpha}</a:srgbClr></a:solidFill>", c & 0xFF_FFFF)
}

fn fill(f: &Ink<u32>) -> String {
    match f {
        Ink::Usual => String::new(),
        Ink::None => "<a:noFill/>".into(),
        Ink::Own(c) => color(*c),
    }
}

fn line(l: &Ink<Stroke>) -> String {
    match l {
        Ink::Usual => String::new(),
        Ink::None => "<a:ln><a:noFill/></a:ln>".into(),
        Ink::Own(s) => {
            let dash = match s.dash.len() {
                0 => "",
                2 if s.dash[0] <= 1.0 => "<a:prstDash val=\"sysDot\"/>",
                2 if s.dash[0] > 5.0 => "<a:prstDash val=\"lgDash\"/>",
                2 => "<a:prstDash val=\"dash\"/>",
                _ => "<a:prstDash val=\"dashDot\"/>",
            };
            format!("<a:ln w=\"{}\">{}{dash}</a:ln>", (s.width * 12_700.0) as i64, color(s.color))
        }
    }
}

fn shape(f: &Ink<u32>, l: &Ink<Stroke>) -> String {
    match format!("{}{}", fill(f), line(l)) {
        x if x.is_empty() => x,
        x => format!("<c:spPr>{x}</c:spPr>"),
    }
}

/// The settings of letters, as `tag` (a:defRPr or a:rPr).
fn letters(l: &Letters, tag: &str) -> String {
    let mut x = format!("<{tag}");
    if l.size > 0.0 {
        let _ = write!(x, " sz=\"{}\"", (l.size * 100.0).round() as i64);
    }
    if let Some(b) = l.bold {
        let _ = write!(x, " b=\"{}\"", u8::from(b));
    }
    if l.italic {
        x += " i=\"1\"";
    }
    let inner = l.color.map(color).unwrap_or_default() + &l.font.as_ref().map(|f| format!("<a:latin typeface=\"{}\"/>", esc(f))).unwrap_or_default();
    if inner.is_empty() { x + "/>" } else { format!("{x}>{inner}</{tag}>") }
}

fn body(l: &Letters) -> String {
    l.turn.map_or("<a:bodyPr/>".into(), |t| format!("<a:bodyPr rot=\"{}\" vert=\"horz\"/>", (t * 60_000.0) as i64))
}

fn text_look(l: &Letters) -> String {
    if *l == Letters::default() {
        return String::new();
    }
    format!("<c:txPr>{}<a:lstStyle/><a:p><a:pPr>{}</a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>", body(l), letters(l, "a:defRPr"))
}

fn layout(p: Option<([f32; 4], bool)>) -> String {
    let Some(([x, y, w, h], inner)) = p else { return "<c:layout/>".into() };
    let size = if w > 0.0 && h > 0.0 { format!("<c:w val=\"{w}\"/><c:h val=\"{h}\"/>") } else { String::new() };
    let target = if inner { "<c:layoutTarget val=\"inner\"/>" } else { "" };
    format!("<c:layout><c:manualLayout>{target}<c:xMode val=\"edge\"/><c:yMode val=\"edge\"/><c:x val=\"{x}\"/><c:y val=\"{y}\"/>{size}</c:manualLayout></c:layout>")
}

fn title(t: &Words) -> String {
    let ps: String = t.text.split('\n').map(|l| format!("<a:p><a:pPr>{}</a:pPr><a:r>{}<a:t>{}</a:t></a:r></a:p>", letters(&t.letters, "a:defRPr"), letters(&t.letters, "a:rPr").replacen("<a:rPr", "<a:rPr lang=\"en-US\"", 1), esc(l))).collect();
    format!("<c:title><c:tx><c:rich>{}<a:lstStyle/>{ps}</c:rich></c:tx>{}<c:overlay val=\"0\"/></c:title>", body(&t.letters), layout(t.at.map(|(x, y)| ([x, y, 0.0, 0.0], false))))
}

/// The cells and their values: as numbers or as text.
fn cells(c: &Cells, number: bool) -> String {
    let (kind, cache) = if number { ("num", "numCache") } else { ("str", "strCache") };
    let format = if number { format!("<c:formatCode>{}</c:formatCode>", if c.format.is_empty() { "General".into() } else { esc(&c.format) }) } else { String::new() };
    let points: String = c
        .values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, v.as_deref().filter(|v| !number || v.trim().parse::<f64>().is_ok_and(f64::is_finite))?)))
        .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v)))
        .collect();
    let all = format!("{format}<c:ptCount val=\"{}\"/>{points}", c.values.len());
    match &c.cells {
        Some(f) => format!("<c:{kind}Ref><c:f>{}</c:f><c:{cache}>{all}</c:{cache}></c:{kind}Ref>", esc(f)),
        None => format!("<c:{kind}Lit>{all}</c:{kind}Lit>"),
    }
}

fn none(c: &Cells) -> bool {
    c.cells.is_none() && c.values.is_empty()
}

fn labels(l: &Labels) -> String {
    let format = if l.format.is_empty() { String::new() } else { format!("<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>", esc(&l.format)) };
    let at = if l.at.is_empty() { String::new() } else { format!("<c:dLblPos val=\"{}\"/>", esc(&l.at)) };
    format!(
        "<c:dLbls>{format}{}{at}<c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"{}\"/><c:showSerName val=\"{}\"/><c:showPercent val=\"{}\"/><c:showBubbleSize val=\"0\"/></c:dLbls>",
        text_look(&l.letters),
        u8::from(l.value),
        u8::from(l.category),
        u8::from(l.series),
        u8::from(l.percent)
    )
}

fn series(s: &Series, kind: Kind) -> String {
    let mut x = format!("<c:ser><c:idx val=\"{0}\"/><c:order val=\"{0}\"/>", s.order);
    if let Some(f) = &s.name.cells {
        let v = s.name.values.iter().flatten().next().map_or(String::new(), |v| format!("<c:pt idx=\"0\"><c:v>{}</c:v></c:pt>", esc(v)));
        let _ = write!(x, "<c:tx><c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val=\"1\"/>{v}</c:strCache></c:strRef></c:tx>", esc(f));
    } else if let Some(v) = s.name.values.iter().flatten().next() {
        let _ = write!(x, "<c:tx><c:v>{}</c:v></c:tx>", esc(v));
    }
    x += &shape(&s.fill, &s.line);
    match kind {
        Kind::Column | Kind::Bar | Kind::Bubble => x += "<c:invertIfNegative val=\"0\"/>",
        Kind::Line | Kind::Scatter | Kind::Radar | Kind::Stock => {
            let symbol = match s.mark {
                Mark::Usual => "",
                Mark::None => "none",
                Mark::Circle => "circle",
                Mark::Square => "square",
                Mark::Diamond => "diamond",
                Mark::Triangle => "triangle",
                Mark::Cross => "x",
                Mark::Plus => "plus",
                Mark::Dash => "dash",
            };
            if !symbol.is_empty() {
                let size = if s.mark_size >= 2.0 && s.mark != Mark::None { format!("<c:size val=\"{}\"/>", (s.mark_size.round() as i32).clamp(2, 72)) } else { String::new() };
                let _ = write!(x, "<c:marker><c:symbol val=\"{symbol}\"/>{size}{}</c:marker>", shape(&s.mark_fill, &Ink::Usual));
            }
        }
        Kind::Pie | Kind::Doughnut if s.explode > 0.0 => _ = write!(x, "<c:explosion val=\"{}\"/>", s.explode.round() as i32),
        _ => {}
    }
    for (i, c) in &s.points {
        let _ = write!(x, "<c:dPt><c:idx val=\"{i}\"/><c:bubble3D val=\"0\"/>{}</c:dPt>", shape(&Ink::Own(*c), &Ink::Usual));
    }
    x += &s.labels.as_ref().map(labels).unwrap_or_default();
    if let Some(t) = s.trend.as_ref().filter(|_| !matches!(kind, Kind::Pie | Kind::Doughnut | Kind::Radar)) {
        let _ = write!(x, "<c:trendline>{}<c:trendlineType val=\"linear\"/><c:dispRSqr val=\"0\"/><c:dispEq val=\"0\"/></c:trendline>", shape(&Ink::Usual, t));
    }
    let mut put = |tag: &str, c: &Cells, number: bool| {
        if !none(c) {
            let _ = write!(x, "<c:{tag}>{}</c:{tag}>", cells(c, number));
        }
    };
    if matches!(kind, Kind::Scatter | Kind::Bubble) {
        put("xVal", &s.xs, true);
        put("yVal", &s.vals, true);
        if kind == Kind::Bubble {
            put("bubbleSize", &s.sizes, true);
        }
    } else {
        put("cat", &s.cats, false);
        put("val", &s.vals, true);
    }
    if matches!(kind, Kind::Line | Kind::Scatter) {
        let _ = write!(x, "<c:smooth val=\"{}\"/>", u8::from(s.smooth));
    }
    x + "</c:ser>"
}

fn group(g: &Group) -> String {
    let tag = match g.kind {
        Kind::Column | Kind::Bar => "barChart",
        Kind::Line => "lineChart",
        Kind::Area => "areaChart",
        Kind::Pie => "pieChart",
        Kind::Doughnut => "doughnutChart",
        Kind::Scatter => "scatterChart",
        Kind::Bubble => "bubbleChart",
        Kind::Radar => "radarChart",
        Kind::Stock => "stockChart",
    };
    let mut x = format!("<c:{tag}>");
    let grouping = |usual: &str| format!("<c:grouping val=\"{}\"/>", ["", "stacked", "percentStacked"].get(usize::from(g.stack)).filter(|s| !s.is_empty()).unwrap_or(&usual));
    match g.kind {
        Kind::Column | Kind::Bar => _ = write!(x, "<c:barDir val=\"{}\"/>{}", if g.kind == Kind::Bar { "bar" } else { "col" }, grouping("clustered")),
        Kind::Line | Kind::Area => x += &grouping("standard"),
        Kind::Scatter => x += "<c:scatterStyle val=\"lineMarker\"/>",
        Kind::Radar => _ = write!(x, "<c:radarStyle val=\"{}\"/>", if g.filled { "filled" } else { "marker" }),
        _ => {}
    }
    if g.kind != Kind::Stock {
        let _ = write!(x, "<c:varyColors val=\"{}\"/>", u8::from(g.vary));
    }
    x.extend(g.series.iter().map(|s| series(s, g.kind)));
    let axes = if g.second { "<c:axId val=\"3\"/><c:axId val=\"4\"/>" } else { "<c:axId val=\"1\"/><c:axId val=\"2\"/>" };
    match g.kind {
        Kind::Column | Kind::Bar => _ = write!(x, "<c:gapWidth val=\"{}\"/><c:overlap val=\"{}\"/>{axes}", g.gap.round().clamp(0.0, 500.0) as i32, g.overlap.round() as i32),
        Kind::Line => _ = write!(x, "<c:marker val=\"1\"/>{axes}"),
        Kind::Pie => _ = write!(x, "<c:firstSliceAng val=\"{}\"/>", g.angle.round().rem_euclid(360.0) as i32),
        Kind::Doughnut => _ = write!(x, "<c:firstSliceAng val=\"{}\"/><c:holeSize val=\"{}\"/>", g.angle.round().rem_euclid(360.0) as i32, g.hole.round().clamp(10.0, 90.0) as i32),
        Kind::Stock => _ = write!(x, "<c:hiLowLines/>{axes}"),
        _ => x += axes,
    }
    x + &format!("</c:{tag}>")
}

/// `ids`: the number of the axis and of the one that it crosses. `at`: its side.
fn axis(a: &Axis, tag: &str, ids: (u8, u8), at: &str, last: &str) -> String {
    let mut x = format!("<c:{tag}><c:axId val=\"{}\"/><c:scaling>", ids.0);
    if let Some(l) = a.log {
        let _ = write!(x, "<c:logBase val=\"{l}\"/>");
    }
    let _ = write!(x, "<c:orientation val=\"{}\"/>", if a.reversed { "maxMin" } else { "minMax" });
    for (t, v) in [("max", a.max), ("min", a.min)] {
        if let Some(v) = v {
            let _ = write!(x, "<c:{t} val=\"{v}\"/>");
        }
    }
    let _ = write!(x, "</c:scaling><c:delete val=\"{}\"/><c:axPos val=\"{at}\"/>", u8::from(a.hidden));
    if let Some(g) = &a.grid {
        let _ = write!(x, "<c:majorGridlines>{}</c:majorGridlines>", shape(&Ink::Usual, g));
    }
    x += &a.title.as_ref().map(title).unwrap_or_default();
    if !a.format.is_empty() {
        let _ = write!(x, "<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>", esc(&a.format));
    }
    let ticks = ["none", "out", "in", "cross"][usize::from(a.ticks.min(3))];
    let _ = write!(
        x,
        "<c:majorTickMark val=\"{ticks}\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"{}\"/>{}{}<c:crossAx val=\"{}\"/><c:crosses val=\"{}\"/>{last}",
        if a.no_text { "none" } else { "nextTo" },
        shape(&Ink::Usual, &a.line),
        text_look(&a.letters),
        ids.1,
        if ids.0 == 4 { "max" } else { "autoZero" }
    );
    if let Some(s) = a.step.filter(|_| tag == "valAx") {
        let _ = write!(x, "<c:majorUnit val=\"{s}\"/>");
    }
    x + &format!("</c:{tag}>")
}

fn legend(l: &Legend) -> String {
    let gone: String = l.gone.iter().map(|i| format!("<c:legendEntry><c:idx val=\"{i}\"/><c:delete val=\"1\"/></c:legendEntry>")).collect();
    format!("<c:legend><c:legendPos val=\"{}\"/>{gone}{}<c:overlay val=\"{}\"/>{}</c:legend>", if l.side.is_empty() { "r" } else { &l.side }, layout(l.place.map(|p| (p, false))), u8::from(l.over), text_look(&l.letters))
}

/// The chart part. None: there is nothing that a chart part can hold.
pub(crate) fn write(p: &Plot) -> Option<String> {
    if p.groups.iter().all(|g| g.series.is_empty()) {
        return None;
    }
    let mut x = format!("{HEAD}<c:chart>{}<c:autoTitleDeleted val=\"{}\"/><c:plotArea>{}", p.title.as_ref().map(title).unwrap_or_default(), u8::from(p.title.is_none()), layout(p.place));
    x.extend(p.groups.iter().map(group));
    let first = p.groups.first()?.kind;
    if !matches!(first, Kind::Pie | Kind::Doughnut) {
        let numbers = matches!(first, Kind::Scatter | Kind::Bubble);
        let (flat, up, far) = if first == Kind::Bar { ("l", "b", "t") } else { ("b", "l", "r") };
        let between = format!("<c:crossBetween val=\"{}\"/>", if p.cat.on_place { "midCat" } else { "between" });
        let (tag, last) = if numbers { ("valAx", "<c:crossBetween val=\"midCat\"/>") } else { ("catAx", "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/>") };
        x += &axis(&p.cat, tag, (1, 2), flat, last);
        x += &axis(&p.val, "valAx", (2, 1), up, &between);
        if p.groups.iter().any(|g| g.second) {
            x += &axis(&Axis { hidden: true, grid: None, title: None, ..p.cat.clone() }, tag, (3, 4), flat, last);
            x += &axis(&p.val2, "valAx", (4, 3), far, &between);
        }
    }
    x += &shape(&p.area_back, &Ink::Usual);
    let _ = write!(x, "</c:plotArea>{}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>{}{}</c:chartSpace>", p.legend.as_ref().map(legend).unwrap_or_default(), shape(&p.back, &p.frame), text_look(&p.letters));
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_part_reads_as_the_same_chart() {
        let cells = |f: &str, v: &[&str], number: bool| Cells { cells: (!f.is_empty()).then(|| f.into()), values: v.iter().map(|v| Some(v.to_string())).collect(), format: if number { "0.0".into() } else { String::new() }, number };
        let stroke = Ink::Own(Stroke { color: 0xFF11_2233, width: 2.0, dash: vec![3.0, 2.0] });
        let one = |order: usize| Series {
            name: cells("'My data'!$B$1", &["A & B"], false),
            cats: cells("'My data'!$A$2:$A$3", &["x", "y"], false),
            vals: cells("'My data'!$B$2:$B$3", &["1.5", "-2"], true),
            order,
            fill: Ink::Own(0x80FF_0000),
            line: stroke.clone(),
            points: vec![(1, 0xFF00_FF00)],
            labels: Some(Labels { value: true, at: "outEnd".into(), format: "0%".into(), ..Default::default() }),
            ..Default::default()
        };
        let line = Series { mark: Mark::Diamond, mark_size: 7.0, mark_fill: Ink::Own(0xFF01_0203), points: Vec::new(), smooth: true, fill: Ink::Usual, ..one(1) };
        let letters = Letters { size: 12.0, bold: Some(true), italic: true, color: Some(0xFF44_5566), font: Some("Arial".into()), turn: Some(-45.0) };
        let axis = Axis { min: Some(-3.0), max: Some(4.0), step: Some(0.5), grid: Some(stroke.clone()), line: stroke.clone(), ticks: 1, letters: letters.clone(), format: "0.00".into(), title: Some(Words { text: "Up".into(), letters: letters.clone(), at: None }), ..Default::default() };
        let p = Plot {
            groups: vec![
                Group { kind: Kind::Bar, stack: 1, gap: 40.0, overlap: 100.0, hole: 50.0, series: vec![one(0)], ..Default::default() },
                Group { kind: Kind::Line, gap: 150.0, hole: 50.0, second: true, series: vec![line], ..Default::default() },
            ],
            title: Some(Words { text: "Two\nlines".into(), letters: letters.clone(), at: Some((0.25, 0.5)) }),
            legend: Some(Legend { side: "b".into(), letters: letters.clone(), gone: vec![1], ..Default::default() }),
            cat: Axis { step: None, ..axis.clone() },
            val: axis.clone(),
            val2: Axis { grid: None, reversed: true, ..axis },
            back: Ink::Own(0xFFFF_FFFF),
            frame: Ink::None,
            area_back: Ink::None,
            letters,
            place: Some(([0.125, 0.25, 0.5, 0.5], true)),
            ..Default::default()
        };
        let x = write(&p).unwrap();
        let back = crate::plot::read(&crate::xml::parse(x.as_bytes()).unwrap(), &|n| u32::from_str_radix(n.attr("val")?, 16).ok(), Vec::new()).unwrap();
        // The line of the file counts its colours as opaque.
        assert_eq!(format!("{back:#?}"), format!("{p:#?}"));
    }
}
