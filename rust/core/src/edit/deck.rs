//! Editing of presentations: slides, objects and the text on them, with undo.
//!
//! The package editors (`slides::pptx`, `slides::odp`) change the file in place. This adds what a user has: a current
//! slide, selected objects, a caret in the text of a shape, steps that can be undone, a clipboard and find.

use super::text;
use crate::file::deck::DeckFile;
use crate::slides::arrange::{self, Align, Point, Rect};
use crate::slides::model::{Deck, DeckEditor, ImageInput, LineFmt, Moment, ObjClip, OwnLayout, ParaEdit, SLine, SObject, SShape, SlideM};
use crate::slides::style::ShapeStyle;
use crate::slides::{places, textbox};

/// The caret or selection in the text of a shape. Paragraph numbers are lines of the shape, places are bytes of
/// [`SLine::words`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TextSel {
    /// The object with the text.
    pub id: i32,
    /// Which drawn shape of the slide it is (its place in `SlideM::shapes`): a group has more than one.
    pub shape: usize,
    /// The row and the column, for the text of a table cell.
    pub cell: Option<(usize, usize)>,
    pub anchor: (usize, usize),
    pub head: (usize, usize),
}

impl TextSel {
    pub fn range(&self) -> ((usize, usize), (usize, usize)) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

/// Where the user is.
#[derive(Clone, PartialEq, Debug, Default)]
struct Place {
    slide: usize,
    objects: Vec<i32>,
    text: Option<TextSel>,
}

struct Step {
    moment: Moment,
    place: Place,
    rev: u64,
    live: u32,
}

/// What a step changed, to read only that again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touch {
    Slide,
    All,
}

/// Steps with the same number in a row are one step of undo. Typing and deleting have numbers of their own.
pub const TYPING: u32 = 1;
pub const DELETING: u32 = 2;

pub struct DeckEdit {
    file: DeckFile,
    deck: Deck,
    objects: Option<(usize, u64, Vec<SObject>)>,
    slide: usize,
    /// Selected objects, in the order of selection.
    pub selected: Vec<i32>,
    pub text: Option<TextSel>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The number of the last live step, 0 when the next one starts anew.
    live: u32,
    rev: u64,
    count: u64,
}

#[derive(Clone)]
pub enum Clip {
    Slides(Vec<u8>),
    Objects(Vec<ObjClip>),
}

const STEPS: usize = 200;

fn rect(o: &SObject) -> Rect {
    Rect::new(o.x, o.y, o.w, o.h)
}

impl DeckEdit {
    pub fn new(mut file: DeckFile) -> DeckEdit {
        file.editor().set_exact(true);
        let mut deck = file.deck();
        if deck.slides.is_empty() {
            // A file without slides holds nothing to keep, and a user needs a slide to work on.
            if let Ok(f) = DeckFile::template("blank") {
                file = f;
                file.editor().set_exact(true);
                deck = file.deck();
            }
            if deck.slides.is_empty() {
                deck.slides.push(SlideM::default());
            }
        }
        DeckEdit { file, deck, objects: None, slide: 0, selected: Vec::new(), text: None, undo: Vec::new(), redo: Vec::new(), live: 0, rev: 0, count: 0 }
    }

    pub fn file(&mut self) -> &mut DeckFile {
        &mut self.file
    }

    /// All slides, as they are drawn. A line of a shape is a paragraph, also an empty one.
    pub fn deck(&self) -> &Deck {
        &self.deck
    }

    pub fn slide(&self) -> usize {
        self.slide
    }

    pub fn this(&self) -> &SlideM {
        &self.deck.slides[self.slide]
    }

    pub fn go(&mut self, i: usize) {
        let i = i.min(self.deck.slides.len().saturating_sub(1));
        if i != self.slide {
            self.slide = i;
            self.selected.clear();
            self.text = None;
            self.live = 0;
        }
    }

    // ---------------------------------------------------------------- steps

    pub fn revision(&self) -> u64 {
        self.rev
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The next step does not join the one before, for example after a click.
    pub fn pause(&mut self) {
        self.live = 0;
    }

    fn moment(&mut self) -> Moment {
        let last = self.undo.last().or(self.redo.last()).map(|s| &s.moment);
        Moment::of(self.file.editor(), last)
    }

    fn place(&self) -> Place {
        Place { slide: self.slide, objects: self.selected.clone(), text: self.text }
    }

    /// One step: `f` changes the file. `live` joins steps of the same control or of typing.
    pub fn step<T>(&mut self, live: u32, touch: Touch, f: impl FnOnce(&mut dyn DeckEditor, usize) -> T) -> T {
        let joined = live > 0 && live == self.live && !self.undo.is_empty();
        if !joined {
            let (moment, place) = (self.moment(), self.place());
            self.undo.push(Step { moment, place, rev: self.rev, live });
            if self.undo.len() > STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.live = live;
        self.count += 1;
        self.rev = self.count;
        let out = f(self.file.editor(), self.slide);
        self.read(touch);
        out
    }

    fn read(&mut self, touch: Touch) {
        self.objects = None;
        let i = self.slide;
        match (touch, self.file.editor().slide(i as i32)) {
            (Touch::Slide, Some(s)) if i < self.deck.slides.len() => self.deck.slides[i] = s,
            _ => self.deck = self.file.deck(),
        }
        self.slide = self.slide.min(self.deck.slides.len().saturating_sub(1));
    }

    fn swap(&mut self, back: bool) -> bool {
        let Some(s) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return false };
        let now = Step { moment: self.moment(), place: self.place(), rev: self.rev, live: s.live };
        self.file.set_editor(s.moment.editor());
        self.rev = s.rev;
        self.live = 0;
        if back { self.redo.push(now) } else { self.undo.push(now) }
        self.read(Touch::All);
        self.slide = s.place.slide.min(self.deck.slides.len().saturating_sub(1));
        self.selected = s.place.objects;
        self.text = s.place.text;
        true
    }

    pub fn undo(&mut self) -> bool {
        self.swap(true)
    }
    pub fn redo(&mut self) -> bool {
        self.swap(false)
    }

    // ---------------------------------------------------------------- slides

    /// Adds a slide with this layout after the current one.
    pub fn add_slide(&mut self, layout: u32) {
        let texts = vec![String::new(); 7];
        self.step(0, Touch::All, |e, i| e.add_slide(i as i32, layout as i32, &texts));
        self.go(self.slide + 1);
    }

    /// The layouts of the file itself. An app offers these first: a slide made with one looks like the others of the file.
    pub fn own_layouts(&mut self) -> Vec<OwnLayout> {
        self.file.editor().own_layouts()
    }

    /// Adds a slide with a layout of the file after the current one.
    pub fn add_slide_of(&mut self, part: &str) {
        let part = part.to_string();
        if self.step(0, Touch::All, |e, i| e.add_slide_of(i as i32, &part)) {
            self.go(self.slide + 1);
        }
    }

    /// Adds a slide after the current one as the button "New slide" does it: with the layout of the current slide, or after a
    /// cover with the first one for a title and a text. A file with no layouts of its own gets the usual title and text.
    pub fn add_next_slide(&mut self) {
        let i = self.slide as i32;
        match self.file.editor().layout_for_next(i) {
            Some(part) => self.add_slide_of(&part),
            None => self.add_slide(1),
        }
    }

    /// Gives the current slide another layout of the file.
    pub fn set_layout_of(&mut self, part: &str) {
        let part = part.to_string();
        self.step(0, Touch::All, |e, i| e.set_layout_of(i as i32, &part));
        self.selected.clear();
        self.text = None;
    }

    pub fn duplicate_slide(&mut self) {
        self.step(0, Touch::All, |e, i| e.duplicate(i as i32));
        self.go(self.slide + 1);
    }

    /// Deletes the current slide; the last one stays.
    pub fn delete_slide(&mut self) -> bool {
        if self.deck.slides.len() < 2 {
            return false;
        }
        self.step(0, Touch::All, |e, i| e.delete(i as i32));
        self.selected.clear();
        self.text = None;
        true
    }

    pub fn move_slide(&mut self, from: usize, to: usize) {
        let n = self.deck.slides.len();
        if from < n && to < n && from != to {
            self.step(0, Touch::All, |e, _| e.move_slide(from as i32, to as i32));
            self.slide = to;
            self.selected.clear();
            self.text = None;
        }
    }

    pub fn set_notes(&mut self, t: &str) {
        let t = t.to_string();
        self.step(9_001, Touch::Slide, |e, i| e.set_notes(i as i32, &t));
    }

    // ---------------------------------------------------------------- objects

    /// The objects of the current slide, the lowest one first.
    pub fn objects(&mut self) -> &[SObject] {
        let i = self.slide;
        if !matches!(&self.objects, Some((s, r, _)) if *s == i && *r == self.rev) {
            let l = self.file.editor().objects(i as i32);
            self.objects = Some((i, self.rev, l));
        }
        self.objects.as_ref().map_or(&[], |o| &o.2)
    }

    pub fn object(&mut self, id: i32) -> Option<SObject> {
        self.objects().iter().find(|o| o.id == id).cloned()
    }

    /// The selected objects, the lowest one first.
    pub fn chosen(&mut self) -> Vec<SObject> {
        let ids = self.selected.clone();
        self.objects().iter().filter(|o| ids.contains(&o.id)).cloned().collect()
    }

    /// The drawn shapes that belong to an object: places in `SlideM::shapes`.
    pub fn shapes_of(&mut self, id: i32) -> Vec<usize> {
        let i = self.slide;
        let key = self.file.editor().key_of(i as i32, id);
        self.this().shapes.iter().enumerate().filter(|(_, s)| s.key.is_some() && s.key == key).map(|(k, _)| k).collect()
    }

    /// The object at a point of the slide (0 to 1), the highest one. `near` is how far from a thin line a click may be,
    /// in the same units of the width.
    pub fn hit(&mut self, x: f32, y: f32, near: f32) -> Option<i32> {
        let k = self.deck.w_pt / self.deck.h_pt.max(1.0);
        let shapes: Vec<(i32, Vec<usize>)> = self.objects().iter().map(|o| o.id).collect::<Vec<_>>().into_iter().map(|id| (id, self.shapes_of(id))).collect();
        let objects = self.objects().to_vec();
        objects.iter().rev().find(|o| {
            // Undo the rotation, in units that are square.
            let (cx, cy) = (o.x + o.w / 2.0, (o.y + o.h / 2.0) / k);
            let a = -o.rotation.to_radians();
            let (dx, dy) = (x - cx, y / k - cy);
            let (px, py) = (dx * a.cos() - dy * a.sin() + cx, (dx * a.sin() + dy * a.cos() + cy) * k);
            let inside = px >= o.x - near && px <= o.x + o.w + near && py >= o.y - near * k && py <= o.y + o.h + near * k;
            if !inside {
                return false;
            }
            let list = shapes.iter().find(|s| s.0 == o.id).map(|s| &s.1[..]).unwrap_or_default();
            let line = matches!(list, [i] if self.deck.slides[self.slide].shapes[*i].geom.to_lowercase().contains("line") || self.deck.slides[self.slide].shapes[*i].geom.contains("Connector"));
            if !line {
                return true;
            }
            // Near the straight line between its ends.
            let (mut ax, mut bx, ay, by) = (o.x, o.x + o.w, o.y / k, (o.y + o.h) / k);
            if o.flip_h != o.flip_v {
                std::mem::swap(&mut ax, &mut bx);
            }
            let (vx, vy) = (bx - ax, by - ay);
            let t = (((px - ax) * vx + (py / k - ay) * vy) / (vx * vx + vy * vy).max(1e-9)).clamp(0.0, 1.0);
            (px - ax - t * vx).hypot(py / k - ay - t * vy) <= near.max(0.004) * 1.5
        })
        .map(|o| o.id)
    }

    /// The objects that are whole inside a frame.
    pub fn inside(&mut self, r: Rect) -> Vec<i32> {
        self.objects().iter().filter(|o| o.x >= r.x && o.y >= r.y && o.x + o.w <= r.right() && o.y + o.h <= r.bottom()).map(|o| o.id).collect()
    }

    /// Selects an object; `more` adds it or takes it out.
    pub fn select(&mut self, id: Option<i32>, more: bool) {
        self.text = None;
        self.live = 0;
        match id {
            Some(id) if more => match self.selected.iter().position(|x| *x == id) {
                Some(k) => _ = self.selected.remove(k),
                None => self.selected.push(id),
            },
            Some(id) => self.selected = vec![id],
            None if !more => self.selected.clear(),
            None => {}
        }
    }

    pub fn select_all(&mut self) {
        self.text = None;
        self.selected = self.objects().iter().map(|o| o.id).collect();
    }

    fn last_id(&mut self) -> Option<i32> {
        self.objects().last().map(|o| o.id)
    }

    /// Selects what a step has just put on the slide.
    fn added(&mut self, before: &[i32]) -> Option<i32> {
        let id = self.objects().iter().map(|o| o.id).rev().find(|i| !before.contains(i)).or_else(|| self.last_id());
        self.text = None;
        self.selected = id.into_iter().collect();
        id
    }

    fn ids(&mut self) -> Vec<i32> {
        self.objects().iter().map(|o| o.id).collect()
    }

    /// Runs `f` for a new object, puts it in `at` when given, and selects it.
    fn add(&mut self, at: Option<Rect>, f: impl FnOnce(&mut dyn DeckEditor, i32)) -> Option<i32> {
        let before = self.ids();
        self.step(0, Touch::Slide, |e, i| {
            f(e, i as i32);
            if let (Some(r), Some(o)) = (at, e.objects(i as i32).into_iter().rev().find(|o| !before.contains(&o.id))) {
                e.update_object(i as i32, o.id, r.x, r.y, r.w, r.h, None);
            }
        });
        self.added(&before)
    }

    pub fn add_shape(&mut self, kind: &str, color: u32, at: Option<Rect>) -> Option<i32> {
        let kind = kind.to_string();
        self.add(at, |e, i| _ = e.add_shape(i, &kind, color as i32))
    }

    /// A line from one point of the slide to another.
    pub fn add_line(&mut self, kind: &str, color: u32, tail: i32, ends: Option<(Point, Point)>) -> Option<i32> {
        let kind = kind.to_string();
        let place = ends.map(|(a, b)| arrange::line_box(a, b));
        self.add(place.map(|p| p.0), |e, i| {
            if let (Some(id), Some((_, h, v))) = (e.add_line(i, &kind, color as i32, 0, tail), place) {
                if h {
                    e.flip_object(i, id, true);
                }
                if v {
                    e.flip_object(i, id, false);
                }
            }
        })
    }

    /// An empty text box with the caret in it.
    pub fn add_text_box(&mut self, at: Option<Rect>) -> Option<i32> {
        let id = self.add(at, |e, i| _ = e.add_text_box(i, ""))?;
        self.start_text(id);
        Some(id)
    }

    /// The empty place of the layout that a new object of this kind goes into: the selected one, or with nothing selected the
    /// first one of the slide that is for it. `kind` is the type of the place: "pic", "tbl", "chart" or "media".
    pub fn place_for(&mut self, kind: &str) -> Option<i32> {
        let (i, sel) = (self.slide as i32, self.selected.clone());
        places::place_for(self.file.editor(), i, kind, &sel)
    }

    /// Like `add`, for an object that fills an empty place of the layout when there is one for it.
    fn add_to_place(&mut self, kind: &str, f: impl FnOnce(&mut dyn DeckEditor, i32)) -> Option<i32> {
        let sel = self.selected.clone();
        let id = self.step(0, Touch::Slide, |e, i| places::add(e, i as i32, kind, &sel, |e| f(e, i as i32)));
        self.text = None;
        self.selected = id.into_iter().collect();
        id
    }

    pub fn add_picture(&mut self, img: &ImageInput) -> Option<i32> {
        self.add_to_place("pic", |e, i| _ = e.add_picture(i, img))
    }

    pub fn add_table(&mut self, rows: usize, cols: usize) -> Option<i32> {
        self.add_to_place("tbl", |e, i| _ = e.add_table(i, rows as i32, cols as i32))
    }

    pub fn add_chart(&mut self, kind: i32, cats: &[String], series: &[(String, Vec<f64>)], title: &str) -> Option<i32> {
        self.add_to_place("chart", |e, i| _ = e.add_chart(i, kind, cats, series, title))
    }

    /// Runs `f` for each selected object, in one step.
    pub fn each(&mut self, live: u32, f: impl Fn(&mut dyn DeckEditor, i32, i32)) {
        let ids = self.selected.clone();
        if !ids.is_empty() {
            self.step(live, Touch::Slide, |e, i| ids.iter().for_each(|id| f(e, i as i32, *id)));
        }
    }

    /// Moves the selected objects to these boxes.
    pub fn put(&mut self, live: u32, boxes: &[(i32, Rect)]) {
        let boxes = boxes.to_vec();
        self.step(live, Touch::Slide, |e, i| boxes.iter().for_each(|(id, r)| e.update_object(i as i32, *id, r.x, r.y, r.w.max(0.0005), r.h.max(0.0005), None)));
    }

    /// Moves with the arrow keys: a small part of the slide, or a larger one.
    pub fn nudge(&mut self, dx: i32, dy: i32, big: bool) {
        let l: Vec<(i32, Rect)> = self.chosen().iter().map(|o| (o.id, arrange::nudge(rect(o), dx, dy, 0.0025, big))).collect();
        if !l.is_empty() {
            self.put(9_002, &l);
        }
    }

    pub fn align(&mut self, how: Align) {
        let o = self.chosen();
        let r = arrange::align(&o.iter().map(rect).collect::<Vec<_>>(), how, o.len() == 1);
        self.put(0, &o.iter().map(|o| o.id).zip(r).collect::<Vec<_>>());
    }

    pub fn distribute(&mut self, horizontal: bool) {
        let o = self.chosen();
        let r = arrange::distribute(&o.iter().map(rect).collect::<Vec<_>>(), horizontal, false);
        self.put(0, &o.iter().map(|o| o.id).zip(r).collect::<Vec<_>>());
    }

    /// 0 one up, 1 one down, 2 to the front, 3 to the back.
    pub fn order(&mut self, how: i32) {
        let ids = self.selected.clone();
        self.step(0, Touch::Slide, |e, i| e.order_objects(i as i32, &ids, how));
    }

    pub fn group(&mut self) {
        let ids = self.selected.clone();
        if ids.len() > 1 {
            let g = self.step(0, Touch::Slide, |e, i| e.group_objects(i as i32, &ids));
            self.selected = g.into_iter().collect();
        }
    }

    pub fn ungroup(&mut self) {
        let ids = self.selected.clone();
        let l = self.step(0, Touch::Slide, |e, i| ids.iter().flat_map(|id| e.ungroup_object(i as i32, *id)).collect::<Vec<_>>());
        if !l.is_empty() {
            self.selected = l;
        }
    }

    pub fn delete_objects(&mut self) {
        self.each(0, |e, i, id| e.remove_object(i, id));
        self.selected.clear();
        self.text = None;
    }

    pub fn duplicate_objects(&mut self) {
        let ids = self.selected.clone();
        if !ids.is_empty() {
            self.selected = self.step(0, Touch::Slide, |e, i| ids.iter().filter_map(|id| e.duplicate_object(i as i32, *id)).collect());
        }
    }

    pub fn style(&mut self, live: u32, f: impl Fn(&mut ShapeStyle)) {
        self.each(live, |e, i, id| {
            let mut s = e.shape_style(i, id).unwrap_or_default();
            f(&mut s);
            e.set_shape_style(i, id, &s);
        });
    }

    // ---------------------------------------------------------------- clipboard

    pub fn copy(&mut self) -> Option<(Clip, String)> {
        let (ids, i) = (self.selected.clone(), self.slide as i32);
        if ids.is_empty() {
            return None;
        }
        // In drawing order, so that what is over the others stays there.
        let ids: Vec<i32> = self.ids().into_iter().filter(|x| ids.contains(x)).collect();
        let shapes: Vec<usize> = ids.iter().flat_map(|id| self.shapes_of(*id)).collect();
        let words = shapes.into_iter().map(|k| shape_words(&self.this().shapes[k])).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        let e = self.file.editor();
        Some((Clip::Objects(ids.iter().filter_map(|id| e.copy_object(i, *id)).collect()), words))
    }

    pub fn paste(&mut self, clip: &Clip) -> bool {
        let Clip::Objects(l) = clip else { return false };
        let there: Vec<(f32, f32)> = self.objects().iter().map(|o| (o.x, o.y)).collect();
        let new = self.step(0, Touch::Slide, |e, i| {
            let i = i as i32;
            let new: Vec<i32> = l.iter().filter_map(|c| e.paste_object(i, c)).collect();
            // A copy on the same place as its original would hide it.
            for o in e.objects(i).iter().filter(|o| new.contains(&o.id) && there.iter().any(|t| (t.0 - o.x).abs() < 0.002 && (t.1 - o.y).abs() < 0.002)) {
                e.update_object(i, o.id, (o.x + 0.03).min(0.95), (o.y + 0.03).min(0.95), o.w, o.h, None);
            }
            new
        });
        if new.is_empty() {
            self.undo();
            self.redo.clear();
            return false;
        }
        self.text = None;
        self.selected = new;
        true
    }

    // ---------------------------------------------------------------- text

    /// The lines of the shape with the caret.
    pub fn lines(&self) -> &[SLine] {
        self.text.and_then(|t| Some(textbox::lines_of(self.this().shapes.get(t.shape)?, t.cell))).unwrap_or(&[])
    }

    fn words(&self) -> Vec<String> {
        self.lines().iter().map(|l| l.words().to_string()).collect()
    }

    /// Puts the caret into an object, at the end of its text. False for one that holds no text.
    pub fn start_text(&mut self, id: i32) -> bool {
        self.start_text_at(id, None)
    }

    /// The same for a click at a point of the slide (0 to 1): a group has more than one text, and this takes the one there.
    pub fn start_text_at(&mut self, id: i32, at: Option<(f32, f32)>) -> bool {
        let shapes = self.shapes_of(id);
        let mut shape = textbox::pick(&self.this().shapes, &shapes, at);
        let words = shapes.iter().all(|k| textbox::takes_text(&self.this().shapes[*k]));
        if shape.is_none() && words && self.object(id).is_some_and(|o| textbox::holds_text(&o.kind)) {
            let i = self.slide as i32;
            // A place for text changes nothing that anyone sees, so it is no step of its own.
            if self.file.editor().ensure_text(i, id) {
                self.read(Touch::Slide);
                let shapes = self.shapes_of(id);
                shape = textbox::pick(&self.this().shapes, &shapes, at);
            }
        }
        let Some(shape) = shape else { return false };
        self.selected = vec![id];
        self.live = 0;
        self.text = Some(TextSel { id, shape, ..Default::default() });
        let end = self.end();
        self.set_caret(end, end);
        true
    }

    /// Puts the caret into a cell of a table, at the end of its text. False for a cell that another one covers.
    pub fn start_cell(&mut self, id: i32, row: usize, col: usize) -> bool {
        let Some(shape) = self.shapes_of(id).into_iter().find(|k| self.this().shapes[*k].grid.is_some()) else { return false };
        let i = self.slide as i32;
        // A place for text changes nothing that anyone sees, so it is no step of its own.
        if !self.file.editor().open_cell(i, id, row, col) {
            return false;
        }
        self.read(Touch::Slide);
        self.selected = vec![id];
        self.live = 0;
        self.text = Some(TextSel { id, shape, cell: Some((row, col)), ..Default::default() });
        let end = self.end();
        self.set_caret(end, end);
        true
    }

    /// Goes to the next cell of the table with the caret, or to the one before. False at the ends.
    pub fn next_cell(&mut self, forward: bool) -> bool {
        let Some((t, (r, c))) = self.text.and_then(|t| Some((t, t.cell?))) else { return false };
        let Some((r, c)) = self.this().shapes.get(t.shape).and_then(|s| s.grid.as_ref()?.beside(r, c, forward)) else { return false };
        self.start_cell(t.id, r, c)
    }

    /// The text with the caret went from the size `before` to `after` (points, with the space around it): a box that grows with
    /// its text does so, in the step that changed the text. See [`textbox::grown`]. False when nothing changed.
    pub fn fit_text(&mut self, before: (f32, f32), after: (f32, f32)) -> bool {
        let Some(t) = self.text.filter(|t| t.cell.is_none()) else { return false };
        self.fit(|e, i| textbox::fit_box(e, i, t.shape, before, after))
    }

    /// The same for the rows of the table with the caret, `heights` in points.
    pub fn fit_rows(&mut self, heights: &[f32]) -> bool {
        let Some(t) = self.text.filter(|t| t.cell.is_some()) else { return false };
        self.fit(|e, i| textbox::fit_rows(e, i, t.shape, heights))
    }

    fn fit(&mut self, f: impl FnOnce(&mut dyn DeckEditor, i32) -> bool) -> bool {
        let done = f(self.file.editor(), self.slide as i32);
        if done {
            self.read(Touch::Slide);
        }
        done
    }

    pub fn stop_text(&mut self) {
        self.text = None;
        self.live = 0;
    }

    fn end(&self) -> (usize, usize) {
        let l = self.lines();
        (l.len().saturating_sub(1), l.last().map_or(0, |l| l.words().len()))
    }

    pub fn set_caret(&mut self, anchor: (usize, usize), head: (usize, usize)) {
        let w = self.words();
        let fit = |p: (usize, usize)| {
            let i = p.0.min(w.len().saturating_sub(1));
            (i, w.get(i).map_or(0, |t| text::fit(t, p.1)))
        };
        let (a, h) = (fit(anchor), fit(head));
        if let Some(t) = &mut self.text {
            if (t.anchor, t.head) != (a, h) {
                t.anchor = a;
                t.head = h;
                self.live = 0;
            }
        }
    }

    pub fn select_all_text(&mut self) {
        self.set_caret((0, 0), self.end());
    }

    /// The place one letter or word further. At an end it goes to the next paragraph.
    pub fn beside(&self, p: (usize, usize), forward: bool, word: bool) -> (usize, usize) {
        let w = self.words();
        let Some(t) = w.get(p.0) else { return p };
        match forward {
            true if p.1 < t.len() => (p.0, if word { text::next_word(t, p.1) } else { text::next(t, p.1) }),
            true if p.0 + 1 < w.len() => (p.0 + 1, 0),
            false if p.1 > 0 => (p.0, if word { text::prev_word(t, p.1) } else { text::prev(t, p.1) }),
            false if p.0 > 0 => (p.0 - 1, w[p.0 - 1].len()),
            _ => p,
        }
    }

    pub fn selected_text(&self) -> String {
        let Some(t) = self.text else { return String::new() };
        let (a, b) = t.range();
        let w = self.words();
        (a.0..=b.0).filter_map(|i| w.get(i).and_then(|t| t.get(if i == a.0 { a.1 } else { 0 }..if i == b.0 { b.1 } else { t.len() }))).collect::<Vec<_>>().join("\n")
    }

    /// Replaces the part between two places with paragraphs.
    fn splice(&mut self, live: u32, a: (usize, usize), b: (usize, usize), new: &str) {
        let w = self.words();
        let Some(r) = self.lines().iter().find_map(|l| l.ref_id) else { return };
        let (Some(ta), Some(tb)) = (w.get(a.0), w.get(b.0)) else { return };
        let new = new.replace("\r\n", "\n").replace('\r', "\n");
        let mut mid: Vec<String> = new.split('\n').map(|t| t.replace('\u{b}', "\n")).collect();
        let last = mid.len() - 1;
        mid[0].insert_str(0, &ta[..a.1]);
        let head = (a.0 + last, mid[last].len());
        mid[last].push_str(&tb[b.1..]);
        let keep = |i: usize| ParaEdit { from: i, text: w[i].clone() };
        let edits: Vec<ParaEdit> = (0..a.0).map(keep).chain(mid.into_iter().map(|text| ParaEdit { from: a.0, text })).chain((b.0 + 1..w.len()).map(keep)).collect();
        self.step(live, Touch::Slide, |e, _| _ = e.set_paras(r, &edits));
        if let Some(t) = &mut self.text {
            t.anchor = head;
            t.head = head;
        }
    }

    /// Types text at the caret, or in place of the selected text. "\n" starts a paragraph, "\u{b}" a line.
    pub fn insert(&mut self, new: &str, live: u32) {
        let Some(t) = self.text else { return };
        let (a, b) = t.range();
        let live = if a == b { live } else { 0 };
        self.splice(live, a, b, new);
        if live == 0 && new.chars().count() == 1 && !new.contains('\n') {
            // The next letters join the one that replaced a selection.
            self.live = TYPING;
        }
    }

    pub fn erase(&mut self, forward: bool, word: bool) {
        let Some(t) = self.text else { return };
        let (mut a, mut b) = t.range();
        if a != b {
            return self.splice(0, a, b, "");
        }
        // Backspace at the start of a list item first takes it out of the list, as in Word.
        if let (false, 0, Some(l)) = (forward, a.1, self.lines().get(a.0)) {
            if l.list > 0 {
                return self.format_paras(0, &LineFmt { list: Some(0), ..Default::default() });
            }
        }
        if forward { b = self.beside(b, true, word) } else { a = self.beside(a, false, word) }
        if a != b {
            self.splice(DELETING, a, b, "");
        }
    }

    /// Enter: a new paragraph. In an empty list item it ends the list.
    pub fn enter(&mut self) {
        let Some(t) = self.text else { return };
        if t.anchor == t.head && self.lines().get(t.head.0).is_some_and(|l| l.words().is_empty() && l.list > 0) {
            return self.format_paras(0, &LineFmt { list: Some(0), ..Default::default() });
        }
        self.insert("\n", 0);
    }

    /// Turns a look of the letters on or off for the whole selection: the other way than its first letter has it.
    pub fn flip(&mut self, live: u32, get: fn(&SLine) -> bool, set: fn(&mut LineFmt, bool)) {
        let on = self.sample().is_some_and(|l| get(&l));
        let mut f = LineFmt::default();
        set(&mut f, !on);
        self.format(live, &f);
    }

    /// The look of the selected letters. Without a selection, of the word at the caret, or of an empty paragraph.
    pub fn format(&mut self, live: u32, f: &LineFmt) {
        let Some(t) = self.text else {
            // Whole objects: all of their text.
            let ids = self.selected.clone();
            let shapes: Vec<usize> = ids.iter().flat_map(|id| self.shapes_of(*id)).collect();
            let l: Vec<(i64, usize)> = shapes.iter().flat_map(|k| &self.this().shapes[*k].lines).filter_map(|l| Some((l.ref_id?, l.words().len()))).collect();
            if !l.is_empty() {
                self.step(live, Touch::Slide, |e, _| l.iter().for_each(|(r, n)| e.format_text(*r, 0, *n, f)));
            }
            return;
        };
        let (mut a, mut b) = t.range();
        let w = self.words();
        if a == b {
            let (x, y) = w.get(a.0).map_or((0, 0), |t| text::word_at(t, a.1));
            a.1 = x;
            b.1 = y;
        }
        let refs: Vec<(Option<i64>, usize, usize)> = (a.0..=b.0).filter_map(|i| Some((self.lines().get(i)?.ref_id, if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { w.get(i)?.len() }))).collect();
        self.step(live, Touch::Slide, |e, _| {
            for (r, x, y) in refs {
                let Some(r) = r else { continue };
                if x == y { e.format_line(r, f) } else { e.format_text(r, x, y, f) }
            }
        });
    }

    /// Alignment, lists, levels and line spacing of the selected paragraphs, or of all text of the selected objects.
    pub fn format_paras(&mut self, live: u32, f: &LineFmt) {
        let refs: Vec<i64> = match self.text {
            Some(t) => {
                let (a, b) = t.range();
                (a.0..=b.0).filter_map(|i| self.lines().get(i)?.ref_id).collect()
            }
            None => {
                let shapes: Vec<usize> = self.selected.clone().iter().flat_map(|id| self.shapes_of(*id)).collect();
                shapes.iter().flat_map(|k| &self.this().shapes[*k].lines).filter_map(|l| l.ref_id).collect()
            }
        };
        if !refs.is_empty() {
            // One at a time from the end: a list in an .odp file can move the paragraphs after it.
            self.step(live, Touch::Slide, |e, _| refs.iter().rev().for_each(|r| e.format_line(*r, f)));
        }
    }

    /// The line whose look the toolbar shows: at the caret, or the first one of the selected object.
    pub fn sample(&mut self) -> Option<SLine> {
        let Some(t) = self.text else {
            let id = *self.selected.first()?;
            let k = self.shapes_of(id).into_iter().find(|k| !self.this().shapes[*k].lines.is_empty())?;
            return self.this().shapes[k].lines.first().cloned();
        };
        let at = t.range().0;
        let mut l = self.lines().get(at.0)?.clone();
        // The part with the letter before the caret; with a selection, the first selected letter.
        let p = if t.anchor == t.head { at.1 } else { at.1 + 1 };
        if let Some(r) = l.runs.iter().find(|r| p <= r.end).or(l.runs.last()).cloned() {
            (l.size_pt, l.bold, l.italic, l.underline, l.color, l.font) = (r.size_pt, r.bold, r.italic, r.underline, r.color, r.font);
        }
        Some(l)
    }

    // ---------------------------------------------------------------- find

    /// Places of a text on all slides: (slide, shape, paragraph, start, end). Text of the layout is left out.
    pub fn find(&self, what: &str, case: bool, whole: bool) -> Vec<(usize, usize, usize, usize, usize)> {
        let mut out = Vec::new();
        for (i, s) in self.deck.slides.iter().enumerate() {
            for (k, sh) in s.shapes.iter().enumerate() {
                for (p, l) in sh.lines.iter().enumerate().filter(|x| x.1.ref_id.is_some()) {
                    out.extend(text::find(l.words(), what, case, whole).into_iter().map(|(a, b)| (i, k, p, a, b)));
                }
            }
        }
        out
    }

    /// Goes to a place that `find` gave and selects it.
    pub fn show(&mut self, h: (usize, usize, usize, usize, usize)) {
        self.go(h.0);
        let key = self.this().shapes.get(h.1).and_then(|s| s.key);
        let i = self.slide as i32;
        let id = self.ids().into_iter().find(|id| self.file.editor().key_of(i, *id) == key);
        if let Some(id) = id {
            self.selected = vec![id];
            self.text = Some(TextSel { id, shape: h.1, cell: None, anchor: (h.2, h.3), head: (h.2, h.4) });
            self.live = 0;
        }
    }

    /// Replaces a text everywhere and says how many times. The new words look as the words that go.
    pub fn replace_all(&mut self, what: &str, with: &str, case: bool, whole: bool) -> usize {
        // The places of the text in each shape, as places in the whole text of that shape.
        let mut l: Vec<(usize, usize, Vec<(usize, usize)>)> = Vec::new();
        for (i, k, p, a, b) in self.find(what, case, whole) {
            let at = textbox::flat(&self.deck.slides[i].shapes[k].lines).1[p];
            match l.last_mut().filter(|x| (x.0, x.1) == (i, k)) {
                Some(x) => x.2.push((at + a, at + b)),
                None => l.push((i, k, vec![(at + a, at + b)])),
            }
        }
        if l.is_empty() {
            return 0;
        }
        self.text = None;
        let mut n = 0;
        self.step(0, Touch::All, |e, _| l.iter().for_each(|(i, k, hits)| n += textbox::replace(e, *i as i32, *k, hits, with)));
        n
    }

    /// The words of a slide in reading order, for a screen reader and the outline.
    pub fn slide_words(&self, i: usize) -> Vec<String> {
        self.deck.slides.get(i).map(|s| s.shapes.iter().filter(|s| s.key.is_some()).map(shape_words).filter(|t| !t.trim().is_empty()).collect()).unwrap_or_default()
    }
}

/// The words of a shape, its table, or what stands for a picture.
pub fn shape_words(s: &SShape) -> String {
    if let Some(t) = &s.table {
        return t.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
    }
    let t = s.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    if t.trim().is_empty() { s.alt_text.clone().or_else(|| s.chart.as_ref().map(|c| c.title.clone())).unwrap_or_default() } else { t }
}
