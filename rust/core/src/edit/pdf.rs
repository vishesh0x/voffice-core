//! Editing of PDF files: pages, marks, form fields and the selection of text, with undo.
//!
//! Every PDF tool of the core takes bytes and gives bytes, so a step of undo is the file before it.

use crate::pdf::{self, PageEdit, PageLink};
use crate::pdf_annot::{self, AnnotInfo, NewAnnot};
use crate::pdf_forms::{self, FieldKind, FormField, Widget};
use crate::pdf_text::{self, PageText, Rect};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A place in the text of the document: the page and how many characters are before it.
pub type At = (usize, usize);

/// What is at a point of a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// A form field: its place in `fields` and in `widgets`.
    Field(usize, usize),
    Link(PageLink),
    /// A comment, mark or drawing.
    Mark(AnnotInfo),
    Text(usize),
    Nothing,
}

struct Step {
    bytes: Arc<Vec<u8>>,
    page: usize,
    rev: u64,
}

pub struct PdfEdit {
    bytes: Arc<Vec<u8>>,
    /// The page that the user looks at.
    pub page: usize,
    pub anchor: At,
    pub head: At,
    count: usize,
    texts: HashMap<usize, Arc<PageText>>,
    links: Option<Arc<Vec<PageLink>>>,
    marks: Option<Arc<Vec<AnnotInfo>>>,
    form: Option<Arc<(Vec<FormField>, Vec<Widget>)>>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    rev: u64,
    steps: u64,
}

/// Undo keeps at most this many bytes of older files.
const MAX_UNDO: usize = 600_000_000;

fn inside(r: (f32, f32, f32, f32), x: f32, y: f32, near: f32) -> bool {
    x >= r.0 - near && x <= r.2 + near && y >= r.1 - near && y <= r.3 + near
}

impl PdfEdit {
    pub fn new(bytes: Vec<u8>) -> Result<PdfEdit, String> {
        let count = pdf::page_count(&bytes)?;
        Ok(PdfEdit {
            bytes: Arc::new(bytes),
            page: 0,
            anchor: (0, 0),
            head: (0, 0),
            count,
            texts: HashMap::new(),
            links: None,
            marks: None,
            form: None,
            undo: Vec::new(),
            redo: Vec::new(),
            rev: 0,
            steps: 0,
        })
    }

    pub fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }
    pub fn pages(&self) -> usize {
        self.count
    }
    pub fn revision(&self) -> u64 {
        self.rev
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn forget(&mut self) {
        self.texts.clear();
        self.links = None;
        self.marks = None;
        self.form = None;
        self.count = pdf::page_count(&self.bytes).unwrap_or(self.count);
        self.page = self.page.min(self.count.saturating_sub(1));
        if self.anchor.0 >= self.count || self.head.0 >= self.count {
            (self.anchor, self.head) = ((0, 0), (0, 0));
        }
    }

    /// One step with a tool of the core. An error changes nothing.
    pub fn apply(&mut self, f: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>) -> Result<(), String> {
        let new = f(&self.bytes)?;
        if pdf::page_count(&new)? == 0 {
            return Err(pdf::UNSAFE_SAVE.into());
        }
        self.set(new);
        Ok(())
    }

    /// The result of a tool that ran in the background on `bytes`.
    pub fn set(&mut self, new: Vec<u8>) {
        if new == *self.bytes {
            return;
        }
        let old = std::mem::replace(&mut self.bytes, Arc::new(new));
        self.undo.push(Step { bytes: old, page: self.page, rev: self.rev });
        self.redo.clear();
        self.steps += 1;
        self.rev = self.steps;
        let mut sum: usize = self.undo.iter().map(|s| s.bytes.len()).sum();
        while sum > MAX_UNDO && self.undo.len() > 1 {
            sum -= self.undo.remove(0).bytes.len();
        }
        self.forget();
    }

    fn swap(&mut self, back: bool) -> bool {
        let Some(s) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return false };
        let now = Step { bytes: std::mem::replace(&mut self.bytes, s.bytes), page: self.page, rev: self.rev };
        self.rev = s.rev;
        if back { self.redo.push(now) } else { self.undo.push(now) }
        self.page = s.page;
        self.forget();
        true
    }

    pub fn undo(&mut self) -> bool {
        self.swap(true)
    }
    pub fn redo(&mut self) -> bool {
        self.swap(false)
    }

    // ---------------------------------------------------------------- pages

    /// The pages in their order, for a change of it.
    fn order(&self) -> Vec<PageEdit> {
        (0..self.count).map(|i| PageEdit { src: Some(i), rotation: 0 }).collect()
    }

    pub fn rotate(&mut self, pages: &[usize], degrees: i32) -> Result<(), String> {
        let mut o = self.order();
        o.iter_mut().enumerate().filter(|(i, _)| pages.contains(i)).for_each(|(_, e)| e.rotation = degrees);
        // The selection stays on its characters only when the page is not turned.
        (self.anchor, self.head) = ((0, 0), (0, 0));
        self.apply(|b| pdf::organize(b, &o))
    }

    /// Deletes pages. One page at least stays.
    pub fn delete_pages(&mut self, pages: &[usize]) -> Result<(), String> {
        let o: Vec<PageEdit> = self.order().into_iter().enumerate().filter(|(i, _)| !pages.contains(i)).map(|x| x.1).collect();
        if o.is_empty() {
            return Err("A PDF file must keep one page.".into());
        }
        (self.anchor, self.head) = ((0, 0), (0, 0));
        self.apply(|b| pdf::organize(b, &o))
    }

    /// Moves pages so that they start before page `to` (counted before the move).
    pub fn move_pages(&mut self, pages: &[usize], to: usize) -> Result<(), String> {
        let o = self.order();
        let (go, stay): (Vec<_>, Vec<_>) = o.into_iter().enumerate().partition(|(i, _)| pages.contains(i));
        let at = stay.iter().filter(|(i, _)| *i < to).count();
        let mut new: Vec<PageEdit> = stay.into_iter().map(|x| x.1).collect();
        let n = go.len();
        new.splice(at..at, go.into_iter().map(|x| x.1));
        if new.iter().enumerate().all(|(i, e)| e.src == Some(i)) || n == 0 {
            return Ok(());
        }
        (self.anchor, self.head) = ((0, 0), (0, 0));
        self.apply(|b| pdf::organize(b, &new))?;
        self.page = at.min(self.count - 1);
        Ok(())
    }

    /// Puts a copy of each page after it, as one step.
    pub fn duplicate_pages(&mut self, pages: &[usize]) -> Result<(), String> {
        let o: Vec<PageEdit> = self.order().into_iter().enumerate().flat_map(|(i, e)| std::iter::repeat_n(e, 1 + usize::from(pages.contains(&i)))).collect();
        self.apply(|b| pdf::organize(b, &o))
    }

    // ---------------------------------------------------------------- text

    pub fn text(&mut self, page: usize) -> Arc<PageText> {
        let b = self.bytes.clone();
        self.texts.entry(page).or_insert_with(|| Arc::new(pdf_text::page(&b, page).unwrap_or_default())).clone()
    }

    /// The text of all pages, read at once: page by page it would read the whole file again for each one.
    pub fn read_all(&mut self) {
        if self.texts.len() < self.count {
            let l = pdf_text::pages_text(&self.bytes).unwrap_or_default();
            self.texts_from(self.rev, l);
        }
    }

    /// Takes texts that another thread read from `bytes` of this revision.
    pub fn texts_from(&mut self, revision: u64, l: Vec<PageText>) {
        if revision == self.rev {
            l.into_iter().enumerate().take(self.count).for_each(|(i, t)| _ = self.texts.entry(i).or_insert_with(|| Arc::new(t)));
        }
    }

    /// Every place of a text. A line end in the file counts as a space, so words that wrap are found too.
    pub fn find(&mut self, what: &str, case: bool, whole: bool) -> Vec<(At, At)> {
        let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
        if what.is_empty() {
            return Vec::new();
        }
        self.read_all();
        let mut out = Vec::new();
        for p in 0..self.count {
            let t = self.text(p);
            let hay: String = t.chars.iter().map(|c| if c.0 == '\n' { ' ' } else { c.0 }).collect();
            let mut at = (0, 0);
            for (a, b) in super::text::find(&hay, &what, case, whole) {
                // Bytes of the text become characters.
                let mut chars = |to: usize| {
                    at = (to, at.1 + hay.get(at.0..to).map_or(0, |s| s.chars().count()));
                    at.1
                };
                let (x, y) = (chars(a), chars(b));
                out.push(((p, x), (p, y)));
            }
        }
        out
    }

    /// The boxes of a part of the text on one page, one for each line.
    pub fn boxes(&mut self, a: At, b: At) -> Vec<Rect> {
        let t = self.text(a.0);
        let n = t.chars.len();
        t.line_boxes(a.1.min(n), b.1.min(n).max(a.1.min(n)))
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    fn range(&self) -> (At, At) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// The place between two characters nearest to a point, or None when the page has no text.
    pub fn place_at(&mut self, page: usize, x: f32, y: f32) -> Option<At> {
        let t = self.text(page);
        let mut best: Option<(f32, usize)> = None;
        for (i, (_, b)) in t.chars.iter().enumerate() {
            let Some(b) = b else { continue };
            let dy = (b.t - y).max(y - b.b).max(0.0);
            let dx = (b.l - x).max(x - b.r).max(0.0);
            // A line above or below is further than the end of the same line.
            let d = dy * 8.0 + dx;
            if best.is_none_or(|k| d < k.0) {
                best = Some((d, if x > (b.l + b.r) / 2.0 { i + 1 } else { i }));
            }
        }
        best.map(|b| (page, b.1))
    }

    /// The word around a place.
    pub fn word_at(&mut self, at: At) -> (At, At) {
        let t = self.text(at.0);
        let word = |i: usize| t.chars.get(i).is_some_and(|c| c.0.is_alphanumeric() || matches!(c.0, '_' | '\u{300}'..='\u{36F}' | '\u{900}'..='\u{DFF}'));
        let mut a = at.1.min(t.chars.len());
        if !word(a) && a > 0 && word(a - 1) {
            a -= 1;
        }
        if !word(a) {
            return ((at.0, a), (at.0, (a + 1).min(t.chars.len())));
        }
        let mut b = a;
        while a > 0 && word(a - 1) {
            a -= 1;
        }
        while word(b) {
            b += 1;
        }
        ((at.0, a), (at.0, b))
    }

    pub fn line_at(&mut self, at: At) -> (At, At) {
        let t = self.text(at.0);
        let i = at.1.min(t.chars.len());
        let a = t.chars[..i].iter().rposition(|c| c.0 == '\n').map_or(0, |k| k + 1);
        let b = t.chars[i..].iter().position(|c| c.0 == '\n').map_or(t.chars.len(), |k| i + k);
        ((at.0, a), (at.0, b))
    }

    /// One character or word further, over page ends too.
    pub fn beside(&mut self, at: At, forward: bool, word: bool) -> At {
        let n = self.text(at.0).chars.len();
        if word {
            let next = if forward { (at.0, (at.1 + 1).min(n)) } else { (at.0, at.1.saturating_sub(1)) };
            if next != at {
                let (a, b) = self.word_at(next);
                return if forward { b.max(next) } else { a.min(next) };
            }
        }
        match forward {
            true if at.1 < n => (at.0, at.1 + 1),
            true if at.0 + 1 < self.count => (at.0 + 1, 0),
            false if at.1 > 0 => (at.0, at.1 - 1),
            false if at.0 > 0 => (at.0 - 1, self.text(at.0 - 1).chars.len()),
            _ => at,
        }
    }

    /// The same place on the line above or below.
    pub fn vertical(&mut self, at: At, down: bool) -> At {
        let t = self.text(at.0);
        let near = |i: usize| t.chars.get(i).and_then(|c| c.1).or_else(|| t.chars.get(i.wrapping_sub(1)).and_then(|c| c.1));
        let Some(b) = near(at.1) else { return self.beside(at, down, false) };
        let h = (b.b - b.t).max(0.005);
        // The nearest line whose middle is over (under) this one.
        let mid = (b.t + b.b) / 2.0;
        let rows = t.chars.iter().filter_map(|c| c.1).map(|c| (c.t + c.b) / 2.0).filter(|m| if down { *m > mid + h * 0.5 } else { *m < mid - h * 0.5 });
        let y = if down { rows.reduce(f32::min) } else { rows.reduce(f32::max) };
        match y {
            Some(y) => self.place_at(at.0, b.l, y).unwrap_or(at),
            None if down && at.0 + 1 < self.count => (at.0 + 1, 0),
            None if !down && at.0 > 0 => (at.0 - 1, self.text(at.0 - 1).chars.len()),
            None => at,
        }
    }

    pub fn select_all(&mut self) {
        let last = self.count - 1;
        self.anchor = (0, 0);
        self.head = (last, self.text(last).chars.len());
    }

    pub fn selected_text(&mut self) -> String {
        let (a, b) = self.range();
        (a.0..=b.0)
            .map(|p| {
                let t = self.text(p);
                let n = t.chars.len();
                let (x, y) = (if p == a.0 { a.1.min(n) } else { 0 }, if p == b.0 { b.1.min(n) } else { n });
                t.chars[x.min(y)..y].iter().map(|c| c.0).collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The boxes of the selection on a page, one for each line.
    pub fn selected_boxes(&mut self, page: usize) -> Vec<Rect> {
        let (a, b) = self.range();
        if a == b || page < a.0 || page > b.0 {
            return Vec::new();
        }
        let t = self.text(page);
        let n = t.chars.len();
        t.line_boxes(if page == a.0 { a.1.min(n) } else { 0 }, if page == b.0 { b.1.min(n) } else { n })
    }

    /// Marks the selected text: "Highlight", "Underline" or "StrikeOut". The words go into the comment.
    pub fn mark(&mut self, kind: &str, rgb: u32, author: &str) -> Result<(), String> {
        let (a, b) = self.range();
        let c = [16, 8, 0].map(|s| (rgb >> s & 255) as f32 / 255.0);
        let list: Vec<(usize, Vec<(f32, f32, f32, f32)>)> = (a.0..=b.0).map(|p| (p, self.selected_boxes(p).iter().map(|r| (r.l, r.t, r.r, r.b)).collect::<Vec<_>>())).filter(|x| !x.1.is_empty()).collect();
        if list.is_empty() {
            return Err("Select some text first.".into());
        }
        self.apply(|bytes| {
            let mut out = bytes.to_vec();
            for (p, boxes) in &list {
                out = crate::pdf_edit::add_text_markup(&out, *p, kind, boxes, c, "", author)?;
            }
            Ok(out)
        })
    }

    // ---------------------------------------------------------------- marks, links and fields

    pub fn links(&mut self) -> Arc<Vec<PageLink>> {
        let b = self.bytes.clone();
        self.links.get_or_insert_with(|| Arc::new(pdf::page_links(&b).unwrap_or_default())).clone()
    }

    pub fn marks(&mut self) -> Arc<Vec<AnnotInfo>> {
        let b = self.bytes.clone();
        self.marks.get_or_insert_with(|| Arc::new(pdf_annot::list_annots(&b).unwrap_or_default())).clone()
    }

    pub fn form(&mut self) -> Arc<(Vec<FormField>, Vec<Widget>)> {
        let b = self.bytes.clone();
        self.form.get_or_insert_with(|| Arc::new((pdf_forms::read_fields(&b).unwrap_or_default(), pdf_forms::widgets(&b).unwrap_or_default()))).clone()
    }

    /// What is at a point: a field first, then a mark, a link, and text.
    pub fn hit(&mut self, page: usize, x: f32, y: f32) -> Hit {
        let near = 0.004;
        let form = self.form();
        for (k, w) in form.1.iter().enumerate().filter(|(_, w)| w.page == page && inside(w.rect, x, y, 0.0)) {
            if let Some(i) = form.0.iter().position(|f| f.name == w.field) {
                return Hit::Field(i, k);
            }
        }
        // The smallest one, because a large drawing can have others in it.
        let size = |r: (f32, f32, f32, f32)| (r.2 - r.0) * (r.3 - r.1);
        if let Some(m) = self.marks().iter().filter(|m| m.page == page && inside(m.rect, x, y, near)).min_by(|a, b| size(a.rect).total_cmp(&size(b.rect))) {
            return Hit::Mark(m.clone());
        }
        if let Some(l) = self.links().iter().find(|l| l.page == page && inside(l.rect, x, y, 0.0)) {
            return Hit::Link(l.clone());
        }
        let t = self.text(page);
        t.chars.iter().position(|c| c.1.is_some_and(|b| inside((b.l, b.t, b.r, b.b), x, y, near))).map_or(Hit::Nothing, Hit::Text)
    }

    pub fn add(&mut self, page: usize, a: &NewAnnot, author: &str) -> Result<(), String> {
        self.apply(|b| pdf_annot::add_annots(b, page, std::slice::from_ref(a), author))
    }

    pub fn delete_mark(&mut self, m: &AnnotInfo) -> Result<(), String> {
        self.apply(|b| pdf_annot::delete_annots(b, &[(m.page, m.index)]))
    }

    /// Gives a field a value. Err names the field when its look could not be made.
    pub fn fill(&mut self, name: &str, value: &str) -> Result<(), String> {
        let mut skipped = Vec::new();
        let v = BTreeMap::from([(name.to_string(), value.to_string())]);
        self.apply(|b| {
            let r = pdf_forms::fill(b, &v, false)?;
            skipped = r.skipped;
            Ok(r.bytes)
        })?;
        if skipped.is_empty() { Ok(()) } else { Err(format!("The field “{name}” cannot show this value.")) }
    }

    /// A click on a check box or a radio button.
    pub fn press(&mut self, field: usize, widget: usize) -> Result<(), String> {
        let form = self.form();
        let (Some(f), Some(w)) = (form.0.get(field), form.1.get(widget)) else { return Ok(()) };
        match f.kind {
            _ if f.read_only => Ok(()),
            FieldKind::Check => self.fill(&f.name, if f.value == "true" { "false" } else { "true" }),
            FieldKind::Radio => self.fill(&f.name, &w.on),
            _ => Ok(()),
        }
    }
}
