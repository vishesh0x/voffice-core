//! Drawings of the older Office files (Excel 97 to 2003), turned into the elements that newer files have for them, so one reader
//! shows both and a save as .xlsx keeps them.

use crate::xml::esc;
use std::collections::BTreeMap;

pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o.checked_add(1)?)?]))
}

pub(crate) fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

/// One record: its version, its instance, its type, and where its content is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rec {
    pub inst: i32,
    pub kind: i32,
    pub body: usize,
    pub end: usize,
}

/// The records from `from` to `to`. One that says it is longer ends at `to`.
pub(crate) fn records(b: &[u8], from: usize, to: usize) -> Vec<Rec> {
    let (mut out, mut p) = (Vec::new(), from);
    let to = to.min(b.len());
    while p + 8 <= to {
        let (Some(v), Some(kind), Some(len)) = (u16_at(b, p), u16_at(b, p + 2), i32_at(b, p + 4)) else { break };
        let end = usize::try_from(len).ok().and_then(|l| (p + 8).checked_add(l)).filter(|e| *e <= to).unwrap_or(to);
        out.push(Rec { inst: i32::from(v >> 4), kind: i32::from(kind), body: p + 8, end });
        p = end;
    }
    out
}

/// The settings of a shape: a value for each number, and the longer data that some have.
#[derive(Clone, Debug, Default)]
pub(crate) struct Props {
    pub all: BTreeMap<u16, i32>,
    pub data: BTreeMap<u16, Vec<u8>>,
}

impl Props {
    pub fn read(&mut self, b: &[u8], r: &Rec) {
        let n = usize::try_from(r.inst).unwrap_or(0);
        let mut at = r.body + n * 6;
        for k in 0..n {
            let o = r.body + k * 6;
            if o + 6 > r.end {
                break;
            }
            let (Some(id), Some(v)) = (u16_at(b, o), i32_at(b, o + 2)) else { break };
            let new = id & 0x3FFF;
            // A set of yes and no: only those that it says change.
            let v = match self.all.get(&new) {
                Some(old) if new & 0x3F == 0x3F => {
                    let said = v >> 16 & 0xFFFF;
                    v & said | old & !said & 0xFFFF | (v | old) & !0xFFFF
                }
                _ => v,
            };
            self.all.insert(new, v);
            if id & 0x8000 != 0 {
                let len = usize::try_from(v).unwrap_or(0);
                let end = at.saturating_add(len).min(r.end);
                self.data.insert(id & 0x3FFF, b.get(at.min(end)..end).unwrap_or(&[]).to_vec());
                at = end;
            }
        }
    }

    pub fn get(&self, id: u16) -> Option<i32> {
        self.all.get(&id).copied()
    }

    /// A yes or no: bit `bit` of the setting `id`, which counts only when its other half says so.
    pub fn flag(&self, id: u16, bit: u32) -> Option<bool> {
        let v = self.get(id)?;
        (v >> (bit + 16) & 1 != 0).then_some(v >> bit & 1 != 0)
    }

    pub fn text(&self, id: u16) -> Option<String> {
        let units: Vec<u16> = self.data.get(&id)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        Some(String::from_utf16_lossy(&units)).filter(|t| !t.is_empty())
    }

    /// Degrees from 0 to 360.
    pub fn turn(&self) -> f64 {
        (f64::from(self.get(4).unwrap_or(0)) / 65536.0).rem_euclid(360.0)
    }
}

/// The name that newer files have for a shape number.
pub(crate) fn preset(kind: i32) -> &'static str {
    const NAMES: [&str; 136] = [
        "rect", "rect", "roundRect", "ellipse", "diamond", "triangle", "rtTriangle", "parallelogram", "trapezoid", "hexagon", "octagon", "plus", "star5", "rightArrow", "rightArrow", "homePlate", "cube",
        "wedgeRoundRectCallout", "star16", "arc", "line", "plaque", "can", "donut", "rect", "rect", "rect", "rect", "rect", "rect", "rect", "rect", "straightConnector1", "bentConnector2", "bentConnector3",
        "bentConnector4", "bentConnector5", "curvedConnector2", "curvedConnector3", "curvedConnector4", "curvedConnector5", "callout1", "callout2", "callout3", "accentCallout1", "accentCallout2", "accentCallout3",
        "borderCallout1", "borderCallout2", "borderCallout3", "accentBorderCallout1", "accentBorderCallout2", "accentBorderCallout3", "ribbon", "ribbon2", "chevron", "pentagon", "noSmoking", "star8", "star16", "star32",
        "wedgeRectCallout", "wedgeRoundRectCallout", "wedgeEllipseCallout", "wave", "foldedCorner", "leftArrow", "downArrow", "upArrow", "leftRightArrow", "upDownArrow", "irregularSeal1", "irregularSeal2",
        "lightningBolt", "heart", "rect", "quadArrow", "leftArrowCallout", "rightArrowCallout", "upArrowCallout", "downArrowCallout", "leftRightArrowCallout", "upDownArrowCallout", "quadArrowCallout", "bevel",
        "leftBracket", "rightBracket", "leftBrace", "rightBrace", "leftUpArrow", "bentUpArrow", "bentArrow", "star24", "stripedRightArrow", "notchedRightArrow", "blockArc", "smileyFace", "verticalScroll",
        "horizontalScroll", "circularArrow", "circularArrow", "uturnArrow", "curvedRightArrow", "curvedLeftArrow", "curvedUpArrow", "curvedDownArrow", "cloudCallout", "ellipseRibbon", "ellipseRibbon2",
        "flowChartProcess", "flowChartDecision", "flowChartInputOutput", "flowChartPredefinedProcess", "flowChartInternalStorage", "flowChartDocument", "flowChartMultidocument", "flowChartTerminator",
        "flowChartPreparation", "flowChartManualInput", "flowChartManualOperation", "flowChartConnector", "flowChartPunchedCard", "flowChartPunchedTape", "flowChartSummingJunction", "flowChartOr", "flowChartCollate",
        "flowChartSort", "flowChartExtract", "flowChartMerge", "flowChartOfflineStorage", "flowChartOnlineStorage", "flowChartMagneticTape", "flowChartMagneticDisk", "flowChartMagneticDrum", "flowChartDisplay",
        "flowChartDelay",
    ];
    const LAST: [&str; 27] = [
        "flowChartAlternateProcess", "flowChartOffpageConnector", "callout1", "accentCallout1", "borderCallout1", "accentBorderCallout1", "leftRightUpArrow", "sun", "moon", "bracketPair", "bracePair", "star4", "doubleWave",
        "actionButtonBlank", "actionButtonHome", "actionButtonHelp", "actionButtonInformation", "actionButtonForwardNext", "actionButtonBackPrevious", "actionButtonEnd", "actionButtonBeginning", "actionButtonReturn",
        "actionButtonDocument", "actionButtonSound", "actionButtonMovie", "rect", "rect",
    ];
    let k = usize::try_from(kind).unwrap_or(0);
    NAMES.get(k).or_else(|| LAST.get(k.wrapping_sub(176))).copied().unwrap_or("rect")
}

/// The outline of a shape: a preset with its adjustments, or its own path.
pub(crate) fn geometry(kind: i32, p: &Props) -> String {
    if kind == 0 || kind == 100 && p.data.contains_key(&0x145) {
        if let Some(path) = custom(p) {
            return path;
        }
    }
    let name = preset(kind);
    let part = |id: u16| p.get(id).map(|v| f64::from(v) / 21600.0);
    let adjust: Vec<f64> = match name {
        "roundRect" | "octagon" | "plus" | "bevel" | "foldedCorner" => part(0x147).into_iter().collect(),
        "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" | "cloudCallout" => match (part(0x147), part(0x148)) {
            (None, None) => Vec::new(),
            (a, b) => vec![a.unwrap_or(0.0625) - 0.5, b.unwrap_or(1.2) - 0.5],
        },
        "bentConnector3" | "curvedConnector3" => part(0x147).into_iter().collect(),
        _ => Vec::new(),
    };
    let list: String = adjust.iter().enumerate().map(|(i, v)| format!("<a:gd name=\"adj{}\" fmla=\"val {:.0}\"/>", if adjust.len() == 1 && !name.contains("Connector") { String::new() } else { (i + 1).to_string() }, v * 100_000.0)).collect();
    format!("<a:prstGeom prst=\"{name}\"><a:avLst>{list}</a:avLst></a:prstGeom>")
}

fn custom(p: &Props) -> Option<String> {
    let points = p.data.get(&0x145)?;
    let count = usize::from(u16_at(points, 0)?);
    let small = matches!(u16_at(points, 4)?, 4 | 0xFFF0);
    let point = |i: usize| -> Option<(i32, i32)> {
        if small {
            Some((i32::from(u16_at(points, 6 + i * 4)? as i16), i32::from(u16_at(points, 8 + i * 4)? as i16)))
        } else {
            Some((i32_at(points, 6 + i * 8)?, i32_at(points, 10 + i * 8)?))
        }
    };
    let (l, t) = (p.get(0x140).unwrap_or(0), p.get(0x141).unwrap_or(0));
    let (r, b) = (p.get(0x142).unwrap_or(21600), p.get(0x143).unwrap_or(21600));
    let (w, h) = (r.checked_sub(l)?, b.checked_sub(t)?);
    if w <= 0 || h <= 0 || count == 0 || count > 20_000 {
        return None;
    }
    let mut path = String::new();
    let mut at = 0;
    let mut put = |tag: &str, n: usize, at: &mut usize| -> Option<()> {
        path += &format!("<a:{tag}>");
        for _ in 0..n {
            let (x, y) = point(*at)?;
            *at += 1;
            path += &format!("<a:pt x=\"{}\" y=\"{}\"/>", x.saturating_sub(l), y.saturating_sub(t));
        }
        path += &format!("</a:{tag}>");
        Some(())
    };
    let segments: Vec<u16> = p.data.get(&0x146).map(|d| d.get(6..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()).unwrap_or_default();
    if segments.is_empty() {
        put("moveTo", 1, &mut at)?;
        while at < count {
            put("lnTo", 1, &mut at)?;
        }
    }
    let mut started = segments.is_empty();
    for s in segments {
        let n = usize::from(s & 0x1FFF).clamp(1, 20_000);
        let done = match s >> 13 {
            0 => (0..n).try_for_each(|_| put("lnTo", 1, &mut at)),
            1 => (0..n).try_for_each(|_| put("cubicBezTo", 3, &mut at)),
            2 => {
                started = true;
                put("moveTo", 1, &mut at)
            }
            3 => put("close", 0, &mut at),
            _ => Some(()),
        };
        if done.is_none() {
            break;
        }
    }
    if !started || path.matches("<a:pt ").count() < 2 {
        return None;
    }
    // A part that could not be read is left out whole.
    let path = match path.rfind("</a:") {
        Some(i) => {
            let end = path[i..].find('>').map_or(path.len(), |k| i + k + 1);
            path[..end].to_string()
        }
        None => return None,
    };
    Some(format!("<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"{w}\" h=\"{h}\">{path}</a:path></a:pathLst></a:custGeom>"))
}

/// A colour as an element: "srgbClr" with the digits, or "schemeClr" with the name.
pub(crate) type Paint = (&'static str, String);

fn paint((tag, val): &Paint, inside: &str) -> String {
    format!("<a:{tag} val=\"{val}\">{inside}</a:{tag}>")
}

fn solid(c: &Paint, opacity: Option<i32>) -> String {
    let alpha = opacity.filter(|o| (0..65_536).contains(o)).map(|o| format!("<a:alpha val=\"{}\"/>", i64::from(o) * 100_000 / 65_536)).unwrap_or_default();
    format!("<a:solidFill>{}</a:solidFill>", paint(c, &alpha))
}

/// The fill and the line of a shape. `color` finds the colour of a stored number (0xRRGGBB), and `picture` the name of the
/// relation of a picture.
pub(crate) fn fill_and_line(kind: i32, p: &Props, color: &dyn Fn(i32) -> u32, picture: &dyn Fn(i32) -> Option<String>) -> String {
    let (fill, line) = fill_line(kind, p, &|c| ("srgbClr", format!("{:06X}", color(c) & 0xFF_FFFF)), picture);
    fill + &line
}

/// The fill and the line of a shape, each as an element, with colours that can have names.
pub(crate) fn fill_line(kind: i32, p: &Props, color: &dyn Fn(i32) -> Paint, picture: &dyn Fn(i32) -> Option<String>) -> (String, String) {
    let plain = matches!(kind, 20 | 32..=40);
    let mut s = String::new();
    let filled = p.flag(0x1BF, 4).unwrap_or(!plain && kind != 75);
    if !filled || plain {
        s += "<a:noFill/>";
    } else {
        let front = color(p.get(0x181).unwrap_or(0xFF_FFFF));
        let back = color(p.get(0x183).unwrap_or(0xFF_FFFF));
        let pic = p.get(0x186).and_then(picture);
        match (p.get(0x180).unwrap_or(0), pic) {
            (2 | 3, Some(id)) => s += &format!("<a:blipFill><a:blip r:embed=\"{id}\"/>{}</a:blipFill>", if p.get(0x180) == Some(3) { "<a:stretch><a:fillRect/></a:stretch>" } else { "<a:tile tx=\"0\" ty=\"0\" sx=\"100000\" sy=\"100000\" flip=\"none\" algn=\"tl\"/>" }),
            (4..=8, _) => {
                let angle = (90.0 - f64::from(p.get(0x18B).unwrap_or(0)) / 65536.0).rem_euclid(360.0);
                let focus = p.get(0x18C).unwrap_or(0);
                let stop = |at: i32, c: &Paint| format!("<a:gs pos=\"{at}\">{}</a:gs>", paint(c, ""));
                // The colours of a set of the program, each with its place in parts of 65536.
                let many: Vec<(i32, Paint)> = p
                    .data
                    .get(&0x197)
                    .map(|d| (0..usize::from(u16_at(d, 0).unwrap_or(0)).min(50)).map_while(|k| Some((i32_at(d, 10 + k * 8)?, color(i32_at(d, 6 + k * 8)?)))).collect())
                    .unwrap_or_default();
                // The focus is where the second colour is, in percent.
                let stops = match focus {
                    _ if many.len() > 1 => many.iter().map(|(at, c)| stop((i64::from(*at).clamp(0, 65_536) * 100_000 / 65_536) as i32, c)).collect(),
                    1..=99 | -99..=-1 => {
                        let (at, a, b) = if focus > 0 { (focus * 1000, &front, &back) } else { (-focus * 1000, &back, &front) };
                        stop(0, a) + &stop(at, b) + &stop(100_000, a)
                    }
                    100 | -100 => stop(0, &back) + &stop(100_000, &front),
                    _ => stop(0, &front) + &stop(100_000, &back),
                };
                s += &format!("<a:gradFill><a:gsLst>{stops}</a:gsLst><a:lin ang=\"{:.0}\" scaled=\"0\"/></a:gradFill>", angle * 60_000.0);
            }
            _ => s += &solid(&front, p.get(0x182)),
        }
    }
    let lined = p.flag(0x1FF, 3).unwrap_or(kind != 75);
    if !lined {
        return (s, "<a:ln><a:noFill/></a:ln>".into());
    }
    let width = p.get(0x1CB).unwrap_or(9525).clamp(0, 20_000_000);
    let fill = std::mem::take(&mut s);
    s += &format!("<a:ln w=\"{width}\">{}", solid(&color(p.get(0x1C0).unwrap_or(0)), p.get(0x1C1)));
    let dash = ["solid", "sysDash", "sysDot", "sysDashDot", "sysDashDotDot", "dot", "dash", "lgDash", "dashDot", "lgDashDot", "lgDashDotDot"];
    if let Some(d) = p.get(0x1CE).and_then(|d| usize::try_from(d).ok()).and_then(|d| dash.get(d)).filter(|d| **d != "solid") {
        s += &format!("<a:prstDash val=\"{d}\"/>");
    }
    let ends = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];
    for (id, tag) in [(0x1D0, "headEnd"), (0x1D1, "tailEnd")] {
        if let Some(e) = p.get(id).and_then(|d| usize::try_from(d).ok()).and_then(|d| ends.get(d)).filter(|e| **e != "none") {
            s += &format!("<a:{tag} type=\"{e}\"/>");
        }
    }
    (fill, s + "</a:ln>")
}

/// The parts of a picture that are cut off, as an element.
pub(crate) fn crop(p: &Props) -> String {
    let c = |id: u16| i64::from(p.get(id).unwrap_or(0)) * 100_000 / 65_536;
    let (t, b, l, r) = (c(0x100), c(0x101), c(0x102), c(0x103));
    if (t, b, l, r) == (0, 0, 0, 0) { String::new() } else { format!("<a:srcRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>") }
}

/// The name and the text for people who cannot see the shape, as attributes.
pub(crate) fn names(id: usize, p: &Props, usual: &str) -> String {
    let name = p.text(0x380).unwrap_or_else(|| format!("{usual} {id}"));
    let descr = p.text(0x381).map(|t| format!(" descr=\"{}\"", esc(&t))).unwrap_or_default();
    format!("<xdr:cNvPr id=\"{id}\" name=\"{}\"{descr}/>", esc(&name))
}

/// The pictures of a store: each with its file type; None for one that is not there.
pub(crate) fn pictures(b: &[u8]) -> Vec<Option<(Vec<u8>, String)>> {
    let mut out = Vec::new();
    let Some(top) = records(b, 0, b.len()).into_iter().find(|r| r.kind == 0xF000) else { return out };
    let Some(store) = records(b, top.body, top.end).into_iter().find(|r| r.kind == 0xF001) else { return out };
    for r in records(b, store.body, store.end) {
        let blip = match r.kind {
            // An entry of 36 bytes, the name, and the picture itself.
            0xF007 => {
                let name = usize::from(b.get(r.body + 33).copied().unwrap_or(0));
                records(b, r.body + 36 + name, r.end).into_iter().next()
            }
            0xF018..=0xF117 => Some(r),
            _ => None,
        };
        out.push(blip.and_then(|k| blip_of(b, &k)));
    }
    out
}

/// The picture that record `r` is or has in it.
pub(crate) fn blip_in(b: &[u8], r: &Rec) -> Option<(Vec<u8>, String)> {
    match r.kind {
        0xF007 => {
            let name = usize::from(b.get(r.body + 33).copied().unwrap_or(0));
            records(b, r.body + 36 + name, r.end).first().and_then(|k| blip_of(b, k))
        }
        0xF018..=0xF117 => blip_of(b, r),
        _ => None,
    }
}

/// The picture whose record starts at `at`.
pub(crate) fn blip_at(b: &[u8], at: usize) -> Option<(Vec<u8>, String)> {
    let size = usize::try_from(i32_at(b, at.checked_add(4)?)?).ok()?;
    let end = at.checked_add(8)?.checked_add(size)?;
    records(b, at, end.min(b.len())).first().and_then(|k| blip_of(b, k))
}

fn blip_of(b: &[u8], r: &Rec) -> Option<(Vec<u8>, String)> {
    // One or two marks of 16 bytes come first; odd instances have two.
    let ids = if r.inst & 1 != 0 { 32 } else { 16 };
    let packed = |ext: &str| -> Option<(Vec<u8>, String)> {
        let head = r.body + ids;
        let zipped = b.get(head + 32)? == &0;
        let data = b.get(head + 34..r.end)?;
        let mut d = if zipped { miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, 200 << 20).ok()? } else { data.to_vec() };
        if ext == "wmf" && !d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
            // The header that says how large the drawing is.
            let v = |k: usize| i32_at(b, head + 4 + k * 4).unwrap_or(0).clamp(-32_768, 32_767) as i16;
            let mut h = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0];
            for n in [v(0), v(1), v(2), v(3), 1440, 0, 0] {
                h.extend_from_slice(&n.to_le_bytes());
            }
            // The sum of all words before it.
            let sum = h.chunks_exact(2).fold(0u16, |a, c| a ^ u16::from_le_bytes([c[0], c[1]]));
            h.extend_from_slice(&sum.to_le_bytes());
            h.append(&mut d);
            d = h;
        }
        Some((d, ext.to_string()))
    };
    match r.kind {
        0xF01A => packed("emf"),
        0xF01B => packed("wmf"),
        0xF01D | 0xF02A => Some((b.get(r.body + ids + 1..r.end)?.to_vec(), "jpeg".into())),
        0xF01E => Some((b.get(r.body + ids + 1..r.end)?.to_vec(), "png".into())),
        0xF01F => Some((crate::legacy::bmp(b.get(r.body + ids + 1..r.end)?), "bmp".into())),
        0xF029 => Some((b.get(r.body + ids + 1..r.end)?.to_vec(), "tiff".into())),
        _ => None,
    }
}
