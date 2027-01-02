//! Writes what [`crate::doc::geo`] holds: indents, tab stops, lines, list definitions, cell space and complete headers.
use super::*;
use crate::doc::around::Side;
use crate::doc::geo::{self, Art, Float, Geo, HfBody, Inline, LineRule, ListLevel, ListShape, Rule, Spot, Stop, StopKind, Wrap};
use crate::doc::numerals;
use std::cell::RefCell;
use std::sync::Arc;

fn tw(v: f32) -> i32 {
    round(v * 20.0)
}

fn border(tag: &str, r: &Rule) -> String {
    if r.width <= 0.0 {
        return format!("<w:{tag} w:val=\"nil\"/>");
    }
    let kind = ["single", "double", "dashed", "dotted"][usize::from(r.kind.min(3))];
    let color = if r.color == 0 { "auto".to_string() } else { hex(r.color) };
    format!("<w:{tag} w:val=\"{kind}\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{color}\"/>", round(r.each() * 8.0).max(2), round(r.space))
}

/// The w:pgBorders of a page whose lines did not come from a Word file.
pub(super) fn page_borders_xml(pg: &crate::doc::PageSetup) -> String {
    let Some(b) = pg.borders.as_deref() else { return String::new() };
    let text = [pg.top, pg.left, pg.bottom, pg.right];
    // Word has no more than 31 points between a line and what it is measured from: the edge of the paper or the text.
    let space = |k: usize, of_sheet: bool| if b.of_sheet == of_sheet { b.sides[k].space } else { text[k] - b.sides[k].space - b.sides[k].width };
    let fits = |of_sheet: bool| (0..4).all(|k| b.sides[k].width <= 0.0 || (0.0..=31.0).contains(&space(k, of_sheet)));
    let of_sheet = if fits(b.of_sheet) { b.of_sheet } else { fits(!b.of_sheet) != b.of_sheet };
    let sides: String = ["top", "left", "bottom", "right"]
        .into_iter()
        .enumerate()
        .filter(|(k, _)| b.sides[*k].width > 0.0)
        .map(|(k, tag)| border(tag, &Rule { space: space(k, of_sheet).clamp(0.0, 31.0), ..b.sides[k] }))
        .collect();
    let display = ["", " w:display=\"firstPage\"", " w:display=\"notFirstPage\""][usize::from(b.pages.min(2))];
    format!("<w:pgBorders{} w:offsetFrom=\"{}\"{display}>{sides}</w:pgBorders>", if b.behind { " w:zOrder=\"back\"" } else { "" }, if of_sheet { "page" } else { "text" })
}

/// w:pBdr, w:shd and w:tabs, in the order of the schema.
pub(super) fn frame_xml(g: &Geo) -> String {
    let mut sb = String::new();
    if g.rules.iter().any(Option::is_some) {
        sb.push_str("<w:pBdr>");
        for (r, tag) in g.rules.iter().zip(["top", "left", "bottom", "right"]) {
            if let Some(r) = r {
                sb.push_str(&border(tag, r));
            }
        }
        sb.push_str("</w:pBdr>");
    }
    if let Some(c) = g.shade {
        sb.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", if c == 0 { "auto".to_string() } else { hex(c) }));
    }
    sb.push_str(&tabs_xml(&g.stops));
    sb
}

fn tabs_xml(stops: &[Stop]) -> String {
    if stops.is_empty() {
        return String::new();
    }
    let mut sb = String::from("<w:tabs>");
    for s in stops {
        let kind = match s.kind { StopKind::Left => "left", StopKind::Centre => "center", StopKind::Right => "right", StopKind::Decimal => "decimal", StopKind::Clear => "clear" };
        let lead = match s.lead { Some('.') => " w:leader=\"dot\"", Some('-') => " w:leader=\"hyphen\"", Some('_') => " w:leader=\"underscore\"", Some('·') => " w:leader=\"middleDot\"", _ => "" };
        sb.push_str(&format!("<w:tab w:val=\"{kind}\"{lead} w:pos=\"{}\"/>", tw(s.at)));
    }
    sb.push_str("</w:tabs>");
    sb
}

/// The attributes of w:spacing for a line height.
pub(super) fn line_attrs(rule: Option<LineRule>, times: Option<f32>) -> String {
    match (rule, times) {
        (Some(LineRule::Exact(v)), _) => format!(" w:line=\"{}\" w:lineRule=\"exact\"", tw(v)),
        (Some(LineRule::AtLeast(v)), _) => format!(" w:line=\"{}\" w:lineRule=\"atLeast\"", tw(v)),
        (None, Some(v)) => format!(" w:line=\"{}\" w:lineRule=\"auto\"", round(v * 240.0)),
        (None, None) => String::new(),
    }
}

pub(super) fn ind_xml(left: Option<f32>, right: Option<f32>, first: Option<f32>) -> String {
    if left.is_none() && right.is_none() && first.is_none() {
        return String::new();
    }
    let mut sb = String::from("<w:ind");
    if let Some(v) = left {
        sb.push_str(&format!(" w:left=\"{}\"", tw(v)));
    }
    if let Some(v) = right {
        sb.push_str(&format!(" w:right=\"{}\"", tw(v)));
    }
    match first {
        Some(v) if v < 0.0 => sb.push_str(&format!(" w:hanging=\"{}\"", tw(-v))),
        Some(v) => sb.push_str(&format!(" w:firstLine=\"{}\"", tw(v))),
        None => {}
    }
    sb.push_str("/>");
    sb
}

/// The lists of a document as Word needs them: a definition for each list of the file, and an instance (numId) for each stretch
/// that counts on. Word counts an instance on through the whole document, while the model starts lists again after a paragraph
/// between them, so a new instance starts wherever the two would differ.
#[derive(Default)]
pub(super) struct Numbering {
    shapes: Vec<Arc<ListShape>>,
    /// numId, the definition it is of, and the numbers that its levels start with.
    instances: Vec<(u32, u32, Vec<(usize, i32)>)>,
    /// The instance in use for each definition, and Word's numbers in it.
    now: HashMap<u32, (u32, [i32; lists::MAX as usize + 1])>,
    of: HashMap<usize, (u32, i32)>,
    /// The instances of the lists in text boxes, by the address of the definition.
    boxes: HashMap<usize, u32>,
}

impl Numbering {
    pub(super) fn new(m: &Doc) -> Numbering {
        // 1 and 2 are the app's own bullets and numbers.
        let mut n = Numbering { instances: vec![(1, 0, Vec::new()), (2, 1, Vec::new())], ..Default::default() };
        n.now.insert(0, (1, Default::default()));
        n.now.insert(1, (2, Default::default()));
        n.story(&m.paras);
        for b in &m.hf_bodies {
            n.story(&b.paras);
        }
        for s in std::iter::once(&m.paras).chain(m.hf_bodies.iter().map(|b| &b.paras)).flat_map(|ps| lists_in(ps)) {
            let key = Arc::as_ptr(&s) as usize;
            if !n.boxes.contains_key(&key) {
                let k = n.definition(&s);
                let id = n.instances.iter().map(|i| i.0).max().unwrap_or(0) + 1;
                n.instances.push((id, k, Vec::new()));
                n.boxes.insert(key, id);
            }
        }
        n
    }

    pub(super) fn of_boxes(&self) -> HashMap<usize, u32> {
        self.boxes.clone()
    }

    /// The number of a definition in the file.
    fn definition(&mut self, s: &Arc<ListShape>) -> u32 {
        let k = self.shapes.iter().position(|o| Arc::ptr_eq(o, s) || o == s).unwrap_or_else(|| {
            self.shapes.push(s.clone());
            self.shapes.len() - 1
        });
        k as u32 + 2
    }

    /// The numId and the level of a paragraph of the document.
    pub(super) fn get(&self, p: &Para) -> Option<(u32, i32)> {
        self.of.get(&(std::ptr::from_ref(p) as usize)).copied()
    }

    fn story(&mut self, ps: &[Para]) {
        let counts = geo::counts(ps);
        for (p, c) in ps.iter().zip(counts) {
            if let Some(t) = &p.table {
                for (_, ps) in &t.rich {
                    self.story(ps);
                }
            }
            let Some(c) = c else { continue };
            let shape = geo::shape_of(p);
            let l = shape.map_or(p.level.clamp(0, lists::MAX) as usize, |s| s.1);
            let def = match shape {
                Some((s, _)) => self.definition(s),
                None => u32::from(p.style == PStyle::Number),
            };
            let bullet = p.style == PStyle::Bullet || shape.is_some_and(|(s, l)| s.levels[l].format == "bullet");
            let start = |k: usize| shape.map_or(1, |(s, _)| s.levels[k].start);
            let state = self.now.get(&def).copied();
            let next = |w: &[i32; lists::MAX as usize + 1], k: usize| if w[k] == 0 { start(k) } else { w[k] + 1 };
            // The levels over this one count too, because a number can name them ("2.1").
            let fits = state.is_some_and(|(_, w)| bullet || (next(&w, l) == c[l] && (0..l).all(|k| c[k] == 0 || c[k] == w[k])));
            let (id, mut w) = match state {
                Some(s) if fits => s,
                _ => {
                    let id = self.instances.iter().map(|i| i.0).max().unwrap_or(0) + 1;
                    let mut w = [0; lists::MAX as usize + 1];
                    let mut from = Vec::new();
                    if !bullet {
                        for (k, n) in c.iter().enumerate().take(l + 1).filter(|(_, n)| **n > 0) {
                            if *n != start(k) || state.is_some() {
                                from.push((k, *n));
                            }
                            w[k] = if k == l { n - 1 } else { *n };
                        }
                    }
                    self.instances.push((id, def, from));
                    (id, w)
                }
            };
            if !bullet {
                w[l] = c[l];
            }
            w.iter_mut().skip(l + 1).for_each(|v| *v = 0);
            self.now.insert(def, (id, w));
            self.of.insert(std::ptr::from_ref(p) as usize, (id, l as i32));
        }
    }

    pub(super) fn xml(&self, looks: &Looks) -> String {
        let mut sb = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
        );
        for own in 0..2 {
            sb.push_str(&format!("<w:abstractNum w:abstractNumId=\"{own}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"));
            for l in 0..=lists::MAX {
                let (format, text) = if own == 0 { ("bullet", looks.bullet(l)) } else { (["decimal", "lowerLetter", "lowerRoman"][(l % 3) as usize], format!("%{}.", l + 1)) };
                sb.push_str(&level_xml(l, &ListLevel { left: 36.0 + 18.0 * l as f32, first: -18.0, format: format.into(), text, start: 1, ..Default::default() }));
            }
            sb.push_str("</w:abstractNum>");
        }
        for (k, s) in self.shapes.iter().enumerate() {
            sb.push_str(&format!("<w:abstractNum w:abstractNumId=\"{}\"><w:multiLevelType w:val=\"multilevel\"/>", k + 2));
            for (l, level) in (0..).zip(&s.levels) {
                sb.push_str(&level_xml(l, level));
            }
            sb.push_str("</w:abstractNum>");
        }
        for (id, def, from) in &self.instances {
            sb.push_str(&format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{def}\"/>"));
            for (l, n) in from {
                sb.push_str(&format!("<w:lvlOverride w:ilvl=\"{l}\"><w:startOverride w:val=\"{n}\"/></w:lvlOverride>"));
            }
            sb.push_str("</w:num>");
        }
        sb.push_str("</w:numbering>");
        sb
    }
}

fn level_xml(l: i32, v: &ListLevel) -> String {
    let legal = if v.legal { "<w:isLgl/>" } else { "" };
    let (format, own) = numerals::word_format(&v.format);
    let format = format!("<w:numFmt w:val=\"{}\"/>", esc(format));
    // Word's formats by example are newer than the first form of .docx, so a program that does not know them gets the common one.
    let format = own.map_or(format.clone(), |e| {
        format!(
            "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice Requires=\"w14\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"><w:numFmt w:val=\"custom\" w:format=\"{}\"/></mc:Choice><mc:Fallback>{format}</mc:Fallback></mc:AlternateContent>",
            esc(&e)
        )
    });
    let mut sb = format!(
        "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"{}\"/>{format}{legal}{}<w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"{}\"/><w:pPr>",
        v.start,
        match v.after { 1 => "<w:suff w:val=\"space\"/>", 2 => "<w:suff w:val=\"nothing\"/>", _ => "" },
        esc(&v.text),
        ["left", "center", "right"][v.align.clamp(0, 2) as usize]
    );
    if let Some(at) = v.stop {
        sb.push_str(&tabs_xml(&[Stop { at, ..Default::default() }]));
    }
    sb.push_str(&ind_xml(Some(v.left), None, Some(v.first)));
    sb.push_str("</w:pPr>");
    let mut r = String::new();
    if !v.font.is_empty() {
        r.push_str(&format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"/>", esc(&v.font)));
    }
    for (tag, on) in [("b", v.bold), ("i", v.italic)] {
        match on { Some(true) => r.push_str(&format!("<w:{tag}/>")), Some(false) => r.push_str(&format!("<w:{tag} w:val=\"0\"/>")), None => {} }
    }
    if v.color != 0 {
        r.push_str(&format!("<w:color w:val=\"{}\"/>", hex(v.color)));
    }
    if v.size > 0.0 {
        r.push_str(&format!("<w:sz w:val=\"{}\"/>", round(v.size * 2.0)));
    }
    if !r.is_empty() {
        sb.push_str(&format!("<w:rPr>{r}</w:rPr>"));
    }
    sb.push_str("</w:lvl>");
    sb
}

/// What the paragraphs of a story have when they do not say it: `Some` in the cells of a table of the app, which have no space
/// between their paragraphs.
pub(super) type Plain = bool;

/// A place on the page as attributes: how far from its start, or the side.
pub(super) fn spot_xml(s: &Spot, by: &str, side: &str, names: [&str; 3]) -> String {
    match s.align {
        0 => format!(" w:{by}=\"{}\"", round(s.by * 20.0)),
        k => format!(" w:{side}=\"{}\"", names[usize::from(k.min(3)) - 1]),
    }
}

/// The frame that a paragraph stands in.
pub(super) fn text_frame_xml(g: &Geo) -> String {
    let Some(f) = &g.frame else { return String::new() };
    let tw = |v: f32| round(v * 20.0);
    let anchor = |v: u8| ["page", "margin", "text", "page"][usize::from(v.min(3))];
    let size = |a: &str, v: f32| if v > 0.0 { format!(" w:{a}=\"{}\"", tw(v)) } else { String::new() };
    format!(
        "<w:framePr{}{}{}{}{} w:wrap=\"{}\" w:vAnchor=\"{}\" w:hAnchor=\"{}\"{}{}/>",
        size("w", f.w),
        size("h", f.h),
        if f.exact { " w:hRule=\"exact\"" } else { "" },
        size("hSpace", f.gap.0),
        size("vSpace", f.gap.1),
        if f.alone { "notBeside" } else { "around" },
        anchor(f.y.from),
        anchor(f.x.from),
        spot_xml(&f.x, "x", "xAlign", ["left", "center", "right"]),
        spot_xml(&f.y, "y", "yAlign", ["top", "center", "bottom"])
    )
}

/// Everything inside the w:pPr of a paragraph, in the order of the schema. `tail` goes last (w:sectPr).
pub(super) fn ppr_xml(m: &Doc, p: &Para, num: Option<(u32, i32)>, plain: Plain, tail: &str, now: &controls::Now) -> String {
    let none = Geo::default();
    let g = p.geo.as_deref().unwrap_or(&none);
    let look = m.looks.of(p);
    let mut sb = if p.is_block() { String::new() } else { format!("<w:pStyle w:val=\"{}\"/>", esc(&style_id_for(m, p))) };
    let (keep_lines, widow) = keeps_xml(p);
    sb.push_str(&keep_lines);
    if p.page_break && !p.col_break {
        sb.push_str("<w:pageBreakBefore/>");
    }
    if let Some(d) = p.drop() {
        let gap = if d.gap > 0.0 { format!(" w:hSpace=\"{}\"", tw(d.gap)) } else { String::new() };
        let (kind, from) = if d.margin { ("margin", "page") } else { ("drop", "text") };
        sb.push_str(&format!("<w:framePr w:dropCap=\"{kind}\" w:lines=\"{}\"{gap} w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"{from}\"/>", d.lines));
    } else if !p.more.as_deref().is_some_and(|m| m.contains("<w:framePr")) {
        sb.push_str(&text_frame_xml(g));
    }
    sb.push_str(&widow);
    if let Some((id, level)) = num {
        sb.push_str(&format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"));
    }
    if p.no_line_numbers {
        sb.push_str("<w:suppressLineNumbers/>");
    }
    sb.push_str(&frame_xml(g));
    match g.rtl {
        Some(false) => sb.push_str("<w:bidi w:val=\"0\"/>"),
        None if m.looks.told_sides || p.is_block() || !geo::from_right(p, &look, false) => {}
        _ => sb.push_str("<w:bidi/>"),
    }
    let (before, after) = (p.before.or(plain.then_some(0.0)), p.after.or(plain.then_some(0.0)));
    let own_line = plain.then(|| if p.style == PStyle::Body && p.style_id.is_none() { 1.0 } else { look.line.min(1.15) });
    let line = line_attrs(g.line, p.line.or(own_line));
    // Space of its own in a style that leaves the space to Word.
    let of_word = look.geo.as_ref().map_or([false; 2], |g| g.auto.map(|a| a == Some(true)));
    if before.is_some() || after.is_some() || !line.is_empty() {
        sb.push_str("<w:spacing");
        if let Some(v) = before {
            sb.push_str(&format!(" w:before=\"{}\"{}", tw(v), if of_word[0] { " w:beforeAutospacing=\"0\"" } else { "" }));
        }
        if let Some(v) = after {
            sb.push_str(&format!(" w:after=\"{}\"{}", tw(v), if of_word[1] { " w:afterAutospacing=\"0\"" } else { "" }));
        }
        sb.push_str(&line);
        sb.push_str("/>");
    }
    let mut left = (p.indent != 0.0 || g.left.is_some()).then_some(p.indent);
    let mut first = (p.first_line != 0.0 || g.first.is_some()).then_some(p.first_line);
    if num.is_some() {
        if geo::shape_of(p).is_none() {
            // A list of the app counts the indent from the place of its level.
            if p.indent != 0.0 {
                left = Some(p.indent + 36.0 + 18.0 * p.level.clamp(0, lists::MAX) as f32);
            }
            first = first.or(left.map(|_| -18.0));
        } else if look.geo.as_ref().is_some_and(|g| g.list.is_some()) {
            // The style is saved without its list, so the paragraph says what the style decided.
            let at = geo::place(p, &look);
            (left, first) = (Some(at.left), Some(at.first));
        }
    }
    sb.push_str(&ind_xml(left, g.right, first));
    match p.align {
        1 => sb.push_str("<w:jc w:val=\"center\"/>"),
        2 => sb.push_str("<w:jc w:val=\"right\"/>"),
        3 => sb.push_str("<w:jc w:val=\"both\"/>"),
        // The style has another side.
        _ if look.align > 0 && !p.is_block() => sb.push_str("<w:jc w:val=\"left\"/>"),
        _ => {}
    }
    let sized = g.end_size > 0.0 && p.runs.is_empty();
    if sized || p.hidden || p.end_rev != 0 {
        // The end mark of the paragraph: a recorded change, hidden, or the height of a paragraph without text.
        sb.push_str(&format!("<w:rPr>{}{}", end_xml(m, p, now), if p.hidden { "<w:vanish/>" } else { "" }));
        if sized {
            sb.push_str(&format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", round(g.end_size * 2.0)));
        }
        sb.push_str("</w:rPr>");
    }
    sb.push_str(tail);
    if let Some(x) = &p.more {
        sb.push_str(x);
        return in_order(sb, &PPR);
    }
    sb
}

/// The pictures of a part that is written: their relationship ids and data.
pub(super) struct Pics {
    prefix: &'static str,
    pub(super) list: RefCell<Vec<(String, Image)>>,
}

impl Pics {
    pub(super) fn new(prefix: &'static str) -> Pics {
        Pics { prefix, list: RefCell::new(Vec::new()) }
    }

    /// An object as the file had it.
    fn kept(&self, o: &object::Object, art: Option<&Art>, now: &controls::Now) -> String {
        let own = art.and_then(Art::picture).filter(|_| o.links.iter().any(|l| l.to == object::Target::Picture));
        now.keeper.xml(o, &own.map(|p| self.add(p).0).unwrap_or_default())
    }

    /// The object of a run as the inside of the run.
    pub(super) fn object(&self, m: &Doc, r: &Run, now: &controls::Now) -> String {
        match (&r.object, &r.art) {
            (Some(o), art) => self.kept(o, art.as_ref().map(|a| &a.art), now),
            (None, Some(i)) => match &i.art {
                Art::Picture(p) => inline_xml(i, p, self),
                Art::Shapes(d) => framed_inline(i, now.keeper.graphic(d, i.w, i.h, &|ps| shape_text(m, ps, self, now)), now.keeper.number()),
            },
            (None, None) => String::new(),
        }
    }

    /// An object on the page as the inside of a run.
    pub(super) fn float(&self, m: &Doc, f: &Float, now: &controls::Now) -> String {
        match (&f.kept, &f.art) {
            (Some(o), art) => self.kept(o, Some(art), now),
            (None, Art::Picture(p)) => float_xml(f, p, self),
            (None, Art::Shapes(d)) => framed_float(f, now.keeper.graphic(d, f.w, f.h, &|ps| shape_text(m, ps, self, now)), now.keeper.number()),
        }
    }

    pub(super) fn in_header(&self) -> bool {
        self.prefix != "rIdCell"
    }

    /// The relationship id and a number for one more picture.
    pub(super) fn add(&self, im: &Image) -> (String, usize) {
        let mut l = self.list.borrow_mut();
        let n = l.len() + 1;
        let id = format!("{}{n}", self.prefix);
        l.push((id.clone(), im.clone()));
        (id, n)
    }

    pub(super) fn name(id: &str, im: &Image) -> String {
        format!("{id}.{}", image_ext(im))
    }

    pub(super) fn rels(&self) -> String {
        self.list
            .borrow()
            .iter()
            .map(|(id, im)| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{}\"/>", Pics::name(id, im)))
            .collect()
    }
}

fn graphic(im: &Image, id: &str, n: usize, cx: i64, cy: i64) -> String {
    let crop = if im.crop_l + im.crop_t + im.crop_r + im.crop_b > 0.0 {
        let k = |v: f32| round(v.clamp(0.0, 0.9) * 100_000.0);
        format!("<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", k(im.crop_l), k(im.crop_t), k(im.crop_r), k(im.crop_b))
    } else {
        String::new()
    };
    format!(
        "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{id}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"
    )
}

fn inline_xml(p: &Inline, im: &Image, pics: &Pics) -> String {
    let (id, n) = pics.add(im);
    let (cx, cy) = emu_size(p.w, p.h);
    framed_inline(p, graphic(im, &id, n, cx, cy), 9000 + n)
}

fn emu_size(w: f32, h: f32) -> (i64, i64) {
    ((w * EMU_PER_PT).round() as i64, (h * EMU_PER_PT).round() as i64)
}

/// The text of a shape as the inside of a w:txbxContent.
fn shape_text(m: &Doc, ps: &[Para], pics: &Pics, now: &controls::Now) -> String {
    let mut out: String = ps
        .iter()
        .map(|p| match &p.table {
            Some(t) => table_xml(m, &Numbering::new(m), t, &m.looks.page, pics, now),
            None => cell_para_xml(m, &Numbering::new(m), p, false, &m.looks.page, pics, now),
        })
        .collect();
    if ps.last().is_none_or(|p| p.table.is_some()) {
        out.push_str("<w:p/>");
    }
    out
}

/// An a:graphic in a line of text.
fn framed_inline(p: &Inline, graphic: String, id: usize) -> String {
    let (cx, cy) = emu_size(p.w, p.h);
    format!(
        "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Object {id}\"/>{graphic}</wp:inline></w:drawing>"
    )
}

fn float_xml(f: &Float, im: &Image, pics: &Pics) -> String {
    let (id, n) = pics.add(im);
    let (cx, cy) = emu_size(f.w, f.h);
    framed_float(f, graphic(im, &id, n, cx, cy), 9000 + n)
}

/// An a:graphic that stands on the page.
fn framed_float(f: &Float, graphic: String, id: usize) -> String {
    let (cx, cy) = emu_size(f.w, f.h);
    let spot = |tag: &str, s: &Spot, own: &str, names: [&str; 3]| {
        let far = if own == "column" { "rightMargin" } else { "bottomMargin" };
        let at = match s.align {
            0 => format!("<wp:posOffset>{}</wp:posOffset>", (s.by * EMU_PER_PT).round() as i64),
            k => format!("<wp:align>{}</wp:align>", names[usize::from(k.min(3)) - 1]),
        };
        format!("<wp:{tag} relativeFrom=\"{}\">{at}</wp:{tag}>", match s.from { 0 => "page", 1 => "margin", 3 => far, _ => own })
    };
    format!(
        "<w:drawing><wp:anchor {} simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
         <wp:simplePos x=\"0\" y=\"0\"/>{}{}<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{}<wp:docPr id=\"{id}\" name=\"Object {id}\"/><wp:cNvGraphicFramePr/>{graphic}</wp:anchor></w:drawing>",
        [("distL", 0), ("distT", 1), ("distR", 2), ("distB", 3)].map(|(a, k)| format!("{a}=\"{}\"", (f.room[k] * EMU_PER_PT).round() as i64)).join(" "),
        u8::from(f.behind),
        spot("positionH", &f.x, "column", ["left", "center", "right"]),
        spot("positionV", &f.y, "paragraph", ["top", "center", "bottom"]),
        match f.wrap {
            Wrap::None => "<wp:wrapNone/>",
            Wrap::Square => match f.side {
                Side::Left => "<wp:wrapSquare wrapText=\"left\"/>",
                Side::Right => "<wp:wrapSquare wrapText=\"right\"/>",
                Side::Larger => "<wp:wrapSquare wrapText=\"largest\"/>",
                _ => "<wp:wrapSquare wrapText=\"bothSides\"/>",
            },
            Wrap::TopBottom => "<wp:wrapTopAndBottom/>",
        }
    )
}

/// A header or footer part with everything that the file had in it.
pub(super) fn hf_body_xml(m: &Doc, nums: &Numbering, b: &HfBody, watermark: &str, page: &PageSetup, pics: &Pics, now: &controls::Now) -> String {
    let tag = if b.footer { "ftr" } else { "hdr" };
    let mut ps = String::new();
    for p in &b.paras {
        if let Some(t) = &p.table {
            ps.push_str(&table_xml(m, nums, t, page, pics, now));
        } else {
            ps.push_str(&hf_para_xml(m, nums, p, false, pics, now));
        }
    }
    if b.paras.last().is_some_and(|p| p.table.is_some()) {
        ps.push_str("<w:p/>");
    }
    let mark = if trim(watermark).is_empty() { String::new() } else { watermark_xml(watermark) };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:{tag} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">{mark}{ps}</w:{tag}>"
    )
}

/// A paragraph with its pictures in the text and its page fields: in a header, or in a cell of it.
pub(super) fn hf_para_xml(m: &Doc, nums: &Numbering, p: &Para, plain: Plain, pics: &Pics, now: &controls::Now) -> String {
    let none = Geo::default();
    let g = p.geo.as_deref().unwrap_or(&none);
    let mut sb = format!("<w:p><w:pPr>{}</w:pPr>", ppr_xml(m, p, nums.get(p), plain, "", now));
    sb.push_str(&now.keeper.hidden(p));
    sb.extend(g.floats.iter().map(|f| format!("<w:r>{}</w:r>", pics.float(m, f, now))));
    for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
        let around = now.at(r);
        sb.push_str(around.map_or("", |a| &a.before));
        if let Some(xml) = around.and_then(|a| a.instead.as_ref()) {
            sb.push_str(xml);
        } else if r.is_object() {
            sb.push_str(&format!("<w:r>{}</w:r>", pics.object(m, r, now)));
        } else {
            let mut rest = r.text.as_str();
            while !rest.is_empty() {
                let next = [(notes::PAGE, "PAGE"), (notes::PAGES, "NUMPAGES")].into_iter().filter_map(|(t, f)| Some((rest.find(t)?, t, f))).min_by_key(|x| x.0);
                let run = |t: &str| run_xml(&Run { text: t.to_string(), link: None, rev: 0, ..r.clone() });
                match next {
                    Some((at, t, field)) => {
                        if at > 0 {
                            sb.push_str(&run(&rest[..at]));
                        }
                        sb.push_str(&format!("<w:fldSimple w:instr=\" {field} \">{}</w:fldSimple>", run("1")));
                        rest = &rest[at + t.len()..];
                    }
                    None => {
                        sb.push_str(&run(rest));
                        rest = "";
                    }
                }
            }
        }
        sb.push_str(around.map_or("", |a| &a.after));
    }
    sb.push_str("</w:p>");
    sb
}
