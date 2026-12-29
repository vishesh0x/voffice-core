//! The core editing layer (`documents_core::edit`) across the boundary, so Android edits with the same code as
//! Linux instead of the old shared Kotlin model. One handle object per editor, like `DeckHandle`: the handle owns
//! the editor plus the file's `Origin`, so `save` goes through `file::prepare` and keeps the save-loss report and
//! password behaviour of the other apps.
//!
//! `version()` is the editor's revision counter. It changes after every edit, undo and redo, so the Kotlin side can
//! publish it into Compose snapshot state (as `RustDeck` does for `DeckHandle`) and read the model again when it
//! moves. Selection moves do not change it; read `selection()` after a tap.
//!
//! This is the command surface, not a rendering model: Android still draws from its existing snapshots
//! (`DocModel`, `SlideDeck`, sheet cells) until it moves its rendering to these handles. `save`/`bytes` give the
//! current file at any moment, which is how the two can be kept in step during migration.

use crate::save::SaveLoss;
use crate::CoreError;
use documents_core::doc::PStyle;
use documents_core::edit::deck::DeckEdit;
use documents_core::edit::pdf::PdfEdit;
use documents_core::edit::sheet::{Paste, Range, SheetEdit};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::edit::{text, Addr, Pos};
use documents_core::file::{self, Content, Origin};
use documents_core::slides::arrange::Align;
use documents_core::slides::model::LineFmt;
use std::sync::{Arc, Mutex, MutexGuard};

/// The bytes for a save, what they drop, and how the file was opened.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PreparedSave {
    pub bytes: Vec<u8>,
    pub losses: Vec<SaveLoss>,
    /// Save must ask for a new name (old format, template, or a damaged file).
    pub as_copy: bool,
    /// The format the file was opened as ("docx", "xlsx", ...).
    pub format: String,
    /// The file has a password now, and a file of this name cannot have one: ask before the save.
    pub drops_password: bool,
}

/// A place in a document: paragraph `para` of the body, or paragraph `sub` of cell (`cell_row`, `cell_col`) of the
/// table in body paragraph `para` when `cell_row` is not -1. `off` counts UTF-16
/// units of the paragraph's text, as Kotlin and Swift do.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct EditPos {
    pub para: i32,
    pub cell_row: i32,
    pub cell_col: i32,
    pub sub: i32,
    pub off: i32,
}

fn shown(edit: &WordEdit, p: Pos) -> EditPos {
    let (r, c) = p.at.cell.map_or((-1, -1), |(r, c)| (r as i32, c as i32));
    let off = text::units(&edit.text_at(&p.at), p.off) as i32;
    EditPos { para: p.at.para as i32, cell_row: r, cell_col: c, sub: p.at.sub as i32, off }
}

fn place(edit: &WordEdit, p: EditPos) -> Pos {
    let n = |v: i32| v.max(0) as usize;
    let at = if p.cell_row < 0 { Addr::body(n(p.para)) } else { Addr::cell(n(p.para), n(p.cell_row), n(p.cell_col), n(p.sub)) };
    let off = text::bytes(&edit.text_at(&at), n(p.off));
    Pos::new(at, off)
}

/// One find hit in a document, sheet or deck, as plain numbers the app can highlight.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct EditHit {
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
    pub e: i32,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in one call must not wedge the editor for every later call.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn prepared(mut content: Content, origin: &Origin, name: &str) -> Result<PreparedSave, CoreError> {
    let p = file::prepare(&mut content, origin, name).map_err(CoreError::from)?;
    Ok(PreparedSave {
        bytes: p.bytes,
        losses: p
            .losses
            .into_iter()
            .map(|l| SaveLoss {
                id: l.id.to_string(),
                before: l.before,
                after: l.after,
            })
            .collect(),
        as_copy: origin.as_copy,
        format: origin.format.clone(),
        drops_password: file::drops_password(origin, name),
    })
}

fn open(
    name: &str,
    bytes: Vec<u8>,
    password: Option<String>,
) -> Result<(Content, Origin), CoreError> {
    file::open_bytes(name, bytes, password.as_deref()).map_err(CoreError::from)
}

fn wrong(what: &str) -> CoreError {
    CoreError::WrongFormat {
        message: format!("This file is not {what}."),
    }
}

// ---------------------------------------------------------------- word

struct WordState {
    edit: WordEdit,
    origin: Origin,
    saved_rev: u64,
}

/// A document being edited: selection, typing, formatting, tables, comments, find, undo. The same editor Linux uses.
#[derive(uniffi::Object)]
pub struct WordEditHandle {
    inner: Mutex<WordState>,
}

#[uniffi::export]
impl WordEditHandle {
    /// Opens a document file (docx, odt, rtf, txt, md, html, legacy doc, ...). `name` is a hint for the format.
    #[uniffi::constructor]
    pub fn open(
        name: String,
        bytes: Vec<u8>,
        password: Option<String>,
    ) -> Result<Arc<Self>, CoreError> {
        let (content, origin) = open(&name, bytes, password)?;
        match content {
            Content::Word(doc) => Ok(Arc::new(Self {
                inner: Mutex::new(WordState {
                    edit: WordEdit::new(*doc),
                    origin,
                    saved_rev: 0,
                }),
            })),
            _ => Err(wrong("a document")),
        }
    }

    /// A new document from a core template ("blank", "letter", ...).
    #[uniffi::constructor]
    pub fn template(id: String) -> Arc<Self> {
        let doc = file::word::template(&id);
        Arc::new(Self {
            inner: Mutex::new(WordState {
                edit: WordEdit::new(doc),
                origin: Origin::new_file("docx"),
                saved_rev: 0,
            }),
        })
    }

    pub fn version(&self) -> i64 {
        lock(&self.inner).edit.revision() as i64
    }
    pub fn dirty(&self) -> bool {
        let s = lock(&self.inner);
        s.edit.revision() != s.saved_rev
    }
    pub fn can_undo(&self) -> bool {
        lock(&self.inner).edit.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        lock(&self.inner).edit.can_redo()
    }
    pub fn undo(&self) -> bool {
        lock(&self.inner).edit.undo()
    }
    pub fn redo(&self) -> bool {
        lock(&self.inner).edit.redo()
    }

    /// Bytes for a save under `name` (its extension picks the format), with the loss report. Marks the file clean
    /// only when the caller then writes them and calls `mark_saved`.
    pub fn save(&self, name: String) -> Result<PreparedSave, CoreError> {
        let s = lock(&self.inner);
        prepared(
            Content::Word(Box::new(s.edit.doc.clone())),
            &s.origin,
            &name,
        )
    }
    pub fn mark_saved(&self) {
        let mut s = lock(&self.inner);
        s.saved_rev = s.edit.revision();
    }

    pub fn para_count(&self) -> i32 {
        lock(&self.inner).edit.doc.paras.len() as i32
    }
    pub fn para_text(&self, para: i32) -> String {
        let s = lock(&self.inner);
        s.edit
            .doc
            .paras
            .get(para.max(0) as usize)
            .map(|p| p.text())
            .unwrap_or_default()
    }
    pub fn text(&self) -> String {
        let s = lock(&self.inner);
        s.edit
            .doc
            .paras
            .iter()
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn word_count(&self) -> i32 {
        lock(&self.inner).edit.words()
    }

    /// (anchor, head) of the selection.
    pub fn selection(&self) -> Vec<EditPos> {
        let s = lock(&self.inner);
        vec![shown(&s.edit, s.edit.anchor), shown(&s.edit, s.edit.head)]
    }
    pub fn has_selection(&self) -> bool {
        lock(&self.inner).edit.has_selection()
    }
    pub fn select(&self, anchor: EditPos, head: EditPos) {
        let mut s = lock(&self.inner);
        let (a, h) = (place(&s.edit, anchor), place(&s.edit, head));
        let (a, h) = (s.edit.fit(a), s.edit.fit(h));
        s.edit.select(a, h);
    }
    pub fn select_all(&self) {
        lock(&self.inner).edit.select_all();
    }
    /// The place one step from `from`: a letter, or a word when `word` is set.
    pub fn step(&self, from: EditPos, forward: bool, word: bool) -> EditPos {
        let s = lock(&self.inner);
        shown(&s.edit, s.edit.step(place(&s.edit, from), forward, word))
    }

    pub fn insert_text(&self, text: String) {
        lock(&self.inner).edit.insert(&text, Kind::Typing);
    }
    pub fn delete_selection(&self) {
        lock(&self.inner).edit.delete_selection();
    }
    /// Backspace (`forward` false) or Delete, by letter or by word.
    pub fn erase(&self, forward: bool, word: bool) {
        lock(&self.inner).edit.erase(forward, word);
    }
    pub fn enter(&self) {
        lock(&self.inner).edit.enter();
    }
    pub fn line_break(&self) {
        lock(&self.inner).edit.line_break();
    }
    pub fn page_break(&self) {
        lock(&self.inner).edit.page_break();
    }

    /// The format at the caret, for toolbar state: [bold, italic, underline, strike] as 0/1, then size in points.
    pub fn caret_format(&self) -> Vec<f32> {
        let s = lock(&self.inner);
        let r = s.edit.typing_format();
        vec![
            r.b as i32 as f32,
            r.i as i32 as f32,
            r.u as i32 as f32,
            r.strike as i32 as f32,
            r.size,
        ]
    }
    pub fn toggle_bold(&self) {
        lock(&self.inner).edit.toggle(|r| r.b, |r, on| r.b = on);
    }
    pub fn toggle_italic(&self) {
        lock(&self.inner).edit.toggle(|r| r.i, |r, on| r.i = on);
    }
    pub fn toggle_underline(&self) {
        lock(&self.inner).edit.toggle(|r| r.u, |r, on| r.u = on);
    }
    pub fn toggle_strike(&self) {
        lock(&self.inner)
            .edit
            .toggle(|r| r.strike, |r, on| r.strike = on);
    }
    /// Font size in points for the selection (or the next letters typed).
    pub fn set_size(&self, points: f32) {
        lock(&self.inner)
            .edit
            .format(Kind::Other, |r| r.size = points);
    }
    /// Text colour as ARGB; 0 is automatic.
    pub fn set_color(&self, argb: i32) {
        lock(&self.inner)
            .edit
            .format(Kind::Other, |r| r.color = argb);
    }
    pub fn set_font(&self, name: Option<String>) {
        lock(&self.inner)
            .edit
            .format(Kind::Other, |r| r.font = name.clone());
    }
    /// Paragraph alignment: 0 left, 1 centre, 2 right, 3 justify.
    pub fn set_align(&self, align: i32) {
        lock(&self.inner)
            .edit
            .format_paras(Kind::Other, |p| p.align = align);
    }
    /// Paragraph style by index: 0 body, 1 title, 2 subtitle, 3-8 headings 1-6 in PStyle order
    /// (3 H1, 4 H2, 5 H3, 6 H4, 7 bullet, 8 number, 9 quote, 10 code, 11 H5, 12 H6).
    pub fn set_style(&self, style: i32) {
        if let Some(s) = PStyle::ALL.get(style.max(0) as usize) {
            lock(&self.inner).edit.set_style(*s, None);
        }
    }
    pub fn toggle_bullet_list(&self) {
        lock(&self.inner).edit.toggle_list(PStyle::Bullet);
    }
    pub fn toggle_number_list(&self) {
        lock(&self.inner).edit.toggle_list(PStyle::Number);
    }
    pub fn indent(&self, more: bool) {
        lock(&self.inner).edit.indent(more);
    }
    pub fn clear_format(&self) {
        lock(&self.inner).edit.clear_format();
    }
    /// 0 lower, 1 upper, 2 title, 3 sentence, 4 toggle (core `change_case` modes).
    pub fn change_case(&self, mode: i32) {
        lock(&self.inner).edit.change_case(mode);
    }

    pub fn selected_text(&self) -> String {
        let s = lock(&self.inner);
        s.edit
            .copy()
            .iter()
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// Hits as (anchor, head) pairs flattened: two EditPos per hit.
    pub fn find(&self, what: String, case: bool, whole: bool) -> Vec<EditPos> {
        let s = lock(&self.inner);
        s.edit
            .find(&what, case, whole)
            .into_iter()
            .flat_map(|(a, b)| [shown(&s.edit, a), shown(&s.edit, b)])
            .collect()
    }
    pub fn replace_all(&self, what: String, with: String, case: bool, whole: bool) -> i32 {
        lock(&self.inner)
            .edit
            .replace_all(&what, &with, case, whole) as i32
    }

    pub fn insert_table(&self, rows: i32, cols: i32) {
        lock(&self.inner)
            .edit
            .insert_table(rows.max(1) as usize, cols.max(1) as usize);
    }
    pub fn insert_text_box(&self, text: String) {
        lock(&self.inner).edit.insert_text_box(&text);
    }
    pub fn add_comment(&self, text: String, author: String, date: String) {
        lock(&self.inner)
            .edit
            .add_comment(&text, &author, &date, None);
    }
    pub fn add_bookmark(&self, name: String) {
        lock(&self.inner).edit.add_bookmark(&name);
    }
    pub fn add_note(&self, end: bool, text: String) {
        lock(&self.inner).edit.add_note(end, &text);
    }
    /// Track changes on or off, and the author name they carry.
    pub fn set_track(&self, on: bool, author: String) {
        let mut s = lock(&self.inner);
        s.edit.track = on;
        if !author.is_empty() {
            s.edit.author = author;
        }
    }
    pub fn any_changes(&self) -> bool {
        lock(&self.inner).edit.any_changes()
    }
    pub fn resolve_changes(&self, accept: bool, all: bool) {
        lock(&self.inner).edit.resolve(accept, all);
    }
    /// Table commands at the caret; no-ops outside a table.
    pub fn table_insert_row(&self, below: bool) {
        lock(&self.inner).edit.insert_row(below);
    }
    pub fn table_insert_col(&self, after: bool) {
        lock(&self.inner).edit.insert_col(after);
    }
    pub fn table_delete_rows(&self) {
        lock(&self.inner).edit.delete_rows();
    }
    pub fn table_delete_cols(&self) {
        lock(&self.inner).edit.delete_cols();
    }
    pub fn table_delete(&self) {
        lock(&self.inner).edit.delete_table();
    }
    pub fn table_merge_cells(&self) {
        lock(&self.inner).edit.merge_cells();
    }
    pub fn table_split_cell(&self) {
        lock(&self.inner).edit.split_cell();
    }
}

// ---------------------------------------------------------------- sheet

struct SheetState {
    edit: SheetEdit,
    origin: Origin,
    saved_rev: u64,
}

/// A workbook being edited: selection, entry, formatting, structure, find, undo. The same editor Linux uses.
#[derive(uniffi::Object)]
pub struct SheetEditHandle {
    inner: Mutex<SheetState>,
}

#[uniffi::export]
impl SheetEditHandle {
    #[uniffi::constructor]
    pub fn open(
        name: String,
        bytes: Vec<u8>,
        password: Option<String>,
    ) -> Result<Arc<Self>, CoreError> {
        let (content, origin) = open(&name, bytes, password)?;
        match content {
            Content::Sheet(wb) => Ok(Arc::new(Self {
                inner: Mutex::new(SheetState {
                    edit: SheetEdit::new(wb),
                    origin,
                    saved_rev: 0,
                }),
            })),
            _ => Err(wrong("a spreadsheet")),
        }
    }

    #[uniffi::constructor]
    pub fn template(id: String) -> Arc<Self> {
        let wb = file::workbook::Workbook::template(&id);
        Arc::new(Self {
            inner: Mutex::new(SheetState {
                edit: SheetEdit::new(wb),
                origin: Origin::new_file("xlsx"),
                saved_rev: 0,
            }),
        })
    }

    pub fn version(&self) -> i64 {
        lock(&self.inner).edit.revision() as i64
    }
    pub fn dirty(&self) -> bool {
        let s = lock(&self.inner);
        s.edit.revision() != s.saved_rev
    }
    pub fn can_undo(&self) -> bool {
        lock(&self.inner).edit.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        lock(&self.inner).edit.can_redo()
    }
    pub fn undo(&self) -> bool {
        lock(&self.inner).edit.undo()
    }
    pub fn redo(&self) -> bool {
        lock(&self.inner).edit.redo()
    }
    pub fn save(&self, name: String) -> Result<PreparedSave, CoreError> {
        let s = lock(&self.inner);
        prepared(Content::Sheet(s.edit.wb.clone()), &s.origin, &name)
    }
    pub fn mark_saved(&self) {
        let mut s = lock(&self.inner);
        s.saved_rev = s.edit.revision();
    }

    pub fn sheet_names(&self) -> Vec<String> {
        lock(&self.inner).edit.wb.names()
    }
    pub fn current_sheet(&self) -> i32 {
        lock(&self.inner).edit.wb.current as i32
    }
    pub fn go_sheet(&self, index: i32) {
        let mut s = lock(&self.inner);
        if index >= 0 && (index as usize) < s.edit.wb.book.sheets.len() {
            s.edit.wb.current = index as usize;
            s.edit.active = (0, 0);
            s.edit.corner = (0, 0);
        }
    }
    pub fn add_sheet(&self) {
        lock(&self.inner).edit.add_sheet();
    }
    pub fn duplicate_sheet(&self, index: i32) {
        if index >= 0 {
            lock(&self.inner).edit.duplicate_sheet(index as usize);
        }
    }
    pub fn delete_sheet(&self, index: i32) -> bool {
        index >= 0 && lock(&self.inner).edit.delete_sheet(index as usize)
    }
    pub fn rename_sheet(&self, index: i32, name: String) -> bool {
        index >= 0
            && lock(&self.inner)
                .edit
                .rename_sheet(index as usize, &name)
    }
    pub fn move_sheet(&self, from: i32, to: i32) {
        if from >= 0 && to >= 0 {
            lock(&self.inner)
                .edit
                .move_sheet(from as usize, to as usize);
        }
    }

    /// [active row, active col, corner row, corner col].
    pub fn selection(&self) -> Vec<i32> {
        let s = lock(&self.inner);
        vec![
            s.edit.active.0 as i32,
            s.edit.active.1 as i32,
            s.edit.corner.0 as i32,
            s.edit.corner.1 as i32,
        ]
    }
    pub fn select(&self, r1: i32, c1: i32, r2: i32, c2: i32) {
        let u = |v: i32| v.max(0) as u32;
        lock(&self.inner)
            .edit
            .select((u(r1), u(c1)), (u(r2), u(c2)));
    }
    /// The text a cell shows, and the text being edited (formula or raw value).
    pub fn shown(&self, row: i32, col: i32) -> String {
        let s = lock(&self.inner);
        s.edit
            .wb
            .shown(s.edit.wb.current, row.max(0) as u32, col.max(0) as u32)
    }
    pub fn editable(&self, row: i32, col: i32) -> String {
        lock(&self.inner)
            .edit
            .editable(row.max(0) as u32, col.max(0) as u32)
    }
    /// Types `text` into the selection, as the formula bar does (numbers, dates and percents are recognised).
    pub fn enter(&self, text: String) {
        let mut s = lock(&self.inner);
        let g = s.edit.range();
        s.edit.enter(&text, g);
    }
    pub fn clear(&self) {
        lock(&self.inner).edit.clear();
    }
    pub fn clear_formats(&self) {
        lock(&self.inner).edit.clear_formats();
    }

    pub fn toggle_bold(&self) {
        lock(&self.inner).edit.flip(0, |f| f.bold, |f, on| f.bold = on);
    }
    pub fn toggle_italic(&self) {
        lock(&self.inner).edit.flip(0, |f| f.italic, |f, on| f.italic = on);
    }
    pub fn toggle_underline(&self) {
        lock(&self.inner)
            .edit.flip(0, |f| f.underline, |f, on| f.underline = on);
    }
    pub fn toggle_wrap(&self) {
        lock(&self.inner).edit.flip(0, |f| f.wrap, |f, on| f.wrap = on);
    }
    /// Fill colour as ARGB; 0 clears it.
    pub fn set_fill(&self, argb: i32) {
        lock(&self.inner).edit.format(0, |f| f.fill = argb as u32);
    }
    pub fn set_text_color(&self, argb: i32) {
        lock(&self.inner).edit.format(0, |f| f.color = argb as u32);
    }
    /// 0 auto, 1 left, 2 centre, 3 right.
    pub fn set_align(&self, align: i32) {
        lock(&self.inner)
            .edit
            .format(0, |f| f.align = align.clamp(0, 3) as u8);
    }
    /// Number format by the core's `num` codes (see CellFmt in the FFI), with a custom code for 16.
    pub fn set_number_format(&self, num: i32, code: Option<String>) {
        lock(&self.inner)
            .edit
            .number_format(num.clamp(0, 255) as u8, code.as_deref());
    }
    pub fn decimals(&self, more: bool) {
        lock(&self.inner).edit.decimals(more);
    }
    pub fn set_borders(&self, what: i32, argb: i32) {
        lock(&self.inner)
            .edit
            .borders(what.clamp(0, 255) as u8, argb as u32);
    }
    pub fn set_note(&self, text: String) {
        lock(&self.inner).edit.set_note(&text);
    }

    pub fn fill_down(&self) {
        lock(&self.inner).edit.fill(true);
    }
    pub fn fill_right(&self) {
        lock(&self.inner).edit.fill(false);
    }
    /// Pastes tab-separated text at the selection. `how`: 0 all, 1 values, 2 formats, 3 transposed.
    pub fn paste_text(&self, text: String, how: i32) {
        let how = match how {
            1 => Paste::Values,
            2 => Paste::Formats,
            3 => Paste::Transposed,
            _ => Paste::All,
        };
        lock(&self.inner).edit.paste(&text, None, how);
    }

    pub fn insert_rows(&self) {
        lock(&self.inner).edit.insert_rows();
    }
    pub fn insert_cols(&self) {
        lock(&self.inner).edit.insert_cols();
    }
    pub fn delete_rows(&self) {
        lock(&self.inner).edit.delete_rows();
    }
    pub fn delete_cols(&self) {
        lock(&self.inner).edit.delete_cols();
    }
    pub fn hide_rows(&self, on: bool) {
        lock(&self.inner).edit.hide(true, on);
    }
    pub fn hide_cols(&self, on: bool) {
        lock(&self.inner).edit.hide(false, on);
    }
    pub fn freeze(&self, rows: i32, cols: i32) {
        lock(&self.inner)
            .edit
            .freeze(rows.max(0) as u32, cols.max(0) as u32);
    }
    pub fn merge(&self) {
        lock(&self.inner).edit.merge();
    }
    pub fn unmerge(&self) {
        lock(&self.inner).edit.unmerge();
    }
    pub fn sort(&self, head: bool, col: i32, up: bool) -> bool {
        let mut s = lock(&self.inner);
        let g: Range = s.edit.range();
        s.edit.sort(g, head, col.max(0) as u32, up)
    }
    pub fn toggle_filter(&self) {
        lock(&self.inner).edit.toggle_filter();
    }
    pub fn remove_duplicates(&self) -> i32 {
        lock(&self.inner).edit.remove_duplicates() as i32
    }
    /// [count, numeric count, sum, average, ...] of the selection, as core `totals`.
    pub fn totals(&self) -> Vec<f64> {
        let (a, b, c, d, e) = lock(&self.inner).edit.totals();
        vec![a as f64, b as f64, c, d, e]
    }
    /// Hits as EditHit { a: sheet, b: row, c: col }.
    pub fn find(&self, what: String, case: bool, whole: bool) -> Vec<EditHit> {
        lock(&self.inner)
            .edit
            .find(&what, case, whole)
            .into_iter()
            .map(|(s, r, c)| EditHit {
                a: s as i32,
                b: r as i32,
                c: c as i32,
                d: 0,
                e: 0,
            })
            .collect()
    }
    pub fn replace_in_selection(&self, what: String, with: String, case: bool, whole: bool) -> i32 {
        let mut s = lock(&self.inner);
        let g = s.edit.range();
        let cells: Vec<(u32, u32)> = (g.r1..=g.r2)
            .flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c)))
            .collect();
        s.edit.replace(&cells, &what, &with, case, whole) as i32
    }
}

// ---------------------------------------------------------------- deck

struct DeckState {
    edit: DeckEdit,
    origin: Origin,
    saved_rev: u64,
}

/// A presentation being edited: slides, objects, shape text, find, undo. The same editor Linux uses. The older
/// `DeckHandle` still gives the drawn deck model; this handle adds selection and undo on top of the same package.
#[derive(uniffi::Object)]
pub struct DeckEditHandle {
    inner: Mutex<DeckState>,
}

#[uniffi::export]
impl DeckEditHandle {
    #[uniffi::constructor]
    pub fn open(
        name: String,
        bytes: Vec<u8>,
        password: Option<String>,
    ) -> Result<Arc<Self>, CoreError> {
        let (content, origin) = open(&name, bytes, password)?;
        match content {
            Content::Slides(f) => Ok(Arc::new(Self {
                inner: Mutex::new(DeckState {
                    edit: DeckEdit::new(f),
                    origin,
                    saved_rev: 0,
                }),
            })),
            _ => Err(wrong("a presentation")),
        }
    }

    #[uniffi::constructor]
    pub fn template(id: String) -> Result<Arc<Self>, CoreError> {
        let f = file::deck::DeckFile::template(&id).map_err(CoreError::from)?;
        Ok(Arc::new(Self {
            inner: Mutex::new(DeckState {
                edit: DeckEdit::new(f),
                origin: Origin::new_file("pptx"),
                saved_rev: 0,
            }),
        }))
    }

    pub fn version(&self) -> i64 {
        lock(&self.inner).edit.revision() as i64
    }
    pub fn dirty(&self) -> bool {
        let s = lock(&self.inner);
        s.edit.revision() != s.saved_rev
    }
    pub fn can_undo(&self) -> bool {
        lock(&self.inner).edit.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        lock(&self.inner).edit.can_redo()
    }
    pub fn undo(&self) -> bool {
        lock(&self.inner).edit.undo()
    }
    pub fn redo(&self) -> bool {
        lock(&self.inner).edit.redo()
    }
    /// The next edit does not join the undo step before it (after a click, say).
    pub fn pause(&self) {
        lock(&self.inner).edit.pause();
    }
    pub fn save(&self, name: String) -> Result<PreparedSave, CoreError> {
        let mut s = lock(&self.inner);
        let copy = s.edit.file().copy();
        prepared(Content::Slides(copy), &s.origin, &name)
    }
    pub fn mark_saved(&self) {
        let mut s = lock(&self.inner);
        s.saved_rev = s.edit.revision();
    }

    pub fn slide_count(&self) -> i32 {
        lock(&self.inner).edit.deck().slides.len() as i32
    }
    pub fn slide(&self) -> i32 {
        lock(&self.inner).edit.slide() as i32
    }
    pub fn go_slide(&self, index: i32) {
        lock(&self.inner).edit.go(index.max(0) as usize);
    }
    pub fn notes(&self) -> String {
        lock(&self.inner).edit.this().notes.clone()
    }
    pub fn set_notes(&self, text: String) {
        lock(&self.inner).edit.set_notes(&text);
    }
    pub fn add_slide(&self, layout: i32) {
        lock(&self.inner).edit.add_slide(layout.max(0) as u32);
    }
    /// The slide layouts of the file itself: an app offers these first.
    pub fn own_layouts(&self) -> Vec<crate::slides_deck::DeckLayout> {
        crate::slides_deck::layouts_out(lock(&self.inner).edit.own_layouts())
    }
    pub fn add_slide_of(&self, part: String) {
        lock(&self.inner).edit.add_slide_of(&part);
    }
    /// The plain "New slide" button: the layout of the current slide, or after a cover the first one with a title and a text.
    pub fn add_next_slide(&self) {
        lock(&self.inner).edit.add_next_slide();
    }
    pub fn set_layout_of(&self, part: String) {
        lock(&self.inner).edit.set_layout_of(&part);
    }
    pub fn duplicate_slide(&self) {
        lock(&self.inner).edit.duplicate_slide();
    }
    pub fn delete_slide(&self) -> bool {
        lock(&self.inner).edit.delete_slide()
    }
    pub fn move_slide(&self, from: i32, to: i32) {
        lock(&self.inner)
            .edit
            .move_slide(from.max(0) as usize, to.max(0) as usize);
    }

    pub fn selected(&self) -> Vec<i32> {
        lock(&self.inner).edit.selected.clone()
    }
    pub fn select_object(&self, id: Option<i32>, more: bool) {
        lock(&self.inner).edit.select(id, more);
    }
    pub fn select_all_objects(&self) {
        lock(&self.inner).edit.select_all();
    }
    /// The object at a point in slide points, if any.
    pub fn hit(&self, x: f32, y: f32, near: f32) -> Option<i32> {
        lock(&self.inner).edit.hit(x, y, near)
    }

    pub fn add_shape(&self, kind: String, color: i32) -> Option<i32> {
        lock(&self.inner).edit.add_shape(&kind, color as u32, None)
    }
    pub fn add_text_box(&self) -> Option<i32> {
        lock(&self.inner).edit.add_text_box(None)
    }
    pub fn add_table(&self, rows: i32, cols: i32) -> Option<i32> {
        lock(&self.inner)
            .edit
            .add_table(rows.max(1) as usize, cols.max(1) as usize)
    }
    pub fn delete_objects(&self) {
        lock(&self.inner).edit.delete_objects();
    }
    pub fn duplicate_objects(&self) {
        lock(&self.inner).edit.duplicate_objects();
    }
    pub fn nudge(&self, dx: i32, dy: i32, big: bool) {
        lock(&self.inner).edit.nudge(dx, dy, big);
    }
    /// 0 left, 1 centre, 2 right, 3 top, 4 middle, 5 bottom.
    pub fn align(&self, how: i32) {
        let how = match how {
            1 => Align::Center,
            2 => Align::Right,
            3 => Align::Top,
            4 => Align::Middle,
            5 => Align::Bottom,
            _ => Align::Left,
        };
        lock(&self.inner).edit.align(how);
    }
    pub fn distribute(&self, horizontal: bool) {
        lock(&self.inner).edit.distribute(horizontal);
    }
    /// Z-order: core `order` codes (front, back, forward, backward as the deck editor defines them).
    pub fn order(&self, how: i32) {
        lock(&self.inner).edit.order(how);
    }
    pub fn group(&self) {
        lock(&self.inner).edit.group();
    }
    pub fn ungroup(&self) {
        lock(&self.inner).edit.ungroup();
    }

    /// Starts editing the text of an object; false when it has none.
    pub fn start_text(&self, id: i32) -> bool {
        lock(&self.inner).edit.start_text(id)
    }
    /// The same for a tap at a point (shares of the slide): a group has more than one text, and this takes the one there.
    pub fn start_text_at(&self, id: i32, x: f32, y: f32) -> bool {
        lock(&self.inner).edit.start_text_at(id, Some((x, y)))
    }
    pub fn stop_text(&self) {
        lock(&self.inner).edit.stop_text();
    }
    pub fn selected_text(&self) -> String {
        lock(&self.inner).edit.selected_text()
    }
    pub fn insert_text(&self, text: String) {
        lock(&self.inner)
            .edit
            .insert(&text, documents_core::edit::deck::TYPING);
    }
    pub fn erase(&self, forward: bool, word: bool) {
        lock(&self.inner).edit.erase(forward, word);
    }
    pub fn enter(&self) {
        lock(&self.inner).edit.enter();
    }
    pub fn toggle_bold(&self) {
        let mut s = lock(&self.inner);
        let on = s.edit.sample().map(|l| l.bold).unwrap_or(false);
        let f = LineFmt {
            bold: Some(!on),
            ..Default::default()
        };
        s.edit.format(0, &f);
    }
    pub fn toggle_italic(&self) {
        let mut s = lock(&self.inner);
        let on = s.edit.sample().map(|l| l.italic).unwrap_or(false);
        let f = LineFmt {
            italic: Some(!on),
            ..Default::default()
        };
        s.edit.format(0, &f);
    }
    /// Hits as EditHit { a: slide, b: shape, c: paragraph, d: start, e: end }; start and end in UTF-16 units.
    pub fn find(&self, what: String, case: bool, whole: bool) -> Vec<EditHit> {
        let s = lock(&self.inner);
        let line = |a: usize, b: usize, c: usize| s.edit.deck().slides.get(a).and_then(|s| s.shapes.get(b)).and_then(|s| s.lines.get(c)).map_or("", |l| l.words());
        s.edit
            .find(&what, case, whole)
            .into_iter()
            .map(|(a, b, c, d, e)| {
                let t = line(a, b, c);
                EditHit { a: a as i32, b: b as i32, c: c as i32, d: text::units(t, d) as i32, e: text::units(t, e) as i32 }
            })
            .collect()
    }
    pub fn replace_all(&self, what: String, with: String, case: bool, whole: bool) -> i32 {
        lock(&self.inner)
            .edit
            .replace_all(&what, &with, case, whole) as i32
    }
}

// ---------------------------------------------------------------- pdf

struct PdfState {
    edit: PdfEdit,
    origin: Origin,
    saved_rev: u64,
}

/// A PDF being edited: pages, text selection, marks, form fields, undo. The same editor Linux uses.
#[derive(uniffi::Object)]
pub struct PdfEditHandle {
    inner: Mutex<PdfState>,
}

#[uniffi::export]
impl PdfEditHandle {
    #[uniffi::constructor]
    pub fn open(
        name: String,
        bytes: Vec<u8>,
        password: Option<String>,
    ) -> Result<Arc<Self>, CoreError> {
        let (content, origin) = open(&name, bytes, password)?;
        match content {
            Content::Pdf(b) => {
                let edit = PdfEdit::new(b).map_err(CoreError::new)?;
                Ok(Arc::new(Self {
                    inner: Mutex::new(PdfState {
                        edit,
                        origin,
                        saved_rev: 0,
                    }),
                }))
            }
            _ => Err(wrong("a PDF")),
        }
    }

    pub fn version(&self) -> i64 {
        lock(&self.inner).edit.revision() as i64
    }
    pub fn dirty(&self) -> bool {
        let s = lock(&self.inner);
        s.edit.revision() != s.saved_rev
    }
    pub fn can_undo(&self) -> bool {
        lock(&self.inner).edit.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        lock(&self.inner).edit.can_redo()
    }
    pub fn undo(&self) -> bool {
        lock(&self.inner).edit.undo()
    }
    pub fn redo(&self) -> bool {
        lock(&self.inner).edit.redo()
    }
    pub fn save(&self, name: String) -> Result<PreparedSave, CoreError> {
        let s = lock(&self.inner);
        prepared(
            Content::Pdf(s.edit.bytes().as_ref().clone()),
            &s.origin,
            &name,
        )
    }
    pub fn mark_saved(&self) {
        let mut s = lock(&self.inner);
        s.saved_rev = s.edit.revision();
    }
    pub fn bytes(&self) -> Vec<u8> {
        lock(&self.inner).edit.bytes().as_ref().clone()
    }

    pub fn page_count(&self) -> i32 {
        lock(&self.inner).edit.pages() as i32
    }
    pub fn page(&self) -> i32 {
        lock(&self.inner).edit.page as i32
    }
    pub fn go_page(&self, index: i32) {
        let mut s = lock(&self.inner);
        let n = s.edit.pages();
        if n > 0 {
            s.edit.page = (index.max(0) as usize).min(n - 1);
        }
    }

    pub fn rotate_pages(&self, pages: Vec<i32>, degrees: i32) -> Result<(), CoreError> {
        let pages: Vec<usize> = pages
            .into_iter()
            .filter(|p| *p >= 0)
            .map(|p| p as usize)
            .collect();
        lock(&self.inner)
            .edit
            .rotate(&pages, degrees)
            .map_err(CoreError::new)
    }
    pub fn delete_pages(&self, pages: Vec<i32>) -> Result<(), CoreError> {
        let pages: Vec<usize> = pages
            .into_iter()
            .filter(|p| *p >= 0)
            .map(|p| p as usize)
            .collect();
        lock(&self.inner)
            .edit
            .delete_pages(&pages)
            .map_err(CoreError::new)
    }
    pub fn move_pages(&self, pages: Vec<i32>, to: i32) -> Result<(), CoreError> {
        let pages: Vec<usize> = pages
            .into_iter()
            .filter(|p| *p >= 0)
            .map(|p| p as usize)
            .collect();
        lock(&self.inner)
            .edit
            .move_pages(&pages, to.max(0) as usize)
            .map_err(CoreError::new)
    }
    pub fn duplicate_pages(&self, pages: Vec<i32>) -> Result<(), CoreError> {
        let pages: Vec<usize> = pages
            .into_iter()
            .filter(|p| *p >= 0)
            .map(|p| p as usize)
            .collect();
        lock(&self.inner)
            .edit
            .duplicate_pages(&pages)
            .map_err(CoreError::new)
    }

    /// Hits as EditHit { a: start page, b: start char, c: end page, d: end char }.
    pub fn find(&self, what: String, case: bool, whole: bool) -> Vec<EditHit> {
        lock(&self.inner)
            .edit
            .find(&what, case, whole)
            .into_iter()
            .map(|(a, b)| EditHit {
                a: a.0 as i32,
                b: a.1 as i32,
                c: b.0 as i32,
                d: b.1 as i32,
                e: 0,
            })
            .collect()
    }
    pub fn select_all_text(&self) {
        lock(&self.inner).edit.select_all();
    }
    pub fn selected_text(&self) -> String {
        lock(&self.inner).edit.selected_text()
    }
    /// Marks the selection: kind is the core mark kind ("highlight", "underline", "strike", ...), colour ARGB.
    pub fn mark_selection(&self, kind: String, argb: i32, author: String) -> Result<(), CoreError> {
        lock(&self.inner)
            .edit
            .mark(&kind, argb as u32, &author)
            .map_err(CoreError::new)
    }
    pub fn fill_field(&self, name: String, value: String) -> Result<(), CoreError> {
        lock(&self.inner)
            .edit
            .fill(&name, &value)
            .map_err(CoreError::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_edit_round_trip_and_undo() {
        let h = WordEditHandle::template("blank".into());
        let v0 = h.version();
        h.insert_text("Hello world".into());
        assert!(h.version() > v0);
        assert!(h.dirty());
        assert!(h.text().contains("Hello world"));
        assert_eq!(h.word_count(), 2);
        h.select_all();
        h.toggle_bold();
        assert_eq!(h.caret_format()[0], 1.0);
        let saved = h.save("note.docx".into()).expect("save docx");
        assert!(!saved.bytes.is_empty());
        h.mark_saved();
        assert!(!h.dirty());
        // Reopen the saved bytes through the same handle type.
        let h2 = WordEditHandle::open("note.docx".into(), saved.bytes, None).expect("reopen");
        assert!(h2.text().contains("Hello world"));
        assert!(h.can_undo());
        while h.undo() {}
        assert!(!h.text().contains("Hello world"));
        assert!(h.can_redo());
    }

    #[test]
    fn sheet_edit_enter_formula_and_undo() {
        let h = SheetEditHandle::template("blank".into());
        h.select(0, 0, 0, 0);
        h.enter("5".into());
        h.select(0, 1, 0, 1);
        h.enter("=A1*2".into());
        assert_eq!(h.shown(0, 1), "10");
        let saved = h.save("book.xlsx".into()).expect("save xlsx");
        let h2 = SheetEditHandle::open("book.xlsx".into(), saved.bytes, None).expect("reopen");
        assert_eq!(h2.shown(0, 1), "10");
        assert!(h.undo());
        assert_eq!(h.shown(0, 1), "");
    }

    #[test]
    fn deck_edit_add_slide_and_undo() {
        let h = DeckEditHandle::template("blank".into()).expect("template");
        let n = h.slide_count();
        h.add_slide(1);
        assert_eq!(h.slide_count(), n + 1);
        let saved = h.save("deck.pptx".into()).expect("save pptx");
        let h2 = DeckEditHandle::open("deck.pptx".into(), saved.bytes, None).expect("reopen");
        assert_eq!(h2.slide_count(), n + 1);
        assert!(h.undo());
        assert_eq!(h.slide_count(), n);
    }

    #[test]
    fn pdf_edit_pages_and_undo() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/corpus/letter.pdf"
        ))
        .expect("fixture");
        let h = PdfEditHandle::open("letter.pdf".into(), bytes, None).expect("open pdf");
        let n = h.page_count();
        assert!(n >= 1);
        h.duplicate_pages(vec![0]).expect("duplicate");
        assert_eq!(h.page_count(), n + 1);
        assert!(h.dirty());
        assert!(h.undo());
        assert_eq!(h.page_count(), n);
        let saved = h.save("letter.pdf".into()).expect("save pdf");
        assert!(saved.bytes.starts_with(b"%PDF"));
    }

    #[test]
    fn wrong_family_is_an_error() {
        let h = WordEditHandle::template("blank".into());
        let saved = h.save("note.docx".into()).expect("save");
        assert!(SheetEditHandle::open("note.docx".into(), saved.bytes, None).is_err());
    }

    fn sheet() -> Arc<SheetEditHandle> {
        SheetEditHandle::open("a.csv".into(), b"Item,1\nB,2\n".to_vec(), None).unwrap()
    }

    #[test]
    fn sheet_steps_are_in_the_history() {
        let h = sheet();
        let names = h.sheet_names();
        h.add_sheet();
        assert!(h.version() > 0 && h.dirty() && h.can_undo());
        assert_eq!((h.sheet_names().len(), h.current_sheet()), (2, 1));
        assert!(h.rename_sheet(1, "Two".into()) && h.delete_sheet(1));
        assert!(h.undo() && h.undo() && h.undo() && !h.can_undo());
        assert_eq!(h.sheet_names(), names);
        // What cannot be done is no step.
        let v = h.version();
        assert!(!h.delete_sheet(0) && !h.rename_sheet(0, "a/b".into()) && !h.delete_sheet(9));
        h.move_sheet(0, 5);
        h.duplicate_sheet(7);
        assert_eq!((h.version(), h.can_undo()), (v, false));
    }

    #[test]
    fn undo_goes_back_to_the_sheet_that_changed() {
        let h = sheet();
        h.duplicate_sheet(0);
        h.go_sheet(0);
        h.enter("Changed".into());
        h.move_sheet(0, 1);
        assert_eq!(h.shown(0, 0), "Changed");
        assert!(h.undo() && h.undo());
        h.go_sheet(0);
        assert_eq!(h.shown(0, 0), "Item");
        // A change in a sheet that is deleted after it.
        h.go_sheet(1);
        h.enter("In the copy".into());
        assert!(h.delete_sheet(1));
        assert!(h.undo() && h.undo());
        h.go_sheet(1);
        assert_eq!(h.shown(0, 0), "Item");
    }

    #[test]
    fn a_look_is_the_same_for_all_selected_cells() {
        let h = sheet();
        h.toggle_bold();
        h.select(0, 0, 0, 1);
        let bold = |c: u32| lock(&h.inner).edit.sheet().fmt_of(0, c).bold;
        assert_eq!((bold(0), bold(1)), (true, false));
        h.toggle_bold();
        assert_eq!((bold(0), bold(1)), (false, false));
        h.toggle_bold();
        assert_eq!((bold(0), bold(1)), (true, true));
    }

    #[test]
    fn places_count_as_kotlin_and_swift_count() {
        let h = WordEditHandle::open("a.txt".into(), "नमस्ते 😀 é word".as_bytes().to_vec(), None).unwrap();
        let hit = h.find("word".into(), true, true);
        let at = "नमस्ते 😀 é ".encode_utf16().count() as i32;
        assert_eq!((hit[0].off, hit[1].off), (at, at + 4));
        h.select(hit[0], hit[1]);
        assert_eq!(h.selected_text(), "word");
        assert_eq!(h.selection(), hit);
        h.insert_text("x".into());
        assert_eq!(h.para_text(0), "नमस्ते 😀 é x");
        let back = h.step(EditPos { off: at, ..hit[0] }, false, false);
        assert_eq!(back.off, at - 1);
    }

    #[test]
    fn a_wrong_password_and_a_lost_password_are_said() {
        let h = WordEditHandle::open("a.txt".into(), b"Text".to_vec(), None).unwrap();
        let plain = h.save("a.docx".into()).unwrap();
        assert!(!plain.drops_password);
        let locked = documents_core::office_crypto::encrypt(&plain.bytes, "pass").unwrap();
        let open = |p: Option<&str>| WordEditHandle::open("a.docx".into(), locked.clone(), p.map(Into::into));
        assert!(matches!(open(None), Err(CoreError::PasswordRequired { .. })));
        assert!(matches!(open(Some("no")), Err(CoreError::WrongPassword { .. })));
        let h = open(Some("pass")).unwrap();
        assert!(!h.save("a.docx".into()).unwrap().drops_password);
        assert!(h.save("a.rtf".into()).unwrap().drops_password);
    }
}
