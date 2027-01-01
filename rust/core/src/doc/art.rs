//! What is drawn in a document besides its text: pictures in a line or on the page, shapes with text in them, groups and
//! charts. A thing in a line is a run of its own with one character ([`PIC`]); a thing on the page belongs to its paragraph.

use super::{Image, Para};
use crate::slides::model::SShape;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The character of a run that stands for its object.
pub const PIC: char = super::object::MARK;

/// What an object shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Art {
    Picture(Image),
    Shapes(Arc<Drawing>),
}

/// Shapes, charts and pictures that belong together.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Drawing {
    pub parts: Vec<Part>,
    /// The words for a screen reader.
    pub alt: String,
    /// The control of a form that these shapes stand for.
    pub control: Option<Arc<FormControl>>,
}

/// A control in a form of an OpenDocument text: a save writes it back, with its events.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FormControl {
    /// Its element, without its own number.
    pub xml: String,
    /// The start tag and the properties of the form that holds it.
    pub form: String,
    pub press: Option<crate::macros::press::Press>,
    /// The name that macros know it by.
    pub name: String,
}

/// One shape of a drawing. Its box is a share (0 to 1) of the box of the drawing.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Part {
    pub shape: SShape,
    /// The text in the shape.
    pub text: Vec<Para>,
    /// The room around the text in points: left, top, right, bottom.
    pub insets: [f32; 4],
    /// Where the text stands: 0 at the top, 1 in the middle, 2 at the bottom.
    pub anchor: i32,
    /// The shape is as high as its text needs, and at least as high as its box.
    pub grow: bool,
    /// The text runs from top to bottom: 0 no, 90 turned to the right, 270 to the left.
    pub turn: i32,
    /// The text goes on in another box, or comes from another one (see [`text_flow`]).
    pub link: Option<Arc<TextLink>>,
}

/// The name of a box whose text goes on in another one, and the name of that one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextLink {
    pub name: String,
    pub next: Option<String>,
}

/// The boxes that one text goes through.
#[derive(Clone, Debug)]
pub struct TextFlow {
    /// The first one has the text.
    pub boxes: Vec<Part>,
    /// The size of each box in points.
    pub sizes: Vec<(f32, f32)>,
    /// Which of them the asked one is.
    pub at: usize,
}

/// The most boxes that one text goes through.
const LONGEST: usize = 200;

/// The boxes that the text of this box goes through. None for a box with a text of its own alone.
pub fn text_flow(doc: &super::Doc, part: &Part) -> Option<TextFlow> {
    let own = part.link.as_ref()?;
    let all: Vec<(&Part, (f32, f32))> = doc
        .paras
        .iter()
        .flat_map(|p| p.floats().iter().map(|f| (&f.art, f.w, f.h)).chain(p.runs.iter().filter_map(|r| r.art.as_ref()).map(|i| (&i.art, i.w, i.h))))
        .filter_map(|(art, w, h)| if let Art::Shapes(d) = art { Some((d, w, h)) } else { None })
        .flat_map(|(d, w, h)| d.parts.iter().filter(|p| p.link.is_some()).map(move |p| (p, (p.shape.w * w, p.shape.h * h))))
        .collect();
    let link = |k: usize| all[k].0.link.as_deref();
    let named = |n: &str| (0..all.len()).find(|k| link(*k).is_some_and(|l| l.name == n));
    let before = |k: usize| link(k).and_then(|l| (0..all.len()).find(|j| *j != k && link(*j).is_some_and(|m| m.next.as_deref() == Some(l.name.as_str()))));
    let mut first = named(&own.name)?;
    for _ in 0..LONGEST {
        match before(first) {
            Some(k) => first = k,
            None => break,
        }
    }
    let mut list = vec![first];
    while let Some(k) = list.last().and_then(|k| link(*k)?.next.as_deref()).and_then(named).filter(|k| !list.contains(k) && list.len() < LONGEST) {
        list.push(k);
    }
    let at = list.iter().position(|k| link(*k).is_some_and(|l| l.name == own.name))?;
    (list.len() > 1).then(|| TextFlow { boxes: list.iter().map(|k| all[*k].0.clone()).collect(), sizes: list.iter().map(|k| all[*k].1).collect(), at })
}

/// An object in a line of text, with its size in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Inline {
    pub art: Art,
    pub w: f32,
    pub h: f32,
}

/// An object that stands on the page and not in a line (the letterhead behind a header, a text box beside the text).
#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub art: Art,
    /// The size in points.
    pub w: f32,
    pub h: f32,
    pub x: Spot,
    pub y: Spot,
    pub behind: bool,
    pub wrap: Wrap,
    /// Where the text stands beside an object of [`Wrap::Square`].
    pub side: super::around::Side,
    /// The room between it and the text: left, top, right, bottom.
    pub room: [f32; 4],
    /// The object as a Word file has it. A program that changes one of the fields above sets this to None.
    pub kept: Option<Arc<super::object::Object>>,
}

/// How the text goes around an object on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Wrap {
    /// The text does not see it.
    #[default]
    None,
    /// The text stands on both sides, or on the side with more room.
    Square,
    /// The text goes on under it.
    TopBottom,
}

/// The place of an object on the page in one direction.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Spot {
    /// From what: 0 the page, 1 the margins, 2 the paragraph (or its column).
    pub from: u8,
    /// How far from there, in points; not used where `align` is set.
    pub by: f32,
    /// 0 none, 1 the start, 2 the middle, 3 the end.
    pub align: u8,
}

impl Art {
    pub fn picture(&self) -> Option<&Image> {
        match self {
            Art::Picture(p) => Some(p),
            Art::Shapes(_) => None,
        }
    }

    /// Everything that changes how it looks.
    pub fn hash_into(&self, h: &mut impl Hasher) {
        match self {
            Art::Picture(p) => {
                (0u8, p.bytes.len(), p.w, p.h, p.rotation).hash(h);
                p.bytes.iter().step_by((p.bytes.len() / 512).max(1)).for_each(|b| b.hash(h));
                [p.crop_l, p.crop_t, p.crop_r, p.crop_b].iter().for_each(|v| v.to_bits().hash(h));
            }
            Art::Shapes(d) => (1u8, d.parts.len(), Arc::as_ptr(d) as usize).hash(h),
        }
    }

    /// The text in its shapes, one line for each paragraph.
    pub fn text(&self) -> String {
        match self {
            Art::Picture(_) => String::new(),
            Art::Shapes(d) => d.parts.iter().flat_map(|p| &p.text).map(Para::text).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n"),
        }
    }
}

impl Inline {
    pub fn hash_into(&self, h: &mut impl Hasher) {
        (self.w.to_bits(), self.h.to_bits()).hash(h);
        self.art.hash_into(h);
    }
}

impl Float {
    /// How high it lies among the objects of its page, as its file says it: a greater number is over a smaller one.
    pub fn level(&self) -> Option<i64> {
        let xml = &self.kept.as_ref()?.xml;
        // The first one is that of the object; the text in it can have objects of its own.
        let at = ["relativeHeight=\"", "z-index:"].iter().filter_map(|m| Some(xml.find(m)? + m.len())).min()?;
        let text = &xml[at..];
        let end = text.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *i == 0 && *c == '-')).map_or(text.len(), |(i, _)| i);
        text[..end].parse().ok()
    }

    pub fn hash_into(&self, h: &mut impl Hasher) {
        let s = |s: &Spot| (s.from, s.by.to_bits(), s.align);
        (self.w.to_bits(), self.h.to_bits(), s(&self.x), s(&self.y), self.behind, self.wrap, self.side).hash(h);
        self.room.iter().for_each(|v| v.to_bits().hash(h));
        self.art.hash_into(h);
    }
}

/// The shapes that show a control of a form, `w` by `h` points.
pub(crate) fn of_control(c: &crate::sheet_controls::Control, w: f32, h: f32) -> Drawing {
    let size = |v: f32| (f64::from(v) * 12_700.0) as i64;
    let place = crate::sheet::Place { cx: size(w), cy: size(h), ..Default::default() };
    let align = |a: i32| match a { 1 => 1, 2 => 2, _ => 0 };
    let parts = crate::sheet_objects::control(c, place).into_iter().map(|mut shape| {
        let lines = std::mem::take(&mut shape.lines);
        let text = lines.iter().filter(|l| !l.text.is_empty()).map(|l| Para {
            align: align(l.align),
            before: Some(0.0),
            after: Some(0.0),
            line: Some(1.0),
            runs: vec![super::Run { text: l.text.clone(), size: l.size_pt, color: l.color.unwrap_or(0xFF00_0000_u32 as i32), b: l.bold, i: l.italic, font: Some(l.font.clone().unwrap_or_else(|| "Arial".into())), ..Default::default() }],
            ..Default::default()
        });
        Part { text: text.collect(), insets: <[f32; 4]>::try_from(shape.insets.as_slice()).unwrap_or([2.0, 0.0, 2.0, 0.0]), anchor: shape.anchor.clamp(0, 2), shape, ..Default::default() }
    });
    Drawing { parts: parts.collect(), alt: c.text.clone(), control: None }
}

/// Runs whose [`PIC`] letters stand for these objects in turn, each in a run of its own.
pub fn with_objects(runs: Vec<super::Run>, objects: Vec<Inline>) -> Vec<super::Run> {
    let mut left = objects.into_iter();
    let mut out = Vec::with_capacity(runs.len());
    for r in runs {
        if r.is_object() || !r.text.contains(PIC) {
            out.push(r);
            continue;
        }
        for (k, part) in r.text.split(PIC).enumerate() {
            if let Some(o) = (k > 0).then(|| left.next()).flatten() {
                out.push(super::Run { text: PIC.to_string(), art: Some(Arc::new(o)), ..r.clone() });
            }
            if !part.is_empty() {
                out.push(super::Run { text: part.into(), ..r.clone() });
            }
        }
    }
    out
}

impl Para {
    /// The objects that stand on the page and move with this paragraph.
    pub fn floats(&self) -> &[Float] {
        self.geo.as_ref().map_or(&[], |g| &g.floats)
    }

    pub fn set_floats(&mut self, floats: Vec<Float>) {
        if floats.is_empty() && self.floats().is_empty() {
            return;
        }
        let mut g = self.geo.as_deref().cloned().unwrap_or_default();
        g.floats = floats;
        self.geo = g.packed();
    }
}

impl Image {
    /// The picture in a type that every program shows.
    fn common(&self) -> Image {
        if !matches!(self.ext.as_str(), "emf" | "wmf") {
            return self.clone();
        }
        match crate::metafile::as_png(&self.bytes).and_then(|b| Image::from_raw(b, self.frac)) {
            Some(p) => Image { bytes: p.bytes, ext: p.ext, w: p.w, h: p.h, ..self.clone() },
            None => self.clone(),
        }
    }
}

impl super::Doc {
    /// The document without its objects, for a format that cannot hold them: a picture becomes a picture paragraph, and the
    /// text of a shape comes after the paragraph that has the shape. In a cell only the words stay. `nested`: the format has
    /// tables in cells.
    pub fn without_objects(&self, nested: bool) -> std::borrow::Cow<'_, super::Doc> {
        fn arts(p: &Para) -> impl Iterator<Item = (&Art, f32)> {
            p.runs.iter().filter_map(|r| r.art.as_ref()).map(|i| (&i.art, i.w)).chain(p.geo.iter().flat_map(|g| &g.floats).map(|f| (&f.art, f.w)))
        }
        let old = |p: &Para| p.image.as_ref().is_some_and(|i| matches!(i.ext.as_str(), "emf" | "wmf"));
        fn any(ps: &[Para], nested: bool) -> bool {
            ps.iter().any(|p| arts(p).next().is_some() || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, c)| any(c, nested) || (!nested && c.iter().any(|q| q.table.is_some())))))
        }
        fn clean(ps: &[Para], width: f32, body: bool, nested: bool, to: &mut Vec<usize>) -> Vec<Para> {
            let mut out: Vec<Para> = Vec::with_capacity(ps.len());
            for p in ps {
                to.push(out.len());
                let mut q = p.clone();
                q.image = q.image.map(|i| i.common());
                if let (Some(t), false, false) = (&p.table, body, nested) {
                    // A table in a cell gives its text to the cell.
                    for (r, row) in t.rows.iter().enumerate() {
                        for c in 0..row.len() {
                            let ps = crate::edit::place::cell_paras(t, r, c);
                            out.extend(clean(&ps, width, false, nested, &mut Vec::new()).into_iter().filter(|p| !p.text().trim().is_empty()));
                        }
                    }
                    continue;
                }
                if let Some(t) = &mut q.table {
                    let kept: Vec<bool> = t.rich.iter().map(|((r, c), _)| t.rich_at(*r as usize, *c as usize).is_some()).collect();
                    for (((r, c), cell), same) in t.rich.iter_mut().zip(kept) {
                        if any(cell, nested) || (!nested && cell.iter().any(|q| q.table.is_some())) {
                            *cell = clean(cell, width, false, nested, &mut Vec::new());
                            if let Some(text) = t.rows.get_mut(*r as usize).and_then(|row| row.get_mut(*c as usize)).filter(|_| same) {
                                *text = super::rich_text(cell);
                            }
                        }
                    }
                }
                if arts(p).next().is_none() {
                    out.push(q);
                    continue;
                }
                q.runs.retain(|r| !r.is_object());
                q.set_floats(Vec::new());
                // A paragraph of objects alone would leave an empty line.
                let mut more: Vec<Para> = Vec::new();
                for (a, w) in arts(p) {
                    let share = (w / width.max(1.0)).clamp(0.02, 1.0);
                    match a {
                        Art::Picture(im) if body => more.push(Para { image: Some(Image { frac: share, wrap: 0, ..im.common() }), align: p.align, ..Para::default() }),
                        Art::Picture(_) => {}
                        Art::Shapes(d) => {
                            for part in &d.parts {
                                if let Some(im) = part.shape.image.as_ref().filter(|_| body).and_then(|i| Image::from_raw(i.bytes.clone(), share * part.shape.w.clamp(0.02, 1.0))) {
                                    more.push(Para { image: Some(im.common()), ..Para::default() });
                                }
                                more.extend(clean(&part.text, width, body, nested, &mut Vec::new()));
                            }
                        }
                    }
                }
                if !q.text().trim().is_empty() || more.is_empty() || q.section_break {
                    more.insert(0, q);
                } else {
                    if q.page_break {
                        (more[0].page_break, more[0].col_break) = (true, q.col_break);
                    }
                }
                out.extend(more);
            }
            out
        }
        if !any(&self.paras, nested) && !self.paras.iter().any(old) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut d = self.clone();
        let mut to = Vec::new();
        d.paras = clean(&self.paras, self.looks.page.text_width(), true, nested, &mut to);
        let mv = |p: &mut Option<usize>| *p = p.and_then(|i| to.get(i).copied());
        d.bookmarks.iter_mut().for_each(|b| mv(&mut b.para));
        d.comments.iter_mut().for_each(|c| mv(&mut c.para));
        std::borrow::Cow::Owned(d)
    }
}
