//! Kotlin-facing API (generated with UniFFI). Thin wrappers only: all logic lives in `documents-core`.

// No unwrap() or expect() outside the tests: a hostile file must give an error, not a panic. CI runs clippy with
// these lints (see .github/workflows/ci.yml).
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use documents_core as core;
use std::sync::{Arc, Mutex};

uniffi::setup_scaffolding!();

mod chart_art;
mod core_more;
pub use core_more::*;
mod edit;
pub use edit::*;
mod doc;
mod doc_more;
mod doc_around;
mod doc_asian;
mod doc_fields;
mod doc_heads;
mod doc_place;
mod legacy;
mod metafile;
pub use legacy::*;
mod logic;
pub use logic::*;
mod office_logic;
pub use office_logic::*;
mod office_more;
pub use office_more::*;
mod docs;
mod pdf_more;
mod macros;
mod protect;
mod save;
mod scan;
mod number_format;
mod sheet_analysis;
pub use sheet_analysis::*;
mod sheet_over;
mod sheet_tools;
pub use sheet_tools::*;
mod slides;
mod pdf_letters;
mod slides_deck;
mod slides_shapes;
pub use slides_shapes::*;
mod slides_style;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod kept_tests;
pub use scan::*;
pub use doc::*;
pub use doc_more::*;
pub use docs::*;
pub use slides::*;
pub use slides_style::*;

/// An evaluated cell value.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum CellValue {
    Number { value: f64 },
    Text { value: String },
    Bool { value: bool },
    Error { code: String },
}

impl From<core::Value> for CellValue {
    fn from(v: core::Value) -> Self {
        match v {
            core::Value::Number(value) => CellValue::Number { value },
            core::Value::Text(value) => CellValue::Text { value },
            core::Value::Bool(value) => CellValue::Bool { value },
            core::Value::Error(code) => CellValue::Error { code },
        }
    }
}

/// One non-empty cell, used for bulk loading.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CellEntry {
    pub row: u32,
    pub col: u32,
    pub raw: String,
}

/// Cell appearance. `num`: 0 General, 1 "0.00", 2 percent, 3 "#,##0", 4 "#,##0.00", 5 date, 6 rupee, 7 dollar, 8 time,
/// 9 date+time, 10 fraction, 11 scientific, 12 text, 13 "0.00%", 14 accounting dollars, 15 red negatives, 16 custom
/// (the format text is `num_fmt`); `align`: 0 auto, 1 left, 2 centre, 3 right; `valign`: 0 auto, 1 top, 2 centre, 3 bottom;
/// `fill`/`color`/border colours: ARGB as a signed int (0 = none/automatic); `rotation`: degrees -90..=90, or 255 for
/// vertical text; `unlocked` cells stay editable on a protected sheet; border styles: 0 none, 1 thin, 2 medium,
/// 3 thick, 4 double, 5 dashed, 6 dotted, 7 hair.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Default)]
pub struct CellFormat {
    pub bold: bool,
    pub italic: bool,
    pub align: i32,
    pub num: i32,
    pub fill: i32,
    pub underline: bool,
    /// Text colour, ARGB as a signed int (0 = automatic).
    pub color: i32,
    pub valign: i32,
    pub wrap: bool,
    pub shrink: bool,
    pub rotation: i32,
    pub unlocked: bool,
    pub border_left_style: i32,
    pub border_left_color: i32,
    pub border_right_style: i32,
    pub border_right_color: i32,
    pub border_top_style: i32,
    pub border_top_color: i32,
    pub border_bottom_style: i32,
    pub border_bottom_color: i32,
    /// Custom number-format text (used when `num` is 16); empty for the built-in codes.
    pub num_fmt: String,
    /// Font size in half points (0 = the workbook's default size).
    pub size: i32,
    /// The whole look that the file gives the cell, by its number; 0 = no more than this record says. Copy it with the format.
    #[uniffi(default = 0)]
    pub look: i32,
}

impl From<core::CellFmt> for CellFormat {
    fn from(f: core::CellFmt) -> Self {
        let b = |i: usize| (f.border[i].style as i32, f.border[i].color as i32);
        let (ls, lc) = b(0); let (rs, rc) = b(1); let (ts, tc) = b(2); let (bs, bc) = b(3);
        CellFormat {
            bold: f.bold, italic: f.italic, align: f.align as i32, num: f.num as i32, fill: f.fill as i32,
            underline: f.underline, color: f.color as i32, valign: f.valign as i32, wrap: f.wrap, shrink: f.shrink,
            rotation: f.rotation as i32, unlocked: f.unlocked,
            border_left_style: ls, border_left_color: lc, border_right_style: rs, border_right_color: rc,
            border_top_style: ts, border_top_color: tc, border_bottom_style: bs, border_bottom_color: bc,
            num_fmt: String::new(),
            size: f.size as i32,
            look: f.look as i32,
        }
    }
}

impl From<CellFormat> for core::CellFmt {
    fn from(f: CellFormat) -> Self {
        let b = |style: i32, color: i32| core::Border { style: style.clamp(0, 7) as u8, color: color as u32 };
        core::CellFmt {
            bold: f.bold, italic: f.italic, align: f.align.clamp(0, 3) as u8, num: f.num.clamp(0, 16) as u8,
            fill: f.fill as u32, underline: f.underline, color: f.color as u32, valign: f.valign.clamp(0, 3) as u8,
            wrap: f.wrap, shrink: f.shrink,
            rotation: if f.rotation == 255 { 255 } else { f.rotation.clamp(-90, 90) as i16 },
            unlocked: f.unlocked,
            border: [b(f.border_left_style, f.border_left_color), b(f.border_right_style, f.border_right_color),
                     b(f.border_top_style, f.border_top_color), b(f.border_bottom_style, f.border_bottom_color)],
            size: f.size.clamp(0, 818) as u16,
            look: f.look.max(0) as u32,
        }
    }
}

/// A cell with a non-default format.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FormatEntry {
    pub row: u32,
    pub col: u32,
    pub format: CellFormat,
}

/// What the conditional formats give one cell, on top of its own format. 0 and false: nothing.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CondLookRec {
    pub row: u32,
    pub col: u32,
    pub fill: u32,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// A data bar from `bar_from` to `bar_to`, as parts of the width; `bar_color` 0: none.
    pub bar_from: f32,
    pub bar_to: f32,
    pub bar_color: u32,
    /// The icon set (0 arrows, 1 circles, 2 flags) and which of its three icons, from the lowest; `icon` -1: none.
    pub icon_set: u8,
    pub icon: i32,
    /// Only the bar or the icon shows, not the value.
    pub alone: bool,
}

/// The format of the rows (or columns) `first` to `last`, counted from 0.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct BandRec {
    pub rows: bool,
    pub first: u32,
    pub last: u32,
    pub format: CellFormat,
}

/// The content of a name as the workbook keeps it. A new content is a place, also without "$"; one of the file can be a distance.
fn typed_name(old: &[(String, String)], name: String, formula: String) -> String {
    if old.iter().any(|(n, f)| n.eq_ignore_ascii_case(&name) && *f == formula) { formula } else { core::refs::fixed(&formula) }
}

/// An AutoFilter: header row, columns, and the shown texts allowed in each filtered column ("" allows empty cells).
#[derive(uniffi::Record)]
pub struct FilterRec {
    pub row: u32,
    pub c1: u32,
    pub c2: u32,
    pub cols: Vec<FilterColumn>,
    /// Filter-by-colour columns (see `FilterColorColumn`).
    pub color_cols: Vec<FilterColorColumn>,
    /// Columns with another kind of filter: dates, conditions, the highest values. A filter that is set keeps the ones it names.
    #[uniffi(default = [])]
    pub other_cols: Vec<u32>,
}

/// One filter-by-colour column: rows show when the cell's fill (or font colour, when `font`) is `color` (ARGB).
#[derive(uniffi::Record)]
pub struct FilterColorColumn {
    pub col: u32,
    pub color: u32,
    pub font: bool,
}

#[derive(uniffi::Record)]
pub struct FilterColumn {
    pub col: u32,
    pub values: Vec<String>,
}

/// A conditional format (see core::CondRule): kind 0 cell-value (op 0 >, 1 <, 2 >=, 3 <=, 4 =, 5 <>, 6 between,
/// 7 not between, 8 contains, 9 blank, 10 not blank), 1 data bar (fill = bar colour, v1/v2 = min/max or blank),
/// 2 colour scale (fill = low, color2 = mid, color3 = high, v1 = mid percentile or blank for 2-colour),
/// 3 icon set (op = set id 0 arrows, 1 circles, 2 flags; v1 = comma thresholds or blank),
/// 4 top/bottom (op 0 top, 1 bottom, 2 above average, 3 below average; v1 = count, v2 = "%" for percent),
/// 5 formula and 6 other tests (see the core): show them as rules that stay, and give them back as they are.
/// fill/color/color2/color3 are ARGB (0 = unchanged/none).
#[derive(uniffi::Record)]
pub struct CondRec {
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub op: u8,
    pub v1: String,
    pub v2: String,
    pub fill: u32,
    pub color: u32,
    pub bold: bool,
    pub kind: u8,
    pub color2: u32,
    pub color3: u32,
}

/// Data validation (see core::Validation): kind 0 list, 1 whole number, 2 decimal, 3 text length, 4 date, 5 time, 6 formula, 7 only a hint.
#[derive(uniffi::Record)]
pub struct ValidationRec {
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub kind: u8,
    pub op: u8,
    pub v1: String,
    pub v2: String,
    pub items: Vec<String>,
    pub allow_blank: bool,
    pub error_title: String,
    pub error: String,
}

/// A column width that is not the default, in characters.
#[derive(uniffi::Record)]
pub struct ColWidth {
    pub col: u32,
    pub width: f32,
}

/// A sparkline drawn in cell (r, c) over r1..=r2 x c1..=c2. Kind: 0 line, 1 column, 2 win/loss; color ARGB (0 = theme blue).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SparklineRec {
    pub r: u32,
    pub c: u32,
    pub kind: u8,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub color: u32,
    pub markers: bool,
}

/// A picture over the grid (a logo and the like): top-left at cell (row, col) plus dx/dy; lengths in EMU (914400 to the inch).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SheetPicRec {
    pub row: u32,
    pub col: u32,
    pub dx: i64,
    pub dy: i64,
    pub cx: i64,
    pub cy: i64,
    pub data: Vec<u8>,
    pub ext: String,
}

/// A cell note (comment) on a sheet. (The PDF `CommentRec` is a different record.)
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SheetCommentRec {
    pub row: u32,
    pub col: u32,
    pub text: String,
}

/// A row height that is not the default, in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct RowHeightRec {
    pub row: u32,
    pub height: f32,
}

/// A group/outline level (1..=7) for one row or column (`index`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct OutlineEntryRec {
    pub index: u32,
    pub level: u8,
}

/// A workbook name: `name` stands for the formula text `formula` ("Sheet1!$A$1:$A$9", "=0.18").
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct NameRec {
    pub name: String,
    pub formula: String,
}

/// A chart over a cell range. `kind`: 0 column, 1 line, 2 pie, 3 bar, 4 area, 5 doughnut.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ChartInfo {
    pub kind: i32,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub header: bool,
    pub title: String,
}

impl From<core::ChartSpec> for ChartInfo {
    fn from(c: core::ChartSpec) -> Self {
        ChartInfo { kind: c.kind as i32, r1: c.r1, c1: c.c1, r2: c.r2, c2: c.c2, header: c.header, title: c.title }
    }
}

impl From<ChartInfo> for core::ChartSpec {
    fn from(c: ChartInfo) -> Self {
        core::ChartSpec { kind: c.kind.clamp(0, 5) as u8, r1: c.r1.min(c.r2), c1: c.c1.min(c.c2), r2: c.r1.max(c.r2), c2: c.c1.max(c.c2), header: c.header, title: c.title, ..Default::default() }
    }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SeriesData {
    pub name: String,
    pub values: Vec<f64>,
}

/// What a chart draws: category labels and one or more named series.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ChartContent {
    pub categories: Vec<String>,
    pub series: Vec<SeriesData>,
}

/// Failure of a call into the core, by kind, so the app can show a message in the user's language for each kind.
/// Flat on the Kotlin side: each variant is a subclass of `CoreException` that carries the English detail as its
/// message, so the message does not clash with `Throwable.message`. Code that catches `CoreException` still catches all.
#[derive(uniffi::Error, Debug)]
#[uniffi(flat_error)]
pub enum CoreError {
    /// Anything that has no kind of its own: a bad argument, a page out of range, a value the user typed.
    Invalid { message: String },
    /// The file is encrypted and needs a password (or Voffice cannot open this kind of protected file yet).
    PasswordRequired { message: String },
    /// The password does not open the file.
    WrongPassword { message: String },
    /// The file is damaged, cut short or not well formed.
    Corrupt { message: String },
    /// The file uses a feature or version that Voffice does not support.
    Unsupported { message: String },
    /// The file, or a part inside it, is above a size limit.
    TooLarge { message: String },
    /// The file is not of the type that was asked for.
    WrongFormat { message: String },
}

impl CoreError {
    /// The error for a message from the core, with the kind that `documents_core::error::kind_of` gives it.
    pub fn new(message: String) -> CoreError {
        use core::error::ErrorKind as K;
        match core::error::kind_of(&message) {
            K::PasswordRequired => CoreError::PasswordRequired { message },
            K::WrongPassword => CoreError::WrongPassword { message },
            K::Corrupt => CoreError::Corrupt { message },
            K::Unsupported => CoreError::Unsupported { message },
            K::TooLarge => CoreError::TooLarge { message },
            K::WrongFormat => CoreError::WrongFormat { message },
            K::Other => CoreError::Invalid { message },
        }
    }

    pub fn message(&self) -> &str {
        match self {
            CoreError::Invalid { message }
            | CoreError::PasswordRequired { message }
            | CoreError::WrongPassword { message }
            | CoreError::Corrupt { message }
            | CoreError::Unsupported { message }
            | CoreError::TooLarge { message }
            | CoreError::WrongFormat { message } => message,
        }
    }
}

impl From<core::file::Problem> for CoreError {
    fn from(p: core::file::Problem) -> Self {
        let message = p.to_string();
        match p {
            core::file::Problem::PasswordNeeded => CoreError::PasswordRequired { message },
            core::file::Problem::WrongPassword => CoreError::WrongPassword { message },
            core::file::Problem::Message(m) => CoreError::new(m),
        }
    }
}

impl From<String> for CoreError {
    fn from(message: String) -> CoreError {
        CoreError::new(message)
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CoreError {}

/// A spreadsheet with formula evaluation. Thread-safe (calls are serialised).
#[derive(uniffi::Object)]
pub struct SheetEngine {
    inner: Mutex<core::Sheet>,
}

impl SheetEngine {

    pub(crate) fn of(sheet: core::Sheet) -> SheetEngine {
        SheetEngine { inner: Mutex::new(sheet) }
    }

    pub(crate) fn copy(&self) -> core::Sheet {
        self.with(|s| s.clone())
    }

    fn with<R>(&self, f: impl FnOnce(&mut core::Sheet) -> R) -> R {
        // A poisoned lock only means an earlier call panicked; the data is still usable.
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
}

#[uniffi::export]
impl SheetEngine {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(core::Sheet::new()) })
    }

    /// Replaces the whole sheet with `cells`.
    pub fn load(&self, cells: Vec<CellEntry>) {
        self.with(|s| {
            *s = core::Sheet::new();
            for c in cells {
                s.set(c.row, c.col, &c.raw);
            }
        })
    }

    /// The sheet without its cells and formats, for an app that keeps those in a model of its own: `start_from` gives a new
    /// engine all that the app cannot say (print setup, shapes, Excel Tables, links, the zoom, the calculation settings).
    pub fn base(&self) -> Arc<SheetEngine> {
        Arc::new(SheetEngine { inner: Mutex::new(self.with(|s| s.base())) })
    }

    /// Call it after `load` and `set_name` and before the other setters, which compare with what the base has.
    pub fn start_from(&self, base: Arc<SheetEngine>) {
        let b = base.with(|b| b.clone());
        self.with(|s| s.start_from(&b))
    }

    /// For a new sheet: what it shares with the first sheet (or its base) of the workbook.
    pub fn join_book(&self, first: Arc<SheetEngine>) {
        let f = first.with(|b| b.clone());
        self.with(|s| s.join_book(&f))
    }

    /// The base for a copy of the sheet.
    pub fn base_of_copy(&self, name: String) -> Arc<SheetEngine> {
        Arc::new(SheetEngine { inner: Mutex::new(self.with(|s| s.base_of_copy(&name))) })
    }

    /// The base after the sheet `old_name` got the name `new_name`.
    pub fn base_after_rename(&self, old_name: String, new_name: String) -> Arc<SheetEngine> {
        let mut b = self.with(|s| s.clone());
        b.follow_rename(&old_name, &new_name);
        Arc::new(SheetEngine { inner: Mutex::new(b) })
    }

    /// The base after the app put rows in another order: row `to[i]` has what row `from_rows[i]` had (-1: nothing) in the
    /// columns `c1` to `c2`.
    pub fn base_after_rows(&self, from_rows: Vec<i64>, to: Vec<i64>, c1: u32, c2: u32) -> Arc<SheetEngine> {
        let mut b = self.with(|s| s.clone());
        b.rows_went(&from_rows, &to, c1, c2);
        Arc::new(SheetEngine { inner: Mutex::new(b) })
    }

    /// The formats of whole rows and columns. A cell without a format of its own has that of its row, else of its column.
    pub fn bands(&self) -> Vec<BandRec> {
        self.with(|s| {
            [true, false]
                .into_iter()
                .flat_map(|rows| {
                    s.bands.list(rows).map(move |(first, last, f, text)| {
                        let mut format: CellFormat = f.into();
                        format.num_fmt = text.cloned().unwrap_or_default();
                        BandRec { rows, first, last, format }
                    })
                })
                .collect()
        })
    }

    /// The width (characters) of columns and the height (points) of rows without a size of their own; none: the usual ones.
    pub fn usual_col(&self) -> Option<f32> { self.with(|s| s.usual_col) }
    pub fn usual_row(&self) -> Option<f32> { self.with(|s| s.usual_row) }

    /// The sheet that shows when the file opens.
    pub fn active(&self) -> bool { self.with(|s| s.active) }
    pub fn set_active(&self, active: bool) { self.with(|s| s.active = active) }

    /// Cells with the number 0 show nothing. Column A is at the right side.
    pub fn hide_zeros(&self) -> bool { self.with(|s| s.hide_zeros) }
    pub fn right_to_left(&self) -> bool { self.with(|s| s.right_to_left) }

    pub fn set(&self, row: u32, col: u32, raw: String) {
        self.with(|s| s.set(row, col, &raw))
    }

    pub fn raw(&self, row: u32, col: u32) -> String {
        self.with(|s| s.raw(row, col))
    }

    pub fn value(&self, row: u32, col: u32) -> CellValue {
        self.with(|s| s.deep(|s| s.value(row, col)).into())
    }

    /// Text as shown with the General number format.
    pub fn display(&self, row: u32, col: u32) -> String {
        self.with(|s| s.deep(|s| s.display(row, col)))
    }

    pub fn rows(&self) -> u32 {
        self.with(|s| s.rows())
    }

    pub fn cols(&self) -> u32 {
        self.with(|s| s.cols())
    }

    pub fn entries(&self) -> Vec<CellEntry> {
        self.with(|s| s.entries().into_iter().map(|(row, col, raw)| CellEntry { row, col, raw }).collect())
    }

    pub fn insert_row(&self, at: u32) {
        self.with(|s| s.insert_row(at))
    }

    pub fn delete_row(&self, at: u32) {
        self.with(|s| s.delete_row(at))
    }

    pub fn insert_col(&self, at: u32) {
        self.with(|s| s.insert_col(at))
    }

    pub fn delete_col(&self, at: u32) {
        self.with(|s| s.delete_col(at))
    }

    pub fn sort_by(&self, col: u32, ascending: bool, header: bool) {
        self.with(|s| {
            s.deep(|s| warm_sheet(s, col));
            s.sort_by(col, ascending, header)
        })
    }

    pub fn name(&self) -> String {
        self.with(|s| s.name.clone())
    }

    pub fn set_name(&self, name: String) {
        self.with(|s| s.name = name)
    }

    /// Text as shown in the grid (the cell's number format applied).
    pub fn shown(&self, row: u32, col: u32) -> String {
        self.with(|s| s.deep(|s| s.shown(row, col)))
    }

    pub fn format_at(&self, row: u32, col: u32) -> CellFormat {
        self.with(|s| {
            let mut f: CellFormat = s.fmt_of(row, col).into();
            f.num_fmt = s.num_text(row, col).cloned().unwrap_or_default();
            f
        })
    }

    pub fn set_format(&self, row: u32, col: u32, format: CellFormat) {
        self.with(|s| {
            if format.num_fmt.is_empty() { s.num_fmt_text.remove(&(row, col)); }
            else { s.num_fmt_text.insert((row, col), format.num_fmt.clone()); }
            s.set_fmt(row, col, format.into())
        })
    }

    pub fn formats(&self) -> Vec<FormatEntry> {
        self.with(|s| {
            let mut out: Vec<FormatEntry> = s.fmt_entries().into_iter().map(|(row, col, f)| {
                let mut format: CellFormat = f.into();
                format.num_fmt = s.num_text(row, col).cloned().unwrap_or_default();
                FormatEntry { row, col, format }
            }).collect();
            // A custom-format text whose format is otherwise plain still has to travel.
            for (&(row, col), text) in &s.num_fmt_text {
                if !out.iter().any(|e| e.row == row && e.col == col) {
                    out.push(FormatEntry { row, col, format: CellFormat { num_fmt: text.clone(), ..Default::default() } });
                }
            }
            out.sort_by_key(|e| (e.row, e.col));
            out
        })
    }

    /// Columns whose width is not the default, in characters.
    pub fn col_widths(&self) -> Vec<ColWidth> {
        self.with(|s| s.col_width_entries().into_iter().map(|(col, width)| ColWidth { col, width }).collect())
    }

    /// Sets a column's width in characters; 0 or less goes back to the default width.
    pub fn set_col_width(&self, col: u32, width: f32) {
        self.with(|s| s.set_col_width(col, if width > 0.0 { Some(width) } else { None }))
    }

    /// The sheet's AutoFilter, if any.
    pub fn filter(&self) -> Option<FilterRec> {
        self.with(|s| s.filter.as_ref().map(|f| FilterRec { row: f.row, c1: f.c1, c2: f.c2,
            cols: f.cols.iter().map(|(c, v)| FilterColumn { col: *c, values: v.clone() }).collect(),
            color_cols: f.color_cols.iter().map(|&(col, color, font)| FilterColorColumn { col, color, font }).collect(),
            other_cols: f.more.iter().map(|m| m.0).collect() }))
    }

    pub fn set_filter(&self, filter: Option<FilterRec>) {
        self.with(|s| {
            let old = s.filter.take();
            s.filter = filter.map(|f| {
                let mut new = core::AutoFilter {
                    row: f.row,
                    c1: f.c1.min(f.c2),
                    c2: f.c1.max(f.c2),
                    cols: f.cols.into_iter().map(|c| (c.col, c.values)).collect(),
                    color_cols: f.color_cols.into_iter().map(|c| (c.col, c.color, c.font)).collect(),
                    ..Default::default()
                };
                // The same area keeps what this record does not say.
                if let Some(o) = old.filter(|o| (o.row, o.c1, o.c2) == (new.row, new.c1, new.c2)) {
                    (new.last, new.no_button) = (o.last, o.no_button);
                    new.more = o.more.into_iter().filter(|m| f.other_cols.contains(&m.0) && !new.cols.iter().any(|c| c.0 == m.0)).collect();
                    new.grow(s);
                }
                new
            });
        })
    }

    /// Conditional formats, first match wins.
    pub fn cond(&self) -> Vec<CondRec> {
        self.with(|s| s.cond.iter().map(|c| CondRec { r1: c.r1, c1: c.c1, r2: c.r2, c2: c.c2, op: c.op, v1: c.v1.clone(), v2: c.v2.clone(), fill: c.fill, color: c.color, bold: c.bold, kind: c.kind, color2: c.color2, color3: c.color3 }).collect())
    }

    pub fn set_cond(&self, rules: Vec<CondRec>) {
        self.with(|s| {
            // A rule that is still the same keeps what the file says about it.
            let old = std::mem::take(&mut s.cond);
            s.cond = rules
                .into_iter()
                .filter(|c| c.kind != 0 || c.op <= 10)
                .map(|c| core::CondRule { own: old.iter().find(|o| (o.kind, o.op, o.fill, o.color, o.bold, &o.v1, &o.v2) == (c.kind, c.op, c.fill, c.color, c.bold, &c.v1, &c.v2)).map(|o| o.own.clone()).unwrap_or_default(), r1: c.r1.min(c.r2), c1: c.c1.min(c.c2), r2: c.r1.max(c.r2), c2: c.c1.max(c.c2), op: c.op, v1: c.v1, v2: c.v2, fill: c.fill, color: c.color, bold: c.bold, kind: c.kind, color2: c.color2, color3: c.color3 })
                .collect()
        })
    }

    pub fn validations(&self) -> Vec<ValidationRec> {
        self.with(|s| {
            s.validations
                .iter()
                .map(|v| ValidationRec { r1: v.r1, c1: v.c1, r2: v.r2, c2: v.c2, kind: v.kind, op: v.op, v1: v.v1.clone(), v2: v.v2.clone(), items: v.items.clone(), allow_blank: v.allow_blank, error_title: v.error_title.clone(), error: v.error.clone() })
                .collect()
        })
    }

    pub fn set_validations(&self, list: Vec<ValidationRec>) {
        self.with(|s| {
            let old = std::mem::take(&mut s.validations);
            s.validations = list
                .into_iter()
                .filter(|v| v.kind <= 7 && v.op <= 7)
                .map(|v| core::Validation { own: old.iter().find(|o| (o.kind, o.op, &o.v1, &o.v2, &o.items, &o.error) == (v.kind, v.op, &v.v1, &v.v2, &v.items, &v.error)).map(|o| o.own.clone()).unwrap_or_default(), r1: v.r1.min(v.r2), c1: v.c1.min(v.c2), r2: v.r1.max(v.r2), c2: v.c1.max(v.c2), kind: v.kind, op: v.op, v1: v.v1, v2: v.v2, items: v.items, allow_blank: v.allow_blank, error_title: v.error_title, error: v.error })
                .collect()
        })
    }

    /// Frozen rows and columns as [rows, cols].
    pub fn freeze(&self) -> Vec<u32> {
        self.with(|s| vec![s.freeze_rows, s.freeze_cols])
    }

    pub fn set_freeze(&self, rows: u32, cols: u32) {
        self.with(|s| { s.freeze_rows = rows; s.freeze_cols = cols; })
    }

    /// Merged ranges, each [r1, c1, r2, c2] (inclusive).
    pub fn merges(&self) -> Vec<Vec<u32>> {
        self.with(|s| s.merges.iter().map(|m| m.to_vec()).collect())
    }

    /// Replaces the merged ranges; entries that are not four numbers or cover a single cell are ignored.
    pub fn set_merges(&self, merges: Vec<Vec<u32>>) {
        self.with(|s| {
            s.merges = merges.iter().filter(|m| m.len() == 4).map(|m| [m[0].min(m[2]), m[1].min(m[3]), m[0].max(m[2]), m[1].max(m[3])]).filter(|m| m[0] != m[2] || m[1] != m[3]).collect();
        })
    }

    pub fn charts(&self) -> Vec<ChartInfo> {
        self.with(|s| s.charts.iter().cloned().map(ChartInfo::from).collect())
    }

    pub fn add_chart(&self, chart: ChartInfo) {
        self.with(|s| s.charts.push(chart.into()))
    }

    /// Puts these charts in place of all. One that the sheet had keeps its place, its colours and the rest of its file.
    pub fn set_charts(&self, charts: Vec<ChartInfo>) {
        self.with(|s| s.put_charts(charts.into_iter().map(Into::into).collect()))
    }

    pub fn remove_chart(&self, index: u32) {
        self.with(|s| {
            if (index as usize) < s.charts.len() {
                s.charts.remove(index as usize);
            }
        })
    }

    /// Data of chart `index`, or null when there is no such chart.
    pub fn chart_content(&self, index: u32) -> Option<ChartContent> {
        self.with(|s| {
            let spec = s.charts.get(index as usize)?.clone();
            let d = s.chart_data(&spec);
            Some(ChartContent { categories: d.categories, series: d.series.into_iter().map(|(name, values)| SeriesData { name, values }).collect() })
        })
    }

    /// Hidden sheet (left out of the tab bar).
    pub fn hidden(&self) -> bool { self.with(|s| s.hidden) }
    pub fn set_hidden(&self, hidden: bool) { self.with(|s| s.hidden = hidden) }

    /// Tab colour, ARGB as a signed int (0 = none).
    pub fn tab_color(&self) -> i32 { self.with(|s| s.tab_color as i32) }
    pub fn set_tab_color(&self, color: i32) { self.with(|s| s.tab_color = color as u32) }

    /// Protected sheet: locked cells (all but `unlocked` ones) refuse edits in the UI.
    pub fn is_protected(&self) -> bool { self.with(|s| s.protected) }
    pub fn set_protected(&self, protected: bool) { self.with(|s| s.protected = protected) }

    /// Gridlines switched off for this sheet.
    pub fn hide_gridlines(&self) -> bool { self.with(|s| s.hide_gridlines) }
    pub fn set_hide_gridlines(&self, hide: bool) { self.with(|s| s.hide_gridlines = hide) }

    /// Rows hidden by hand or by a collapsed group, sorted.
    pub fn hidden_rows(&self) -> Vec<u32> { self.with(|s| s.hidden_rows.iter().copied().collect()) }
    pub fn set_hidden_rows(&self, rows: Vec<u32>) { self.with(|s| s.hidden_rows = rows.into_iter().collect()) }

    /// Columns hidden by hand or by a collapsed group, sorted.
    pub fn hidden_cols(&self) -> Vec<u32> { self.with(|s| s.hidden_cols.iter().copied().collect()) }
    pub fn set_hidden_cols(&self, cols: Vec<u32>) { self.with(|s| s.hidden_cols = cols.into_iter().collect()) }

    /// Row heights that differ from the default, in points, by row.
    pub fn row_heights(&self) -> Vec<RowHeightRec> {
        self.with(|s| { let mut v: Vec<_> = s.row_heights.iter().map(|(&row, &height)| RowHeightRec { row, height }).collect(); v.sort_by_key(|e| e.row); v })
    }
    /// Replaces the row heights; non-positive or non-finite heights are dropped (the row goes back to the default).
    pub fn set_row_heights(&self, heights: Vec<RowHeightRec>) {
        self.with(|s| s.row_heights = heights.into_iter().filter(|h| h.height.is_finite() && h.height > 0.0).map(|h| (h.row, h.height)).collect())
    }

    /// Group/outline level per row (1..=7), by row.
    pub fn row_outline(&self) -> Vec<OutlineEntryRec> {
        self.with(|s| { let mut v: Vec<_> = s.row_outline.iter().map(|(&index, &level)| OutlineEntryRec { index, level }).collect(); v.sort_by_key(|e| e.index); v })
    }
    pub fn set_row_outline(&self, entries: Vec<OutlineEntryRec>) {
        self.with(|s| s.row_outline = entries.into_iter().filter(|e| e.level > 0).map(|e| (e.index, e.level.min(7))).collect())
    }

    /// Group/outline level per column (1..=7), by column.
    pub fn col_outline(&self) -> Vec<OutlineEntryRec> {
        self.with(|s| { let mut v: Vec<_> = s.col_outline.iter().map(|(&index, &level)| OutlineEntryRec { index, level }).collect(); v.sort_by_key(|e| e.index); v })
    }
    pub fn set_col_outline(&self, entries: Vec<OutlineEntryRec>) {
        self.with(|s| s.col_outline = entries.into_iter().filter(|e| e.level > 0).map(|e| (e.index, e.level.min(7))).collect())
    }

    /// Cell notes, by row then column.
    pub fn comments(&self) -> Vec<SheetCommentRec> {
        self.with(|s| s.comments.iter().map(|(&(row, col), text)| SheetCommentRec { row, col, text: text.clone() }).collect())
    }
    /// Replaces the cell notes; empty texts are dropped.
    pub fn set_comments(&self, comments: Vec<SheetCommentRec>) {
        self.with(|s| s.comments = comments.into_iter().filter(|c| !c.text.is_empty()).map(|c| ((c.row, c.col), c.text)).collect())
    }

    /// The values that the saving program calculated for formulas (kind 0 number, 1 text, 2 Boolean, 3 error), shown
    /// when this engine cannot calculate a formula. Setting a cell removes its saved value.
    pub fn saved_values(&self) -> Vec<crate::office_more::FormulaValueRec> {
        self.with(|s| {
            s.saved_values
                .iter()
                .map(|(&(row, col), v)| {
                    let (kind, num, text, flag) = match v {
                        core::Value::Number(n) => (0, *n, String::new(), false),
                        core::Value::Text(t) => (1, 0.0, t.clone(), false),
                        core::Value::Bool(b) => (2, 0.0, String::new(), *b),
                        core::Value::Error(e) => (3, 0.0, e.clone(), false),
                    };
                    crate::office_more::FormulaValueRec { row: row as i32, col: col as i32, kind, num, text, flag }
                })
                .collect()
        })
    }
    /// Replaces the saved formula values; entries for cells that hold no formula are dropped.
    pub fn set_saved_values(&self, values: Vec<crate::office_more::FormulaValueRec>) {
        self.with(|s| {
            s.saved_values.clear();
            for v in values {
                if v.row < 0 || v.col < 0 || !s.raw(v.row as u32, v.col as u32).starts_with('=') {
                    continue;
                }
                let value = match v.kind {
                    0 => core::Value::Number(v.num),
                    1 => core::Value::Text(v.text),
                    2 => core::Value::Bool(v.flag),
                    _ => core::Value::Error(v.text),
                };
                s.saved_values.insert((v.row as u32, v.col as u32), value);
            }
            s.forget_values();
        })
    }

    /// Sparklines drawn in cells.
    pub fn sparklines(&self) -> Vec<SparklineRec> {
        self.with(|s| s.sparklines.iter().map(|sp| SparklineRec { r: sp.r, c: sp.c, kind: sp.kind, r1: sp.r1, c1: sp.c1, r2: sp.r2, c2: sp.c2, color: sp.color, markers: sp.markers }).collect())
    }
    pub fn set_sparklines(&self, list: Vec<SparklineRec>) {
        self.with(|s| s.sparklines = list.into_iter().map(|sp| core::Sparkline {
            r: sp.r, c: sp.c, kind: sp.kind.min(2), r1: sp.r1.min(sp.r2), c1: sp.c1.min(sp.c2),
            r2: sp.r1.max(sp.r2), c2: sp.c1.max(sp.c2), color: sp.color, markers: sp.markers }).collect())
    }

    /// Pictures over the grid.
    pub fn pictures(&self) -> Vec<SheetPicRec> {
        self.with(|s| s.pictures.iter().map(|p| SheetPicRec { row: p.row, col: p.col, dx: p.dx, dy: p.dy, cx: p.cx, cy: p.cy, data: p.data.clone(), ext: p.ext.clone() }).collect())
    }
    /// Replaces the pictures; one with no size or no bytes is dropped.
    pub fn set_pictures(&self, list: Vec<SheetPicRec>) {
        self.with(|s| {
            // A picture of the file that is still there keeps what the file says about it.
            let mut old = std::mem::take(&mut s.pictures);
            s.pictures = list
                .into_iter()
                .filter(|p| p.cx > 0 && p.cy > 0 && !p.data.is_empty())
                .map(|p| {
                    let file = old.iter().position(|o| o.file.is_some() && o.data == p.data).and_then(|k| old.remove(k).file);
                    core::SheetPic { row: p.row, col: p.col, dx: p.dx.max(0), dy: p.dy.max(0), cx: p.cx, cy: p.cy, data: p.data, ext: p.ext, file }
                })
                .collect();
        })
    }

    /// The workbook names this sheet evaluates with (the same list on every sheet of a workbook).
    pub fn names(&self) -> Vec<NameRec> {
        self.with(|s| s.names.iter().map(|(name, formula)| NameRec { name: name.clone(), formula: formula.clone() }).collect())
    }
    pub fn set_names(&self, names: Vec<NameRec>) {
        self.with(|s| {
            let list = names.into_iter().map(|n| (n.name.clone(), typed_name(&s.names, n.name, n.formula))).collect();
            s.names = std::sync::Arc::new(list)
        })
    }

    /// CSV text of the displayed values.
    pub fn to_csv(&self) -> String {
        self.with(|s| core::csv::write(s))
    }
}

/// The sheets of one file, evaluated together (formulas may read other sheets: "Sales!B2"). The app's sheet editor keeps its own
/// editable cells and sends each change here; a desktop app can keep its cells here alone. Thread-safe (calls are serialised).
/// Evaluates every cell of column `col`, so a sort that follows reads its keys from the memo.
fn warm_sheet(s: &mut core::Sheet, col: u32) {
    for r in 0..s.rows() {
        s.value(r, col);
    }
}

#[derive(uniffi::Object)]
pub struct BookEngine {
    inner: Mutex<core::Book>,
}

impl BookEngine {
    fn with<R>(&self, f: impl FnOnce(&mut core::Book) -> R) -> R {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
}

/// Appends `v` to `out`: tag 0 number (f64), 1 text, 2 boolean (u8), 3 error code; texts are a u32 byte length and UTF-8. All
/// numbers little-endian.
fn pack_value(out: &mut Vec<u8>, v: &core::Value) {
    fn text(out: &mut Vec<u8>, t: &str) {
        out.extend_from_slice(&(t.len() as u32).to_le_bytes());
        out.extend_from_slice(t.as_bytes());
    }
    match v {
        core::Value::Number(n) => { out.push(0); out.extend_from_slice(&n.to_le_bytes()); }
        core::Value::Text(t) => { out.push(1); text(out, t); }
        core::Value::Bool(b) => { out.push(2); out.push(*b as u8); }
        core::Value::Error(e) => { out.push(3); text(out, e); }
    }
}

#[uniffi::export]
impl BookEngine {
    /// A new book. `standalone`: a sheet that belongs to no file (its references to other sheets are #REF!).
    #[uniffi::constructor]
    pub fn new(standalone: bool) -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(core::Book::new(standalone)) })
    }

    /// Replaces the sheets with empty ones called `names`.
    pub fn reset(&self, names: Vec<String>) {
        self.with(|b| b.reset(&names))
    }

    /// Renames the sheets in order.
    pub fn rename(&self, names: Vec<String>) {
        self.with(|b| b.rename(&names))
    }

    /// Sets the workbook names (named ranges, constants, LAMBDAs): `names[k]` stands for the formula text `formulas[k]`
    /// ("Sheet1!$A$1:$A$9", "=0.18").
    pub fn set_names(&self, names: Vec<String>, formulas: Vec<String>) {
        self.with(|b| {
            let list = names.into_iter().zip(formulas).map(|(n, f)| (n.clone(), typed_name(b.names(), n, f))).collect();
            b.set_names(list)
        })
    }

    pub fn sheet_count(&self) -> u32 {
        self.with(|b| b.sheets.len() as u32)
    }

    /// Puts a copy of `sheet` (cells, formats and everything else) in slot `index`.
    pub fn put_sheet(&self, index: u32, sheet: Arc<SheetEngine>) {
        let copy = sheet.with(|s| s.clone());
        self.with(|b| b.put(index as usize, copy))
    }

    /// A copy of sheet `index` as a separate engine (empty when there is no such sheet).
    pub fn sheet(&self, index: u32) -> Arc<SheetEngine> {
        let s = self.with(|b| b.sheets.get(index as usize).cloned().unwrap_or_default());
        Arc::new(SheetEngine { inner: Mutex::new(s) })
    }

    /// Sets cells of sheet `index`; an empty `raw` clears the cell.
    pub fn set_cells(&self, index: u32, cells: Vec<CellEntry>) {
        self.with(|b| b.set_cells(index as usize, cells.into_iter().map(|c| (c.row, c.col, c.raw))))
    }

    pub fn raw(&self, index: u32, row: u32, col: u32) -> String {
        self.with(|b| b.sheets.get(index as usize).map(|s| s.raw(row, col)).unwrap_or_default())
    }

    /// Evaluated value of a cell.
    pub fn value(&self, index: u32, row: u32, col: u32) -> CellValue {
        self.with(|b| b.deep(|b| b.value(index as usize, row, col)).into())
    }

    /// Text as shown in the grid (the cell's number format applied).
    pub fn shown(&self, index: u32, row: u32, col: u32) -> String {
        self.with(|b| match b.deep(|b| b.value(index as usize, row, col)) {
            core::Value::Number(n) => b.sheets.get(index as usize).map(|s| s.fmt_number(row, col, n)).unwrap_or_else(|| core::numfmt::fmt_num(n, 0)),
            v => v.display(),
        })
    }

    /// Whether the rules for entries (validation) of sheet `index` take this text in a cell. A rule that only warns takes all.
    pub fn takes_entry(&self, index: u32, row: u32, col: u32, text: String) -> bool {
        self.with(|b| b.deep(|b| b.refused(index as usize, row, col, &text).is_none()))
    }

    /// The looks that the conditional formats of sheet `index` give the cells in an area; cells without one are left out. Formula
    /// rules read the other sheets too.
    pub fn cond_looks(&self, index: u32, r1: u32, c1: u32, r2: u32, c2: u32) -> Vec<CondLookRec> {
        let i = index as usize;
        self.with(|b| {
            b.deep(|b| {
                let mut looks = core::sheet_grid::CondLooks::default();
                let mut out = Vec::new();
                let Some(s) = b.sheets.get(i) else { return out };
                let areas: Vec<[u32; 4]> = s.cond.iter().map(|k| [k.r1.max(r1), k.c1.max(c1), k.r2.min(r2), k.c2.min(c2)]).filter(|a| a[0] <= a[2] && a[1] <= a[3]).collect();
                for r in areas.iter().map(|a| a[0]).min().unwrap_or(1)..=areas.iter().map(|a| a[2]).max().unwrap_or(0) {
                    for c in areas.iter().map(|a| a[1]).min().unwrap_or(1)..=areas.iter().map(|a| a[3]).max().unwrap_or(0) {
                        if !areas.iter().any(|a| (a[0]..=a[2]).contains(&r) && (a[1]..=a[3]).contains(&c)) {
                            continue;
                        }
                        let v = b.value(i, r, c);
                        let own = s.fmt_of(r, c);
                        let k = looks.look(b, i, r, c, &v, &v.display());
                        let (bar_from, bar_to, bar_color) = k.bar.unwrap_or_default();
                        let rec = CondLookRec {
                            row: r,
                            col: c,
                            fill: if k.fill != own.fill { k.fill } else { 0 },
                            color: if k.fmt.color != own.color { k.fmt.color } else { 0 },
                            bold: k.fmt.bold && !own.bold,
                            italic: k.fmt.italic && !own.italic,
                            underline: k.fmt.underline && !own.underline,
                            strike: k.strike,
                            bar_from: bar_from as f32,
                            bar_to: bar_to as f32,
                            bar_color,
                            icon_set: k.icon.map_or(0, |i| i.0),
                            icon: k.icon.map_or(-1, |i| i.1 as i32),
                            alone: k.alone,
                        };
                        if rec.fill != 0 || rec.color != 0 || rec.bold || rec.italic || rec.underline || rec.strike || rec.bar_color != 0 || rec.icon >= 0 {
                            out.push(rec);
                        }
                    }
                }
                out
            })
        })
    }

    /// The value of every formula cell of sheet `index`, row by row, in one buffer (one call instead of one per cell): for each cell
    /// its row and column (u32 each) and its value (see `pack_value`).
    pub fn formula_values(&self, index: u32) -> Vec<u8> {
        self.with(|b| {
            let vals = b.deep(|b| b.formula_values(index as usize));
            let mut out = Vec::with_capacity(vals.len() * 17);
            for (r, c, v) in &vals {
                out.extend_from_slice(&r.to_le_bytes());
                out.extend_from_slice(&c.to_le_bytes());
                pack_value(&mut out, v);
            }
            out
        })
    }

    /// These four move the formulas on the other sheets, the workbook names and the rules too: read them back after the call.
    pub fn insert_row(&self, index: u32, at: u32) {
        self.with(|b| b.insert_row(index as usize, at))
    }

    pub fn delete_row(&self, index: u32, at: u32) {
        self.with(|b| b.delete_row(index as usize, at))
    }

    pub fn insert_col(&self, index: u32, at: u32) {
        self.with(|b| b.insert_col(index as usize, at))
    }

    pub fn delete_col(&self, index: u32, at: u32) {
        self.with(|b| b.delete_col(index as usize, at))
    }

    /// Sorts the data rows of sheet `index` by a column (row 0 stays when `header`); keys see the other sheets.
    pub fn sort_by(&self, index: u32, col: u32, ascending: bool, header: bool) {
        self.with(|b| {
            // Work out every formula first (with the deep-formula retry), so the sort keys come from the memo.
            b.deep(|b| { for i in 0..b.sheets.len() { b.formula_values(i); } });
            b.sort_by(index as usize, col, ascending, header)
        })
    }
}

/// Each formula with its relative references moved by `rows` and `cols` (a formula copied and pasted elsewhere).
#[uniffi::export]
pub fn formulas_offset(formulas: Vec<String>, rows: i64, cols: i64) -> Vec<String> {
    formulas.iter().map(|f| core::refs::offset(f, rows, cols)).collect()
}

/// Each formula with its references to sheet `old` pointing at `new` (a sheet renamed).
#[uniffi::export]
pub fn formulas_rename_sheet(formulas: Vec<String>, old: String, new: String) -> Vec<String> {
    formulas.iter().map(|f| core::rename_sheet_refs(f, &old, &new)).collect()
}

/// How a sheet name is written in a formula (quoted when needed).
/// One spreadsheet function for autocomplete and tooltips: name, signature (optional arguments in [brackets]), short description.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FunctionHelp {
    pub name: String,
    pub syntax: String,
    pub summary: String,
}

impl From<core::formula_help::FunctionHelp> for FunctionHelp {
    fn from(f: core::formula_help::FunctionHelp) -> Self {
        FunctionHelp { name: f.name, syntax: f.syntax, summary: f.summary }
    }
}

/// Autocomplete: `start` is where the typed word begins (UTF-16 units); accepting replaces start..cursor with `NAME(`.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FormulaSuggestions {
    pub start: u32,
    pub items: Vec<FunctionHelp>,
}

/// The function whose arguments hold the cursor, and the argument number (from 0).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FormulaCallTip {
    pub function: FunctionHelp,
    pub argument: u32,
}

/// Every function of the formula engine, sorted by name.
#[uniffi::export]
pub fn formula_functions() -> Vec<FunctionHelp> {
    core::formula_help::functions().into_iter().map(Into::into).collect()
}

/// Functions whose names start with the word before `cursor` (UTF-16 units) in `formula`, at most `limit`.
#[uniffi::export]
pub fn formula_suggestions(formula: String, cursor: u32, limit: u32) -> Option<FormulaSuggestions> {
    core::formula_help::suggestions(&formula, cursor, limit)
        .map(|s| FormulaSuggestions { start: s.start, items: s.items.into_iter().map(Into::into).collect() })
}

/// The function call around `cursor` (UTF-16 units) in `formula`, for a tooltip.
#[uniffi::export]
pub fn formula_call_tip(formula: String, cursor: u32) -> Option<FormulaCallTip> {
    core::formula_help::call_tip(&formula, cursor).map(|t| FormulaCallTip { function: t.function.into(), argument: t.argument })
}

#[uniffi::export]
pub fn sheet_ref_name(name: String) -> String {
    core::sheet_ref_name(&name)
}

/// Parses CSV text (delimiter auto-detected) into a new sheet.
#[uniffi::export]
pub fn read_csv(text: String) -> Arc<SheetEngine> {
    Arc::new(SheetEngine { inner: Mutex::new(core::csv::read(&text)) })
}

/// Reads an .xlsx file into one engine per sheet.
#[uniffi::export]
pub fn read_xlsx(data: Vec<u8>) -> Result<Vec<Arc<SheetEngine>>, CoreError> {
    let wb = core::xlsx::read(&data).map_err(CoreError::new)?;
    Ok(wb.sheets.into_iter().map(|s| Arc::new(SheetEngine { inner: Mutex::new(s) })).collect())
}

/// Writes the sheets, in order, as an .xlsx file.
#[uniffi::export]
pub fn write_xlsx(sheets: Vec<Arc<SheetEngine>>) -> Result<Vec<u8>, CoreError> {
    let wb = core::xlsx::Workbook { sheets: sheets.iter().map(|e| e.with(|s| s.clone())).collect() };
    core::xlsx::write(&wb).map_err(CoreError::new)
}

/// Reads an .ods file into one engine per sheet.
#[uniffi::export]
pub fn read_ods(data: Vec<u8>) -> Result<Vec<Arc<SheetEngine>>, CoreError> {
    let wb = core::ods::read(&data).map_err(CoreError::new)?;
    Ok(wb.sheets.into_iter().map(|s| Arc::new(SheetEngine { inner: Mutex::new(s) })).collect())
}

/// Writes the sheets, in order, as an .ods file.
#[uniffi::export]
pub fn write_ods(sheets: Vec<Arc<SheetEngine>>) -> Result<Vec<u8>, CoreError> {
    let wb = core::xlsx::Workbook { sheets: sheets.iter().map(|e| e.with(|s| s.clone())).collect() };
    core::ods::write(&wb).map_err(CoreError::new)
}

/// Page corners found in a live camera frame, in the frame after rotation.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FrameDetection {
    /// TL, TR, BR, BL as x0, y0, x1, y1, ... (0..1), or null when no page was found.
    pub corners: Option<Vec<f32>>,
    pub width: u32,
    pub height: u32,
}

fn flatten(q: [(f32, f32); 4]) -> Vec<f32> {
    q.iter().flat_map(|p| [p.0, p.1]).collect()
}

pub(crate) fn check_rgba(rgba: &[u8], width: u32, height: u32) -> Result<(usize, usize), CoreError> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)).is_none_or(|n| rgba.len() < n) {
        return Err(CoreError::Invalid { message: "pixel buffer does not match the image size".into() });
    }
    Ok((w, h))
}

/// Finds the page in an RGBA photo: TL, TR, BR, BL as x0, y0, x1, y1, ... (0..1), or null.
#[uniffi::export]
pub fn detect_page(rgba: Vec<u8>, width: u32, height: u32) -> Result<Option<Vec<f32>>, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(core::imaging::detect_quad(&rgba, w, h).map(flatten))
}

/// Live-preview detection on a camera Y plane (`row_stride` bytes per row, `rotation` clockwise degrees).
#[uniffi::export]
pub fn detect_page_frame(y: Vec<u8>, width: u32, height: u32, row_stride: u32, rotation: i32) -> Option<FrameDetection> {
    core::imaging::detect_quad_frame(&y, width as usize, height as usize, row_stride as usize, rotation)
        .map(|(q, w, h)| FrameDetection { corners: q.map(flatten), width: w as u32, height: h as u32 })
}

/// Shadow and colour-cast removal that keeps colour (pictures and coloured print stay as they are). Returns RGBA of the same size.
#[uniffi::export]
pub fn enhance_color(rgba: Vec<u8>, width: u32, height: u32) -> Result<Vec<u8>, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(core::imaging::magic_color(&rgba, w, h))
}

/// What a photo shows, to pick a filter for it.
#[derive(uniffi::Enum)]
pub enum PageKind {
    /// Not a document page: keep it as it is.
    Photo,
    /// A page with coloured print, pictures or coloured ink.
    Colour,
    /// Dark text on plain paper.
    Text,
}

#[uniffi::export]
pub fn page_kind(rgba: Vec<u8>, width: u32, height: u32) -> Result<PageKind, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(match core::imaging::scan_kind(&rgba, w, h) {
        core::imaging::ScanKind::Photo => PageKind::Photo,
        core::imaging::ScanKind::Colour => PageKind::Colour,
        core::imaging::ScanKind::Text => PageKind::Text,
    })
}

/// Clean paper: an even white page and dark ink (faint print darkened), as grayscale RGBA; `black_and_white` makes it pure black and white.
#[uniffi::export]
pub fn clean_paper(rgba: Vec<u8>, width: u32, height: u32, black_and_white: bool) -> Result<Vec<u8>, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(core::imaging::clean_paper(&rgba, w, h, black_and_white))
}

/// Whiteboard: an even white board with strong, dark marker colours. Returns RGBA of the same size.
#[uniffi::export]
pub fn whiteboard(rgba: Vec<u8>, width: u32, height: u32) -> Result<Vec<u8>, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(core::imaging::whiteboard(&rgba, w, h))
}

// ------------------------------------------------------------------ PDF (files are read and written on the Rust side, so large documents are not copied through the bridge)

fn io(e: std::io::Error) -> CoreError {
    CoreError::new(e.to_string())
}

pub(crate) fn invalid(message: String) -> CoreError {
    CoreError::new(message)
}

/// One output page of `pdf_organize`: `src` is the zero-based source page or -1 for a blank page; `rotation` adds clockwise degrees.
#[derive(uniffi::Record, Debug, Clone)]
pub struct PageEditRec {
    pub src: i32,
    pub rotation: i32,
}

/// A line recognised by OCR, in image pixels.
#[derive(uniffi::Record, Debug, Clone)]
pub struct OcrLineRec {
    pub text: String,
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

#[uniffi::export]
pub fn pdf_page_count(path: String) -> Result<u32, CoreError> {
    core::pdf::page_count(&std::fs::read(path).map_err(io)?).map(|n| n as u32).map_err(invalid)
}

/// Joins the PDFs at `inputs`, in order, into `output`.
#[uniffi::export]
pub fn pdf_merge(inputs: Vec<String>, output: String) -> Result<(), CoreError> {
    let parts = inputs.iter().map(|p| std::fs::read(p).map_err(io)).collect::<Result<Vec<_>, _>>()?;
    std::fs::write(output, core::pdf::merge(&parts).map_err(invalid)?).map_err(io)
}

/// Reorder, rotate, delete, duplicate and insert blank pages (see `PageEditRec`).
#[uniffi::export]
pub fn pdf_organize(input: String, edits: Vec<PageEditRec>, output: String) -> Result<(), CoreError> {
    let edits: Vec<core::pdf::PageEdit> = edits.iter().map(|e| core::pdf::PageEdit { src: usize::try_from(e.src).ok(), rotation: e.rotation }).collect();
    let out = core::pdf::organize(&std::fs::read(input).map_err(io)?, &edits).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

#[uniffi::export]
pub fn pdf_rotate_all(input: String, degrees: i32, output: String) -> Result<(), CoreError> {
    let out = core::pdf::rotate_all(&std::fs::read(input).map_err(io)?, degrees).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// A freehand stroke: `pts` is x0, y0, x1, y1, ... in page space (0..1, origin top left).
#[derive(uniffi::Record, Debug, Clone)]
pub struct StrokeRec {
    pub pts: Vec<f32>,
    pub argb: u32,
    pub width_pt: f32,
    pub alpha: f32,
}

/// A picture on a page: straight RGBA pixels, centre and width as fractions of the page.
#[derive(uniffi::Record, Debug, Clone)]
pub struct StampRec {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
}

/// Annotations of one page (zero-based index).
#[derive(uniffi::Record, Debug, Clone)]
pub struct PageMarksRec {
    pub page: u32,
    pub strokes: Vec<StrokeRec>,
    pub stamps: Vec<StampRec>,
}

/// A page to replace by a JPEG of it.
#[derive(uniffi::Record, Debug, Clone)]
pub struct RedactPageRec {
    pub page: u32,
    pub jpeg: Vec<u8>,
}

/// Burns strokes and stamps into the pages.
#[uniffi::export]
pub fn pdf_annotate(input: String, marks: Vec<PageMarksRec>, output: String) -> Result<(), CoreError> {
    let map: std::collections::BTreeMap<usize, core::pdf::PageMarks> = marks
        .into_iter()
        .map(|m| {
            let strokes = m.strokes.into_iter().map(|s| core::pdf::Stroke { pts: s.pts.chunks_exact(2).map(|p| (p[0], p[1])).collect(), argb: s.argb, width_pt: s.width_pt, alpha: s.alpha }).collect();
            let stamps = m.stamps.into_iter().map(|s| core::pdf::Stamp { rgba: s.rgba, width: s.width, height: s.height, cx: s.cx, cy: s.cy, w: s.w }).collect();
            (m.page as usize, core::pdf::PageMarks { strokes, stamps })
        })
        .collect();
    let out = core::pdf::annotate(&std::fs::read(input).map_err(io)?, &map).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Replaces the listed pages by pictures of them (redaction).
#[uniffi::export]
pub fn pdf_redact(input: String, pages: Vec<RedactPageRec>, output: String) -> Result<(), CoreError> {
    let pages: Vec<(usize, Vec<u8>)> = pages.into_iter().map(|p| (p.page as usize, p.jpeg)).collect();
    let out = core::pdf::replace_pages_with_jpegs(&std::fs::read(input).map_err(io)?, &pages).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// A small grey picture: one byte for each point.
#[derive(uniffi::Record, Debug, Clone)]
pub struct GrayRec {
    pub px: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The picture of a page (RGBA) in grey, about 600 points wide, for [`pdf_redact_keep_text`].
#[uniffi::export]
pub fn pdf_page_gray(rgba: Vec<u8>, width: u32, height: u32) -> GrayRec {
    let g = core::pdf::Gray::of_rgba(&rgba, width as usize, height as usize, 620);
    GrayRec { px: g.px, width: g.w as u32, height: g.h as u32 }
}

/// A page to redact: the JPEG with the black boxes in it, the boxes (l, t, r, b each, 0..1 of the page as displayed) and the same
/// picture in grey.
#[derive(uniffi::Record, Debug, Clone)]
pub struct RedactKeepRec {
    pub page: u32,
    pub jpeg: Vec<u8>,
    pub boxes: Vec<f32>,
    pub picture: GrayRec,
}

/// Replaces the listed pages by pictures of them. The words that no box touches can still be selected and searched.
#[uniffi::export]
pub fn pdf_redact_keep_text(input: String, pages: Vec<RedactKeepRec>, output: String) -> Result<(), CoreError> {
    let pages: Vec<core::pdf::RedactedPage> = pages
        .into_iter()
        .map(|p| core::pdf::RedactedPage {
            index: p.page as usize,
            jpeg: p.jpeg,
            boxes: p.boxes.chunks_exact(4).map(|b| core::pdf_text::Rect { l: b[0], t: b[1], r: b[2], b: b[3] }).collect(),
            picture: core::pdf::Gray { px: p.picture.px, w: p.picture.width as usize, h: p.picture.height as usize },
        })
        .collect();
    let out = core::pdf::redact_pages(&std::fs::read(input).map_err(io)?, &pages).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Encrypts (AES-128) with one password that opens the file.
#[uniffi::export]
pub fn pdf_protect(input: String, password: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::protect(&std::fs::read(input).map_err(io)?, &password).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Removes the encryption; fails with "Incorrect password" when the password is wrong.
#[uniffi::export]
pub fn pdf_unlock(input: String, password: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::unlock(&std::fs::read(input).map_err(io)?, &password).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// An image embedded in a PDF.
#[derive(uniffi::Record, Debug, Clone)]
pub struct PdfImageInfo {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub jpeg: bool,
    pub comps: u32,
    pub recompressible: bool,
}

/// Pixels of an embedded image: the JPEG file itself (`jpeg`), or raw interleaved 8-bit samples.
#[derive(uniffi::Record, Debug, Clone)]
pub struct PdfImagePixels {
    pub width: u32,
    pub height: u32,
    pub comps: u32,
    pub jpeg: bool,
    pub data: Vec<u8>,
}

/// Lists the images of a PDF and replaces them with recompressed JPEGs.
#[derive(uniffi::Object)]
pub struct PdfImageEditor {
    inner: Mutex<Option<core::pdf::PdfImages>>,
}

impl PdfImageEditor {
    fn with<T>(&self, f: impl FnOnce(&mut core::pdf::PdfImages) -> Result<T, String>) -> Result<T, CoreError> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(g.as_mut().ok_or_else(|| invalid("the document was already saved".into()))?).map_err(invalid)
    }
}

#[uniffi::export]
impl PdfImageEditor {
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Arc<Self>, CoreError> {
        let imgs = core::pdf::PdfImages::open(&std::fs::read(path).map_err(io)?).map_err(invalid)?;
        Ok(Arc::new(PdfImageEditor { inner: Mutex::new(Some(imgs)) }))
    }

    pub fn images(&self) -> Result<Vec<PdfImageInfo>, CoreError> {
        self.with(|i| Ok(i.images().iter().map(|m| PdfImageInfo { id: m.id, width: m.width, height: m.height, jpeg: m.jpeg, comps: m.comps, recompressible: m.recompressible }).collect()))
    }

    pub fn pixels(&self, id: u32) -> Result<PdfImagePixels, CoreError> {
        self.with(|i| i.pixels(id).map(|p| PdfImagePixels { width: p.width, height: p.height, comps: p.comps, jpeg: p.jpeg, data: p.data }))
    }

    pub fn replace(&self, id: u32, jpeg: Vec<u8>) -> Result<(), CoreError> {
        self.with(|i| i.replace(id, &jpeg))
    }

    /// Writes the PDF to `output`; the editor cannot be used afterwards.
    pub fn save(&self, output: String) -> Result<(), CoreError> {
        let imgs = self.inner.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or_else(|| invalid("the document was already saved".into()))?;
        std::fs::write(output, imgs.save().map_err(invalid)?).map_err(io)
    }
}

/// A bookmark: `page` is zero-based (-1 when unknown), `level` the nesting depth.
#[derive(uniffi::Record, Debug, Clone)]
pub struct OutlineRec {
    pub title: String,
    pub page: i32,
    pub level: u32,
}

/// Bookmarks of a PDF in reading order.
#[uniffi::export]
pub fn pdf_outline(input: String) -> Result<Vec<OutlineRec>, CoreError> {
    let o = core::pdf::outline(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    Ok(o.into_iter().map(|e| OutlineRec { title: e.title, page: e.page, level: e.level }).collect())
}

/// Matches of a search on one page: `rects` is l, t, r, b, l, t, r, b, ... (0..1, origin top left, page as displayed).
#[derive(uniffi::Record, Debug, Clone)]
pub struct SearchHitRec {
    pub page: u32,
    pub rects: Vec<f32>,
}

/// Case-insensitive text search; returns only the pages that contain the text.
#[uniffi::export]
pub fn pdf_search(input: String, query: String) -> Result<Vec<SearchHitRec>, CoreError> {
    let hits = core::pdf_text::search(&std::fs::read(input).map_err(io)?, &query).map_err(invalid)?;
    Ok(hits.into_iter().map(|(page, rects)| SearchHitRec { page: page as u32, rects: rects.iter().flat_map(|r| [r.l, r.t, r.r, r.b]).collect() }).collect())
}

/// A fillable form field. `kind` is "text", "check", "radio" or "choice".
#[derive(uniffi::Record, Debug, Clone)]
pub struct FormFieldRec {
    pub name: String,
    pub kind: String,
    pub value: String,
    pub options: Vec<String>,
    pub multiline: bool,
    pub read_only: bool,
    pub page: i32,
    /// Size of the field on the page, in points.
    pub width: f32,
    pub height: f32,
    /// Acrobat date/time format (e.g. "dd/mm/yyyy"); empty = not a date field.
    pub date_format: String,
    /// The field's name for people (/TU, the tooltip); empty when the file has none.
    pub alt_name: String,
}

/// A picture of a field's value (straight RGBA), for text the standard PDF font cannot draw.
#[derive(uniffi::Record, Debug, Clone)]
pub struct FieldPictureRec {
    pub name: String,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[uniffi::export]
pub fn pdf_form_fields(input: String) -> Result<Vec<FormFieldRec>, CoreError> {
    use core::pdf_forms::FieldKind;
    let fields = core::pdf_forms::read_fields(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    Ok(fields
        .into_iter()
        .map(|f| FormFieldRec {
            kind: match f.kind {
                FieldKind::Text => "text",
                FieldKind::Check => "check",
                FieldKind::Radio => "radio",
                FieldKind::Choice => "choice",
            }
            .into(),
            name: f.name,
            value: f.value,
            options: f.options,
            multiline: f.multiline,
            read_only: f.read_only,
            page: f.page,
            width: f.width,
            height: f.height,
            date_format: f.date_format,
            alt_name: f.alt_name,
        })
        .collect())
}

/// Sets field values (`names[i]` = `values[i]`) and draws their appearances; with `flatten` the form is burned into the pages when nothing
/// was skipped. Returns the names of the fields that could not take their value.
#[uniffi::export]
pub fn pdf_fill_form(input: String, names: Vec<String>, values: Vec<String>, flatten: bool, output: String, pictures: Vec<FieldPictureRec>) -> Result<Vec<String>, CoreError> {
    let map: std::collections::BTreeMap<String, String> = names.into_iter().zip(values).collect();
    let pics: std::collections::BTreeMap<String, core::pdf_forms::FieldPicture> =
        pictures.into_iter().map(|p| (p.name, core::pdf_forms::FieldPicture { rgba: p.rgba, width: p.width, height: p.height })).collect();
    let r = core::pdf_forms::fill_with(&std::fs::read(input).map_err(io)?, &map, flatten, &pics).map_err(invalid)?;
    std::fs::write(output, r.bytes).map_err(io)?;
    Ok(r.skipped)
}

/// All text of a PDF, pages separated by a blank line (`password` may be empty).
#[uniffi::export]
pub fn pdf_text(input: String, password: String) -> Result<String, CoreError> {
    let mut bytes = std::fs::read(input).map_err(io)?;
    if !password.is_empty() {
        bytes = core::pdf::unlock(&bytes, &password).map_err(invalid)?;
    }
    let pages = core::pdf_text::pages_text(&bytes).map_err(invalid)?;
    Ok(pages.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n\n"))
}

/// Each page's text on its own (`password` may be empty): for copying the text of the page being read.
#[uniffi::export]
pub fn pdf_page_texts(input: String, password: String) -> Result<Vec<String>, CoreError> {
    let mut bytes = std::fs::read(input).map_err(io)?;
    if !password.is_empty() {
        bytes = core::pdf::unlock(&bytes, &password).map_err(invalid)?;
    }
    Ok(core::pdf_text::pages_text(&bytes).map_err(invalid)?.iter().map(|p| p.text()).collect())
}

/// A pale diagonal text on every page.
#[uniffi::export]
pub fn pdf_watermark(input: String, text: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::watermark(&std::fs::read(input).map_err(io)?, &text).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// "n / total" at the bottom centre of every page.
#[uniffi::export]
pub fn pdf_page_numbers(input: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::page_numbers(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Builds a PDF of scanned pages (a JPEG per page, optional invisible text layer).
#[derive(uniffi::Object)]
pub struct ScanPdfBuilder {
    inner: Mutex<Option<core::pdf::ScanPdf>>,
}

#[uniffi::export]
impl ScanPdfBuilder {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(ScanPdfBuilder { inner: Mutex::new(Some(core::pdf::ScanPdf::new())) })
    }

    pub fn add_jpeg_page(&self, jpeg: Vec<u8>, a4: bool, lines: Vec<OcrLineRec>) -> Result<(), CoreError> {
        let lines: Vec<core::pdf::OcrLine> = lines.into_iter().map(|l| core::pdf::OcrLine { text: l.text, l: l.l, t: l.t, r: l.r, b: l.b }).collect();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().ok_or_else(|| invalid("the document was already finished".into()))?.add_jpeg_page(&jpeg, a4, &lines).map_err(invalid)
    }

    pub fn page_count(&self) -> u32 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|d| d.page_count() as u32).unwrap_or(0)
    }

    /// Writes the PDF to `output`. The builder cannot be used afterwards.
    pub fn finish(&self, output: String) -> Result<(), CoreError> {
        let doc = self.inner.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or_else(|| invalid("the document was already finished".into()))?;
        std::fs::write(output, doc.finish().map_err(invalid)?).map_err(io)
    }
}

/// "B3" -> (row 2, col 1), or null.
#[uniffi::export]
pub fn parse_cell_ref(text: String) -> Option<CellEntry> {
    core::parse_ref(&text).map(|(row, col)| CellEntry { row, col, raw: String::new() })
}

#[uniffi::export]
pub fn column_name(col: u32) -> String {
    core::col_name(col)
}

/// Applies a cell number format code 0..=15 (see `CellFormat`); 16 custom needs `fmt_custom` with the format text.
#[uniffi::export]
pub fn format_number(value: f64, format: i32) -> String {
    core::numfmt::fmt_num(value, format)
}

/// Version of the native core, to confirm the library loaded.
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_carry_their_kind() {
        assert!(matches!(crate::doc::read_docx(b"hello".to_vec(), false, false), Err(CoreError::WrongFormat { .. })));
        assert!(matches!(read_xlsx(b"hello".to_vec()), Err(CoreError::WrongFormat { .. })));
        assert!(matches!(CoreError::new(core::legacy::PASSWORD.into()), CoreError::PasswordRequired { .. }));
        assert!(matches!(CoreError::new("Incorrect password".into()), CoreError::WrongPassword { .. }));
        assert!(matches!(CoreError::new("Broken Word document".into()), CoreError::Corrupt { .. }));
        assert!(matches!(CoreError::new("Page 4 is not in this document".into()), CoreError::Invalid { .. }));
        // The text stays the same for every kind.
        assert_eq!(CoreError::new("Unsupported Word version".into()).to_string(), "Unsupported Word version");
    }

    #[test]
    fn wrapper_round_trip() {
        let e = SheetEngine::new();
        e.load(vec![CellEntry { row: 0, col: 0, raw: "2".into() }, CellEntry { row: 1, col: 0, raw: "=A1*21".into() }]);
        assert_eq!(e.value(1, 0), CellValue::Number { value: 42.0 });
        assert_eq!(e.display(1, 0), "42");
        e.set(0, 0, "=1/0".into());
        assert_eq!(e.value(1, 0), CellValue::Error { code: "#DIV/0!".into() });
        assert_eq!(e.rows(), 2);
        assert_eq!(parse_cell_ref("C7".into()).map(|c| (c.row, c.col)), Some((6, 2)));
        assert_eq!(format_number(1234.5, 4), "1,234.50");
    }

    #[test]
    fn xlsx_through_the_wrapper() {
        let a = SheetEngine::new();
        a.set_name("Data".into());
        a.set(0, 0, "Month".into());
        a.set(0, 1, "Sales".into());
        a.set(1, 0, "Jan".into());
        a.set(1, 1, "=10*1.5".into());
        a.set_format(1, 1, CellFormat { bold: true, italic: false, align: 3, num: 4, fill: 0xFFFFF3C4u32 as i32, underline: true, color: 0xFFC00000u32 as i32, ..Default::default() });
        a.add_chart(ChartInfo { kind: 0, r1: 0, c1: 0, r2: 1, c2: 1, header: true, title: "T".into() });
        let bytes = write_xlsx(vec![a, SheetEngine::new()]).unwrap();
        let back = read_xlsx(bytes).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].name(), "Data");
        assert_eq!(back[0].shown(1, 1), "15.00");
        assert_eq!(back[0].format_at(1, 1).fill, 0xFFFFF3C4u32 as i32);
        assert!(back[0].format_at(1, 1).underline);
        assert_eq!(back[0].format_at(1, 1).color, 0xFFC00000u32 as i32);
        assert_eq!(back[0].formats().len(), 1);
        let c = back[0].chart_content(0).unwrap();
        assert_eq!(c.categories, vec!["Jan".to_string()]);
        assert_eq!(c.series, vec![SeriesData { name: "Sales".into(), values: vec![15.0] }]);
        assert!(back[0].chart_content(5).is_none());
        assert!(read_xlsx(b"nope".to_vec()).is_err());
    }

    #[test]
    fn ods_through_the_wrapper() {
        let a = SheetEngine::new();
        a.set_name("Data".into());
        a.set(0, 0, "x".into());
        a.set(1, 0, "=2*21".into());
        a.set_format(1, 0, CellFormat { bold: true, italic: false, align: 0, num: 3, fill: 0, underline: false, color: 0, ..Default::default() });
        let back = read_ods(write_ods(vec![a]).unwrap()).unwrap();
        assert_eq!(back[0].name(), "Data");
        assert_eq!(back[0].display(1, 0), "42");
        assert!(back[0].format_at(1, 0).bold);
        assert!(read_ods(b"nope".to_vec()).is_err());
    }

    #[test]
    fn imaging_through_the_wrapper() {
        let (w, h) = (64u32, 48u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| { let v = 150 + (i % 7) as u8; [v, v, v, 255] }).collect();
        assert_eq!(clean_paper(rgba.clone(), w, h, true).unwrap().len(), rgba.len());
        assert_eq!(enhance_color(rgba.clone(), w, h).unwrap().len(), rgba.len());
        let flat: Vec<u8> = (0..200 * 150).flat_map(|_| [128u8, 128, 128, 255]).collect();
        assert_eq!(detect_page(flat, 200, 150).unwrap(), None);
        assert!(detect_page(vec![0; 10], w, h).is_err());
        assert!(detect_page_frame(vec![0; 10], w, h, w, 0).is_none());
        let f = detect_page_frame(vec![120; (w * h) as usize], w, h, w, 90).unwrap();
        assert_eq!((f.width, f.height, f.corners), (240, 320, None));
    }

    #[test]
    fn pdf_through_the_wrapper() {
        let dir = std::env::temp_dir().join(format!("documents-ffi-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().to_string();
        let jpeg = include_bytes!("../../core/tests/fixtures/tiny_rgb.jpg").to_vec();
        let line = OcrLineRec { text: "hello".into(), l: 1, t: 1, r: 20, b: 6 };
        let b = ScanPdfBuilder::new();
        b.add_jpeg_page(jpeg.clone(), false, vec![line]).unwrap();
        b.add_jpeg_page(jpeg, true, vec![]).unwrap();
        assert_eq!(b.page_count(), 2);
        b.finish(p("a.pdf")).unwrap();
        assert!(b.finish(p("again.pdf")).is_err());
        assert_eq!(pdf_page_count(p("a.pdf")).unwrap(), 2);
        pdf_merge(vec![p("a.pdf"), p("a.pdf")], p("m.pdf")).unwrap();
        assert_eq!(pdf_page_count(p("m.pdf")).unwrap(), 4);
        pdf_organize(p("m.pdf"), vec![PageEditRec { src: 3, rotation: 90 }, PageEditRec { src: -1, rotation: 0 }], p("o.pdf")).unwrap();
        assert_eq!(pdf_page_count(p("o.pdf")).unwrap(), 2);
        pdf_rotate_all(p("o.pdf"), 90, p("r.pdf")).unwrap();
        pdf_watermark(p("r.pdf"), "DRAFT".into(), p("w.pdf")).unwrap();
        pdf_page_numbers(p("w.pdf"), p("n.pdf")).unwrap();
        assert!(pdf_outline(p("n.pdf")).unwrap().is_empty());
        assert!(pdf_form_fields(p("n.pdf")).unwrap().is_empty());
        assert!(pdf_fill_form(p("n.pdf"), vec!["a".into()], vec!["b".into()], false, p("f.pdf"), Vec::new()).is_err());
        assert!(pdf_search(p("n.pdf"), "hello".into()).unwrap().is_empty());
        assert!(pdf_text(p("a.pdf"), String::new()).unwrap().contains("hello"));
        let ed = PdfImageEditor::open(p("n.pdf")).unwrap();
        let list = ed.images().unwrap();
        assert_eq!(list.len(), 1, "one picture page and one blank page");
        assert!(list.iter().all(|i| i.jpeg && i.recompressible));
        assert_eq!(ed.pixels(list[0].id).unwrap().data.len(), include_bytes!("../../core/tests/fixtures/tiny_rgb.jpg").len());
        ed.replace(list[0].id, include_bytes!("../../core/tests/fixtures/tiny_gray.jpg").to_vec()).unwrap();
        ed.save(p("img.pdf")).unwrap();
        assert!(ed.save(p("again.pdf")).is_err());
        assert_eq!(pdf_page_count(p("img.pdf")).unwrap(), 2);
        pdf_protect(p("n.pdf"), "pw".into(), p("locked.pdf")).unwrap();
        assert!(pdf_page_count(p("locked.pdf")).is_err());
        assert!(pdf_unlock(p("locked.pdf"), "bad".into(), p("x.pdf")).is_err());
        assert!(pdf_text(p("locked.pdf"), "bad".into()).is_err());
        assert!(pdf_text(p("locked.pdf"), "pw".into()).is_ok());
        pdf_unlock(p("locked.pdf"), "pw".into(), p("unlocked.pdf")).unwrap();
        assert_eq!(pdf_page_count(p("unlocked.pdf")).unwrap(), 2);
        let mark = PageMarksRec { page: 0, strokes: vec![StrokeRec { pts: vec![0.1, 0.1, 0.9, 0.9], argb: 0xFFFF0000, width_pt: 2.0, alpha: 1.0 }], stamps: vec![] };
        pdf_annotate(p("n.pdf"), vec![mark], p("an.pdf")).unwrap();
        pdf_redact(p("an.pdf"), vec![RedactPageRec { page: 1, jpeg: include_bytes!("../../core/tests/fixtures/tiny_gray.jpg").to_vec() }], p("red.pdf")).unwrap();
        assert_eq!(pdf_page_count(p("red.pdf")).unwrap(), 2);
        assert!(pdf_redact(p("an.pdf"), vec![RedactPageRec { page: 9, jpeg: vec![] }], p("bad.pdf")).is_err());
        assert_eq!(pdf_page_count(p("n.pdf")).unwrap(), 2);
        assert!(pdf_page_count(p("missing.pdf")).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn sheet_state_round_trip() {
        let e = SheetEngine::new();
        e.set(0, 0, "1234.5".into());
        e.set_format(0, 0, CellFormat { num: 16, num_fmt: "#,##0.00".into(), valign: 1, wrap: true, rotation: 45,
            unlocked: true, border_left_style: 1, border_left_color: 0xFFFF0000u32 as i32, ..Default::default() });
        assert_eq!(e.shown(0, 0), "1,234.50");
        let f = e.format_at(0, 0);
        assert_eq!((f.num, f.num_fmt.as_str(), f.valign, f.wrap, f.rotation, f.unlocked, f.border_left_style), (16, "#,##0.00", 1, true, 45, true, 1));
        assert_eq!(e.formats()[0].format.num_fmt, "#,##0.00");
        e.set_hidden(true); e.set_tab_color(0xFF00FF00u32 as i32); e.set_protected(true); e.set_hide_gridlines(true);
        assert!(e.hidden() && e.is_protected() && e.hide_gridlines());
        assert_eq!(e.tab_color(), 0xFF00FF00u32 as i32);
        e.set_hidden_rows(vec![3, 1, 3]); assert_eq!(e.hidden_rows(), vec![1, 3]);
        e.set_hidden_cols(vec![2]); assert_eq!(e.hidden_cols(), vec![2]);
        e.set_row_heights(vec![RowHeightRec { row: 1, height: 30.0 }, RowHeightRec { row: 2, height: -1.0 }]);
        assert_eq!(e.row_heights(), vec![RowHeightRec { row: 1, height: 30.0 }]);
        e.set_row_outline(vec![OutlineEntryRec { index: 1, level: 9 }]);
        e.set_col_outline(vec![OutlineEntryRec { index: 0, level: 2 }]);
        assert_eq!(e.row_outline()[0].level, 7);
        assert_eq!(e.col_outline()[0].level, 2);
        e.set_comments(vec![SheetCommentRec { row: 0, col: 0, text: "note".into() }, SheetCommentRec { row: 1, col: 0, text: String::new() }]);
        assert_eq!(e.comments().len(), 1);
        e.set_sparklines(vec![SparklineRec { r: 0, c: 1, kind: 1, r1: 0, c1: 0, r2: 0, c2: 0, color: 0, markers: true }]);
        assert_eq!(e.sparklines()[0].kind, 1);
        e.set_cond(vec![CondRec { r1: 0, c1: 0, r2: 9, c2: 0, op: 0, v1: String::new(), v2: String::new(),
            fill: 0xFF0000FF, color: 0, bold: false, kind: 2, color2: 0xFFFFFF00, color3: 0xFFFF0000 }]);
        assert_eq!((e.cond()[0].kind, e.cond()[0].color2, e.cond()[0].color3), (2, 0xFFFFFF00, 0xFFFF0000));
        e.set_filter(Some(FilterRec { row: 0, c1: 0, c2: 1, cols: vec![],
            color_cols: vec![FilterColorColumn { col: 0, color: 0xFFFFFF00, font: true }], other_cols: vec![] }));
        let flt = e.filter().unwrap();
        assert_eq!((flt.color_cols[0].col, flt.color_cols[0].color, flt.color_cols[0].font), (0, 0xFFFFFF00, true));
        e.set_names(vec![NameRec { name: "Rate".into(), formula: "=0.18".into() }]);
        e.set(1, 0, "=Rate*100".into());
        assert_eq!(e.display(1, 0), "18");
        assert_eq!(e.names()[0].name, "Rate");
        // Structural edits move the new state with the core sheet.
        e.insert_row(0);
        assert_eq!(e.hidden_rows(), vec![2, 4]);
        assert_eq!(e.comments()[0].row, 1);
        assert_eq!(e.sparklines()[0].r, 1);
        assert_eq!(e.format_at(1, 0).num_fmt, "#,##0.00");
    }

    #[test]
    fn csv_through_the_wrapper() {
        let e = read_csv("a;b\n1;=A2*2\n".into());
        assert_eq!(e.display(1, 1), "2");
        assert_eq!(e.to_csv(), "a,b\n1,2\n");
    }
}

/// Crops pages (zero-based; empty = all): the share of the page as displayed to cut from each edge.
#[uniffi::export]
pub fn pdf_crop(input: String, pages: Vec<u32>, left: f32, top: f32, right: f32, bottom: f32, output: String) -> Result<(), CoreError> {
    let pages: Vec<usize> = pages.into_iter().map(|p| p as usize).collect();
    let out = core::pdf_edit::crop(&std::fs::read(input).map_err(io)?, &pages, left, top, right, bottom).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// One document property (Title, Author, Subject, Keywords, Creator, Producer, CreationDate).
#[derive(uniffi::Record, Debug, Clone)]
pub struct MetaRec {
    pub key: String,
    pub value: String,
}

#[uniffi::export]
pub fn pdf_metadata(input: String) -> Result<Vec<MetaRec>, CoreError> {
    let m = core::pdf_edit::metadata(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    Ok(m.into_iter().map(|(key, value)| MetaRec { key, value }).collect())
}

#[uniffi::export]
pub fn pdf_set_metadata(input: String, title: String, author: String, subject: String, keywords: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf_edit::set_metadata(&std::fs::read(input).map_err(io)?, &title, &author, &subject, &keywords).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Replaces the bookmarks (pages are zero-based; a negative page goes to the first page).
#[uniffi::export]
pub fn pdf_set_outline(input: String, marks: Vec<OutlineRec>, output: String) -> Result<(), CoreError> {
    let marks: Vec<core::pdf_edit::Bookmark> = marks.into_iter().map(|m| core::pdf_edit::Bookmark { title: m.title, page: m.page.max(0) as usize, level: m.level }).collect();
    let out = core::pdf_edit::set_outline(&std::fs::read(input).map_err(io)?, &marks).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// A comment annotation (sticky note, highlight, shape…); `x`, `y` are its place on the page as displayed (0..1, top left).
#[derive(uniffi::Record, Debug, Clone)]
pub struct CommentRec {
    pub page: u32,
    pub index: u32,
    pub kind: String,
    pub author: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
}

#[uniffi::export]
pub fn pdf_comments(input: String) -> Result<Vec<CommentRec>, CoreError> {
    let c = core::pdf_edit::comments(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    Ok(c.into_iter().map(|c| CommentRec { page: c.page as u32, index: c.index as u32, kind: c.kind, author: c.author, text: c.text, x: c.x, y: c.y }).collect())
}

#[uniffi::export]
pub fn pdf_add_note(input: String, page: u32, x: f32, y: f32, text: String, author: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf_edit::add_note(&std::fs::read(input).map_err(io)?, page as usize, x, y, &text, &author).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// The characters of one page with their boxes, for selecting text: one box (l, t, r, b on the page as displayed, 0..1) per Unicode
/// scalar value of `text`, in order; -1 for inferred spaces and line breaks, which have no box.
#[derive(uniffi::Record, Debug, Clone)]
pub struct PageCharsRec {
    pub text: String,
    pub boxes: Vec<f32>,
}

#[uniffi::export]
pub fn pdf_page_chars(input: String, page: u32) -> Result<PageCharsRec, CoreError> {
    let p = core::pdf_text::page(&std::fs::read(input).map_err(io)?, page as usize).map_err(invalid)?;
    let mut text = String::with_capacity(p.chars.len());
    let mut boxes = Vec::with_capacity(p.chars.len() * 4);
    for (c, b) in &p.chars {
        text.push(*c);
        match b {
            Some(r) => boxes.extend([r.l, r.t, r.r, r.b]),
            None => boxes.extend([-1.0; 4]),
        }
    }
    Ok(PageCharsRec { text, boxes })
}

/// Marks text with a Highlight, Underline or StrikeOut annotation. `rects` are line boxes (l, t, r, b, 0..1, page as displayed);
/// `rgb` is 0xRRGGBB; `text` (the marked words) becomes the comment's contents.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn pdf_text_markup(input: String, page: u32, kind: String, rects: Vec<f32>, rgb: u32, text: String, author: String, output: String) -> Result<(), CoreError> {
    let boxes: Vec<(f32, f32, f32, f32)> = rects.chunks_exact(4).map(|r| (r[0], r[1], r[2], r[3])).collect();
    let c = [(rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF].map(|v| v as f32 / 255.0);
    let out = core::pdf_edit::add_text_markup(&std::fs::read(input).map_err(io)?, page as usize, &kind, &boxes, c, &text, &author).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// A text markup annotation to draw over the page: `boxes` as in [PageCharsRec] (four values per marked line), `rgb` 0xRRGGBB.
#[derive(uniffi::Record, Debug, Clone)]
pub struct MarkupRec {
    pub page: u32,
    pub index: u32,
    pub kind: String,
    pub rgb: u32,
    pub boxes: Vec<f32>,
}

#[uniffi::export]
pub fn pdf_markups(input: String) -> Result<Vec<MarkupRec>, CoreError> {
    let m = core::pdf_edit::markup_boxes(&std::fs::read(input).map_err(io)?).map_err(invalid)?;
    Ok(m.into_iter()
        .map(|m| {
            let [r, g, b] = m.rgb.map(|v| (v * 255.0).round() as u32);
            MarkupRec { page: m.page as u32, index: m.index as u32, kind: m.kind, rgb: (r << 16) | (g << 8) | b, boxes: m.boxes.iter().flat_map(|b| [b.0, b.1, b.2, b.3]).collect() }
        })
        .collect())
}

/// Changes a comment's text, or deletes it when `text` is None.
#[uniffi::export]
pub fn pdf_edit_comment(input: String, page: u32, index: u32, text: Option<String>, output: String) -> Result<(), CoreError> {
    let out = core::pdf_edit::edit_comment(&std::fs::read(input).map_err(io)?, page as usize, index as usize, text.as_deref()).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Each page as table rows (cells split at wide gaps), for exporting a PDF to a spreadsheet.
#[uniffi::export]
pub fn pdf_page_rows(input: String, password: String) -> Result<Vec<Vec<Vec<String>>>, CoreError> {
    let bytes = std::fs::read(input).map_err(io)?;
    let bytes = if password.is_empty() { bytes } else { core::pdf::unlock(&bytes, &password).map_err(invalid)? };
    Ok(core::pdf_text::pages_text(&bytes).map_err(invalid)?.iter().map(|p| p.rows()).collect())
}
