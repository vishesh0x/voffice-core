//! What a shape takes from the theme: the fills, lines and effects that its style names, the background of a slide, and the
//! colours of a picture.

use super::super::model::{Recolor, STile};
use super::*;

const FILL_TAGS: [&str; 5] = ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill"];

fn fill_node(n: &Node) -> Option<&Node> {
    n.children.iter().find(|c| FILL_TAGS.contains(&c.name.as_str()))
}

/// Puts the colour `by` in place of each "phClr" of a theme style; the changes of the theme come after the ones of the colour.
fn with_color(n: &mut Node, by: &Node) {
    for c in &mut n.children {
        if c.name == "a:schemeClr" && c.attr("val") == Some("phClr") {
            let mut to = by.clone();
            for k in &c.children {
                to.add(k.clone());
            }
            *c = to;
        } else {
            with_color(c, by);
        }
    }
}

impl ThemeInfo {
    /// Entry `n` (from 1) of a list of the theme's styles, with the colour of the reference in it.
    fn style(&self, list: &str, n: usize, color: Option<&Node>) -> Option<Node> {
        let mut e = self.fmt.as_ref()?.child(list)?.children.get(n.checked_sub(1)?)?.clone();
        if let Some(c) = color {
            with_color(&mut e, c);
        }
        Some(e)
    }

    /// The fill of a reference: 1 to 3 are the fills of shapes, 1001 to 1003 the ones of backgrounds.
    pub(super) fn fill_ref(&self, r: &Node) -> Option<Node> {
        let n = attr_i(r, "idx")?;
        let color = r.children.first();
        match n {
            1..=999 => self.style("a:fillStyleLst", n as usize, color),
            1001..=1999 => self.style("a:bgFillStyleLst", n as usize - 1000, color),
            _ => None,
        }
    }

    /// The properties of a shape with all that its style takes from the theme put in where they say nothing.
    pub(super) fn with_style(&self, sp_pr: Option<&Node>, style: Option<&Node>) -> Option<Node> {
        let Some(style) = style.filter(|_| self.fmt.is_some()) else { return sp_pr.cloned() };
        let mut out = sp_pr.cloned().unwrap_or_else(|| Node::new("p:spPr", &[]));
        if fill_node(&out).is_none() && out.child("a:grpFill").is_none() {
            if let Some(f) = style.child("a:fillRef").and_then(|r| self.fill_ref(r)) {
                out.add(f);
            }
        }
        let line = style.child("a:lnRef").and_then(|r| self.style("a:lnStyleLst", attr_i(r, "idx")?.max(0) as usize, r.children.first()));
        if let Some(mut base) = line {
            if let Some(own) = out.child("a:ln") {
                for (k, v) in &own.attrs {
                    base.set_attr(k, Some(v));
                }
                if fill_node(own).is_some() {
                    base.retain_children(|c| !FILL_TAGS.contains(&c.name.as_str()));
                }
                for c in &own.children {
                    let name = c.name.clone();
                    base.retain_children(|k| k.name != name);
                    base.add(c.clone());
                }
            }
            out.retain_children(|c| c.name != "a:ln");
            out.add(base);
        }
        if !out.children.iter().any(|c| matches!(c.name.as_str(), "a:effectLst" | "a:effectDag")) {
            let effect = style.child("a:effectRef").and_then(|r| self.style("a:effectStyleLst", attr_i(r, "idx")?.max(0) as usize, r.children.first()));
            if let Some(l) = effect.as_ref().and_then(|e| e.child("a:effectLst")) {
                out.add(l.clone());
            }
        }
        Some(out)
    }
}

/// The changes of the colours of a picture that its a:blip names.
pub(super) fn recolor_of(blip: &Node, th: &ThemeInfo) -> Vec<Recolor> {
    let share = |n: &Node, a: &str| attr_f(n, a).map_or(0.0, |v| (v / 100_000.0).clamp(-1.0, 1.0));
    let s = th.color_scheme();
    let color = |n: &Node| {
        // Scheme names go through the colour map of the master.
        let e = n.children.first().unwrap_or(n);
        let alpha = style::color_of(e, &s).map_or(0xFF00_0000, |c| c & 0xFF00_0000);
        color_el(e, th, None).map(|c| c as u32 & 0xFF_FFFF | alpha)
    };
    blip.children
        .iter()
        .filter_map(|e| {
            Some(match e.name.as_str() {
                "a:grayscl" => Recolor::Gray,
                "a:biLevel" => Recolor::BlackWhite(share(e, "thresh")),
                "a:lum" => Recolor::Light(share(e, "bright"), share(e, "contrast")),
                "a:duotone" => Recolor::Duo(color_el(e.children.first()?, th, None)? as u32, color_el(e.children.get(1)?, th, None)? as u32),
                "a:clrChange" => Recolor::Swap(color(e.child("a:clrFrom")?)?, color(e.child("a:clrTo")?)?),
                _ => return None,
            })
        })
        .collect()
}

/// How a picture fill repeats (a:tile), or None when it covers the shape once.
pub(super) fn tile_of(fill: &Node, pic: &Picture) -> Option<STile> {
    let none = Node::default();
    let t = match fill.child("a:tile") {
        Some(t) => t,
        // A fill that does not say how: the picture repeats in its own size.
        None if fill.child("a:stretch").is_none() => &none,
        None => return None,
    };
    let share = |a: &str| attr_f(t, a).map_or(1.0, |v| v / 100_000.0).abs().clamp(0.01, 100.0);
    let dpi = attr_f(fill, "dpi").filter(|d| *d > 0.0).unwrap_or(96.0);
    let shift = |a: &str| (attr_f(t, a).unwrap_or(0.0) / EMU).clamp(-10_000.0, 10_000.0);
    let align = match t.attr("algn").unwrap_or("tl") {
        "t" => (1, 0),
        "tr" => (2, 0),
        "l" => (0, 1),
        "ctr" => (1, 1),
        "r" => (2, 1),
        "bl" => (0, 2),
        "b" => (1, 2),
        "br" => (2, 2),
        _ => (0, 0),
    };
    let flip = t.attr("flip").unwrap_or("none");
    Some(STile {
        w: (pic.width as f32 * 72.0 / dpi * share("sx")).max(1.0),
        h: (pic.height as f32 * 72.0 / dpi * share("sy")).max(1.0),
        dx: shift("tx"),
        dy: shift("ty"),
        align,
        flip: (flip.contains('x'), flip.contains('y')),
    })
}

/// A pattern fill (a:pattFill) as a small picture that repeats.
pub(super) fn pattern_of(fill: &Node, th: &ThemeInfo) -> Option<(Picture, STile)> {
    let color = |t: &str, or: u32| fill.child(t).and_then(|c| c.children.first()).and_then(|c| color_el(c, th, None)).map_or(or, |c| c as u32);
    let (fg, bg) = (color("a:fgClr", 0xFF00_0000), color("a:bgClr", 0xFFFF_FFFF));
    let rows = pattern_rows(fill.attr("prst").unwrap_or("pct50"));
    // A bitmap file of 8 x 8 points with 24 bits each: every reader of pictures knows it.
    let mut b = Vec::with_capacity(54 + 192);
    b.extend(b"BM");
    for v in [54 + 192, 0, 54, 40, 8, 8, 1 | 24 << 16, 0, 192, 3780, 3780, 0, 0u32] {
        b.extend(v.to_le_bytes());
    }
    for row in rows.iter().rev() {
        for x in 0..8 {
            let c = if row & (0x80 >> x) != 0 { fg } else { bg };
            b.extend(&c.to_le_bytes()[..3]);
        }
    }
    let pic = Picture { bytes: b, width: 8, height: 8 };
    Some((pic, STile { w: 6.0, h: 6.0, dx: 0.0, dy: 0.0, align: (0, 0), flip: (false, false) }))
}

/// The points of a preset pattern, one byte for each of 8 rows, the left point first.
fn pattern_rows(name: &str) -> [u8; 8] {
    match name {
        "pct5" => [0x80, 0, 0, 0, 0x08, 0, 0, 0],
        "pct10" => [0x80, 0, 0x08, 0, 0x80, 0, 0x08, 0],
        "pct20" => [0x88, 0, 0x22, 0, 0x88, 0, 0x22, 0],
        "pct25" => [0x88, 0x22, 0x88, 0x22, 0x88, 0x22, 0x88, 0x22],
        "pct30" => [0xAA, 0x44, 0xAA, 0x11, 0xAA, 0x44, 0xAA, 0x11],
        "pct40" => [0xAA, 0x55, 0xAA, 0x51, 0xAA, 0x55, 0xAA, 0x15],
        "pct60" => [0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB, 0x55],
        "pct70" => [0x77, 0xDD, 0x77, 0xDD, 0x77, 0xDD, 0x77, 0xDD],
        "pct75" => [0x77, 0xFF, 0xDD, 0xFF, 0x77, 0xFF, 0xDD, 0xFF],
        "pct80" => [0xF7, 0xFF, 0x7F, 0xFF, 0xF7, 0xFF, 0x7F, 0xFF],
        "pct90" => [0xFF, 0xFF, 0xFF, 0xF7, 0xFF, 0xFF, 0xFF, 0x7F],
        "horz" | "ltHorz" => [0xFF, 0, 0, 0, 0xFF, 0, 0, 0],
        "narHorz" => [0xFF, 0, 0xFF, 0, 0xFF, 0, 0xFF, 0],
        "dkHorz" => [0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0],
        "vert" | "ltVert" => [0x88; 8],
        "narVert" => [0xAA; 8],
        "dkVert" => [0xCC; 8],
        "dashHorz" => [0xF0, 0, 0, 0, 0x0F, 0, 0, 0],
        "dashVert" => [0x80, 0x80, 0x80, 0x80, 0x08, 0x08, 0x08, 0x08],
        "cross" | "smGrid" => [0xFF, 0x88, 0x88, 0x88, 0xFF, 0x88, 0x88, 0x88],
        "lgGrid" => [0xFF, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
        "dotGrid" => [0xAA, 0, 0x80, 0, 0x80, 0, 0x80, 0],
        "dnDiag" | "ltDnDiag" => [0x88, 0x44, 0x22, 0x11, 0x88, 0x44, 0x22, 0x11],
        "dkDnDiag" => [0xCC, 0x66, 0x33, 0x99, 0xCC, 0x66, 0x33, 0x99],
        "wdDnDiag" => [0xC1, 0xE0, 0x70, 0x38, 0x1C, 0x0E, 0x07, 0x83],
        "dashDnDiag" => [0, 0, 0x88, 0x44, 0x22, 0x11, 0, 0],
        "upDiag" | "ltUpDiag" => [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88],
        "dkUpDiag" => [0x33, 0x66, 0xCC, 0x99, 0x33, 0x66, 0xCC, 0x99],
        "wdUpDiag" => [0x83, 0x07, 0x0E, 0x1C, 0x38, 0x70, 0xE0, 0xC1],
        "dashUpDiag" => [0, 0, 0x11, 0x22, 0x44, 0x88, 0, 0],
        "diagCross" | "openDmnd" => [0x82, 0x44, 0x28, 0x10, 0x28, 0x44, 0x82, 0x01],
        "dotDmnd" => [0x80, 0, 0x22, 0, 0x08, 0, 0x22, 0],
        "solidDmnd" => [0x10, 0x38, 0x7C, 0xFE, 0x7C, 0x38, 0x10, 0],
        "smCheck" => [0x99, 0x66, 0x66, 0x99, 0x99, 0x66, 0x66, 0x99],
        "lgCheck" => [0xF0, 0xF0, 0xF0, 0xF0, 0x0F, 0x0F, 0x0F, 0x0F],
        "horzBrick" => [0xFF, 0x80, 0x80, 0x80, 0xFF, 0x08, 0x08, 0x08],
        "diagBrick" => [0x01, 0x02, 0x04, 0x08, 0x18, 0x24, 0x42, 0x81],
        "zigZag" => [0x81, 0x42, 0x24, 0x18, 0x81, 0x42, 0x24, 0x18],
        "wave" => [0, 0x18, 0x25, 0xC0, 0, 0x18, 0x25, 0xC0],
        "weave" => [0x88, 0x54, 0x22, 0x45, 0x88, 0x14, 0x22, 0x51],
        "plaid" => [0xAA, 0x55, 0xAA, 0x55, 0xF0, 0xF0, 0xF0, 0xF0],
        "trellis" => [0xFF, 0x66, 0xFF, 0x99, 0xFF, 0x66, 0xFF, 0x99],
        "sphere" => [0x77, 0x89, 0x8F, 0x8F, 0x77, 0x98, 0xF8, 0xF8],
        "shingle" => [0x03, 0x84, 0x48, 0x30, 0x0C, 0x02, 0x01, 0x01],
        "divot" => [0, 0x10, 0x08, 0x10, 0, 0x01, 0x80, 0x01],
        "smConfetti" => [0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04],
        "lgConfetti" => [0xB1, 0x30, 0x03, 0x1B, 0xD8, 0xC0, 0x0C, 0x8D],
        _ => [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55],
    }
}

/// A picture that fills a shape, a cell or a slide.
#[derive(Clone)]
pub(super) struct PicFill {
    pub(super) pic: Picture,
    pub(super) crop: Option<SCrop>,
    pub(super) opacity: f32,
    pub(super) tile: Option<STile>,
    pub(super) recolor: Vec<Recolor>,
}

impl PicFill {
    pub(super) fn put(self, sh: &mut SShape) {
        sh.image = Some(self.pic);
        sh.crop = self.crop;
        sh.opacity = self.opacity;
        sh.tile = self.tile;
        sh.recolor = self.recolor;
    }
}

impl Reader<'_> {
    /// The picture or pattern of the fill in `holder`. `part` is the part whose relationships name the picture.
    pub(super) fn pic_fill_of(&mut self, holder: &Node, part: &str, th: &ThemeInfo) -> Option<PicFill> {
        if let Some(f) = holder.child("a:pattFill") {
            let (pic, tile) = pattern_of(f, th)?;
            return Some(PicFill { pic, crop: None, opacity: 1.0, tile: Some(tile), recolor: Vec::new() });
        }
        let bf = holder.child("a:blipFill")?;
        let blip = bf.child("a:blip")?;
        let rid = blip.attr("r:embed").map(|s| s.to_string());
        // A fill that comes from the theme has its picture there.
        let pic = self.picture(part, rid.as_deref()).or_else(|| self.picture(th.part.as_deref()?, rid.as_deref()))?;
        let crop = crop_of_fill(bf).or_else(|| {
            let r = bf.child("a:stretch")?.child("a:fillRect")?;
            let v = |k: &str| (attr_f(r, k).unwrap_or(0.0) / 100_000.0).clamp(-10.0, 0.9);
            let (l, t, rr, b) = (v("l"), v("t"), v("r"), v("b"));
            // The picture is larger than the shape (values below 0): the shape shows a part of it.
            let (w, h) = (1.0 - l - rr, 1.0 - t - b);
            let c = SCrop { left: -l / w, top: -t / h, right: -rr / w, bottom: -b / h };
            (w > 0.01 && h > 0.01 && [l, t, rr, b].iter().any(|v| *v != 0.0)).then_some(c)
        });
        Some(PicFill { tile: tile_of(bf, &pic), recolor: recolor_of(blip, th), opacity: opacity_of_fill(bf), crop, pic })
    }

    /// The background that `bg` (p:bg) says: its colour, and a shape over the whole slide for more than a colour.
    pub(super) fn background(&mut self, bg: &Node, part: &str, th: &ThemeInfo) -> (Option<i32>, Option<SShape>) {
        let from_theme;
        let pr = match (bg.child("p:bgPr"), bg.child("p:bgRef")) {
            (Some(pr), _) => pr,
            (None, Some(r)) => {
                let plain = r.children.first().and_then(|c| color_el(c, th, None));
                match th.fill_ref(r) {
                    Some(f) => {
                        let mut n = Node::new("p:bgPr", &[]);
                        n.add(f);
                        from_theme = n;
                        &from_theme
                    }
                    None => return (plain, None),
                }
            }
            _ => return (None, None),
        };
        let color = fill_color_of(Some(pr), th);
        let whole = SShape { w: 1.0, h: 1.0, ..Default::default() };
        if let Some(p) = self.pic_fill_of(pr, part, th) {
            let mut sh = whole;
            p.put(&mut sh);
            return (color, Some(sh));
        }
        if pr.child("a:gradFill").is_some() {
            if let Some(f) = fill_of_holder(pr, th) {
                // A gradient is drawn as a shape over the whole slide (the colour of the slide is the first one).
                return (color, Some(SShape { fill: color, look: Some(ShapeStyle { fill: Some(f), ..Default::default() }), ..whole }));
            }
        }
        (color, None)
    }
}

/// A copy whose scheme colours are the ones that the colour map of the master means ("bg1" can be the dark one).
pub(super) fn mapped(n: &Node, th: &ThemeInfo) -> Node {
    let mut n = n.clone();
    fn go(n: &mut Node, th: &ThemeInfo) {
        if n.name == "a:schemeClr" {
            if let Some(to) = n.attr("val").and_then(|v| th.map.get(v)).cloned() {
                n.set_attr("val", Some(&to));
            }
        }
        n.children.iter_mut().for_each(|c| go(c, th));
    }
    go(&mut n, th);
    n
}
