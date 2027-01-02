//! An app that shows a text as paragraphs, pictures and text boxes (Android) has the pictures and the text boxes of the page as
//! paragraphs of their own, after the paragraph that they belong to. Before a save they go back where the file had them.

use super::art::{Art, Float, Inline, Wrap};
use super::object::{Held, Object, ObjectKind, Shown};
use super::show::Sight;
use super::{Doc, Image, Para, Run, TextBox};
use std::sync::Arc;

impl Doc {
    /// The document for such an app. Shapes without text, and what stands in a line, stay in their paragraph.
    pub fn apart(mut self) -> Doc {
        if !self.paras.iter().any(|p| p.floats().iter().any(|f| shown(f, 1.0).is_some())) {
            return self;
        }
        let width = self.looks.page.text_width();
        let (mut out, mut to) = (Vec::with_capacity(self.paras.len()), Vec::with_capacity(self.paras.len()));
        for mut p in std::mem::take(&mut self.paras) {
            to.push(out.len());
            let (mut stay, mut own) = (Vec::new(), Vec::new());
            for (order, f) in p.floats().iter().enumerate() {
                match shown(f, width) {
                    Some(s) => own.push(alone(f, order, s, &p)),
                    None => stay.push(f.clone()),
                }
            }
            if let Some(last) = own.last_mut() {
                p.set_floats(stay);
                // The section ends after all of the paragraph.
                (last.section_break, last.section_page) = (std::mem::take(&mut p.section_break), p.section_page.take());
            }
            out.push(p);
            out.append(&mut own);
        }
        self.paras = out;
        self.move_marks(&to);
        self
    }

    /// The way back. `all`: also the objects of a Word file, for a file of another kind; a Word file takes those as they were.
    pub fn together(mut self, all: bool) -> Doc {
        let (mut out, mut to): (Vec<Para>, Vec<usize>) = (Vec::with_capacity(self.paras.len()), Vec::with_capacity(self.paras.len()));
        let mut seen: Vec<*const Object> = Vec::new();
        for mut p in std::mem::take(&mut self.paras) {
            lines(&mut p, all);
            let mut floats: Vec<(usize, Float)> = Vec::new();
            p.objects.retain(|h| match (&h.shown, page(&h.object, all)) {
                (Shown::Not, Some(f)) => {
                    floats.push((h.object.order, f.clone()));
                    false
                }
                _ => true,
            });
            let object = p.objects.iter().find(|h| h.shown != Shown::Not).filter(|h| page(&h.object, all).is_some()).map(|h| h.object.clone());
            let own = object.and_then(|o| {
                let same = p.intact().is_some();
                // The pieces of one object go back as the one that they were.
                let again = seen.contains(&Arc::as_ptr(&o));
                if o.pieces > 1 && !same {
                    return None;
                }
                seen.push(Arc::as_ptr(&o));
                let f = page(&o, all)?;
                let f = if same { f.clone() } else { changed(f, &p, self.looks.page.text_width())? };
                Some((o.order, (!again).then_some(f)))
            });
            let Some((order, f)) = own else {
                add(&mut p, floats);
                to.push(out.len());
                out.push(p);
                continue;
            };
            floats.extend(f.map(|f| (order, f)));
            // The paragraph that had it can be gone, or a table stands there now.
            if out.last().is_none_or(|q| q.table.is_some() || q.text_box.is_some()) || p.page_break {
                out.push(Para { page_break: p.page_break, col_break: p.col_break, region: p.region.clone(), ..Para::default() });
            }
            to.push(out.len() - 1);
            let host = out.last_mut().unwrap();
            add(host, floats);
            if p.section_break {
                (host.section_break, host.section_page) = (true, p.section_page);
            }
        }
        self.paras = out;
        self.move_marks(&to);
        self
    }

    fn move_marks(&mut self, to: &[usize]) {
        let mv = |p: &mut Option<usize>| *p = p.and_then(|i| to.get(i).copied());
        self.bookmarks.iter_mut().for_each(|b| mv(&mut b.para));
        self.comments.iter_mut().for_each(|c| mv(&mut c.para));
    }
}

/// How the app shows an object of the page as a paragraph. None: it does not.
fn shown(f: &Float, width: f32) -> Option<Shown> {
    match &f.art {
        Art::Picture(im) => Some(Shown::picture(&picture(im, f, width))),
        Art::Shapes(d) if d.control.is_none() && d.parts.iter().all(|p| p.link.is_none()) => {
            let text = f.art.text();
            let part = d.parts.iter().find(|p| !p.text.is_empty())?;
            let shape = match part.shape.geom.as_str() {
                "ellipse" => 2,
                "roundRect" => 1,
                _ => 0,
            };
            (!text.is_empty()).then(|| Shown::Text(TextBox { text, shape, fill: part.shape.fill.unwrap_or(0) }))
        }
        Art::Shapes(_) => None,
    }
}

fn picture(im: &Image, f: &Float, width: f32) -> Image {
    let middle = match f.x.align {
        1 => 0.0,
        2 => 0.5,
        3 => 1.0,
        _ => (f.x.by + f.w / 2.0) / width.max(1.0),
    };
    let wrap = match f.wrap {
        Wrap::Square if middle > 0.5 => 2,
        Wrap::None if f.behind => 3,
        Wrap::None => 4,
        _ => 1,
    };
    Image { frac: (f.w / width.max(1.0)).clamp(0.01, 1.0), wrap, ..im.clone() }
}

/// The paragraph of an object.
fn alone(f: &Float, order: usize, shown: Shown, of: &Para) -> Para {
    let (image, text_box, kind) = match (&shown, &f.art) {
        (Shown::Text(t), _) => (None, Some(t.clone()), ObjectKind::Shape),
        (Shown::Picture(v), Art::Picture(im)) => (Some(Image { frac: v[2], wrap: v[8] as i32, ..im.clone() }), None, ObjectKind::Picture),
        _ => (None, None, ObjectKind::Shape),
    };
    let object = Object { kind, floating: true, w: f.w, h: f.h, pieces: 1, order, sight: Some(Arc::new(Sight::Page(f.clone()))), ..Object::default() };
    Para { image, text_box, region: of.region.clone(), objects: vec![Held { object: Arc::new(object), shown }], of_last: true, ..Para::default() }
}

/// Where the object stands on the page, when it goes back. An object with the XML of a Word file goes only to another kind of file.
fn page(o: &Object, all: bool) -> Option<&Float> {
    match o.sight.as_deref() {
        Some(Sight::Page(f)) if all || o.xml.is_empty() => Some(f),
        _ => None,
    }
}

fn add(p: &mut Para, mut floats: Vec<(usize, Float)>) {
    if floats.is_empty() {
        return;
    }
    floats.sort_by_key(|f| f.0);
    let mut all = p.floats().to_vec();
    for (order, f) in floats {
        all.insert(order.min(all.len()), f);
    }
    p.set_floats(all);
}

/// The objects in the lines of a paragraph, and of the paragraphs in its cells.
fn lines(p: &mut Para, all: bool) {
    let line = |r: &Run| match r.object.as_ref().filter(|o| r.art.is_none() && (all || o.xml.is_empty()))?.sight.as_deref()? {
        Sight::Line(i) => Some(Arc::new(Inline::clone(i))),
        Sight::Page(_) => None,
    };
    for r in &mut p.runs {
        if let Some(i) = line(r) {
            (r.art, r.object) = (Some(i), None);
        }
    }
    for q in p.table.iter_mut().flat_map(|t| &mut t.rich).flat_map(|c| &mut c.1) {
        lines(q, all);
    }
}

/// The object with what the person changed in its paragraph. None: it is no object of the page any more.
fn changed(f: &Float, p: &Para, width: f32) -> Option<Float> {
    let was = match shown(f, width)? { Shown::Text(t) => Some(t), _ => None };
    let now = f.art.picture().map(|im| picture(im, f, width).wrap);
    let mut f = f.clone();
    match (&mut f.art, &p.text_box, &p.image) {
        (Art::Shapes(d), Some(t), _) => {
            let was = was?;
            let d = Arc::make_mut(d);
            let at = d.parts.iter().position(|q| !q.text.is_empty())?;
            if was.text != t.text {
                let old = std::mem::take(&mut d.parts[at].text);
                let like = |i: usize| old.get(i).or(old.last()).cloned().unwrap_or_default();
                d.parts[at].text = t.text.split('\n').enumerate().map(|(i, l)| with_text(like(i), l)).collect();
                d.parts.iter_mut().skip(at + 1).for_each(|q| q.text.clear());
            }
            if was.fill != t.fill {
                d.parts[at].shape.fill = Some(t.fill).filter(|c| *c != 0);
                d.parts[at].shape.look = None;
            }
            if was.shape != t.shape {
                d.parts[at].shape.geom = ["rect", "roundRect", "ellipse", "rect"][t.shape.clamp(0, 3) as usize].into();
            }
        }
        (Art::Picture(old), _, Some(im)) => {
            if now != Some(im.wrap) {
                return None;
            }
            let w = if im.frac == (f.w / width.max(1.0)).clamp(0.01, 1.0) { f.w } else { im.frac * width };
            let aspect = super::docx::image_aspect(im).max(0.01);
            (f.h, f.w) = (w / aspect, w);
            *old = im.clone();
        }
        _ => return None,
    }
    Some(f)
}

/// The paragraph with another text, in the look of its first words.
fn with_text(mut p: Para, text: &str) -> Para {
    if p.text() != text {
        let first = p.runs.iter().find(|r| !r.is_object()).cloned().unwrap_or_default();
        p.runs = if text.is_empty() { Vec::new() } else { vec![Run { text: text.into(), ..first }] };
        (p.image, p.table, p.text_box) = (None, None, None);
    }
    p
}
