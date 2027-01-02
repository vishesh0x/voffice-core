//! The charts, shapes and groups of a paragraph as an app draws them that has no objects in its text: each one is a small
//! slide with a size of its own.

use crate::macros::press::Press;
use super::around::{start, Extent, Side};
use super::art::{Art, Float, Inline, Part, Spot, TextLink, Wrap};
use super::object::Shown;
use super::{Look, Looks, PStyle, PageSetup, Para, Run};
use crate::slides::model::{Picture, SCrop, SLine, SPara, SRun, SShape};
use std::sync::Arc;

/// An object as a small slide of `w` by `h` points.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scene {
    pub shapes: Vec<SShape>,
    pub w: f32,
    pub h: f32,
    /// Where it stands between the margins: 0 left, 1 in the middle, 2 right.
    pub align: i32,
    /// The words for a screen reader.
    pub alt: String,
    /// It stands in the text as a letter does: a paragraph with nothing else has no line of text.
    pub in_text: bool,
    /// For one in the text: how many letters (as UTF-16 counts them) of its paragraph stand before it.
    pub at: Option<usize>,
    /// For an object that the text does not see (in front of it or behind it): where it is. All others take room in the text.
    pub place: Option<Place>,
    /// For an object on the page that takes room: how far its left edge is from that of the sheet.
    pub x: Option<f32>,
    /// For an object on the page that takes room: where the text goes around it.
    pub around: Option<Around>,
    /// The text in its shapes as the file has it, with the number of the shape: for an app that draws more than the lines of a slide.
    pub words: Vec<(usize, Vec<Para>)>,
    /// The boxes whose text can go on in others, with the number of the shape.
    pub links: Vec<(usize, Arc<TextLink>)>,
    /// The macro that a press on it starts, after a yes for the file.
    pub press: Option<Press>,
}

/// The place of an object that the text goes around.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Around {
    pub x: Spot,
    pub y: Spot,
    /// The room between it and the text: left, top, right, bottom.
    pub room: [f32; 4],
    /// [`Side::None`]: the text goes on under it.
    pub side: Side,
}

/// Where an object lies on the sheet, in points.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Place {
    /// From the left edge of the sheet.
    pub x: f32,
    /// From the top edge of the sheet, or from the top of its paragraph.
    pub y: f32,
    pub of_sheet: bool,
    pub behind: bool,
}

/// What an object looks like that the paragraph shows in no other way.
#[derive(Clone, Debug, PartialEq)]
pub enum Sight {
    Line(Inline),
    Page(Float),
}

/// The objects of a paragraph that an app with text, pictures and text boxes alone does not show.
pub fn scenes(p: &Para, looks: &Looks) -> Vec<Scene> {
    let on_page = p.floats().iter().map(|f| on_page(f, looks).map(|s| Scene { press: Press::of_float(f), ..s }));
    let held = p.objects.iter().filter(|h| h.shown == Shown::Not).filter_map(|h| h.object.sight.as_deref()).map(|s| seen(s, p, looks));
    let mut before = 0;
    let in_text = p.runs.iter().filter_map(|r| {
        let scene = match (&r.art, &r.object) {
            (Some(i), _) => in_line(i, p, looks),
            (None, Some(o)) => o.sight.as_deref().and_then(|s| seen(s, p, looks)),
            _ => None,
        };
        if !r.is_object() {
            before += r.text.encode_utf16().count();
        }
        scene.map(|s| {
            // A picture has no words of its own: the file can say what it shows.
            let alt = if s.alt.is_empty() { r.object.as_ref().map(|o| o.name.clone()).unwrap_or_default() } else { s.alt };
            Some(Scene { at: s.in_text.then_some(before), press: Press::of_run(r), alt, ..s })
        })
    });
    on_page.chain(held).chain(in_text).flatten().collect()
}

/// The object of the file that a paragraph with a picture or a text box is a piece of.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeScene {
    /// The same for all pieces of one object, and for no other object of the document.
    pub key: usize,
    /// How many paragraphs are pieces of it. As long as all of them are there and as they were, the object shows in their place.
    pub pieces: usize,
    pub scene: Scene,
}

/// The look that the file gives the picture or the text box of this paragraph, as long as the app did not change it.
pub fn whole(p: &Para, looks: &Looks) -> Option<WholeScene> {
    let o = p.intact()?;
    let scene = Scene { press: Press::of_object(o), ..seen(o.sight.as_deref()?, p, looks)? };
    Some(WholeScene { key: Arc::as_ptr(o) as usize, pieces: o.pieces.max(1), scene })
}

fn seen(s: &Sight, p: &Para, looks: &Looks) -> Option<Scene> {
    match s {
        Sight::Line(i) => in_line(i, p, looks),
        Sight::Page(f) => on_page(f, looks),
    }
}

fn in_line(i: &Inline, p: &Para, looks: &Looks) -> Option<Scene> {
    let align = match p.align { 1 | 2 => p.align, _ => 0 };
    scene(&i.art, i.w, i.h, looks).map(|s| Scene { align, in_text: true, ..s })
}

fn on_page(f: &Float, looks: &Looks) -> Option<Scene> {
    let x = left(&f.x, f.w, &looks.page);
    let middle = (x + f.w / 2.0) / looks.page.w;
    let align = if middle < 0.4 { 0 } else if middle > 0.6 { 2 } else { 1 };
    let align = if f.x.align > 0 { i32::from(f.x.align.min(3)) - 1 } else { align };
    scene(&f.art, f.w, f.h, looks).map(|s| Scene {
        align,
        place: (f.wrap == Wrap::None).then(|| place(f, x, &looks.page)),
        x: (f.wrap != Wrap::None).then_some(x),
        around: (f.wrap != Wrap::None).then_some(Around { x: f.x, y: f.y, room: f.room, side: if f.wrap == Wrap::TopBottom { Side::None } else { f.side } }),
        ..s
    })
}

/// How far an object is from the left edge of the sheet.
fn left(x: &Spot, w: f32, page: &PageSetup) -> f32 {
    let text = (page.left, page.w - page.right);
    start(x, w, &Extent { sheet: page.w, text, own: text })
}

fn place(f: &Float, x: f32, page: &PageSetup) -> Place {
    let of_sheet = f.y.from != 2;
    let y = if of_sheet { start(&f.y, f.h, &Extent { sheet: page.h, text: (page.top, page.h - page.bottom), own: (0.0, 0.0) }) } else { f.y.by };
    Place { x, y, of_sheet, behind: f.behind }
}

fn scene(art: &Art, w: f32, h: f32, looks: &Looks) -> Option<Scene> {
    let mut links = Vec::new();
    let (shapes, alt, words) = match art {
        Art::Picture(i) => {
            let crop = SCrop { left: i.crop_l, top: i.crop_t, right: i.crop_r, bottom: i.crop_b };
            let image = Picture::of(i.bytes.clone())?;
            (vec![SShape { w: 1.0, h: 1.0, rotation: i.rotation as f32, image: Some(image), crop: (!crop.is_empty()).then_some(crop), ..Default::default() }], String::new(), Vec::new())
        }
        Art::Shapes(d) => {
            let words = d.parts.iter().enumerate().filter(|(_, p)| !p.text.is_empty()).map(|(i, p)| (i, p.text.clone())).collect();
            links.extend(d.parts.iter().enumerate().filter_map(|(i, p)| Some((i, p.link.clone()?))));
            (d.parts.iter().map(|p| shape(p, looks)).collect(), d.alt.clone(), words)
        }
    };
    (w.is_finite() && h.is_finite() && !shapes.is_empty()).then_some(Scene { shapes, w, h, alt, words, links, ..Default::default() })
}

/// A shape with its text as lines.
fn shape(p: &Part, looks: &Looks) -> SShape {
    let mut s = p.shape.clone();
    if !p.text.is_empty() || p.link.is_some() {
        s.lines = lines(&p.text, looks);
        s.insets = p.insets.to_vec();
        s.anchor = p.anchor;
        s.text_turn = p.turn as f32;
        s.text_fit = if p.grow { 2 } else { 0 };
        s.wrap = true;
    }
    s
}

fn lines(ps: &[Para], looks: &Looks) -> Vec<SLine> {
    let mut out = Vec::new();
    for p in ps {
        if let Some(t) = &p.table {
            out.extend(t.rows.iter().map(|r| SLine::new(r.join("\t").replace('\n', " "), looks.body().size_pt)));
            continue;
        }
        out.push(words(p, &looks.of(p)));
    }
    out
}

fn words(p: &Para, look: &Look) -> SLine {
    let size = |r: &Run| if r.size > 0.0 { r.size } else { look.size_pt };
    let color = |r: &Run| Some(if r.color != 0 { r.color } else { look.color }).filter(|c| *c != 0);
    let mut text = String::new();
    let mut runs = Vec::new();
    for r in p.runs.iter().filter(|r| !r.is_object() && !r.hidden && r.rev != 2) {
        text.push_str(&r.text);
        runs.push(SRun {
            end: text.len(),
            size_pt: size(r),
            bold: r.b || look.bold,
            italic: r.i || look.italic,
            underline: r.u,
            color: color(r),
            font: r.font.clone().or_else(|| Some(look.font.clone()).filter(|f| !f.is_empty())),
            caps: if r.caps { 2 } else { u8::from(r.small_caps) },
            rise: match r.va { 1 => 33, 2 => -25, _ => 0 },
            strike: r.strike,
            letter_pt: r.spacing,
            back: Some(r.hl).filter(|c| *c != 0),
            link: None,
        });
    }
    let first = runs.first().cloned();
    let list = match p.style { PStyle::Bullet => 1, PStyle::Number => 2, _ => 0 };
    SLine {
        text,
        size_pt: first.as_ref().map_or(look.size_pt, |r| r.size_pt),
        bold: first.as_ref().map_or(look.bold, |r| r.bold),
        italic: first.as_ref().map_or(look.italic, |r| r.italic),
        underline: first.as_ref().is_some_and(|r| r.underline),
        color: first.as_ref().map_or(Some(look.color).filter(|c| *c != 0), |r| r.color),
        font: first.as_ref().map_or_else(|| Some(look.font.clone()).filter(|f| !f.is_empty()), |r| r.font.clone()),
        align: p.align.clamp(0, 2),
        bullet: list == 1,
        list,
        spacing: p.line.unwrap_or(look.line),
        space_before: p.before.unwrap_or(look.before),
        space_after: p.after.unwrap_or(look.after),
        para: Some(Box::new(SPara { margin: p.indent, indent: p.first_line, justify: p.align == 3, ..Default::default() })),
        runs: if runs.len() > 1 { runs } else { Vec::new() },
        ..Default::default()
    }
}
