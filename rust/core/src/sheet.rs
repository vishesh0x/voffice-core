//! A sheet of raw cell strings with lazy formula evaluation.

use crate::parser::{Grid, Parser, Val};
use crate::value::{parse_number, Value};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// One cell border side: style 0 none, 1 thin, 2 medium, 3 thick, 4 double, 5 dashed, 6 dotted, 7 hair; colour ARGB (0 = automatic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Border {
    pub style: u8,
    pub color: u32,
}

/// Cell appearance. Number format codes: 0 General, 1 "0.00", 2 "0%", 3 "#,##0", 4 "#,##0.00", 5 date, 6 rupee currency,
/// 7 dollar currency, 8 time, 9 date+time, 10 fraction, 11 scientific, 12 text, 13 "0.00%", 14 accounting dollars,
/// 15 "#,##0.00" with red negatives, 16 custom (the format text is in `Sheet::num_fmt_text`).
/// Alignment: 0 auto, 1 left, 2 centre, 3 right. Vertical: 0 auto, 1 top, 2 centre, 3 bottom. Fill/text colour ARGB (0 = none/automatic).
/// Rotation is degrees -90..=90, or 255 for vertical text. `unlocked` cells stay editable on a protected sheet (Excel locks by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellFmt {
    pub bold: bool,
    pub italic: bool,
    pub align: u8,
    pub num: u8,
    pub fill: u32,
    /// Underlined text.
    pub underline: bool,
    /// Text colour as ARGB (0 = automatic).
    pub color: u32,
    pub valign: u8,
    pub wrap: bool,
    pub shrink: bool,
    pub rotation: i16,
    pub unlocked: bool,
    /// Borders: [left, right, top, bottom].
    pub border: [Border; 4],
    /// Font size in half points (0 = the workbook's default size).
    pub size: u16,
    /// The number of the whole look that the file gives the cell (see [`crate::cell_look`]); 0 = no more than the fields above.
    pub look: u32,
}

impl CellFmt {
    pub fn is_plain(&self) -> bool {
        *self == CellFmt::default()
    }
}

/// The formats of whole rows and columns, for the cells that have none of their own. A row comes before a column.
#[derive(Debug, Clone, Default)]
pub struct Bands {
    rows: std::collections::BTreeMap<u32, Band>,
    cols: std::collections::BTreeMap<u32, Band>,
}

/// One format from a first row or column (the key) to the last one, with its number-format text.
#[derive(Debug, Clone)]
struct Band {
    last: u32,
    fmt: CellFmt,
    text: Option<String>,
}

impl Bands {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.cols.is_empty()
    }

    /// Adds a format for the rows (or columns) `first..=last`, which have none yet.
    pub fn add(&mut self, rows: bool, first: u32, last: u32, fmt: CellFmt, text: Option<String>) {
        if rows { &mut self.rows } else { &mut self.cols }.insert(first, Band { last, fmt, text });
    }

    fn at(list: &std::collections::BTreeMap<u32, Band>, i: u32) -> Option<&Band> {
        list.range(..=i).next_back().map(|b| b.1).filter(|b| b.last >= i)
    }

    /// Whether the row or the column of a cell has a format.
    pub(crate) fn covers(&self, r: u32, c: u32) -> bool {
        self.of(r, c).is_some()
    }

    fn of(&self, r: u32, c: u32) -> Option<&Band> {
        Self::at(&self.rows, r).or_else(|| Self::at(&self.cols, c))
    }

    /// (first, last, format, text) of each, rows or columns.
    pub fn list(&self, rows: bool) -> impl Iterator<Item = (u32, u32, CellFmt, Option<&String>)> {
        if rows { &self.rows } else { &self.cols }.iter().map(|(k, b)| (*k, b.last, b.fmt, b.text.as_ref()))
    }

    fn shift(&mut self, by_row: bool, at: u32, insert: bool) {
        let list = if by_row { &mut self.rows } else { &mut self.cols };
        *list = std::mem::take(list)
            .into_iter()
            .filter_map(|(first, mut b)| {
                let (first, last) = moved_span(first, b.last, at, insert)?;
                let most = if by_row { 1_048_576 } else { 16_384 } - 1;
                b.last = last.min(most);
                (first <= most).then_some((first, b))
            })
            .collect();
    }
}

/// An AutoFilter over columns c1..=c2 with its header on `row`. `cols` lists the filtered columns and the shown texts allowed in
/// each ("" allows empty cells); columns not listed show every row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoFilter {
    pub row: u32,
    pub c1: u32,
    pub c2: u32,
    pub cols: Vec<(u32, Vec<String>)>,
    /// Filter-by-colour columns: (column, ARGB colour, true = font colour, false = fill colour).
    pub color_cols: Vec<(u32, u32, bool)>,
    /// Columns with another kind of filter.
    pub more: Vec<(u32, std::sync::Arc<crate::sheet_filter::Test>)>,
    /// Columns that show no button.
    pub no_button: std::collections::BTreeSet<u32>,
    /// The last row of the area; None: all rows with content.
    pub last: Option<u32>,
    /// The order that the rows were put in, as an Excel file has it.
    pub sort: String,
}

/// A conditional format: cells in r1..=r2 × c1..=c2 whose value meets the condition are drawn with `fill`, `color` (ARGB, 0 = unchanged)
/// and `bold`. `op`: 0 >, 1 <, 2 >=, 3 <=, 4 =, 5 <>, 6 between v1 and v2, 7 not between, 8 text contains v1, 9 blank, 10 not blank.
/// v1 / v2 are constants as typed (a number, or text); rules earlier in the list win.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CondRule {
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
    /// Rule kind: 0 cell-value (op above), 1 data bar (fill = bar colour, v1/v2 = min/max or blank for automatic),
    /// 2 colour scale (fill = low, color2 = mid, color3 = high, v1 = mid percentile or blank for a 2-colour scale),
    /// 3 icon set (op = icon set id 0 arrows, 1 circles, 2 flags; v1 = comma thresholds or blank for equal buckets),
    /// 4 top/bottom (op: 0 top, 1 bottom, 2 above average, 3 below average; v1 = count, v2 = "%" for percent),
    /// 5 formula (v1 = "=…" relative to the top-left cell),
    /// 6 other tests (op: 0 values that are there more than once, 1 only once, 2 text without v1, 3 begins with v1, 4 ends with v1,
    /// 5 errors, 6 no errors, 7 dates in the period v1 such as "lastWeek"; 255 a test that this version does not know).
    pub kind: u8,
    pub color2: u32,
    pub color3: u32,
    /// What the file says about the rule.
    pub own: crate::sheet_rules::RuleFile,
}

impl CondRule {
    pub fn cell(r1: u32, c1: u32, r2: u32, c2: u32, op: u8, v1: String, v2: String, fill: u32, color: u32, bold: bool) -> Self {
        CondRule { r1, c1, r2, c2, op, v1, v2, fill, color, bold, ..Default::default() }
    }
}

/// A sparkline drawn in cell (r, c) over the source range r1..=r2 x c1..=c2. Kind: 0 line, 1 column, 2 win/loss.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sparkline {
    pub r: u32,
    pub c: u32,
    pub kind: u8,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    /// Line/bar colour ARGB (0 = theme blue).
    pub color: u32,
    pub markers: bool,
}

/// Data validation on r1..=r2 × c1..=c2. `kind`: 0 list, 1 whole number, 2 decimal, 3 text length, 4 date, 5 time, 6 a formula
/// (v1) that must be true, 7 any value (the cell only has a hint). For a list, `items` holds the
/// choices, or `v1` a range of cells that holds them ("=$F$1:$F$3"); otherwise the value is compared with `op` (0 >, 1 <, 2 >=, 3 <=,
/// 4 =, 5 <>, 6 between, 7 not between) against v1 (and v2). `error` is the message shown when an entry is refused.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Validation {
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
    /// What the file says about the rule.
    pub own: crate::sheet_rules::RuleFile,
}

/// A chart over a cell range. `kind`: 0 column, 1 line, 2 pie, 3 bar, 4 area, 5 doughnut. With several columns the first one holds the category labels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartSpec {
    pub kind: u8,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
    pub header: bool,
    pub title: String,
    /// 0: the series stand side by side; 1: on each other; 2: on each other, as parts of 100 %.
    pub stack: u8,
    /// Where it floats. Without a place it is on the right of the cells.
    pub place: Option<Place>,
    /// The colours of its series (of its parts, for a pie); 0 or none is the usual colour.
    pub colors: Vec<u32>,
    /// The chart as it is in the file.
    pub part: Option<std::sync::Arc<crate::charts::ChartPart>>,
}

/// The print setup of a sheet from an xlsx file. It stays with the sheet, also when the sheet moves or gets another name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrintSetup {
    /// Print options, margins, page setup, header and footer and page breaks, as they are in the sheet part.
    pub xml: String,
    /// The page setup says how many pages the sheet has.
    pub fit: bool,
    /// The print area and the rows and columns that each page has: the built-in names with their references.
    pub names: Vec<(String, String)>,
}

/// Where a chart is on the sheet, as [`SheetPic`] has it: a cell, the distance from its corner, and the size (EMU).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub row: u32,
    pub col: u32,
    pub dx: i64,
    pub dy: i64,
    pub cx: i64,
    pub cy: i64,
}

impl ChartSpec {
    pub fn range(&self) -> String {
        format!("{}:{}", crate::refs::ref_name(self.r1, self.c1), crate::refs::ref_name(self.r2, self.c2))
    }
}

/// A picture that floats over the grid, such as a logo. The top-left corner is at cell (`row`, `col`) plus `dx`/`dy`;
/// all lengths are in EMU (914400 to the inch). `ext` is the file type ("png", "jpeg", ...).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetPic {
    pub row: u32,
    pub col: u32,
    pub dx: i64,
    pub dy: i64,
    pub cx: i64,
    pub cy: i64,
    pub data: Vec<u8>,
    pub ext: String,
    /// What the file says about it besides.
    pub file: Option<std::sync::Arc<crate::sheet_objects::PictureFile>>,
}

/// Data behind a chart: category labels and named series.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartData {
    pub categories: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
}

#[derive(Default, Clone)]
pub struct Sheet {
    pub name: String,
    cells: CellMap<String>,
    fmts: CellMap<CellFmt>,
    pub charts: Vec<ChartSpec>,
    /// Charts of the file that have no [`ChartSpec`].
    pub kept_charts: Vec<crate::charts::KeptChart>,
    /// What an OpenDocument file has around the objects of the sheet.
    pub odf: std::sync::Arc<crate::ods_objects::Kept>,
    /// The look of a cell without a format: its font is the usual one of the workbook. 0: Calibri 11.
    pub usual_look: u32,
    /// The width (characters) and the height (points) of columns and rows without a size of their own, when the file gives them.
    pub usual_col: Option<f32>,
    pub usual_row: Option<f32>,
    /// The rules of LibreOffice hold: a row without a height is as high as its letters need, and a page that has only colours
    /// does not print.
    pub libre: bool,
    /// How the sheet is printed, as the file says it.
    pub print: PrintSetup,
    /// Excel Tables, pivot tables and comment threads of the file.
    pub parts: crate::sheet_parts::SheetParts,
    /// Pictures over the grid (a logo and the like).
    pub pictures: Vec<SheetPic>,
    /// Shapes, text boxes, SmartArt, form controls and embedded documents over the grid.
    pub objects: Vec<crate::sheet_objects::SheetObject>,
    pub(crate) around: std::sync::Arc<crate::sheet_objects::Around>,
    /// Column widths that differ from the default, in characters of the default font (Excel's unit).
    col_widths: HashMap<u32, f32>,
    /// Frozen rows at the top and columns at the left (they stay in view while scrolling).
    pub freeze_rows: u32,
    pub freeze_cols: u32,
    /// An AutoFilter: rows below its header row are shown only when they match every column's allowed values.
    pub filter: Option<AutoFilter>,
    /// Merged ranges as [r1, c1, r2, c2] (inclusive, r1 <= r2, c1 <= c2); the top-left cell holds the value and is drawn over the range.
    pub merges: Vec<[u32; 4]>,
    /// Conditional formats, first match wins.
    pub cond: Vec<CondRule>,
    /// Data validations.
    pub validations: Vec<Validation>,
    /// Hidden sheet (left out of the tab bar; a workbook keeps at least one visible sheet).
    pub hidden: bool,
    /// Hidden so that only a macro can show it again ("very hidden" in Excel). Has a meaning only with `hidden`.
    pub very_hidden: bool,
    /// The name that the macros of the file have for this sheet; it stays when the user renames the sheet.
    pub code_name: String,
    /// Tab colour ARGB (0 = none).
    pub tab_color: u32,
    /// Protected sheet: locked cells refuse edits in the UI (no password).
    pub protected: bool,
    /// Gridlines switched off for this sheet.
    pub hide_gridlines: bool,
    /// The file has the sheet as a chart without cells.
    pub only_chart: bool,
    /// Cells with the number 0 show nothing.
    pub hide_zeros: bool,
    /// Column A is at the right side.
    pub right_to_left: bool,
    /// The sheet that shows when the file opens.
    pub active: bool,
    /// Settings of the file that the apps do not change.
    pub kept: crate::sheet_kept::Kept,
    /// Rows / columns hidden by hand or by a collapsed group.
    pub hidden_rows: std::collections::BTreeSet<u32>,
    pub hidden_cols: std::collections::BTreeSet<u32>,
    /// Row heights that differ from the default, in points.
    pub row_heights: HashMap<u32, f32>,
    /// Group/outline level per row / column (1..=7; absent = not grouped).
    pub row_outline: HashMap<u32, u8>,
    pub col_outline: HashMap<u32, u8>,
    /// Cell notes by (row, col).
    pub comments: std::collections::BTreeMap<(u32, u32), String>,
    /// Links, text with formats in it, and what the file says about notes, by (row, col).
    pub extras: std::collections::BTreeMap<(u32, u32), crate::sheet_extra::Extra>,
    /// Custom number-format text for cells whose format code is 16.
    pub num_fmt_text: std::collections::BTreeMap<(u32, u32), String>,
    /// The formats of whole rows and columns.
    pub bands: Bands,
    /// Sparklines drawn in cells.
    pub sparklines: Vec<Sparkline>,
    /// The value that the program that saved the file stored for a formula. Shown in place of the error when this engine
    /// cannot calculate the formula (a link to another file, a function it does not know). Changing the cell removes it.
    pub saved_values: std::collections::BTreeMap<(u32, u32), Value>,
    /// Formulas of a file that fill a fixed number of cells, as (rows, columns): array formulas typed with Ctrl+Shift+Enter
    /// ("{=TRANSPOSE(A1:B3)}"). (0, 0): the formula gives one value, whatever it calculates, as each plain formula in a file
    /// does. Other formulas spill as far as their result goes. The covered cells are empty here; `saved_values` can hold what
    /// the file has for them. Changing the cell of the formula removes the entry.
    pub fixed: std::collections::BTreeMap<(u32, u32), (u32, u32)>,
    // Evaluation cache (see `eval`): memoised formula values, cells being evaluated (cycle detection), warm-up flag and the
    // current nesting depth. Cleared by every change to the cells.
    memo: RefCell<CellMap<Val>>,
    /// The values of areas that formulas read, by the corners (top, left, bottom, right), and how many cells they hold.
    areas: RefCell<(AreaMap, usize)>,
    evaluating: RefCell<HashSet<(u32, u32), BuildHasherDefault<CellHasher>>>,
    /// The last values of the cells whose formulas go round in a circle, when the workbook lets them ([`crate::sheet_calc`]).
    rounds: RefCell<CellMap<Val>>,
    warm: Cell<bool>,
    /// Whether the memoised values were computed with the workbook in reach (a sheet alone sees no other sheets).
    memo_book: Cell<bool>,
    /// Arrays that formulas spilled (=SEQUENCE(5), =FILTER(...)): each array by the cell of its formula, and each other cell it
    /// covers with that formula's cell. Part of the evaluation cache.
    arrays: RefCell<CellMap<Grid>>,
    spills: RefCell<Spills>,
    /// Workbook names (named ranges, constants, LAMBDAs) as (name, formula text such as "Sheet1!$A$1:$A$9"); the same list on every
    /// sheet of a workbook (see `Book::set_names`).
    pub names: std::sync::Arc<Vec<(String, String)>>,
    /// The other workbooks that formulas read, with the values that the file has of them; the same list on every sheet.
    pub linked: std::sync::Arc<crate::sheet_linked::Linked>,
    /// The functions of the macros that formulas can use, after the person allowed them; the same on every sheet.
    pub(crate) functions: Option<std::sync::Arc<crate::macros::cells::Functions>>,
    /// How the workbook calculates; the same on every sheet.
    pub rules: crate::sheet_calc::Shared,
    /// The names that only this sheet has; here they come before workbook names, and other sheets write "Sheet1!Name".
    pub own_names: Vec<(String, String)>,
}

/// Which cells the arrays of formulas cover. A small array has an entry for each cell; a big one is one entry, because an array
/// can cover millions of cells.
#[derive(Clone, Default, PartialEq)]
struct Spills {
    /// The cell of the formula, by each other cell that its array covers.
    small: CellMap<(u32, u32)>,
    /// The cell of the formula and the rows and columns of its array, in the order of the cells.
    big: Vec<((u32, u32), (u32, u32))>,
}

impl Spills {
    const SMALL: u64 = 4096;

    fn get(&self, k: &(u32, u32)) -> Option<(u32, u32)> {
        if let Some(a) = self.small.get(k) {
            return Some(*a);
        }
        let covers = |((r, c), (rows, cols)): &&((u32, u32), (u32, u32))| *k != (*r, *c) && k.0 >= *r && k.0 - r < *rows && k.1 >= *c && k.1 - c < *cols;
        self.big.iter().find(covers).map(|b| b.0)
    }

    fn others((r, c): (u32, u32), (rows, cols): (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
        (0..rows).flat_map(move |i| (0..cols).map(move |j| (r + i, c + j))).skip(1)
    }

    fn put(&mut self, at: (u32, u32), size: (u32, u32)) {
        if u64::from(size.0) * u64::from(size.1) <= Self::SMALL {
            self.small.extend(Self::others(at, size).map(|k| (k, at)));
        } else {
            let i = self.big.partition_point(|b| b.0 < at);
            self.big.insert(i, (at, size));
        }
    }

    fn remove(&mut self, at: (u32, u32), size: (u32, u32)) {
        if u64::from(size.0) * u64::from(size.1) <= Self::SMALL {
            for k in Self::others(at, size) {
                if self.small.get(&k) == Some(&at) {
                    self.small.remove(&k);
                }
            }
        } else {
            self.big.retain(|b| b.0 != at);
        }
    }

    /// Whether another array than the one of `at` covers a cell of this area.
    fn meets(&self, at: (u32, u32), size: (u32, u32)) -> bool {
        let inside = |k: &(u32, u32)| k.0 >= at.0 && k.0 - at.0 < size.0 && k.1 >= at.1 && k.1 - at.1 < size.1;
        let crosses = |((r, c), (rows, cols)): &((u32, u32), (u32, u32))| (*r, *c) != at && *r < at.0 + size.0 && at.0 < r + rows && *c < at.1 + size.1 && at.1 < c + cols;
        if self.big.iter().any(crosses) {
            return true;
        }
        if u64::from(size.0) * u64::from(size.1) > self.small.len() as u64 {
            self.small.iter().any(|(k, a)| *a != at && *k != at && inside(k))
        } else {
            Self::others(at, size).any(|k| self.small.get(&k).is_some_and(|a| *a != at))
        }
    }

    fn cells(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.small.keys().copied().chain(self.big.iter().flat_map(|(at, size)| Self::others(*at, *size)))
    }

    fn clear(&mut self) {
        self.small.clear();
        self.big.clear();
    }
}

/// Map keyed by (row, column). Formula evaluation reads cells millions of times, and the default hasher (SipHash, built to resist
/// hostile keys) costs more than the rest of a lookup; cell positions need no such protection.
type AreaMap = HashMap<(u32, u32, u32, u32), std::sync::Arc<[Option<Val>]>>;
pub(crate) type CellMap<V> = HashMap<(u32, u32), V, BuildHasherDefault<CellHasher>>;

/// FxHash-style hasher for cell positions.
#[derive(Default, Clone, Copy)]
pub(crate) struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(x as u64);
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// The calculated values of a sheet while they are put aside (see [`Sheet::cache_out`]).
pub(crate) struct CacheOut {
    memo: CellMap<Val>,
    areas: (AreaMap, usize),
    arrays: CellMap<Grid>,
    spills: Spills,
    warm: bool,
}

thread_local! {
    /// Formulas being evaluated on this thread, across all sheets (a chain through several sheets is one chain). Same as Kotlin.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// The cell where a chain of formulas got too long to follow at once: its sheet, row and column. While it is set, the values
    /// on the way back count for nothing, and `Sheet::go_on` calculates from that cell.
    static CUT: Cell<Option<Place3>> = const { Cell::new(None) };
}

/// A sheet by its address in memory, a row and a column.
type Place3 = (usize, u32, u32);

/// Deepest chain of not-yet-evaluated formulas followed at once. Only a stack guard: after the row-major warm-up, chains that point up
/// or left resolve one level deep, so only long chains pointing down or right can reach it. A longer one goes on from a new start.
pub const MAX_DEPTH: u32 = 256;

impl Sheet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(name: &str) -> Self {
        Sheet { name: name.to_string(), ..Default::default() }
    }

    pub fn fmt_of(&self, r: u32, c: u32) -> CellFmt {
        self.fmts.get(&(r, c)).copied().unwrap_or_else(|| self.band_fmt(r, c))
    }

    /// The usual font of the workbook: its name and its size in half points.
    pub fn usual_font(&self) -> (String, u16) {
        let l = crate::cell_look::look(self.usual_look);
        let size = l.as_ref().map_or(0, |l| l.font_size());
        (l.and_then(|l| l.font_name().map(str::to_string)).unwrap_or_else(|| "Calibri".into()), if size == 0 { 22 } else { size })
    }

    /// A format of this sheet with all that it leaves to the workbook: the size of the letters and the look with the font.
    pub fn drawn(&self, mut f: CellFmt) -> CellFmt {
        if f.size == 0 {
            f.size = self.usual_font().1;
        }
        if f.look == 0 {
            f.look = self.usual_look;
        }
        f
    }

    fn band_fmt(&self, r: u32, c: u32) -> CellFmt {
        if self.bands.is_empty() { CellFmt::default() } else { self.bands.of(r, c).map(|b| b.fmt).unwrap_or_default() }
    }

    /// The text of the custom number format that the cell has, from itself or from its row or column.
    pub fn num_text(&self, r: u32, c: u32) -> Option<&String> {
        match self.num_fmt_text.get(&(r, c)) {
            None if !self.bands.is_empty() && !self.fmts.contains_key(&(r, c)) => self.bands.of(r, c)?.text.as_ref(),
            t => t,
        }
    }

    /// Sets a cell format; the format that the cell has without one of its own (the default, mostly) clears it.
    pub fn set_fmt(&mut self, r: u32, c: u32, f: CellFmt) {
        let clear = f == self.band_fmt(r, c) && (f.is_plain() || f.num != 16 && !self.cells.contains_key(&(r, c)));
        if clear {
            self.fmts.remove(&(r, c));
        } else {
            self.fmts.insert((r, c), f);
        }
    }

    /// Sets the format that a file gives a cell, also when its row or column has the same one.
    pub(crate) fn put_fmt(&mut self, r: u32, c: u32, f: CellFmt) {
        if !f.is_plain() || !self.band_fmt(r, c).is_plain() {
            self.fmts.insert((r, c), f);
        }
    }

    /// Every non-default format as (row, col, format).
    pub fn fmt_entries(&self) -> Vec<(u32, u32, CellFmt)> {
        let mut v: Vec<_> = self.fmts.iter().map(|(&(r, c), &f)| (r, c, f)).collect();
        v.sort_by_key(|e| (e.0, e.1));
        v
    }

    /// Text as shown in the grid: the number format is applied to numbers.
    pub fn shown(&self, r: u32, c: u32) -> String {
        match self.value(r, c) {
            Value::Number(n) if n == 0.0 && self.hide_zeros => String::new(),
            Value::Number(n) => self.fmt_number(r, c, n),
            v => self.fmt_text(r, c, v),
        }
    }

    /// A number with the cell's number format (custom format text when the code is 16).
    pub fn fmt_number(&self, r: u32, c: u32, n: f64) -> String {
        let code = self.fmt_of(r, c).num;
        self.count_days();
        if code == 16 {
            if let Some(text) = self.num_text(r, c) {
                return crate::numfmt::fmt_custom(n, text);
            }
        }
        crate::numfmt::fmt_num(n, code as i32)
    }

    /// Text, a truth value or an error with the cell's number format: a custom format can add words around text or hide it.
    fn fmt_text(&self, r: u32, c: u32, v: Value) -> String {
        match (&v, self.custom_format(r, c)) {
            (Value::Text(t), Some(code)) => crate::numfmt::shown_custom_text(t, code).text,
            _ => v.display(),
        }
    }

    /// The text of the custom number format of a cell.
    fn custom_format(&self, r: u32, c: u32) -> Option<&str> {
        (self.fmt_of(r, c).num == 16).then(|| self.num_text(r, c).map(String::as_str)).flatten()
    }

    /// Dates that are read and shown now count as this workbook does.
    pub(crate) fn count_days(&self) {
        crate::numfmt::excel_days(!self.rules.search.odf);
    }

    /// The text colour (0xRRGGBB) that the number format of a cell gives its value ("[Red]-0.00"); None when it asks for none.
    pub fn number_color(&self, r: u32, c: u32, v: &Value) -> Option<u32> {
        match v {
            Value::Number(n) if self.fmt_of(r, c).num == 15 => (*n < 0.0).then_some(0xFF0000),
            Value::Number(n) => crate::numfmt::shown_custom(*n, self.custom_format(r, c)?).color,
            Value::Text(t) => crate::numfmt::shown_custom_text(t, self.custom_format(r, c)?).color,
            _ => None,
        }
    }

    pub fn chart_data(&self, spec: &ChartSpec) -> ChartData {
        let int = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        let [_, _, r2, c2] = crate::core_more::chart_rect(int(spec.r1), int(spec.c1), int(spec.r2), int(spec.c2), int(self.rows()), int(self.cols()));
        let spec = ChartSpec { r2: r2.max(0) as u32, c2: c2.max(0) as u32, ..spec.clone() };
        let first = spec.r1 + u32::from(spec.header);
        let multi = spec.c2 > spec.c1;
        let ser_cols: Vec<u32> = if multi { (spec.c1 + 1..=spec.c2).collect() } else { vec![spec.c1] };
        let cats = (first..=spec.r2).map(|r| if multi { self.shown(r, spec.c1) } else { format!("{}", r - first + 1) }).collect();
        let series = ser_cols
            .iter()
            .enumerate()
            .map(|(k, &c)| {
                let name = if spec.header {
                    let n = self.shown(spec.r1, c);
                    if n.trim().is_empty() { format!("Series {}", k + 1) } else { n }
                } else {
                    format!("Series {}", k + 1)
                };
                let vals = (first..=spec.r2).map(|r| if let Value::Number(n) = self.value(r, c) { n } else { 0.0 }).collect();
                (name, vals)
            })
            .collect();
        ChartData { categories: cats, series }
    }

    /// Raw text of a cell ("" when empty). Formulas start with '='.
    /// Whether a cell holds anything (cheaper than `raw` for a check).
    pub(crate) fn has(&self, r: u32, c: u32) -> bool {
        self.cells.contains_key(&(r, c))
    }

    pub fn raw(&self, r: u32, c: u32) -> String {
        self.cells.get(&(r, c)).cloned().unwrap_or_default()
    }

    /// Keeps sizes and areas that a file gives inside what the screen can show: row heights 0-409 points (no NaN),
    /// at most 1000 frozen rows and columns, merges inside the sheet with their corners in order, outline levels 0-7.
    /// A damaged or hostile file then cannot make the grid draw a million frozen rows.
    pub fn keep_in_range(&mut self) {
        self.row_heights.retain(|_, h| h.is_finite() && *h >= 0.0);
        self.row_heights.values_mut().for_each(|h| *h = h.min(409.0));
        self.freeze_rows = self.freeze_rows.min(1000);
        self.freeze_cols = self.freeze_cols.min(1000);
        let merges = std::mem::take(&mut self.merges);
        for m in merges {
            let n = [m[0].min(m[2]).min(1_048_575), m[1].min(m[3]).min(16_383), m[0].max(m[2]).min(1_048_575), m[1].max(m[3]).min(16_383)];
            if (n[0] != n[2] || n[1] != n[3]) && !self.merges.contains(&n) {
                self.merges.push(n);
            }
        }
        self.row_outline.values_mut().for_each(|l| *l = (*l).min(7));
        self.col_outline.values_mut().for_each(|l| *l = (*l).min(7));
        self.hidden_rows.retain(|r| *r < 1_048_576);
        self.hidden_cols.retain(|c| *c < 16_384);
    }

    /// Moves the dates of a file saved with the 1904 date system (old Mac Excel: day 0 is 1904-01-01) to the 1900 system
    /// that this engine uses: a number constant in a date-formatted cell gets 1462 days more. Formulas are left as
    /// they are; they calculate from the moved cells.
    pub fn from_1904_dates(&mut self) {
        let keys: Vec<(u32, u32)> = self.cells.keys().copied().collect();
        for (r, c) in keys {
            let fmt = self.fmt_of(r, c);
            let date = match fmt.num {
                5 | 9 => true,
                16 => self.num_text(r, c).is_some_and(|t| crate::numfmt::is_date_format(t)),
                _ => false,
            };
            if !date {
                continue;
            }
            let raw = &self.cells[&(r, c)];
            if raw.starts_with(['=', '\'']) {
                continue;
            }
            if let Some(n) = parse_number(raw).filter(|n| n.is_finite()) {
                let moved = (n + 1462.0).to_string();
                self.cells.insert((r, c), moved);
            }
        }
        self.changed();
    }

    /// Sets a cell to text from a file: text that would read as a number, TRUE/FALSE or a formula gets the apostrophe
    /// that marks text (see [`text_raw`]).
    pub fn set_text(&mut self, r: u32, c: u32, text: &str) {
        self.set(r, c, &text_raw(text));
    }

    /// Sets a cell; an empty string clears it.
    pub fn set(&mut self, r: u32, c: u32, v: &str) {
        self.changed();
        self.rounds.get_mut().remove(&(r, c));
        self.saved_values.remove(&(r, c));
        if let Some((rows, cols)) = self.fixed.remove(&(r, c)) {
            // What the file had for the other cells of the array goes with it.
            let gone: Vec<(u32, u32)> = self.saved_values.range((r, c)..(r.saturating_add(rows), 0)).map(|(k, _)| *k).filter(|k| k.1 >= c && k.1 - c < cols && !self.cells.contains_key(k)).collect();
            for k in gone {
                self.saved_values.remove(&k);
            }
        }
        if v.is_empty() {
            self.cells.remove(&(r, c));
        } else {
            self.cells.insert((r, c), v.to_string());
        }
    }

    /// Lets go of the cells that `keep` does not name and of all formats of cells.
    pub(crate) fn keep_cells(&mut self, keep: impl Fn(&(u32, u32)) -> bool) {
        self.changed();
        self.cells.retain(|k, _| keep(k));
        self.fmts.clear();
    }

    /// Takes the cells of another sheet in place of its own.
    pub(crate) fn take_cells(&mut self, from: &mut Sheet) {
        self.changed();
        self.cells = std::mem::take(&mut from.cells);
    }

    pub fn rows(&self) -> u32 {
        self.cells.keys().map(|k| k.0 + 1).max().unwrap_or(0)
    }

    /// The cells that hold something, in no order.
    pub fn filled(&self) -> impl Iterator<Item = ((u32, u32), &str)> {
        self.cells.iter().map(|(k, t)| (*k, t.as_str()))
    }

    /// No cell has a look of its own.
    pub fn is_unformatted(&self) -> bool {
        self.fmts.is_empty()
    }

    pub fn cols(&self) -> u32 {
        self.cells.keys().map(|k| k.1 + 1).max().unwrap_or(0)
    }

    /// The columns that hold a value or a format, row by row, sorted: lets writers skip the empty grid (a single cell at XFD1048576
    /// must not make them visit seventeen billion empty cells).
    pub fn used_cells(&self) -> std::collections::BTreeMap<u32, Vec<u32>> {
        let mut m: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
        for &(r, c) in self.cells.keys().chain(self.fmts.keys()) {
            m.entry(r).or_default().push(c);
        }
        for v in m.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        m
    }

    /// The cells that hold a formula.
    pub(crate) fn formula_cells(&self) -> Vec<(u32, u32)> {
        self.cells.iter().filter(|(_, v)| v.starts_with('=')).map(|(&k, _)| k).collect()
    }

    /// Every non-empty cell as (row, col, raw).
    pub fn entries(&self) -> Vec<(u32, u32, String)> {
        let mut v: Vec<_> = self.cells.iter().map(|(&(r, c), s)| (r, c, s.clone())).collect();
        v.sort();
        v
    }

    /// Drops the calculated values, so the next read calculates again (after `saved_values` changed).
    pub fn forget_values(&mut self) {
        self.changed();
    }

    fn changed(&mut self) {
        if let Some(f) = &self.functions {
            f.changed();
        }
        self.memo.get_mut().clear();
        *self.areas.get_mut() = Default::default();
        self.arrays.get_mut().clear();
        self.spills.get_mut().clear();
        self.warm.set(false);
    }

    /// Writes the formulas in another way that gives the same values: the values of the file stay.
    pub(crate) fn reword(&mut self, f: &dyn Fn(&str) -> String) {
        for (r, c, raw) in self.entries() {
            let new = if raw.starts_with('=') { f(&raw) } else { continue };
            if new != raw {
                let (value, size) = (self.saved_values.remove(&(r, c)), self.fixed.get(&(r, c)).copied());
                self.set(r, c, &new);
                self.saved_values.extend(value.map(|v| ((r, c), v)));
                self.fixed.extend(size.map(|s| ((r, c), s)));
            }
        }
    }

    /// Whether the word is a name of the workbook though it looks like a cell: LibreOffice had 1,024 columns for a long time, so its
    /// files can have a name such as MIN1, which is a cell now.
    pub(crate) fn named_like_cell(&self, word: &str) -> bool {
        word.len() > 3 && word.as_bytes()[..3].iter().all(u8::is_ascii_alphabetic) && crate::parse_ref(word).is_some() && self.name_text(word).is_some()
    }

    /// The formula text of workbook name `word` (any case), if there is one.
    pub(crate) fn name_text(&self, word: &str) -> Option<String> {
        self.own_names.iter().chain(self.names.iter()).find(|(n, _)| n.eq_ignore_ascii_case(word)).map(|(_, t)| t.clone())
    }

    /// The formula of the name `word` as the cell (`r`, `c`) has it.
    pub(crate) fn name_for(&self, word: &str, r: u32, c: u32) -> Option<String> {
        self.name_text(word).map(|t| crate::refs::name_at(&t, r, c))
    }

    /// A cell as a formula reads it: Blank when it is empty and no array covers it.
    pub(crate) fn cell_val(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Val {
        if let Some(v) = crate::sheet_whatif::other(self, r, c) {
            return v;
        }
        if !self.has(r, c) && self.spills.borrow().get(&(r, c)).is_none() && !self.saved_values.contains_key(&(r, c)) {
            return Val::Blank;
        }
        self.eval_in(r, c, book)
    }

    /// The whole array the formula in (r, c) spilled (A1#); the formula's value when it gave one value; #REF! for other cells.
    pub(crate) fn spill_of(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Val {
        if !self.raw(r, c).starts_with('=') {
            return Val::Err("#REF!".into());
        }
        let v = self.eval_in(r, c, book);
        match self.arrays.borrow().get(&(r, c)) {
            Some(g) => Val::Grid(g.clone()),
            None => v,
        }
    }

    /// The value an array puts in the empty cell (r, c), if one covers it.
    fn spilled(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Option<Val> {
        let anchor = self.spills.borrow().get(&(r, c))?;
        self.eval_in(anchor.0, anchor.1, book);
        // The formula may have spilled elsewhere on this evaluation.
        if self.spills.borrow().get(&(r, c)) != Some(anchor) {
            return None;
        }
        let arrays = self.arrays.borrow();
        let g = arrays.get(&anchor)?;
        let v = g.cells.get(((r - anchor.0) as usize) * g.cols + (c - anchor.1) as usize)?;
        Some(v.clone().unwrap_or(Val::Num(0.0)))
    }

    /// Puts the array `g`, the result of the formula in (r, c), in the cells from (r, c) on; the formula's own value is the array's
    /// first item. A cell in the way (one with content, or one another array covers) makes the formula #SPILL!, as in Excel.
    fn spill(&self, r: u32, c: u32, g: Grid) -> Val {
        // The cells that the array covers get other values.
        *self.areas.borrow_mut() = Default::default();
        if let Some(old) = self.arrays.borrow_mut().remove(&(r, c)) {
            self.spills.borrow_mut().remove((r, c), (old.rows as u32, old.cols as u32));
        }
        if r as u64 + g.rows as u64 > 1_048_576 || c as u64 + g.cols as u64 > 16_384 {
            return Val::Err("#SPILL!".into());
        }
        let size = (g.rows as u32, g.cols as u32);
        if self.any_cell_in((r, c), size) || self.spills.borrow().meets((r, c), size) {
            return Val::Err("#SPILL!".into());
        }
        let first = g.cells.first().cloned().flatten().unwrap_or(Val::Num(0.0));
        self.spills.borrow_mut().put((r, c), size);
        self.arrays.borrow_mut().insert((r, c), g);
        first
    }

    /// Whether a cell of this area has content, other than its first one.
    fn any_cell_in(&self, at: (u32, u32), size: (u32, u32)) -> bool {
        if u64::from(size.0) * u64::from(size.1) > self.cells.len() as u64 {
            self.cells.keys().any(|k| *k != at && k.0 >= at.0 && k.0 - at.0 < size.0 && k.1 >= at.1 && k.1 - at.1 < size.1)
        } else {
            Spills::others(at, size).any(|(r, c)| self.has(r, c))
        }
    }

    /// The cells of an area that can have a value, in the order of the rows, when they are few next to the size of the area.
    /// None: the caller looks at each cell.
    pub(crate) fn filled_in(&self, a: &crate::parser::Area) -> Option<Vec<(u32, u32)>> {
        let size = u64::from(a.r2 - a.r1 + 1) * u64::from(a.c2 - a.c1 + 1);
        let spills = self.spills.borrow();
        let known = self.cells.len() + spills.small.len() + self.saved_values.len();
        if size < 4096 || size / 4 < known as u64 || crate::sheet_whatif::on() {
            return None;
        }
        // The part of each big array in the area.
        let parts: Vec<[u32; 4]> = spills
            .big
            .iter()
            .map(|((r, c), (rows, cols))| [(*r).max(a.r1), (*c).max(a.c1), (r + rows - 1).min(a.r2), (c + cols - 1).min(a.c2)])
            .filter(|p| p[0] <= p[2] && p[1] <= p[3])
            .collect();
        if parts.iter().map(|p| u64::from(p[2] - p[0] + 1) * u64::from(p[3] - p[1] + 1)).sum::<u64>() > size / 4 {
            return None;
        }
        let inside = |k: &&(u32, u32)| (a.r1..=a.r2).contains(&k.0) && (a.c1..=a.c2).contains(&k.1);
        let mut out: Vec<(u32, u32)> = self.cells.keys().chain(spills.small.keys()).chain(self.saved_values.keys()).filter(inside).copied().collect();
        out.extend(parts.iter().flat_map(|p| (p[0]..=p[2]).flat_map(|r| (p[1]..=p[3]).map(move |c| (r, c)))));
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Every cell an array covers, with the cell of its formula.
    pub(crate) fn spilled_cells(&self) -> Vec<(u32, u32)> {
        self.spills.borrow().cells().collect()
    }

    /// The cells (rows, columns) that the formula in (r, c) fills now: the size that the file gives, else the array it spilled.
    pub(crate) fn extent(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Option<(u32, u32)> {
        self.eval_in(r, c, book);
        match self.fixed.get(&(r, c)) {
            Some((0, _)) => None,
            Some(size) => Some(*size),
            None => self.arrays.borrow().get(&(r, c)).map(|g| (g.rows as u32, g.cols as u32)),
        }
    }

    /// The cell with the formula that spilled a value into this one.
    pub(crate) fn spill_start(&self, r: u32, c: u32) -> Option<(u32, u32)> {
        self.spills.borrow().get(&(r, c))
    }

    /// The cell with the formula of the array that was typed with Ctrl+Shift+Enter and that covers this cell.
    pub(crate) fn array_start(&self, r: u32, c: u32) -> Option<(u32, u32)> {
        self.fixed.range(..=(r, c)).rev().find(|(a, size)| r - a.0 < size.0 && c >= a.1 && c - a.1 < size.1).map(|(a, _)| *a)
    }

    /// True when an array formula with a fixed size covers the cell.
    fn in_fixed(&self, r: u32, c: u32) -> bool {
        self.fixed.range(..=(r, c)).rev().any(|(a, size)| r - a.0 < size.0 && c >= a.1 && c - a.1 < size.1)
    }

    /// The empty cells that arrays cover, with the value that shows in each.
    pub(crate) fn array_cells(&self, book: Option<&[Sheet]>) -> std::collections::BTreeMap<(u32, u32), Value> {
        // The first evaluation finds every array.
        if let Some((r, c)) = self.cells.iter().find(|(_, v)| v.starts_with('=')).map(|(k, _)| *k) {
            self.eval_in(r, c, book);
        }
        let mut at: Vec<(u32, u32)> = self.spilled_cells();
        at.extend(self.saved_values.keys().filter(|k| !self.cells.contains_key(k) && self.in_fixed(k.0, k.1)));
        at.into_iter().filter(|k| !self.has(k.0, k.1)).map(|k| (k, self.eval_in(k.0, k.1, book).into_value())).collect()
    }

    /// How a file stores the formula `f` (with "=") of the cell (r, c).
    pub(crate) fn stored(&self, r: u32, c: u32, f: &str, book: Option<&[Sheet]>, odf: bool) -> Stored {
        let range_name = |n: &str| self.name_text(n).is_some_and(|t| crate::formula_text::is_range(&t));
        let size = self.extent(r, c, book);
        match (self.fixed.get(&(r, c)), crate::formula_text::store(f, &range_name, odf)) {
            (Some((1.., _)), _) => Stored::Array(size.unwrap_or((1, 1))),
            (Some(_), crate::formula_text::Store::Plain(p)) => Stored::Plain(p),
            (Some(_), _) => Stored::Plain(f.to_string()),
            (None, crate::formula_text::Store::Plain(p)) if size.is_none() => Stored::Plain(p),
            (None, _) => Stored::Spill(size.unwrap_or((1, 1))),
        }
    }

    /// A formula of a file that is not marked as an array formula: it gives one value (see `formula_text::plain`).
    pub(crate) fn set_plain_formula(&mut self, r: u32, c: u32, f: &str, odf: bool) {
        let names: Vec<(String, String)> = self.own_names.iter().chain(self.names.iter()).cloned().collect();
        let range_name = |n: &str| names.iter().find(|x| x.0.eq_ignore_ascii_case(n)).is_some_and(|x| crate::formula_text::is_range(&x.1));
        let (f, several) = crate::formula_text::plain(f, &range_name, odf);
        // A name can stand for a list or for a calculation that gives one.
        let list = names.iter().any(|(n, t)| t.contains(['{', '(']) && f.to_lowercase().contains(&n.to_lowercase()));
        self.set(r, c, &f);
        if several || list {
            self.fixed.insert((r, c), (0, 0));
        }
    }

    /// An array formula of a file that fills `rows` x `cols` cells.
    pub(crate) fn set_array_formula(&mut self, r: u32, c: u32, f: &str, rows: u32, cols: u32) {
        self.set(r, c, f);
        self.fixed.insert((r, c), (rows.clamp(1, 1_048_576u32.saturating_sub(r).max(1)), cols.clamp(1, 16_384u32.saturating_sub(c).max(1))));
    }

    /// Drops the cached formula values without a change to this sheet: a formula here may read another sheet that changed.
    /// Runs `f`, and runs it once more with a much bigger stack when a formula was too deep for the caller's stack (see `stack`).
    pub fn deep<T: Send>(&mut self, f: impl Fn(&mut Sheet) -> T + Sync) -> T {
        crate::stack::deep_run(self, Sheet::forget, f)
    }

    /// Takes the calculated values away, for a calculation with other values in some cells. The arrays stay as they are.
    pub(crate) fn cache_out(&self) -> CacheOut {
        CacheOut {
            memo: self.memo.take(),
            areas: self.areas.take(),
            arrays: self.arrays.borrow().clone(),
            spills: self.spills.borrow().clone(),
            warm: self.warm.replace(true),
        }
    }

    /// Puts the calculated values back.
    pub(crate) fn cache_in(&self, k: CacheOut) {
        self.memo.replace(k.memo);
        self.areas.replace(k.areas);
        self.arrays.replace(k.arrays);
        self.spills.replace(k.spills);
        self.warm.set(k.warm);
    }

    /// The cells and their looks for the engine of the macros, without pictures and charts.
    pub(crate) fn for_functions(&self) -> Sheet {
        Sheet {
            name: self.name.clone(),
            cells: self.cells.clone(),
            fmts: self.fmts.clone(),
            usual_look: self.usual_look,
            usual_col: self.usual_col,
            usual_row: self.usual_row,
            libre: self.libre,
            col_widths: self.col_widths.clone(),
            filter: self.filter.clone(),
            merges: self.merges.clone(),
            hidden: self.hidden,
            code_name: self.code_name.clone(),
            hidden_rows: self.hidden_rows.clone(),
            hidden_cols: self.hidden_cols.clone(),
            row_heights: self.row_heights.clone(),
            comments: self.comments.clone(),
            extras: self.extras.clone(),
            num_fmt_text: self.num_fmt_text.clone(),
            bands: self.bands.clone(),
            saved_values: self.saved_values.clone(),
            fixed: self.fixed.clone(),
            names: self.names.clone(),
            linked: self.linked.clone(),
            rules: self.rules.clone(),
            own_names: self.own_names.clone(),
            ..Sheet::default()
        }
    }

    pub(crate) fn forget(&self) {
        if let Some(f) = &self.functions {
            f.changed();
        }
        self.memo.borrow_mut().clear();
        *self.areas.borrow_mut() = Default::default();
        self.arrays.borrow_mut().clear();
        self.spills.borrow_mut().clear();
        self.warm.set(false);
    }

    /// The values of an area that another formula read before.
    pub(crate) fn area_kept(&self, a: &crate::parser::Area) -> Option<std::sync::Arc<[Option<Val>]>> {
        self.areas.borrow().0.get(&(a.r1, a.c1, a.r2, a.c2)).cloned()
    }

    /// Keeps the values of an area for the next formula, when all of them are final.
    pub(crate) fn keep_area(&self, a: &crate::parser::Area, cells: &std::sync::Arc<[Option<Val>]>) {
        const LEAST: usize = 64;
        const MOST: usize = 4_000_000;
        let n = cells.len();
        if n < LEAST || self.unfinished(a) {
            return;
        }
        let mut kept = self.areas.borrow_mut();
        if kept.1 + n > MOST {
            *kept = Default::default();
        }
        if kept.1 + n <= MOST && kept.0.insert((a.r1, a.c1, a.r2, a.c2), cells.clone()).is_none() {
            kept.1 += n;
        }
    }

    /// Whether a formula in the area has no result yet: it is being evaluated, or an array can still fill its cells.
    fn unfinished(&self, a: &crate::parser::Area) -> bool {
        let memo = self.memo.borrow();
        let open = |k: &(u32, u32), t: &String| t.starts_with('=') && !memo.contains_key(k);
        let size = u64::from(a.r2 - a.r1 + 1) * u64::from(a.c2 - a.c1 + 1);
        if size < self.cells.len() as u64 {
            (a.r1..=a.r2).any(|r| (a.c1..=a.c2).any(|c| self.cells.get(&(r, c)).is_some_and(|t| open(&(r, c), t))))
        } else {
            self.cells.iter().any(|(k, t)| (a.r1..=a.r2).contains(&k.0) && (a.c1..=a.c2).contains(&k.1) && open(k, t))
        }
    }

    /// Evaluates a cell. Formula results are memoised until the next change; a cell that refers back to itself (directly or through
    /// others) is `#CIRC!`, found with the set of cells being evaluated, so a long legitimate chain such as a running total is fine.
    pub(crate) fn eval(&self, r: u32, c: u32) -> Val {
        self.eval_in(r, c, None)
    }

    /// Evaluates a cell with the other sheets of its workbook in reach ("Sales!B2"); without them such references are #REF!.
    pub(crate) fn eval_in(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Val {
        let t: &str = self.cells.get(&(r, c)).map(String::as_str).unwrap_or("");
        if let Some(f) = t.strip_prefix('=') {
            if self.memo_book.get() != book.is_some() {
                self.forget();
                self.memo_book.set(book.is_some());
            }
            let d = DEPTH.with(Cell::get);
            if !self.warm.get() && d == 0 {
                self.warm_up(book);
            }
            if let Some(v) = self.memo.borrow().get(&(r, c)) {
                return v.clone();
            }
            let v = self.step(f, r, c, book);
            return if d == 0 && CUT.with(Cell::get).is_some() { self.go_on(r, c, book) } else { v };
        }
        if t.is_empty() {
            // An array of a formula that was not calculated yet can cover this cell.
            if !self.warm.get() && DEPTH.with(Cell::get) == 0 {
                self.warm_up(book);
            }
            if let Some(v) = self.spilled(r, c, book) {
                return v;
            }
            // A cell of an array whose formula cannot be calculated here: what the file has for it.
            if let Some(v) = self.saved_values.get(&(r, c)).filter(|_| self.in_fixed(r, c)) {
                return Val::from_value(v.clone());
            }
        }
        // A leading apostrophe marks text that would otherwise read as a number, TRUE/FALSE or a formula ("'00123").
        if let Some(text) = t.strip_prefix('\'') {
            return Val::Text(text.to_string());
        }
        if let Some(n) = parse_number(t) {
            return Val::Num(n);
        }
        if t.eq_ignore_ascii_case("true") {
            Val::Bool(true)
        } else if t.eq_ignore_ascii_case("false") {
            Val::Bool(false)
        } else if t.starts_with('#') && crate::formula_text::ERRORS.contains(&t) {
            Val::Err(t.to_string())
        } else {
            Val::Text(t.to_string())
        }
    }

    /// The value of a formula ("=...") as if it stood in the cell (r, c). An array gives its first value.
    pub(crate) fn calc(&self, f: &str, r: u32, c: u32, book: Option<&[Sheet]>) -> Value {
        let _work = crate::parser::work_begin();
        if self.memo_book.get() != book.is_some() {
            self.forget();
            self.memo_book.set(book.is_some());
        }
        let out = crate::stack::guarded(|| Parser::at(f.strip_prefix('=').unwrap_or(f), self, book, r, c).run());
        match out {
            Ok(Val::Grid(g)) => g.get(0, 0).into_value(),
            Ok(v) => v.into_value(),
            Err(code) => Value::Error(code),
        }
    }

    /// First evaluation after a change: every formula in row-major order, so references to cells above or to the left are cached.
    /// When a formula spills an array, formulas evaluated before it may have read the covered cells as empty: then every formula is
    /// evaluated once more with the arrays known (at most three rounds).
    fn warm_up(&self, book: Option<&[Sheet]>) {
        self.warm.set(true);
        // One limit for the whole recalculation (see parser::WORK_BUDGET), so the time it takes has a bound.
        let _work = crate::parser::work_begin();
        let mut keys: Vec<(u32, u32)> = self.cells.iter().filter(|(_, v)| v.starts_with('=')).map(|(&k, _)| k).collect();
        keys.sort_unstable();
        for round in 0..3 {
            let before = self.spills.borrow().clone();
            for &(r, c) in &keys {
                self.eval_in(r, c, book);
            }
            if *self.spills.borrow() == before || round == 2 {
                break;
            }
            self.memo.borrow_mut().clear();
            *self.areas.borrow_mut() = Default::default();
        }
        crate::sheet_calc::go_round(self, &keys, book);
    }

    fn address(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    /// Calculates the formula `f` of a cell and keeps its value, unless a chain on the way got too long (`CUT`).
    fn step(&self, f: &str, r: u32, c: u32, book: Option<&[Sheet]>) -> Val {
        let d = DEPTH.with(Cell::get);
        if self.rules.rounds.is_some() && self.evaluating.borrow().contains(&(r, c)) {
            // The value of the last round: at first what the file has.
            let first = || self.saved_values.get(&(r, c)).map_or(Val::Num(0.0), |v| Val::from_value(v.clone()));
            return self.rounds.borrow_mut().entry((r, c)).or_insert_with(first).clone();
        }
        if CUT.with(Cell::get).is_some() || self.evaluating.borrow().contains(&(r, c)) {
            return Val::Err("#CIRC!".into());
        }
        if d >= MAX_DEPTH || d > 0 && crate::stack::tight() {
            CUT.with(|x| x.set(Some((self.address(), r, c))));
            return Val::Err("#CIRC!".into());
        }
        self.evaluating.borrow_mut().insert((r, c));
        DEPTH.with(|x| x.set(d + 1));
        let refused = crate::parser::work_refused();
        let (out, place) = crate::stack::guarded(|| {
            let mut p = Parser::at(f, self, book, r, c);
            let v = p.run();
            // A formula that takes one value: of a reference it is the cell in its row or column (=INDIRECT("Sales[Name]")).
            let place = if self.fixed.get(&(r, c)).is_some_and(|size| size.0 == 0) && matches!(v, Ok(Val::Grid(_))) { p.area_read(0).map(|a| p.crossing(&a)) } else { None };
            (v, place)
        });
        let out = place.unwrap_or(out);
        // A range or array this formula needed was past the recalculation's limit: its value is not known.
        let out = if crate::parser::work_refused() != refused { Err("#CALC!".to_string()) } else { out };
        DEPTH.with(|x| x.set(d));
        self.evaluating.borrow_mut().remove(&(r, c));
        if CUT.with(Cell::get).is_some() {
            return Val::Err("#CIRC!".into());
        }
        // No "-0".
        let out = out.map(|v| if let Val::Num(n) = v { Val::Num(n + 0.0) } else { v });
        let v = match out {
            Ok(Val::Num(n)) if !n.is_finite() => Val::Err("#NUM!".into()),
            Ok(v) => match (v, self.fixed.get(&(r, c))) {
                (Val::Grid(g), Some((0, _))) => match g.get(0, 0) {
                    Val::Blank => Val::Num(0.0),
                    v => v,
                },
                (v, Some(&(rows, cols))) if rows > 0 && (rows, cols) != (1, 1) => self.spill(r, c, stretch(&v, rows as usize, cols as usize)),
                (Val::Grid(g), Some(_)) => g.get(0, 0),
                (Val::Grid(g), None) => self.spill(r, c, g),
                (v, _) => v,
            },
            Err(code) => Val::Err(code),
        };
        let v = match (&v, self.saved_values.get(&(r, c))) {
            (Val::Err(code), Some(saved)) if matches!(code.as_str(), "#NAME?" | "#ERR!" | "#REF!" | "#CALC!") => Val::from_value(saved.clone()),
            _ => v,
        };
        self.memo.borrow_mut().insert((r, c), v.clone());
        v
    }

    /// The value of a cell whose chain of formulas is too long to follow at once: first the cell where it was cut, and from there
    /// back to this one. The cells that wait count as being calculated, so one that comes back to them finds a circle.
    fn go_on(&self, r: u32, c: u32, book: Option<&[Sheet]>) -> Val {
        let find = |at: usize| if at == self.address() { Some(self) } else { book.and_then(|b| b.iter().find(|s| s.address() == at)) };
        let circle = || Val::Err("#CIRC!".into());
        let mut open: Vec<Place3> = vec![(self.address(), r, c)];
        let mut last = circle();
        while let Some(next) = CUT.with(Cell::take) {
            if let Some((s, r, c)) = open.last().and_then(|o| Some((find(o.0)?, o.1, o.2))) {
                s.evaluating.borrow_mut().insert((r, c));
            }
            open.push(next);
            while let Some(&(s, r, c)) = open.last() {
                if let Some(s) = find(s) {
                    s.evaluating.borrow_mut().remove(&(r, c));
                    let known = s.memo.borrow().get(&(r, c)).cloned();
                    last = match (known, s.cells.get(&(r, c)).and_then(|t| t.strip_prefix('='))) {
                        (Some(v), _) => v,
                        (None, Some(f)) => s.step(f, r, c, book),
                        (None, None) => circle(),
                    };
                    if CUT.with(Cell::get).is_some() {
                        break;
                    }
                }
                open.pop();
            }
        }
        last
    }

    /// Whether formulas of the sheet go round in a circle.
    pub(crate) fn goes_round(&self) -> bool {
        !self.rounds.borrow().is_empty()
    }

    /// Takes the values of this round for the next one, and says how far the last ones moved. None: no circle.
    pub(crate) fn next_round(&self, step: fn(&Val, &Val) -> f64) -> Option<f64> {
        let memo = self.memo.borrow();
        let mut last = self.rounds.borrow_mut();
        let mut moved = None;
        for (k, old) in last.iter_mut() {
            if let Some(new) = memo.get(k) {
                moved = Some(step(old, new).max(moved.unwrap_or(0.0)));
                *old = new.clone();
            }
        }
        moved
    }

    /// Drops the values of a round.
    pub(crate) fn drop_round(&self) {
        self.memo.borrow_mut().clear();
        *self.areas.borrow_mut() = Default::default();
    }

    /// Evaluated value of a cell, with the other sheets of its workbook in reach.
    pub fn value_in(&self, r: u32, c: u32, book: &[Sheet]) -> Value {
        self.eval_in(r, c, Some(book)).into_value()
    }

    /// Text as shown in the grid (number format applied), with the other sheets of its workbook in reach.
    pub fn shown_in(&self, r: u32, c: u32, book: &[Sheet]) -> String {
        match self.value_in(r, c, book) {
            Value::Number(n) if n == 0.0 && self.hide_zeros => String::new(),
            Value::Number(n) => self.fmt_number(r, c, n),
            v => self.fmt_text(r, c, v),
        }
    }

    /// Evaluated value of a cell.
    pub fn value(&self, r: u32, c: u32) -> Value {
        self.eval(r, c).into_value()
    }

    /// Text as shown with the General number format.
    pub fn display(&self, r: u32, c: u32) -> String {
        self.value(r, c).display()
    }

    /// Structural edits keep formulas pointing at the same cells: references at or after the change move, a range grows or shrinks
    /// when the change falls inside it, a reference to a deleted cell becomes #REF!. Charts move the same way. Same rules as Kotlin.
    pub(crate) fn shift(&mut self, by_row: bool, at: u32, insert: bool) {
        self.changed();
        let fix = |v: &str| -> String {
            crate::refs::rewrite_refs(v, |r1, c1, r2, c2| moved_range(by_row, at, insert, [r1, c1, r2, c2]))
        };
        let mv = |r: u32, c: u32| -> Option<(u32, u32)> {
            let v = if by_row { r } else { c };
            let nv = if insert { if v >= at { v + 1 } else { v } } else if v == at { return None } else if v > at { v - 1 } else { v };
            Some(if by_row { (nv, c) } else { (r, nv) })
        };
        let span = |a: u32, b: u32| moved_span(a, b, at, insert);
        let old = std::mem::take(&mut self.cells);
        for ((r, c), v) in old {
            if let Some(k) = mv(r, c) {
                let nv = if v.starts_with('=') {
                    fix(&v)
                } else {
                    v
                };
                self.cells.insert(k, nv);
            }
        }
        let old = std::mem::take(&mut self.fmts);
        for ((r, c), v) in old {
            if let Some(k) = mv(r, c) {
                self.fmts.insert(k, v);
            }
        }
        self.bands.shift(by_row, at, insert);
        self.kept.shift(by_row, at, insert);
        // The filter moves with its header row / columns; deleting its header row or all its columns removes it.
        self.filter = self.filter.take().and_then(|f| f.shifted(by_row, at, insert));
        if !by_row {
            // Column widths move with their columns; a deleted column's width goes.
            let old = std::mem::take(&mut self.col_widths);
            for (c, w) in old {
                let nc = if insert { if c >= at { Some(c + 1) } else { Some(c) } } else if c == at { None } else if c > at { Some(c - 1) } else { Some(c) };
                if let Some(nc) = nc {
                    self.col_widths.insert(nc, w);
                }
            }
        }
        // Merged ranges grow, shrink and move like ranges in formulas; one that shrinks to a single cell is dropped.
        let old = std::mem::take(&mut self.merges);
        for m in old {
            let moved = if by_row { span(m[0], m[2]).map(|(a, b)| [a, m[1], b, m[3]]) } else { span(m[1], m[3]).map(|(a, b)| [m[0], a, m[2], b]) };
            if let Some(n) = moved.filter(|n| n[0] != n[2] || n[1] != n[3]) {
                self.merges.push(n);
            }
        }
        // Conditional formats grow, shrink and move with their range; one whose rows or columns are all deleted goes.
        let old = std::mem::take(&mut self.cond);
        for mut cr in old {
            let moved = if by_row { span(cr.r1, cr.r2).map(|(a, b)| { cr.r1 = a; cr.r2 = b; }) } else { span(cr.c1, cr.c2).map(|(a, b)| { cr.c1 = a; cr.c2 = b; }) };
            if moved.is_some() {
                // The formula of a rule moves as the formulas in cells do.
                cr.fix(&fix);
                self.cond.push(cr);
            }
        }
        let old = std::mem::take(&mut self.validations);
        for mut v in old {
            let moved = if by_row { span(v.r1, v.r2).map(|(a, b)| { v.r1 = a; v.r2 = b; }) } else { span(v.c1, v.c2).map(|(a, b)| { v.c1 = a; v.c2 = b; }) };
            if moved.is_some() {
                // The cells that hold the choices of a list, or the limits, can move too.
                v.fix(&fix);
                self.validations.push(v);
            }
        }
        // Hidden rows/columns, heights, outline levels, notes, custom formats and sparklines move the same way.
        {
            let mv_set = |set: &mut std::collections::BTreeSet<u32>| {
                let old = std::mem::take(set);
                for v in old {
                    if insert { set.insert(if v >= at { v + 1 } else { v }); }
                    else if v != at { set.insert(if v > at { v - 1 } else { v }); }
                }
            };
            if by_row { mv_set(&mut self.hidden_rows); } else { mv_set(&mut self.hidden_cols); }
            let mv_map = |map: &mut HashMap<u32, f32>| {
                let old = std::mem::take(map);
                for (v, h) in old {
                    if insert { map.insert(if v >= at { v + 1 } else { v }, h); }
                    else if v != at { map.insert(if v > at { v - 1 } else { v }, h); }
                }
            };
            if by_row { mv_map(&mut self.row_heights); }
            let mv_outline = |map: &mut HashMap<u32, u8>| {
                let old = std::mem::take(map);
                for (v, l) in old {
                    if insert { map.insert(if v >= at { v + 1 } else { v }, l); }
                    else if v != at { map.insert(if v > at { v - 1 } else { v }, l); }
                }
            };
            if by_row { mv_outline(&mut self.row_outline); } else { mv_outline(&mut self.col_outline); }
            let mv_cells = |map: &mut std::collections::BTreeMap<(u32, u32), String>| {
                let old = std::mem::take(map);
                for ((r, c), v) in old {
                    if let Some(k) = mv(r, c) { map.insert(k, v); }
                }
            };
            self.extras = std::mem::take(&mut self.extras).into_iter().filter_map(|((r, c), v)| Some((mv(r, c)?, v))).collect();
            mv_cells(&mut self.comments);
            mv_cells(&mut self.num_fmt_text);
            let old = std::mem::take(&mut self.saved_values);
            for ((r, c), v) in old {
                if let Some(k) = mv(r, c) { self.saved_values.insert(k, v); }
            }
            let old = std::mem::take(&mut self.fixed);
            for ((r, c), v) in old {
                if let Some(k) = mv(r, c) { self.fixed.insert(k, v); }
            }
            let old = std::mem::take(&mut self.sparklines);
            for mut sp in old {
                let anchor = mv(sp.r, sp.c);
                let moved = if by_row { span(sp.r1, sp.r2).map(|(a, b)| { sp.r1 = a; sp.r2 = b; }) } else { span(sp.c1, sp.c2).map(|(a, b)| { sp.c1 = a; sp.c2 = b; }) };
                if let (Some((r, c)), Some(())) = (anchor, moved) {
                    sp.r = r; sp.c = c;
                    self.sparklines.push(sp);
                }
            }
        }
        let old = std::mem::take(&mut self.charts);
        let place = |r: &mut u32, c: &mut u32| {
            let v = if by_row { r } else { c };
            if insert && *v >= at { *v += 1 } else if !insert && *v > at { *v -= 1 }
        };
        for p in &mut self.pictures {
            place(&mut p.row, &mut p.col);
        }
        for o in &mut self.objects {
            place(&mut o.place.row, &mut o.place.col);
        }
        self.parts.shift(by_row, at, insert, &fix);
        // The references inside the parts of the file have the name of the sheet.
        let own = self.name.clone();
        let part = |f: &str| crate::refs::rewrite_sheet_refs(f, &own, |r1, c1, r2, c2| moved_range(by_row, at, insert, [r1, c1, r2, c2]));
        for k in &mut self.kept_charts {
            place(&mut k.place.row, &mut k.place.col);
            k.follow(part);
        }
        for mut ch in old {
            if let Some(p) = &mut ch.place {
                place(&mut p.row, &mut p.col);
            }
            let was = ch.clone();
            let moved = if by_row { span(ch.r1, ch.r2).map(|(a, b)| { ch.r1 = a; ch.r2 = b; }) } else { span(ch.c1, ch.c2).map(|(a, b)| { ch.c1 = a; ch.c2 = b; }) };
            if moved.is_some() {
                ch.follow(&was, part);
                self.charts.push(ch);
            }
        }
    }

    /// Whether row `r` is shown under the sheet's filter (always true without one, and for the header row and the rows above).
    pub fn row_visible(&self, r: u32) -> bool {
        if self.hidden_rows.contains(&r) {
            return false;
        }
        let Some(f) = &self.filter else { return true };
        // Rows below the used range stay shown (new rows can be typed in), as in Excel.
        r >= self.rows() || f.passes(self, r)
    }

    /// Whether the filter of the sheet hides row `r`. A file can have a filter that Voffice cannot calculate: then the hidden rows
    /// in its area are those of the filter.
    pub(crate) fn filter_hides(&self, r: u32) -> bool {
        let Some(f) = &self.filter else { return false };
        let works = !(f.cols.is_empty() && f.color_cols.is_empty() && f.more.is_empty());
        let in_area = r > f.row && f.last.is_none_or(|l| r <= l);
        works && in_area && (self.hidden_rows.contains(&r) || r < self.rows() && !f.passes(self, r))
    }

    /// Width of column `c` in characters, when it is not the default.
    pub fn col_width(&self, c: u32) -> Option<f32> {
        self.col_widths.get(&c).copied()
    }
    /// Sets (or with None clears) the width of column `c`; widths are kept between 0.5 and 255 characters, as in Excel.
    pub fn set_col_width(&mut self, c: u32, w: Option<f32>) {
        match w {
            Some(w) if w.is_finite() && w > 0.0 => {
                self.col_widths.insert(c, w.clamp(0.5, 255.0));
            }
            _ => {
                self.col_widths.remove(&c);
            }
        }
    }
    /// Every non-default column width as (column, width), by column.
    pub fn col_width_entries(&self) -> Vec<(u32, f32)> {
        let mut v: Vec<_> = self.col_widths.iter().map(|(&c, &w)| (c, w)).collect();
        v.sort_by_key(|e| e.0);
        v
    }

    pub fn insert_row(&mut self, at: u32) {
        self.shift(true, at, true);
    }

    pub fn delete_row(&mut self, at: u32) {
        self.shift(true, at, false);
    }

    pub fn insert_col(&mut self, at: u32) {
        self.shift(false, at, true);
    }

    pub fn delete_col(&mut self, at: u32) {
        self.shift(false, at, false);
    }

    /// Sorts data rows by a column; row 0 stays in place when `header` is true. Rows are compared by their evaluated values (numbers
    /// before text, text case-insensitively, blanks last in both directions) and move whole: values, formats, and formulas, whose
    /// relative references move with their row. Same rules as Kotlin.
    pub fn sort_by(&mut self, col: u32, asc: bool, header: bool) {
        let start = if header { 1 } else { 0 };
        let keys: Vec<Value> = (start..self.rows()).map(|r| self.value(r, col)).collect();
        self.sort_rows(start, keys, asc);
    }

    /// Moves the rows from `start` down into the order of `keys` (one evaluated key per row, row `start` first). Formulas move with
    /// their row. See [`Sheet::sort_by`].
    pub(crate) fn sort_rows(&mut self, start: u32, keys: Vec<Value>, asc: bool) {
        let n = self.rows();
        if n < start + 2 || keys.len() != (n - start) as usize {
            return;
        }
        let cols = self.cols();
        struct RowData { r: u32, key: Value, raw: Vec<String>, fmt: Vec<Option<CellFmt>>, notes: Vec<Option<String>>, numfmts: Vec<Option<String>>, saved: Vec<Option<Value>>, fixed: Vec<Option<(u32, u32)>>, extras: Vec<Option<crate::sheet_extra::Extra>> }
        let mut data: Vec<RowData> = (start..n)
            .zip(keys)
            .map(|(r, key)| RowData { r, key, raw: (0..cols).map(|c| self.raw(r, c)).collect(), fmt: (0..cols).map(|c| self.fmts.get(&(r, c)).copied()).collect(),
                notes: (0..cols).map(|c| self.comments.get(&(r, c)).cloned()).collect(), numfmts: (0..cols).map(|c| self.num_fmt_text.get(&(r, c)).cloned()).collect(),
                saved: (0..cols).map(|c| self.saved_values.get(&(r, c)).cloned()).collect(), fixed: (0..cols).map(|c| self.fixed.get(&(r, c)).copied()).collect(),
                extras: (0..cols).map(|c| self.extras.get(&(r, c)).cloned()).collect() })
            .collect();
        fn blank(v: &Value) -> bool { matches!(v, Value::Text(t) if t.is_empty()) }
        data.sort_by(|a, b| {
            if blank(&a.key) != blank(&b.key) {
                return if blank(&a.key) { Ordering::Greater } else { Ordering::Less };
            }
            let o = match (&a.key, &b.key) {
                (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
                (Value::Number(_), _) => Ordering::Less,
                (_, Value::Number(_)) => Ordering::Greater,
                (x, y) => x.display().to_lowercase().cmp(&y.display().to_lowercase()),
            };
            if asc { o } else { o.reverse() }
        });
        self.changed();
        for (i, row) in data.iter().enumerate() {
            let target = start + i as u32;
            let d = target as i64 - row.r as i64;
            for c in 0..cols {
                let v = &row.raw[c as usize];
                if v.is_empty() { self.cells.remove(&(target, c)); } else {
                    let nv = if v.starts_with('=') && d != 0 { crate::refs::offset_rows(v, d) } else { v.clone() };
                    self.cells.insert((target, c), nv);
                }
                match row.fmt[c as usize] { Some(f) => { self.fmts.insert((target, c), f); } None => { self.fmts.remove(&(target, c)); } }
                match &row.notes[c as usize] { Some(n) => { self.comments.insert((target, c), n.clone()); } None => { self.comments.remove(&(target, c)); } }
                match &row.numfmts[c as usize] { Some(n) => { self.num_fmt_text.insert((target, c), n.clone()); } None => { self.num_fmt_text.remove(&(target, c)); } }
                match &row.saved[c as usize] { Some(v) => { self.saved_values.insert((target, c), v.clone()); } None => { self.saved_values.remove(&(target, c)); } }
                match row.fixed[c as usize] { Some(v) => { self.fixed.insert((target, c), v); } None => { self.fixed.remove(&(target, c)); } }
                match &row.extras[c as usize] { Some(v) => { self.extras.insert((target, c), v.clone()); } None => { self.extras.remove(&(target, c)); } }
            }
        }
    }

}

/// How a file stores a formula; see [`Sheet::stored`].
pub(crate) enum Stored {
    /// As this text.
    Plain(String),
    /// As an array formula with a fixed size (rows, columns).
    Array((u32, u32)),
    /// As a formula that spills, now over this size.
    Spill((u32, u32)),
}

/// The result of an array formula in the cells that the formula fills: one value, row or column repeats; cells past the result
/// are #N/A, and results past the cells do not show.
fn stretch(v: &Val, rows: usize, cols: usize) -> Grid {
    Grid::build(rows, cols, |r, c| match v {
        Val::Grid(g) => {
            let (r, c) = (if g.rows == 1 { 0 } else { r }, if g.cols == 1 { 0 } else { c });
            if r < g.rows && c < g.cols {
                match g.get(r, c) {
                    Val::Blank => Val::Num(0.0),
                    v => v,
                }
            } else {
                Val::Err("#N/A".into())
            }
        }
        v => v.clone(),
    })
}

/// Where rows or columns `a..=b` are after an insert or a delete at `at`; None when they are gone.
fn moved_span(a: u32, b: u32, at: u32, insert: bool) -> Option<(u32, u32)> {
    if insert {
        return Some((if a >= at { a + 1 } else { a }, if b >= at { b + 1 } else { b }));
    }
    let na = if a > at { a - 1 } else { a };
    if b < at {
        return Some((na, b));
    }
    let nb = b.checked_sub(1)?;
    if nb < na || (a == at && b == at) { None } else { Some((na, nb)) }
}

/// Where a range [r1, c1, r2, c2] is after an insert or a delete of row or column `at`; None when all of it is gone.
pub(crate) fn moved_range(by_row: bool, at: u32, insert: bool, [r1, c1, r2, c2]: [u32; 4]) -> Option<[u32; 4]> {
    if by_row {
        moved_span(r1, r2, at, insert).map(|(a, b)| [a, c1, b, c2])
    } else {
        moved_span(c1, c2, at, insert).map(|(a, b)| [r1, a, r2, b])
    }
}

/// The raw cell text for `text` read from a file as text: an apostrophe goes in front when the text would otherwise read
/// as a number, TRUE/FALSE or a formula, or starts with an apostrophe itself. Excel uses the same mark.
pub fn text_raw(text: &str) -> std::borrow::Cow<'_, str> {
    let marked = text.starts_with(['=', '\''])
        || parse_number(text).is_some()
        || text.eq_ignore_ascii_case("true")
        || crate::formula_text::ERRORS.contains(&text)
        || text.eq_ignore_ascii_case("false");
    if marked { format!("'{text}").into() } else { text.into() }
}
