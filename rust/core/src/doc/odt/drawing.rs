//! Pictures, shapes, text boxes, charts and groups in a text file: in the line of text or on the page, as the file has them. The
//! reader of presentations knows how each element looks; the text in a shape is read like that of the document.

use super::place::clean;
use super::*;
use crate::doc::around::Side;
use crate::doc::art::{Art, Drawing, Float, Inline, Part, Wrap, PIC};
use crate::slides::model::SShape;
use crate::slides::odp::Drawer;
use std::sync::Arc;

/// Text boxes in text boxes that are read.
const DEEPEST: usize = 6;

/// A control in the forms of the document.
pub(super) struct Formed {
    look: Option<crate::sheet_controls::Control>,
    held: Arc<crate::doc::art::FormControl>,
}

/// An element with only the names that this program declares in its files.
fn known(n: &Node) -> Node {
    let good = |k: &str| k.split_once(':').is_some_and(|(p, _)| matches!(p, "form" | "office" | "script" | "xlink" | "xml" | "text" | "draw" | "svg" | "table" | "style" | "fo"));
    let mut out = Node { name: n.name.clone(), text: n.text.clone(), ..Default::default() };
    out.attrs = n.attrs.iter().filter(|(k, _)| good(k)).cloned().collect();
    out.children = n.children.iter().filter(|c| good(&c.name)).map(known).collect();
    out
}

/// The controls of the document by their names.
pub(super) fn forms(body: &Node) -> HashMap<String, Formed> {
    fn go(n: &Node, form: &str, out: &mut HashMap<String, Formed>, depth: usize) {
        if depth > 40 {
            return;
        }
        if n.name == "form:form" || n.name == "office:forms" {
            let mut head = known(n);
            head.children.retain(|c| c.name == "form:properties" || c.name == "office:event-listeners");
            let mut start = String::new();
            if n.name == "form:form" {
                head.to_xml(&mut start);
            }
            return n.children.iter().filter(|c| c.name.starts_with("form:")).for_each(|c| go(c, &start, out, depth + 1));
        }
        let Some(id) = n.attr("form:id").or_else(|| n.attr("xml:id")).filter(|_| n.name.starts_with("form:")) else { return };
        let mut own = known(n);
        own.attrs.retain(|(k, _)| k != "form:id" && k != "xml:id");
        let mut xml = String::new();
        own.to_xml(&mut xml);
        let held = crate::doc::art::FormControl { xml, form: form.to_string(), press: crate::sheet_controls::pressed(n, None), name: n.attr("form:name").unwrap_or("").to_string() };
        out.insert(id.to_string(), Formed { look: crate::sheet_controls::of_odf(n, None), held: Arc::new(held) });
    }
    let mut out = HashMap::new();
    body.kids("office:forms").for_each(|f| go(f, "", &mut out, 0));
    out
}

/// What a [`Reader`] needs for the objects of the text.
pub(super) struct Drawings<'a> {
    pub drawer: Drawer<'a>,
    /// Text boxes, and cells, around the text that is read now.
    pub depth: usize,
    pub cells: usize,
}

impl<'a> Drawings<'a> {
    pub fn new(entries: &'a crate::slides::model::Entries, content: &Node) -> Self {
        Drawings { drawer: Drawer::new(entries, content), depth: 0, cells: 0 }
    }
}

/// Whether there is something to draw in it.
pub(super) fn any(n: &Node) -> bool {
    !n.all("draw:frame").is_empty() || !n.all("draw:custom-shape").is_empty() || n.children.iter().any(|c| c.name == "office:body" || c.name == "office:master-styles")
}

/// An element with its box in points: left, top, width, height.
type Boxed<'n> = (&'n Node, [f32; 4]);

fn box_of(n: &Node) -> Option<[f32; 4]> {
    let p = crate::ods_objects::box_of(n)?;
    p.iter().all(|v| v.is_finite()).then_some(p)
}

/// The shapes of a group, or the element itself.
fn leaves<'n>(n: &'n Node, depth: usize, out: &mut Vec<Boxed<'n>>) {
    if n.attr_local("display") == Some("none") || out.len() > 4000 {
        return;
    }
    if matches!(n.name.as_str(), "draw:g" | "draw:a") {
        if depth < 24 {
            n.children.iter().for_each(|c| leaves(c, depth + 1, out));
        }
    } else if n.name.starts_with("draw:") {
        // The height of a text box is often only the least one.
        let least = n.child("draw:text-box").and_then(|t| pt(t.attr("fo:min-height"))).unwrap_or(0.0);
        out.extend(box_of(n).map(|b| (n, [b[0], b[1], b[2], b[3].max(least)])));
    }
}

/// Whether a frame has only a picture in it, which stands upright.
fn plain_picture(n: &Node) -> bool {
    n.name == "draw:frame" && n.attr("draw:transform").is_none() && n.child("draw:image").is_some() && !n.children.iter().any(|c| matches!(c.name.as_str(), "draw:object" | "draw:text-box" | "draw:plugin" | "table:table"))
}

impl Reader<'_> {
    /// Whether objects show in their place.
    pub(super) fn drawn(&self) -> bool {
        self.drawings.is_some()
    }

    /// Whether a picture that is alone in its line can be a paragraph of its own here, which the editor can change.
    fn lone(&self) -> bool {
        !self.in_header && self.drawings.as_ref().is_some_and(|d| d.depth == 0 && d.cells == 0)
    }

    /// An object in a paragraph or between two of them. `out`: the runs of the paragraph.
    #[inline(never)]
    pub(super) fn drawing(&mut self, n: &Node, f: &F, out: Option<&mut Vec<Run>>) {
        if n.name == "draw:a" {
            let link = F { link: n.attr("xlink:href").map(str::to_string), ..f.clone() };
            let kids: Vec<&Node> = n.children.iter().filter(|c| c.name.starts_with("draw:")).collect();
            return match out {
                Some(out) => kids.into_iter().for_each(|c| self.drawing(c, &link, Some(&mut *out))),
                None => kids.into_iter().for_each(|c| self.drawing(c, &link, None)),
            };
        }
        if f.hidden == Some(true) || self.concealed {
            return;
        }
        let mut found = Vec::new();
        leaves(n, 0, &mut found);
        let Some([x, y, w, h]) = found.iter().map(|b| b.1).reduce(|a, b| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
        }) else {
            return;
        };
        let (w, h) = (clean(w, 0.75, 6000.0), clean(h, 0.75, 6000.0));
        let gs = n.attr("draw:style-name");
        let Some(art) = self.art(n, &found, [x, y, w, h]) else { return };
        let line = n.attr("text:anchor-type") == Some("as-char");
        if let Some(out) = out.filter(|_| line) {
            out.push(Run { art: Some(Arc::new(Inline { art, w, h })), ..f.run(PIC.to_string()) });
            return;
        }
        let attr = |a: &str| self.graphic_attr(gs, a);
        let side = |a: &str| clean(pt(attr(&format!("fo:margin-{a}")).or_else(|| attr("fo:margin")).as_deref()).unwrap_or(0.0), 0.0, 400.0);
        let wrap = match attr("style:wrap").as_deref() {
            Some("run-through") => Wrap::None,
            Some("left" | "right" | "parallel" | "dynamic" | "biggest") => Wrap::Square,
            Some(_) => Wrap::TopBottom,
            None if n.name == "draw:frame" => Wrap::TopBottom,
            None => Wrap::None,
        };
        let float = Float {
            kept: None,
            art,
            w,
            h,
            x: place::spot(attr("style:horizontal-pos").as_deref(), attr("style:horizontal-rel").as_deref(), Some(x)),
            y: place::spot(attr("style:vertical-pos").as_deref(), attr("style:vertical-rel").as_deref(), Some(y)),
            behind: wrap == Wrap::None && attr("style:run-through").as_deref() == Some("background"),
            wrap,
            side: match attr("style:wrap").as_deref() {
                Some("left") => Side::Left,
                Some("right") => Side::Right,
                Some("dynamic" | "biggest") => Side::Larger,
                _ => Side::Both,
            },
            room: [side("left"), side("top"), side("right"), side("bottom")],
        };
        self.floats.push(float);
    }

    fn art(&mut self, n: &Node, found: &[Boxed], [x, y, w, h]: [f32; 4]) -> Option<Art> {
        let gs = n.attr("draw:style-name");
        let ruled = |r: &Self, gs: Option<&str>| r.edges_of(gs).iter().any(Option::is_some) || r.back_of(gs).is_some();
        if plain_picture(n) && !ruled(self, gs) {
            if let Img::Some(mut pic) = self.image_from(n) {
                if pic.ready() {
                    pic.wrap = 0;
                    return Some(Art::Picture(pic));
                }
            }
        }
        if let [(e, _)] = found {
            if let Some(d) = self.control(e, w, h) {
                return Some(Art::Shapes(Arc::new(d)));
            }
        }
        let mut parts = Vec::new();
        for (e, b) in found {
            let frame = e.name == "draw:frame";
            let text = e.child("draw:text-box").filter(|_| frame);
            let host = text.or_else(|| (!frame).then_some(*e));
            let (words, grow) = match host {
                Some(t) => (self.words_in(t), text.is_some_and(|t| t.attr("fo:min-height").is_some() || e.attr("svg:height").is_none()) || !frame && self.graphic_attr(e.attr("draw:style-name"), "draw:auto-grow-height").as_deref() == Some("true")),
                None => (Vec::new(), false),
            };
            let style = e.attr("draw:style-name");
            let mut shown = self.drawings.as_ref().map(|d| d.drawer.shapes(e, [x, y, w, h])).unwrap_or_default();
            let place = SShape { x: (b[0] - x) / w, y: (b[1] - y) / h, w: b[2] / w, h: b[3] / h, ..Default::default() };
            if shown.is_empty() {
                shown.push(place.clone());
            }
            if frame {
                // The border and the background of a frame of the text.
                let back = self.back_of(style);
                let edges = self.edges_of(style);
                let s = &mut shown[0];
                // Only the text box says how high the frame is.
                s.h = if e.attr("svg:height").is_none() { place.h } else { s.h };
                if back.is_some() && s.fill.is_none() && s.look.as_ref().is_none_or(|l| l.fill.is_none()) {
                    s.fill = back;
                }
                let same = edges[0].is_some() && edges.iter().all(|e| *e == edges[0]);
                if let Some((width, color)) = edges[0].filter(|_| same) {
                    if s.image.is_some() || s.chart.is_some() {
                        shown.push(SShape { line: Some(color), line_w: width, geom: "rect".into(), ..place.clone() });
                    } else {
                        (s.line, s.line_w) = (Some(color), width);
                    }
                } else {
                    for (k, e) in edges.iter().enumerate() {
                        let Some((width, color)) = *e else { continue };
                        let (x, y) = (place.x + if k == 2 { place.w } else { 0.0 }, place.y + if k == 3 { place.h } else { 0.0 });
                        let (w, h) = if k % 2 == 0 { (0.0, place.h) } else { (place.w, 0.0) };
                        shown.push(SShape { x, y, w, h, line: Some(color), line_w: width, geom: "line".into(), ..Default::default() });
                    }
                }
            }
            // Letters that fill a shape are the shape.
            if e.child("draw:enhanced-geometry").is_some_and(|g| g.attr("draw:text-path") == Some("true")) {
                parts.extend(shown.into_iter().map(|shape| Part { shape, ..Part::default() }));
                continue;
            }
            // The shape that holds the text is the one that the text of the slide stood in.
            let own = shown.iter().position(|s| !s.lines.is_empty()).unwrap_or(0);
            for (k, mut s) in shown.into_iter().enumerate() {
                let mut part = Part::default();
                s.lines = Vec::new();
                if k == own && !words.is_empty() {
                    part.text = words.clone();
                    let pad = |a: &str| clean(pt(self.graphic_attr(style, &format!("fo:padding-{a}")).or_else(|| self.graphic_attr(style, "fo:padding")).as_deref()).unwrap_or(0.0), 0.0, 400.0);
                    part.insets = match s.insets.as_slice() {
                        [l, t, r, b] if !frame => [*l, *t, *r, *b],
                        _ => [pad("left"), pad("top"), pad("right"), pad("bottom")],
                    };
                    // The text area of the shape is a part of its box.
                    if let Some([l, t, tw, th]) = s.text_box {
                        let (sw, sh) = (s.w * w, s.h * h);
                        for (i, v) in part.insets.iter_mut().zip([l * sw, t * sh, (1.0 - l - tw) * sw, (1.0 - t - th) * sh]) {
                            *i = clean(*i + v, 0.0, 4000.0);
                        }
                    }
                    part.anchor = s.anchor.clamp(0, 2);
                    part.turn = (s.text_turn.rem_euclid(360.0) / 90.0).round() as i32 % 4 * 90;
                    part.grow = grow || s.text_fit == 2;
                }
                part.shape = s;
                parts.push(part);
            }
        }
        let alt = ["svg:desc", "svg:title"].iter().find_map(|k| n.child(k)).map(|t| t.text.trim().to_string()).unwrap_or_default();
        (!parts.is_empty()).then(|| Art::Shapes(Arc::new(Drawing { parts, alt, control: None })))
    }

    /// A control: its look is in the forms of the document and not at its place.
    fn control(&self, n: &Node, w: f32, h: f32) -> Option<Drawing> {
        let own = self.forms.get(n.attr("draw:control").filter(|_| n.name == "draw:control")?)?;
        let mut d = own.look.as_ref().map(|c| crate::doc::art::of_control(c, w, h)).unwrap_or_default();
        if d.parts.is_empty() {
            d.parts.push(Part { shape: SShape { w: 1.0, h: 1.0, ..Default::default() }, ..Default::default() });
        }
        d.control = Some(own.held.clone());
        Some(d)
    }

    /// The lines around a frame: left, top, right, bottom, with their width and colour.
    fn edges_of(&self, style: Option<&str>) -> [Option<(f32, i32)>; 4] {
        ["left", "top", "right", "bottom"].map(|s| {
            let v = self.graphic_attr(style, &format!("fo:border-{s}")).or_else(|| self.graphic_attr(style, "fo:border"))?;
            if v.contains("none") || v.contains("hidden") {
                return None;
            }
            let width = v.split_whitespace().find_map(|p| pt(Some(p))).filter(|w| *w > 0.0)?;
            Some((width.min(50.0), v.split_whitespace().find(|p| p.starts_with('#')).map_or(0xFF00_0000_u32 as i32, |c| hex_color(Some(c)))))
        })
    }

    fn back_of(&self, style: Option<&str>) -> Option<i32> {
        let by_fill = self.graphic_attr(style, "draw:fill");
        if by_fill.is_some() {
            return None;
        }
        let c = self.graphic_attr(style, "fo:background-color").filter(|c| c.starts_with('#'))?;
        Some(hex_color(Some(&c))).filter(|c| *c != 0)
    }

    /// The text in a shape or a text box. Empty when it shows nothing.
    fn words_in(&mut self, host: &Node) -> Vec<Para> {
        if !host.children.iter().any(|c| c.name.starts_with("text:") || c.name.starts_with("table:") || c.name.starts_with("draw:") && host.name == "draw:text-box") {
            return Vec::new();
        }
        match &mut self.drawings {
            Some(d) if d.depth < DEEPEST => d.depth += 1,
            _ => return Vec::new(),
        }
        let paras = std::mem::take(&mut self.paras);
        let floats = std::mem::take(&mut self.floats);
        let (pending, names, orphans) = (std::mem::take(&mut self.pending), std::mem::take(&mut self.pending_bookmarks), std::mem::take(&mut self.orphan_bookmarks));
        let (flips, cuts) = (std::mem::take(&mut self.flips), std::mem::take(&mut self.cuts));
        let (depth, item, region) = (std::mem::take(&mut self.list_depth), std::mem::take(&mut self.item), self.region.take());
        let (masters, breaks, page) = (std::mem::take(&mut self.para_master), std::mem::take(&mut self.master_breaks), self.page_now.clone());
        let after = self.break_after.take();
        let (marks, comments) = (self.bookmarks.len(), self.comments.len());
        self.block(host, None, false);
        let mut own = std::mem::replace(&mut self.paras, paras);
        self.end_floats(&mut own);
        self.floats = floats;
        (self.pending, self.pending_bookmarks, self.orphan_bookmarks) = (pending, names, orphans);
        (self.flips, self.cuts) = (flips, cuts);
        (self.list_depth, self.item, self.region) = (depth, item, region);
        (self.para_master, self.master_breaks, self.page_now) = (masters, breaks, page);
        self.break_after = after;
        // What stands in the box belongs to the paragraph that has the box.
        self.pending_bookmarks.extend(self.bookmarks.drain(marks..).map(|b| b.name));
        self.comments.iter_mut().skip(comments).for_each(|c| c.para = None);
        if let Some(d) = &mut self.drawings {
            d.depth -= 1;
        }
        let shows = |p: &Para| p.is_block() || !kt::blank(&p.text()) || !p.floats().is_empty();
        if own.iter().any(shows) { own } else { Vec::new() }
    }

    /// Objects after the last paragraph go with that one.
    pub(super) fn end_floats(&mut self, paras: &mut Vec<Para>) {
        if self.floats.is_empty() {
            return;
        }
        let mut floats = std::mem::take(&mut self.floats);
        if paras.last().is_none_or(Para::is_block) {
            paras.push(Para::default());
        }
        if let Some(p) = paras.last_mut() {
            let mut all = p.floats().to_vec();
            all.append(&mut floats);
            p.set_floats(all);
        }
    }

    /// The picture of a paragraph that has nothing else, and is no wider than the text.
    pub(super) fn lone_picture(&self, runs: &[Run]) -> Option<Image> {
        if !self.lone() || !self.floats.is_empty() || !runs.iter().all(|r| r.art.is_some() || kt::blank(&r.text)) {
            return None;
        }
        let mut arts = runs.iter().filter_map(|r| r.art.as_ref());
        let (Some(i), None) = (arts.next(), arts.next()) else { return None };
        let text = self.page_now.as_ref().unwrap_or(&self.looks.page).text_width().max(1.0);
        let im = i.art.picture()?;
        let (w, h) = (im.w.max(1) as f32 * (1.0 - im.crop_l - im.crop_r).max(0.05), im.h.max(1) as f32 * (1.0 - im.crop_t - im.crop_b).max(0.05));
        ((h / w * i.w / i.h - 1.0).abs() < 0.03 && i.w <= text * 1.01).then(|| Image { frac: (i.w / text).clamp(0.002, 1.0), ..im.clone() })
    }
}
