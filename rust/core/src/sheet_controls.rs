//! How the form controls of a sheet look: buttons, check boxes, lists, scroll bars. The file gives their kind, words and
//! state and no picture. Here they become plain shapes, so that each app draws them as it draws other shapes.

use crate::macros::press::Press;
use crate::sheet::{Place, Sheet};
use crate::xml::{esc, Node};
use std::collections::HashMap;

const PT: i64 = 12_700;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Button,
    Check,
    Option,
    Edit,
    Label,
    Group,
    List,
    Drop,
    Spin,
    Scroll,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Control {
    pub kind: Kind,
    /// The words on it, or the value of an edit field.
    pub text: String,
    /// The words with their fonts, as a `txBody` element of a drawing; None: plain words.
    pub body: Option<String>,
    /// On, off, or a grey "neither".
    pub on: Option<bool>,
    /// The lines of a list, and which are chosen.
    pub items: Vec<String>,
    pub chosen: Vec<usize>,
    /// Its own colour behind the words.
    pub fill: Option<u32>,
    /// Where the button of a scroll bar is: 0 at the start, 1 at the end.
    pub at: f64,
}

/// What a control of an .xlsx file says about itself: `data` is its x:ClientData, `text` its words, `sheet` holds its list.
pub(crate) fn of_vml(data: &Node, text: &str, sheet: &Sheet) -> Option<Control> {
    let get = |k: &str| data.children.iter().find(|c| c.name.rsplit(':').next() == Some(k)).map(|c| c.text.trim());
    let num = |k: &str| get(k).and_then(|v| v.parse::<i64>().ok());
    let kind = match data.attr("ObjectType")? {
        "Button" => Kind::Button,
        "Checkbox" => Kind::Check,
        "Radio" => Kind::Option,
        "Edit" => Kind::Edit,
        "Label" => Kind::Label,
        "GBox" => Kind::Group,
        "List" => Kind::List,
        "Drop" => Kind::Drop,
        "Spin" => Kind::Spin,
        "Scroll" => Kind::Scroll,
        _ => return None,
    };
    let mut c = Control { kind, text: text.to_string(), on: match num("Checked") { Some(2) => None, v => Some(v.is_some_and(|v| v != 0)) }, ..Default::default() };
    c.list(get("FmlaRange").unwrap_or(""), num("Sel").unwrap_or(0), sheet);
    c.scroll(num("Val").unwrap_or(0), num("Min").unwrap_or(0), num("Max").unwrap_or(100));
    Some(c)
}

/// An ActiveX control of a sheet or of a document. None: it has a picture and no words, or it is of another program.
pub(crate) fn of_active(c: &crate::macros::dialog::Control) -> Option<Control> {
    use crate::macros::dialog::Kind as K;
    let kind = match c.kind {
        K::Button | K::Toggle => Kind::Button,
        K::Label => Kind::Label,
        K::Text => Kind::Edit,
        K::Check => Kind::Check,
        K::Radio => Kind::Option,
        K::List => Kind::List,
        K::Combo => Kind::Drop,
        K::Spin => Kind::Spin,
        K::Scroll => Kind::Scroll,
        _ => return None,
    };
    let text = if matches!(c.kind, K::Text | K::Combo) { if c.password { "\u{2022}".repeat(c.value.chars().count()) } else { c.value.clone() } } else { c.text.clone() };
    let align = if kind == Kind::Button { "ctr" } else { ["l", "ctr", "r"][usize::from(c.align.min(2))] };
    let top = if c.lines && c.kind == K::Text || c.kind == K::Label { "t" } else { "ctr" };
    let size = if c.size == 0 { 8.0 } else { f64::from(c.size) / 20.0 };
    let body = (!text.is_empty()).then(|| body_in(&text, align, top, size, &format!("{:06X}", c.ink.unwrap_or(0) & 0xFF_FFFF), None).replace("<a:rPr ", if c.bold { "<a:rPr b=\"1\" " } else { "<a:rPr " }));
    let mut o = Control { kind, text, body, on: c.on, fill: c.fill, ..Default::default() };
    o.scroll(c.now.into(), c.min.into(), c.max.into());
    Some(o)
}

/// The controls in the forms of a sheet or of a document, by their names.
pub(crate) fn by_name<'a>(holder: &'a Node, out: &mut HashMap<&'a str, &'a Node>) {
    fn go<'a>(n: &'a Node, out: &mut HashMap<&'a str, &'a Node>, deep: usize) {
        for id in [n.attr("form:id"), n.attr("xml:id")].into_iter().flatten() {
            out.insert(id, n);
        }
        if deep < 40 {
            n.children.iter().filter(|c| c.name.starts_with("form:") && c.name != "form:properties").for_each(|c| go(c, out, deep + 1));
        }
    }
    holder.kids("office:forms").for_each(|f| go(f, out, 0));
}

/// The macro of an object of an OpenDocument file. `control`: its element in the forms.
pub(crate) fn pressed(n: &Node, control: Option<&Node>) -> Option<Press> {
    // What a control calls when it is used; the other events (the mouse is over it, it gets the keyboard) are no press.
    const EVENTS: [&str; 9] = ["dom:click", "form:performaction", "form:approveaction", "form:itemstatechange", "dom:mousedown", "dom:mouseup", "on-click", "on-performaction", "on-itemstatechange"];
    let all: Vec<&Node> = [Some(n), control].into_iter().flatten().flat_map(|n| n.kids("office:event-listeners")).flat_map(|l| l.kids("script:event-listener")).collect();
    let l = EVENTS.iter().find_map(|e| all.iter().find(|l| l.attr("script:event-name") == Some(e)))?;
    if let Some(a) = l.attr("xlink:href").filter(|a| !a.is_empty()) {
        return Some(Press::Script(a.to_string()));
    }
    // The form of older files.
    let name = l.attr("script:macro-name")?;
    let place = name.split_once(':').map_or("document", |p| p.0);
    let name = name.split_once(':').map_or(name, |p| p.1);
    Some(Press::Script(format!("vnd.sun.star.script:{name}?language=Basic&location={place}")))
}

/// A control of an OpenDocument file: the element in its forms. `sheet`: where the lines of a list can be.
pub(crate) fn of_odf(n: &Node, sheet: Option<&Sheet>) -> Option<Control> {
    let get = |k: &str| n.attr(&format!("form:{k}"));
    let yes = |k: &str| get(k) == Some("true");
    let value = || get("current-value").or_else(|| get("value")).unwrap_or("").to_string();
    let label = get("label").unwrap_or("").to_string();
    let num = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok());
    let mut c = Control { text: label, ..Default::default() };
    c.kind = match n.name.strip_prefix("form:")? {
        "button" => Kind::Button,
        "checkbox" => {
            c.on = match get("current-state").or_else(|| get("state")) { Some("checked") => Some(true), Some("unknown") => None, _ => Some(false) };
            Kind::Check
        }
        "radio" => {
            c.on = Some(if get("current-selected").is_some() { yes("current-selected") } else { yes("selected") });
            Kind::Option
        }
        "fixed-text" => Kind::Label,
        "frame" => Kind::Group,
        "listbox" => {
            let l: Vec<&Node> = n.kids("form:option").collect();
            c.items = l.iter().map(|o| o.attr("form:label").or_else(|| o.attr("form:value")).unwrap_or("").to_string()).collect();
            let on = |o: &&Node, k: &str| o.attr(k) == Some("true");
            c.chosen = l.iter().enumerate().filter(|(_, o)| on(o, "form:current-selected") || o.attr("form:current-selected").is_none() && on(o, "form:selected")).map(|p| p.0).collect();
            if let Some((from, s)) = get("source-cell-range").zip(sheet).filter(|_| c.items.is_empty()) {
                c.list(&crate::formula_text::odf_reference(from).unwrap_or_default(), 0, s);
            }
            if yes("dropdown") { Kind::Drop } else { Kind::List }
        }
        "combobox" => {
            c.text = value();
            Kind::Drop
        }
        "text" | "textarea" | "formatted-text" | "number" | "date" | "time" | "file" => {
            c.text = value();
            Kind::Edit
        }
        "password" => Kind::Edit,
        "value-range" => {
            let (low, high) = (num("min-value").unwrap_or(0.0), num("max-value").unwrap_or(100.0));
            c.scroll(num("current-value").or_else(|| num("value")).unwrap_or(low) as i64, low as i64, high as i64);
            if n.attr("form:control-implementation").is_some_and(|i| i.contains("Spin")) { Kind::Spin } else { Kind::Scroll }
        }
        _ => return None,
    };
    Some(c)
}

impl Control {
    /// Takes the lines of a list from the cells of its own sheet. `sel`: the chosen line, from 1.
    pub fn list(&mut self, range: &str, sel: i64, sheet: &Sheet) {
        let range = match range.rsplit_once('!') {
            Some((s, r)) if s.trim_matches('\'').replace("''", "'").eq_ignore_ascii_case(&sheet.name) => r,
            Some(_) => return,
            None => range,
        };
        let Some([r1, c, r2, _]) = crate::sheet_parts::area_of(range) else { return };
        self.items = (r1..=r2.min(r1.saturating_add(200))).map(|r| sheet.shown(r, c)).collect();
        self.chosen = usize::try_from(sel - 1).into_iter().collect();
    }

    pub fn scroll(&mut self, value: i64, min: i64, max: i64) {
        self.at = if max > min { ((value - min) as f64 / (max - min) as f64).clamp(0.0, 1.0) } else { 0.0 };
    }

    /// The colours of its box and of the line around it.
    fn frame(&self) -> (Option<String>, Option<&'static str>) {
        let own = self.fill.map(|f| format!("{:06X}", f & 0xFF_FFFF));
        let (fill, line) = match self.kind {
            Kind::Button | Kind::Spin | Kind::Scroll => (Some("F0F0F0"), Some("A0A0A0")),
            Kind::Edit | Kind::List | Kind::Drop => (Some("FFFFFF"), Some("A0A0A0")),
            Kind::Check | Kind::Option | Kind::Label => (None, None),
            Kind::Group => return (None, None),
        };
        (own.or(fill.map(str::to_string)), line)
    }

    /// The elements of a drawing that show it, in one group with the size of `place`.
    pub fn xml(&self, place: &Place) -> String {
        self.xml_at(0, 0, place.cx, place.cy)
    }

    pub fn xml_at(&self, x: i64, y: i64, w: i64, h: i64) -> String {
        let (left, top) = (x, y);
        let (w, h) = (w.max(1), h.max(1));
        let mut s = String::new();
        if let (Some(f), l) = self.frame() {
            s += &part("rect", (0, 0, w, h), "", Some(&f), l, "");
        }
        // A box with words: the fonts of the file, else those of the kind of control.
        let words = |b: (i64, i64, i64, i64), align: &str| {
            let body = self.body.clone().unwrap_or_else(|| body(&self.text, align, "ctr", 10.0));
            part("rect", b, "", None, None, &body)
        };
        match self.kind {
            Kind::Button => s += &words((0, 0, w, h), "ctr"),
            Kind::Label | Kind::Edit => s += &words((0, 0, w, h), "l"),
            Kind::Check | Kind::Option => {
                let d = (11 * PT).min(h).min(w);
                let (x, y) = (PT.min(w - d), (h - d) / 2);
                let round = self.kind == Kind::Option;
                let back = if self.on.is_none() { "D0D0D0" } else { "FFFFFF" };
                s += &part(if round { "ellipse" } else { "rect" }, (x, y, d, d), "", Some(back), Some("606060"), "");
                if self.on == Some(true) || self.on.is_none() && !round {
                    if round {
                        s += &part("ellipse", (x + d * 3 / 10, y + d * 3 / 10, d * 4 / 10, d * 4 / 10), "", Some("202020"), None, "");
                    } else {
                        let go = |n: &str, px: i64, py: i64| format!("<a:{n}><a:pt x=\"{px}\" y=\"{py}\"/></a:{n}>");
                        let path = format!("<a:custGeom><a:avLst/><a:gdLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"10000\" h=\"10000\" fill=\"none\">{}{}{}</a:path></a:pathLst></a:custGeom>", go("moveTo", 2000, 5000), go("lnTo", 4000, 8000), go("lnTo", 8000, 2000));
                        s += &part("", (x, y, d, d), &path, None, Some("202020"), "").replace("w=\"9525\"", "w=\"19050\"");
                    }
                }
                let left = x + d + 2 * PT;
                if w > left && !(self.text.is_empty() && self.body.is_none()) {
                    s += &words((left, 0, w - left, h), "l");
                }
            }
            Kind::Group => {
                let top = (6 * PT).min(h / 2);
                s += &part("rect", (0, top, w, h - top), "", None, Some("A0A0A0"), "");
                if !self.text.trim().is_empty() {
                    let wide = (self.text.chars().count() as i64 * 11 * PT / 2 + 6 * PT).min(w - (6 * PT).min(w / 2));
                    let body = self.body.clone().unwrap_or_else(|| body(&self.text, "l", "ctr", 10.0));
                    s += &part("rect", ((6 * PT).min(w / 2), 0, wide, (2 * top).max(1)), "", Some("FFFFFF"), None, &body);
                }
            }
            Kind::List => {
                let line = 13 * PT;
                for (k, t) in self.items.iter().enumerate().take(usize::try_from(h / line).unwrap_or(0)) {
                    let on = self.chosen.contains(&k);
                    let words = body(t, "l", "ctr", 9.0);
                    s += &part("rect", (PT, PT + k as i64 * line, (w - 2 * PT).max(1), line), "", on.then_some("CFE0F5"), None, &words);
                }
            }
            Kind::Drop => {
                let b = (14 * PT).min(w);
                let t = self.chosen.first().and_then(|k| self.items.get(*k)).unwrap_or(&self.text);
                if w > b && !t.is_empty() {
                    s += &part("rect", (0, 0, w - b, h), "", None, None, &body(t, "l", "ctr", 9.0));
                }
                s += &part("rect", (w - b, 0, b, h), "", Some("F0F0F0"), Some("A0A0A0"), "");
                s += &arrow((w - b, 0, b, h), "down");
            }
            Kind::Spin | Kind::Scroll => {
                let across = w > h;
                let d = if self.kind == Kind::Spin { if across { w / 2 } else { h / 2 } } else { if across { h.min(w / 2) } else { w.min(h / 2) } }.max(1);
                let (one, two) = if across { ((0, 0, d, h), (w - d, 0, d, h)) } else { ((0, 0, w, d), (0, h - d, w, d)) };
                for (b, way) in [(one, if across { "left" } else { "up" }), (two, if across { "right" } else { "down" })] {
                    s += &part("rect", b, "", Some("E4E4E4"), Some("A0A0A0"), "");
                    s += &arrow(b, way);
                }
                let room = if across { w } else { h } - 3 * d;
                if self.kind == Kind::Scroll && room > 0 {
                    let at = d + (room as f64 * self.at) as i64;
                    s += &part("rect", if across { (at, 0, d, h) } else { (0, at, w, d) }, "", Some("C8C8C8"), Some("A0A0A0"), "");
                }
            }
        }
        format!("<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id=\"2\" name=\"\"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></xdr:grpSpPr>{s}</xdr:grpSp>")
    }
}

/// One shape of a control. `path`: its own form, in place of the known one.
fn part(form: &str, (x, y, w, h): (i64, i64, i64, i64), path: &str, fill: Option<&str>, line: Option<&str>, body: &str) -> String {
    let paint = |c: Option<&str>| c.map_or("<a:noFill/>".to_string(), |c| format!("<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>"));
    let form = if path.is_empty() { format!("<a:prstGeom prst=\"{form}\"><a:avLst/></a:prstGeom>") } else { path.to_string() };
    format!(
        "<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"3\" name=\"\"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>{form}{}<a:ln w=\"9525\">{}</a:ln></xdr:spPr>{body}</xdr:sp>",
        w.max(1),
        h.max(1),
        paint(fill),
        paint(line)
    )
}

/// A small triangle in the middle of a button.
fn arrow((x, y, w, h): (i64, i64, i64, i64), way: &str) -> String {
    let d = w.min(h).min(12 * PT) / 2;
    let (l, t) = (x + (w - d) / 2, y + (h - d) / 2);
    let go = |n: &str, (px, py): (i64, i64)| format!("<a:{n}><a:pt x=\"{}\" y=\"{}\"/></a:{n}>", px * 1000, py * 1000);
    let p = match way {
        "up" => [(0, 7), (10, 7), (5, 2)],
        "down" => [(0, 3), (10, 3), (5, 8)],
        "left" => [(7, 0), (7, 10), (2, 5)],
        _ => [(3, 0), (3, 10), (8, 5)],
    };
    let path = format!("<a:custGeom><a:avLst/><a:gdLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"10000\" h=\"10000\">{}{}{}<a:close/></a:path></a:pathLst></a:custGeom>", go("moveTo", p[0]), go("lnTo", p[1]), go("lnTo", p[2]));
    part("", (l, t, d, d), &path, Some("404040"), None, "")
}

/// Words in one font.
pub(crate) fn body(text: &str, align: &str, anchor: &str, size: f64) -> String {
    body_in(text, align, anchor, size, "000000", None)
}

pub(crate) fn body_in(text: &str, align: &str, anchor: &str, size: f64, color: &str, face: Option<&str>) -> String {
    let face = face.map(|f| format!("<a:latin typeface=\"{}\"/>", esc(f))).unwrap_or_default();
    let lines: String = text.lines().map(|l| format!("<a:p><a:pPr algn=\"{align}\"/><a:r><a:rPr sz=\"{:.0}\"><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill>{face}</a:rPr><a:t>{}</a:t></a:r></a:p>", size * 100.0, esc(l))).collect();
    format!("<xdr:txBody><a:bodyPr wrap=\"square\" lIns=\"27432\" tIns=\"0\" rIns=\"27432\" bIns=\"0\" anchor=\"{anchor}\"/>{}</xdr:txBody>", if lines.is_empty() { "<a:p/>".into() } else { lines })
}
