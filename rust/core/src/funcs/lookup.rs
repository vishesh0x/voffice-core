//! Lookup, reference and dynamic-array functions: XLOOKUP / XMATCH / INDEX with all their modes, references (ROW, ADDRESS,
//! OFFSET, INDIRECT...), array shaping (SORT, FILTER, UNIQUE, VSTACK, TAKE...), matrices and the LAMBDA helpers (MAP, REDUCE...).
//!
//! Arrays keep empty cells as `None`; a spilled empty cell shows 0, as in Excel. Sorting and comparing follow Excel's order:
//! numbers, then text (without case), then FALSE / TRUE, then errors; empty cells always last.

use super::base::{self, boolean, cell_in_array, cell_out, err, grid, order, wild};
use super::Ctx;
use crate::parser::{lift1, spread, spread_size, Area, Grid, Lambda, Parser, Val, R};
use crate::refs::{col_name, parse_ref};
use std::cmp::Ordering;
use std::collections::HashMap;

/// The functions of this group that work on single values (see `super::elementwise`).
pub(crate) const ELEMENTWISE: &[&str] = &["ADDRESS", "HYPERLINK"];

/// Formula autocomplete: name, syntax and a short description of each function of this file.
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("ROW", "ROW([reference])", "The row number of a cell, or the row numbers of a range."),
    ("COLUMN", "COLUMN([reference])", "The column number of a cell, or the column numbers of a range."),
    ("ADDRESS", "ADDRESS(row, column, [abs_num], [a1], [sheet_text])", "A cell address as text, such as $B$3."),
    ("OFFSET", "OFFSET(reference, rows, cols, [height], [width])", "The values of a range moved from a reference."),
    ("INDIRECT", "INDIRECT(ref_text, [a1])", "The values at a reference given as text."),
    ("AREAS", "AREAS(reference)", "The number of areas in a reference."),
    ("FORMULATEXT", "FORMULATEXT(reference)", "The formula of a cell as text."),
    ("ISFORMULA", "ISFORMULA(reference)", "TRUE when a cell holds a formula."),
    ("HYPERLINK", "HYPERLINK(link_location, [friendly_name])", "A link; shows the friendly name or the link."),
    ("INDEX", "INDEX(array, row_num, [column_num], [area_num])", "The value at a row and column; 0 gives a whole row or column."),
    ("CHOOSE", "CHOOSE(index_num, value1, [value2], ...)", "The value at a position in a list of values."),
    (
        "VLOOKUP",
        "VLOOKUP(lookup_value, table_array, col_index_num, [range_lookup])",
        "Finds a value in the first column of a table.",
    ),
    (
        "HLOOKUP",
        "HLOOKUP(lookup_value, table_array, row_index_num, [range_lookup])",
        "Finds a value in the first row of a table.",
    ),
    ("MATCH", "MATCH(lookup_value, lookup_array, [match_type])", "The position of a value in a row or column."),
    (
        "XMATCH",
        "XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])",
        "The position of a value, with more match modes.",
    ),
    (
        "XLOOKUP",
        "XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])",
        "Finds a value and returns the matching item, row or column.",
    ),
    (
        "LOOKUP",
        "LOOKUP(lookup_value, lookup_vector, [result_vector])",
        "Finds the last value not greater than a value in sorted data.",
    ),
    ("UNIQUE", "UNIQUE(array, [by_col], [exactly_once])", "The distinct rows or columns of an array."),
    ("FILTER", "FILTER(array, include, [if_empty])", "The rows or columns of an array that meet a condition."),
    ("SORT", "SORT(array, [sort_index], [sort_order], [by_col])", "An array sorted by one or more of its columns."),
    ("SORTBY", "SORTBY(array, by_array1, [sort_order1], ...)", "An array sorted by other arrays."),
    ("TRANSPOSE", "TRANSPOSE(array)", "Swaps the rows and columns of an array."),
    ("SEQUENCE", "SEQUENCE(rows, [columns], [start], [step])", "An array of numbers in sequence."),
    ("RANDARRAY", "RANDARRAY([rows], [columns], [min], [max], [integer])", "An array of random numbers."),
    ("VSTACK", "VSTACK(array1, [array2], ...)", "Puts arrays one below the other."),
    ("HSTACK", "HSTACK(array1, [array2], ...)", "Puts arrays side by side."),
    ("TOCOL", "TOCOL(array, [ignore], [scan_by_column])", "An array as one column."),
    ("TOROW", "TOROW(array, [ignore], [scan_by_column])", "An array as one row."),
    ("WRAPROWS", "WRAPROWS(vector, wrap_count, [pad_with])", "Wraps a row or column into rows."),
    ("WRAPCOLS", "WRAPCOLS(vector, wrap_count, [pad_with])", "Wraps a row or column into columns."),
    ("TAKE", "TAKE(array, rows, [columns])", "The first or last rows and columns of an array."),
    ("DROP", "DROP(array, rows, [columns])", "An array without its first or last rows and columns."),
    ("CHOOSEROWS", "CHOOSEROWS(array, row_num1, [row_num2], ...)", "The given rows of an array."),
    ("CHOOSECOLS", "CHOOSECOLS(array, col_num1, [col_num2], ...)", "The given columns of an array."),
    ("EXPAND", "EXPAND(array, rows, [columns], [pad_with])", "Makes an array bigger, filling the new cells."),
    ("MMULT", "MMULT(array1, array2)", "The matrix product of two arrays."),
    ("MINVERSE", "MINVERSE(array)", "The inverse of a square matrix."),
    ("MDETERM", "MDETERM(array)", "The determinant of a square matrix."),
    ("MUNIT", "MUNIT(dimension)", "The identity matrix of a size."),
    ("GETPIVOTDATA", "GETPIVOTDATA(data_field, pivot_table, [field1, item1], ...)", "A value from a pivot table's cells: the total of data_field, or the value for the items named."),
    ("FLATTEN", "FLATTEN(range1, [range2], ...)", "All values of the ranges in one column."),
    ("ARRAYFORMULA", "ARRAYFORMULA(array_formula)", "The result of a formula over arrays."),
    ("MAP", "MAP(array1, [array2], ..., lambda)", "Applies a LAMBDA to each value of arrays."),
    ("REDUCE", "REDUCE([initial_value], array, lambda)", "Combines the values of an array into one value."),
    ("SCAN", "SCAN([initial_value], array, lambda)", "Each step of combining the values of an array."),
    ("BYROW", "BYROW(array, lambda)", "Applies a LAMBDA to each row of an array."),
    ("BYCOL", "BYCOL(array, lambda)", "Applies a LAMBDA to each column of an array."),
    ("MAKEARRAY", "MAKEARRAY(rows, columns, lambda)", "An array of values made by a LAMBDA."),
    ("ISOMITTED", "ISOMITTED(argument)", "TRUE when a LAMBDA argument was left out."),
];

/// Excel's sheet size.
const MAX_ROW: i64 = 1_048_576;
const MAX_COL: i64 = 16_384;
/// The largest array a function makes (the same limit as a range).
const MAX_CELLS: i64 = 4_000_000;

type Func = fn(&[Val], &Ctx) -> R<Val>;

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let mut name = name;
    while let Some(n) = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")) {
        name = n;
    }
    let f: Func = match name {
        "ROW" => |a, cx| row_col(a, cx, true),
        "COLUMN" => |a, cx| row_col(a, cx, false),
        "ADDRESS" => |a, _| address(a),
        "OFFSET" => offset,
        "MULTIPLE.OPERATIONS" => crate::sheet_whatif::operations,
        "INDIRECT" => indirect,
        "AREAS" => areas,
        "SINGLE" => at_sign,
        "ANCHORARRAY" => anchor_array,
        "FORMULATEXT" => |a, cx| formula_info(a, cx, true),
        "ISFORMULA" => |a, cx| formula_info(a, cx, false),
        "HYPERLINK" => hyperlink,
        "INDEX" => index,
        // Base MATCH / VLOOKUP / HLOOKUP, once for each value of an array of lookup values (=MATCH({"a";"b"}, A:A, 0) spills).
        "MATCH" | "VLOOKUP" | "HLOOKUP" if matches!(args.first(), Some(Val::Grid(g)) if g.rows * g.cols > 1) => {
            return Some(lift1(&args[0], &|x| {
                let mut one = args.to_vec();
                one[0] = x.clone();
                base::call(name, &one)
            }));
        }
        "CHOOSE" if matches!(args.first(), Some(Val::Grid(g)) if g.rows * g.cols > 1) => |a, _| choose(a),
        "CHOOSE" => |a, cx| {
            if let Some(area) = a.first().and_then(|v| Parser::num(v).ok()).filter(|k| *k >= 1.0).and_then(|k| cx.area(k as usize)) {
                cx.gives(area.clone());
            }
            base::call("CHOOSE", a)
        },
        "XMATCH" => |a, _| xmatch(a),
        "XLOOKUP" => xlookup,
        "LOOKUP" => |a, _| lookup(a),
        "UNIQUE" => |a, _| unique(a),
        "FILTER" => filter,
        "SORT" => |a, _| sort(a),
        "SORTBY" => |a, _| sortby(a),
        "TRANSPOSE" => |a, _| transpose(a),
        "SEQUENCE" => |a, _| sequence(a),
        "RANDARRAY" => |a, _| randarray(a),
        "VSTACK" => |a, _| stack(a, true),
        "HSTACK" => |a, _| stack(a, false),
        "TOCOL" => |a, _| to_line(a, true),
        "TOROW" => |a, _| to_line(a, false),
        "WRAPROWS" => |a, cx| wrap(a, cx, true),
        "WRAPCOLS" => |a, cx| wrap(a, cx, false),
        "TAKE" => |a, _| take_drop(a, true),
        "DROP" => |a, _| take_drop(a, false),
        "CHOOSEROWS" => |a, _| choose_lines(a, true),
        "CHOOSECOLS" => |a, _| choose_lines(a, false),
        "EXPAND" => expand,
        "MMULT" => |a, _| mmult(a),
        "MINVERSE" => |a, _| minverse(a),
        "MDETERM" => |a, _| mdeterm(a),
        "MUNIT" => |a, _| munit(a),
        "GETPIVOTDATA" => getpivotdata,
        "FLATTEN" => |a, _| flatten(a),
        "ARRAYFORMULA" => |a, _| arg(a, 0).cloned(),
        "MAP" => map,
        "REDUCE" => |a, cx| reduce(a, cx, false),
        "SCAN" => |a, cx| reduce(a, cx, true),
        "BYROW" => |a, cx| by_line(a, cx, true),
        "BYCOL" => |a, cx| by_line(a, cx, false),
        "MAKEARRAY" => make_array,
        "ISOMITTED" => isomitted,
        _ => return None,
    };
    Some(f(args, cx))
}

// ---------------------------------------------------------------------------------------------------------------------------
// Helpers

/// Argument `k` (a missing required argument is a formula error).
fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}

/// An optional argument: None when it is left out or empty (=SEQUENCE(3,,10)).
fn opt(args: &[Val], k: usize) -> Option<&Val> {
    match args.get(k) {
        None | Some(Val::Blank) => None,
        Some(v) => Some(v),
    }
}

/// An optional argument that may be an empty cell: left out or an empty argument is None, a reference to an empty cell is its
/// value (XLOOKUP's if_not_found, FILTER's if_empty, pad_with).
fn given<'v>(args: &'v [Val], k: usize, cx: &Ctx) -> Option<&'v Val> {
    match args.get(k) {
        None => None,
        Some(Val::Blank) if cx.area(k).is_none() => None,
        Some(v) => Some(v),
    }
}

/// A whole number argument, truncated toward zero as Excel does for counts and positions.
fn int(v: &Val) -> R<i64> {
    let d = Parser::num(v)?;
    if !d.is_finite() || d.abs() > 2_147_483_647.0 {
        return err("#NUM!");
    }
    Ok(d.trunc() as i64)
}

fn opt_int(args: &[Val], k: usize, default: i64) -> R<i64> {
    opt(args, k).map_or(Ok(default), int)
}

fn opt_bool(args: &[Val], k: usize, default: bool) -> R<bool> {
    opt(args, k).map_or(Ok(default), boolean)
}

/// The whole numbers in a value or an array (sort indexes, row numbers).
fn ints(v: &Val) -> R<Vec<i64>> {
    match v {
        Val::Grid(g) => g
            .cells
            .iter()
            .map(|c| match c {
                Some(x) => int(x),
                None => Ok(0),
            })
            .collect(),
        x => Ok(vec![int(x)?]),
    }
}

/// An argument as a grid, an error value being one cell (VSTACK(1/0) holds the error).
fn as_grid(v: &Val) -> Grid {
    match v {
        Val::Grid(g) => g.clone(),
        Val::Blank => Grid { rows: 1, cols: 1, cells: [None].into() },
        x => Grid { rows: 1, cols: 1, cells: [Some(x.clone())].into() },
    }
}

/// A grid of `rows` x `cols` filled by `f(r, c)`, keeping empty cells empty.
fn make(rows: usize, cols: usize, mut f: impl FnMut(usize, usize) -> Option<Val>) -> Grid {
    let mut cells = Vec::with_capacity(rows * cols);
    for r in 0..rows {
        for c in 0..cols {
            cells.push(f(r, c));
        }
    }
    Grid { rows, cols, cells: cells.into() }
}

/// A result array; one cell is that cell's value.
fn out(g: Grid) -> Val {
    if g.rows == 1 && g.cols == 1 {
        return cell_out(&g.cells[0]);
    }
    Val::Grid(g)
}

/// The size of an array a function makes: a negative size is #VALUE!, an empty one #CALC!, a too large one #VALUE! / #NUM!.
fn size(rows: i64, cols: i64) -> R<(usize, usize)> {
    if rows < 0 || cols < 0 {
        return err("#VALUE!");
    }
    if rows == 0 || cols == 0 {
        return err("#CALC!");
    }
    if rows > MAX_ROW || cols > MAX_COL {
        return err("#VALUE!");
    }
    if rows * cols > MAX_CELLS {
        return err("#NUM!");
    }
    Ok((rows as usize, cols as usize))
}

fn is_blank(c: &Option<Val>) -> bool {
    matches!(c, None | Some(Val::Blank))
}

/// A cell made ready for sorting and comparing: text in lower case, computed once.
enum Key {
    N(f64),
    T(String),
    B(bool),
    E,
    Blank,
}

fn key_of(c: Option<&Val>) -> Key {
    match c {
        None | Some(Val::Blank) => Key::Blank,
        Some(Val::Num(n)) => Key::N(*n),
        Some(Val::Text(t)) => Key::T(t.to_lowercase()),
        Some(Val::Bool(b)) => Key::B(*b),
        Some(_) => Key::E,
    }
}

fn rank(k: &Key) -> u8 {
    match k {
        Key::N(_) => 0,
        Key::T(_) => 1,
        Key::B(_) => 2,
        Key::E => 3,
        Key::Blank => 4,
    }
}

/// Excel's sort order: numbers < text (without case) < FALSE < TRUE < errors; `desc` turns it round; empty cells stay last.
fn key_cmp(a: &Key, b: &Key, desc: bool) -> Ordering {
    let o = match (a, b) {
        (Key::Blank, Key::Blank) => return Ordering::Equal,
        (Key::Blank, _) => return Ordering::Greater,
        (_, Key::Blank) => return Ordering::Less,
        (Key::N(x), Key::N(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Key::T(x), Key::T(y)) => x.cmp(y),
        (Key::B(x), Key::B(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    };
    if desc {
        o.reverse()
    } else {
        o
    }
}

/// Appends a text that is the same for two cells exactly when UNIQUE counts them as the same (text without case).
fn push_key(c: &Option<Val>, out: &mut String) {
    use std::fmt::Write;
    match c {
        None | Some(Val::Blank) => out.push('_'),
        Some(Val::Num(n)) => {
            let n = if *n == 0.0 { 0.0 } else { *n };
            let _ = write!(out, "n{:x}", n.to_bits());
        }
        Some(Val::Text(t)) => {
            out.push('t');
            out.extend(t.chars().flat_map(char::to_lowercase));
        }
        Some(Val::Bool(b)) => out.push_str(if *b { "b1" } else { "b0" }),
        Some(Val::Err(e)) => {
            out.push('e');
            out.push_str(e);
        }
        Some(_) => out.push('?'),
    }
    out.push('\u{1}');
}

// ---------------------------------------------------------------------------------------------------------------------------
// References

/// ROW / COLUMN: the formula's own row or column with no argument; one number for a cell, an array of numbers for a range
/// (a column of row numbers, a row of column numbers).
fn row_col(args: &[Val], cx: &Ctx, row: bool) -> R<Val> {
    if args.is_empty() {
        return Ok(Val::Num((if row { cx.row() } else { cx.col() }) as f64 + 1.0));
    }
    let a = reference(args, cx, 0)?;
    let (lo, hi) = if row { (a.r1, a.r2) } else { (a.c1, a.c2) };
    if lo == hi {
        return Ok(Val::Num(lo as f64 + 1.0));
    }
    let n = (hi - lo + 1) as usize;
    let (rows, cols) = if row { (n, 1) } else { (1, n) };
    Ok(Val::Grid(Grid::build(rows, cols, |r, c| Val::Num((lo as usize + r + c) as f64 + 1.0))))
}

/// How a sheet name is written before "!": bare when it is a plain word that cannot be read as a cell, else in quotes.
fn quote_sheet(name: &str) -> String {
    let plain = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    let up = name.to_uppercase();
    let r1c1 = (up.starts_with('R') && up[1..].starts_with(|c: char| c.is_ascii_digit() || c == 'C'))
        || (up.starts_with('C') && up[1..].chars().all(|c| c.is_ascii_digit()));
    if plain && parse_ref(name).is_none() && !r1c1 {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// ADDRESS(row, column, [abs_num], [a1], [sheet_text]): abs_num 1 $A$1, 2 A$1, 3 $A1, 4 A1; a1 FALSE gives R1C1 style
/// (R2C[3] for a relative column). An empty sheet_text adds no sheet (as LibreOffice).
fn address(args: &[Val]) -> R<Val> {
    let r = int(arg(args, 0)?)?;
    let c = int(arg(args, 1)?)?;
    let abs = opt_int(args, 2, 1)?;
    let a1 = opt_bool(args, 3, true)?;
    let sheet = opt(args, 4).map(Parser::text).transpose()?;
    if !(1..=4).contains(&abs) || r < 1 || c < 1 || r > MAX_ROW || c > MAX_COL {
        return err("#VALUE!");
    }
    let (row_abs, col_abs) = (abs == 1 || abs == 2, abs == 1 || abs == 3);
    let body = if a1 {
        format!("{}{}{}{}", if col_abs { "$" } else { "" }, col_name(c as u32 - 1), if row_abs { "$" } else { "" }, r)
    } else {
        let part = |n: i64, abs: bool| if abs { n.to_string() } else { format!("[{n}]") };
        format!("R{}C{}", part(r, row_abs), part(c, col_abs))
    };
    Ok(Val::Text(match sheet {
        Some(s) if !s.is_empty() => format!("{}{}{}", quote_sheet(&s), if super::search::rules().odf && a1 { '.' } else { '!' }, body),
        _ => body,
    }))
}

/// The argument that must be a reference, or its error / #VALUE! when it is not one.
fn reference<'c>(args: &[Val], cx: &'c Ctx, k: usize) -> R<&'c Area> {
    match cx.area(k) {
        Some(a) => Ok(a),
        None => match args.get(k) {
            Some(Val::Err(c)) => Err(c.clone()),
            None => err("#ERR!"),
            _ => err("#VALUE!"),
        },
    }
}

/// OFFSET(reference, rows, cols, [height], [width]): the values of the area moved by rows / cols and resized (a negative height
/// or width reaches up or left from the moved corner, as Excel allows); 0 high or wide, or outside the sheet, is #REF!.
fn offset(args: &[Val], cx: &Ctx) -> R<Val> {
    let a = reference(args, cx, 0)?.clone();
    let dr = int(arg(args, 1)?)?;
    let dc = int(arg(args, 2)?)?;
    let h = opt_int(args, 3, (a.r2 - a.r1 + 1) as i64)?;
    let w = opt_int(args, 4, (a.c2 - a.c1 + 1) as i64)?;
    if h == 0 || w == 0 {
        return err("#REF!");
    }
    let span = |start: i64, n: i64| if n > 0 { (start, start + n - 1) } else { (start + n + 1, start) };
    let (r1, r2) = span(a.r1 as i64 + dr, h);
    let (c1, c2) = span(a.c1 as i64 + dc, w);
    if r1 < 0 || c1 < 0 || r2 >= MAX_ROW || c2 >= MAX_COL {
        return err("#REF!");
    }
    let to = Area { sheet: a.sheet, r1: r1 as u32, c1: c1 as u32, r2: r2 as u32, c2: c2 as u32, beyond: (0, 0) };
    cx.gives(to.clone());
    cx.area_val(&to)
}

/// SINGLE(reference) is @reference: its cell in the row or column of the formula, or the first value of an array.
fn at_sign(args: &[Val], cx: &Ctx) -> R<Val> {
    match (arg(args, 0)?, cx.area(0)) {
        (Val::Grid(_), Some(a)) => cx.p.crossing(a),
        (Val::Grid(g), None) => Ok(g.get(0, 0)),
        (v, _) => Ok(v.clone()),
    }
}

/// ANCHORARRAY(A1) is A1#: the whole array of the formula in A1.
fn anchor_array(args: &[Val], cx: &Ctx) -> R<Val> {
    let a = reference(args, cx, 0)?;
    Ok(cx.area_sheet(a)?.spill_of(a.r1, a.c1, cx.p.book))
}

/// AREAS(reference): the number of areas, as in AREAS((A1:A3,C1)).
fn areas(args: &[Val], cx: &Ctx) -> R<Val> {
    if let Some(all) = cx.areas(0) {
        return Ok(Val::Num(all.len() as f64));
    }
    reference(args, cx, 0)?;
    Ok(Val::Num(1.0))
}

/// FORMULATEXT / ISFORMULA: read the cell's text as written (a range gives an array). A cell without a formula is #N/A for
/// FORMULATEXT.
fn formula_info(args: &[Val], cx: &Ctx, text: bool) -> R<Val> {
    let a = reference(args, cx, 0)?;
    let on = cx.area_sheet(a)?;
    let one = |r: u32, c: u32| -> Val {
        // Each cell of an array has the formula of it, in braces.
        let start = on.array_start(r, c);
        let raw = start.or_else(|| on.spill_start(r, c).filter(|_| text)).map_or_else(|| on.raw(r, c), |(r, c)| on.raw(r, c));
        match (text, raw.starts_with('=')) {
            (true, true) if start.is_some() => Val::Text(format!("{{{raw}}}")),
            (true, true) => Val::Text(raw),
            (true, false) => Val::Err("#N/A".into()),
            (false, f) => Val::Bool(f),
        }
    };
    if a.r1 == a.r2 && a.c1 == a.c2 {
        return Ok(one(a.r1, a.c1));
    }
    let (rows, cols) = ((a.r2 - a.r1 + 1) as i64, (a.c2 - a.c1 + 1) as i64);
    if rows * cols > MAX_CELLS {
        return err("#REF!");
    }
    Ok(Val::Grid(Grid::build(rows as usize, cols as usize, |r, c| one(a.r1 + r as u32, a.c1 + c as u32))))
}

/// HYPERLINK(link, [friendly_name]): the cell shows the friendly name when there is one, else the link.
fn hyperlink(args: &[Val], cx: &Ctx) -> R<Val> {
    let link = arg(args, 0)?;
    match given(args, 1, cx) {
        Some(Val::Err(c)) => Err(c.clone()),
        Some(v) => Ok(v.clone()),
        None => Ok(Val::Text(Parser::text(link)?)),
    }
}

/// INDIRECT(ref_text, [a1]): the values at a reference written as text: "B2", "B2:C9", "A:A", "2:3", "Sheet 2!B2" (quoted or
/// not), R1C1 text with a1 FALSE ("R2C3", "R[-1]C", "R1C1:R2C2", "R2", "C3"), or a workbook name that is a reference.
fn indirect(args: &[Val], cx: &Ctx) -> R<Val> {
    let t = Parser::text(arg(args, 0)?)?;
    let a1 = opt_bool(args, 1, true)?;
    // "Sales.B2" is a cell of a sheet in an OpenDocument file.
    let t = if super::search::rules().odf && a1 && t.contains('.') && !t.contains('!') { crate::formula_text::odf_reference(t.trim()).unwrap_or(t) } else { t };
    // A part of a table: Sales[Amount].
    let table = |t: &str| t.contains('[').then(|| Parser::at(t, cx.sheet(), cx.p.book, cx.row(), cx.col()).reference()).flatten();
    let area = match ref_area(&t, a1, cx).filter(|_| !cx.sheet().named_like_cell(&t)).or_else(|| table(&t)) {
        Some(a) => a,
        None => {
            // A workbook name: its formula text, when that is a reference (in A1 style).
            let Some(f) = cx.sheet().name_for(&t, cx.row(), cx.col()) else { return err("#REF!") };
            let f = f.strip_prefix('=').unwrap_or(&f).trim();
            ref_area(f, true, cx).or_else(|| table(f)).ok_or_else(|| "#REF!".to_string())?
        }
    };
    cx.gives(area.clone());
    cx.area_val(&area)
}

/// The area that reference text names, if it is a valid reference to a sheet in reach.
fn ref_area(t: &str, a1: bool, cx: &Ctx) -> Option<Area> {
    // An optional sheet: 'Sheet name'!..., Sheet!...
    let (sheet, rest) = if let Some(q) = t.strip_prefix('\'') {
        let mut name = String::new();
        let mut it = q.char_indices();
        let end = loop {
            let (i, c) = it.next()?;
            if c == '\'' {
                if q[i + 1..].starts_with('\'') {
                    name.push('\'');
                    it.next();
                    continue;
                }
                break i + 1;
            }
            name.push(c);
        };
        (Some(name), q[end..].strip_prefix('!')?)
    } else {
        match t.rfind('!') {
            Some(i) => (Some(t[..i].to_string()), &t[i + 1..]),
            None => (None, t),
        }
    };
    // The sheet: one of the workbook, or this sheet by its own name (a sheet alone has no workbook).
    let (target, sheet) = match sheet {
        None => (cx.sheet(), None),
        Some(n) => match cx.find_sheet(&n) {
            Some(s) => (s, Some(s.name.clone())),
            None if n.eq_ignore_ascii_case(&cx.sheet().name) => (cx.sheet(), None),
            None => return None,
        },
    };
    let (a, b) = match rest.split_once(':') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let mut area = if a1 {
        Parser::area_of(a, b, target).ok()?
    } else {
        let here = (cx.row() as i64, cx.col() as i64);
        let (r1, c1) = rc_part(a, here)?;
        let (r2, c2) = match b {
            Some(b) => rc_part(b, here)?,
            None => (r1, c1),
        };
        let last_row = target.rows().max(1) as i64 - 1;
        let last_col = target.cols().max(1) as i64 - 1;
        // R2 / R2:R5 are whole rows, C3 / C3:C4 whole columns; the two parts must have the same form.
        let (r1, r2, c1, c2) = match (r1, r2, c1, c2) {
            (Some(r1), Some(r2), Some(c1), Some(c2)) => (r1, r2, c1, c2),
            (Some(r1), Some(r2), None, None) => (r1, r2, 0, last_col),
            (None, None, Some(c1), Some(c2)) => (0, last_row, c1, c2),
            _ => return None,
        };
        if [r1, r2, c1, c2].iter().any(|&x| x < 0) {
            return None;
        }
        Area { sheet: None, r1: r1.min(r2) as u32, c1: c1.min(c2) as u32, r2: r1.max(r2) as u32, c2: c1.max(c2) as u32, beyond: (0, 0) }
    };
    if area.r2 as i64 >= MAX_ROW || area.c2 as i64 >= MAX_COL {
        return None;
    }
    area.sheet = sheet;
    Some(area)
}

/// One part of an R1C1 reference: (row, column), 0-based, each None when the part leaves it out ("R2" is a whole row).
/// R / C alone is the formula's own row / column, R[n] / C[n] are relative to it.
fn rc_part(s: &str, here: (i64, i64)) -> Option<(Option<i64>, Option<i64>)> {
    let s = s.to_uppercase();
    let b = s.as_bytes();
    let num = |i: &mut usize, base: i64| -> Option<i64> {
        if b.get(*i) == Some(&b'[') {
            let end = s[*i..].find(']')? + *i;
            let n: i64 = s[*i + 1..end].parse().ok()?;
            *i = end + 1;
            return Some(base + n);
        }
        let st = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        if st == *i {
            return Some(base);
        }
        let n: i64 = s[st..*i].parse().ok()?;
        if n < 1 {
            return None;
        }
        Some(n - 1)
    };
    let mut i = 0;
    let mut row = None;
    let mut col = None;
    if b.first() == Some(&b'R') {
        i += 1;
        row = Some(num(&mut i, here.0)?);
    }
    if b.get(i) == Some(&b'C') {
        i += 1;
        col = Some(num(&mut i, here.1)?);
    }
    if i != b.len() || (row.is_none() && col.is_none()) {
        return None;
    }
    Some((row, col))
}

// ---------------------------------------------------------------------------------------------------------------------------
// Lookups

/// A one-cell array as its value.
fn first(v: &Val) -> Val {
    match v {
        Val::Grid(g) if g.rows * g.cols == 1 => g.get(0, 0),
        x => x.clone(),
    }
}

/// INDEX(array, row_num, [column_num], [area_num]): row 0 gives the whole column, column 0 the whole row (both 0: the whole
/// array); with only row_num, a single row or column is indexed along its length and a table gives a whole row. Arrays of row
/// or column numbers give an array of values. Base INDEX had no 0 / whole-line forms.
fn index(args: &[Val], cx: &Ctx) -> R<Val> {
    let which = match opt(args, 3) {
        Some(a) => int(a)?,
        None => 1,
    };
    let area = match cx.areas(0) {
        Some(all) => Some(usize::try_from(which - 1).ok().and_then(|k| all.get(k)).ok_or("#REF!")?),
        None if which != 1 => return err("#REF!"),
        None => cx.area(0),
    };
    // Of a reference only the part that counts is calculated.
    let g = match area {
        Some(_) => None,
        None => Some(grid(arg(args, 0)?)?),
    };
    let (rows, cols) = match (area, &g) {
        (Some(a), _) => ((a.r2 - a.r1 + 1) as usize, (a.c2 - a.c1 + 1) as usize),
        (None, Some(g)) => (g.rows, g.cols),
        (None, None) => return err("#VALUE!"),
    };
    let rv = arg(args, 1)?;
    let two = args.len() < 3;
    let blank = Val::Blank;
    let cv = args.get(2).unwrap_or(&blank);
    let pick = |rv: &Val, cv: &Val| -> R<Val> {
        let (r, c) = if two {
            let k = int(rv)?;
            if rows == 1 {
                (1, k)
            } else if cols == 1 {
                (k, 1)
            } else {
                (k, 0)
            }
        } else {
            (int(rv)?, int(cv)?)
        };
        if r < 0 || c < 0 {
            return err("#VALUE!");
        }
        if r as usize > rows || c as usize > cols {
            // An empty cell of a whole column or row.
            let more = area.map_or((0, 0), |a| a.beyond);
            return if r as usize <= rows + more.0 as usize && c as usize <= cols + more.1 as usize && r > 0 && c > 0 { Ok(Val::Blank) } else { err("#REF!") };
        }
        if let Some(a) = area {
            let part = |k: i64, lo: u32, hi: u32| if k == 0 { (lo, hi) } else { (lo + k as u32 - 1, lo + k as u32 - 1) };
            let ((r1, r2), (c1, c2)) = (part(r, a.r1, a.r2), part(c, a.c1, a.c2));
            let part = Area { sheet: a.sheet.clone(), r1, c1, r2, c2, beyond: (0, 0) };
            let v = cx.area_val(&part);
            cx.gives(part);
            return v;
        }
        let Some(g) = &g else { return err("#VALUE!") };
        let (r, c) = (r as usize, c as usize);
        Ok(match (r, c) {
            (0, 0) => out(g.clone()),
            (0, c) => out(make(g.rows, 1, |i, _| g.at(i, c - 1).clone())),
            (r, 0) => out(make(1, g.cols, |_, j| g.at(r - 1, j).clone())),
            (r, c) => cell_out(g.at(r - 1, c - 1)),
        })
    };
    match spread_size(&[rv, cv]) {
        Some((rows, cols)) if rows * cols > 1 => {
            let all = Val::Grid(Grid::build(rows, cols, |r, c| match pick(&spread(rv, r, c), &spread(cv, r, c)) {
                Ok(Val::Grid(g)) => cell_in_array(&g.cells[0]),
                Ok(v) => cell_in_array(&Some(v)),
                Err(e) => Val::Err(e),
            }));
            // More than one place is no reference.
            cx.p.place.take();
            Ok(all)
        }
        _ => pick(&first(rv), &first(cv)),
    }
}

/// CHOOSE with an array of indexes: each place takes that place of the chosen argument (=CHOOSE({1,2}, B1:B5, A1:A5) puts two
/// columns side by side). Base CHOOSE takes one index.
fn choose(args: &[Val]) -> R<Val> {
    let refs: Vec<&Val> = args.iter().collect();
    let (rows, cols) = spread_size(&refs).unwrap_or((1, 1));
    Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
        let k = match spread(&args[0], r, c) {
            Val::Err(e) => return Val::Err(e),
            v => match Parser::num(&v) {
                Ok(d) => d.trunc(),
                Err(e) => return Val::Err(e),
            },
        };
        if k < 1.0 || k as usize >= args.len() {
            return Val::Err("#VALUE!".into());
        }
        match spread(&args[k as usize], r, c) {
            Val::Blank => Val::Num(0.0),
            v => v,
        }
    })))
}

/// Where `v` is in `cells` for XMATCH / XLOOKUP. match_mode 0 exact, -1 exact or the next smaller, 1 exact or the next larger,
/// 2 wildcards (* ? ~); search_mode 1 first to last, -1 last to first, 2 / -2 binary search on data sorted up / down.
/// Text compares without case; a number never matches text.
fn xfind(v: &Val, cells: &std::sync::Arc<[Option<Val>]>, mode: i64, search: i64) -> R<Option<usize>> {
    if !(-1..=2).contains(&mode) || !matches!(search, -2 | -1 | 1 | 2) {
        return err("#VALUE!");
    }
    if matches!(v, Val::Blank) && mode != 2 {
        // No value to look for: the first empty cell.
        let empty = |c: &Option<Val>| matches!(c, None | Some(Val::Blank));
        return Ok(if search < 0 { cells.iter().rposition(empty) } else { cells.iter().position(empty) });
    }
    if search.abs() == 2 {
        return Ok(binary(v, cells, mode, search == -2));
    }
    if (mode, search) == (0, 1) {
        if let Some(hit) = super::keys::first(cells, 0, 1, cells.len(), v) {
            return Ok(hit);
        }
    }
    let n = cells.len();
    let wanted = if mode == -1 { Ordering::Less } else { Ordering::Greater };
    let mut best: Option<usize> = None;
    for k in 0..n {
        let i = if search == 1 { k } else { n - 1 - k };
        let c = &cells[i];
        if mode == 2 {
            if let Val::Text(p) = v {
                if matches!(c, Some(Val::Text(t)) if wild(p, t)) {
                    return Ok(Some(i));
                }
                continue;
            }
        }
        let Some(o) = order(c, v) else { continue };
        if o == Ordering::Equal {
            return Ok(Some(i));
        }
        if (mode == -1 || mode == 1) && o == wanted {
            // Closer than the best so far (the first one found wins a tie).
            let closer = match best.and_then(|b| cells[b].as_ref()) {
                None => true,
                Some(b) => order(c, b) == Some(wanted.reverse()),
            };
            if closer {
                best = Some(i);
            }
        }
    }
    Ok(best)
}

/// Binary search for XMATCH / XLOOKUP search_mode 2 / -2 (Excel assumes sorted data; empty cells count as the end). Wildcards
/// are not used in a binary search (match_mode 2 there is an exact match).
fn binary(v: &Val, cells: &[Option<Val>], mode: i64, desc: bool) -> Option<usize> {
    let kv = key_of(Some(v));
    let pos = |c: &Option<Val>| key_cmp(&key_of(c.as_ref()), &kv, desc);
    let (mut lo, mut hi) = (0, cells.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if pos(&cells[mid]) == Ordering::Less {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo < cells.len() && pos(&cells[lo]) == Ordering::Equal {
        return Some(lo);
    }
    let same = |i: usize| rank(&key_of(cells[i].as_ref())) == rank(&kv);
    // In the sort direction, `lo` is the first value after `v`, `lo - 1` the last one before it.
    let after = mode == if desc { -1 } else { 1 };
    match mode {
        -1 | 1 if after => (lo < cells.len() && same(lo)).then_some(lo),
        -1 | 1 => (lo > 0 && same(lo - 1)).then_some(lo - 1),
        _ => None,
    }
}

/// XMATCH(lookup_value, lookup_array, [match_mode], [search_mode]): the 1-based position (an array of lookup values gives an
/// array of positions).
fn xmatch(args: &[Val]) -> R<Val> {
    let v = arg(args, 0)?;
    let look = grid(arg(args, 1)?)?;
    let mode = opt_int(args, 2, 0)?;
    let search = opt_int(args, 3, 1)?;
    if !look.is_line() {
        return err("#VALUE!");
    }
    lift1(v, &|x| {
        if let Val::Err(c) = x {
            return Err(c.clone());
        }
        match xfind(x, &look.cells, mode, search)? {
            Some(i) => Ok(Val::Num(i as f64 + 1.0)),
            None => err("#N/A"),
        }
    })
}

/// XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode]): the item of return_array
/// at the place found; when return_array has more columns than a lookup column (or more rows than a lookup row), the whole row
/// (column) is returned. Base XLOOKUP had only the exact mode (and used wildcards in it, which Excel does not).
fn xlookup(args: &[Val], cx: &Ctx) -> R<Val> {
    let v = arg(args, 0)?;
    let look = grid(arg(args, 1)?)?;
    let ret = grid(arg(args, 2)?)?;
    let missing = given(args, 3, cx).cloned();
    let mode = opt_int(args, 4, 0)?;
    let search = opt_int(args, 5, 1)?;
    if !look.is_line() {
        return err("#VALUE!");
    }
    // Down a column (a row of return_array for each place), or along a row.
    let down = if look.rows > 1 {
        true
    } else if look.cols > 1 {
        false
    } else {
        ret.rows == 1 || ret.cols != 1
    };
    if (down && ret.rows != look.rows) || (!down && ret.cols != look.cols) {
        return err("#VALUE!");
    }
    let one = |x: &Val| -> R<Val> {
        if let Val::Err(c) = x {
            return Err(c.clone());
        }
        let hit = xfind(x, &look.cells, mode, search)?;
        if let (Some(i), Some(a), false) = (hit, cx.area(2), matches!(v, Val::Grid(_))) {
            let i = i as u32;
            cx.gives(if down { Area { r1: a.r1 + i, r2: a.r1 + i, ..a.clone() } } else { Area { c1: a.c1 + i, c2: a.c1 + i, ..a.clone() } });
        }
        match hit {
            Some(i) if down => Ok(out(make(1, ret.cols, |_, c| ret.at(i, c).clone()))),
            Some(i) => Ok(out(make(ret.rows, 1, |r, _| ret.at(r, i).clone()))),
            None => missing.clone().ok_or_else(|| "#N/A".to_string()),
        }
    };
    match v {
        Val::Grid(g) if g.rows * g.cols > 1 => Ok(Val::Grid(Grid::build(g.rows, g.cols, |r, c| match one(&g.get(r, c)) {
            Ok(Val::Grid(x)) => cell_in_array(&x.cells[0]),
            Ok(x) => x,
            Err(e) => Val::Err(e),
        }))),
        _ => one(&first(v)),
    }
}

/// LOOKUP(lookup_value, lookup_vector, [result_vector]): the last value not greater than lookup_value in sorted data (values of
/// another type and errors are passed over, so =LOOKUP(2, 1/(A1:A9="x"), B1:B9) finds the last "x"). Without result_vector, a
/// table wider than tall is searched in its first row and gives its last row, else first column / last column.
fn lookup(args: &[Val]) -> R<Val> {
    let v = arg(args, 0)?;
    let g = grid(arg(args, 1)?)?;
    let (keys, res): (Vec<Option<Val>>, Vec<Option<Val>>) = match args.get(2) {
        Some(r) => {
            let rg = grid(r)?;
            if !rg.is_line() || (!g.is_line() && !super::search::rules().odf) {
                return err("#N/A");
            }
            // LibreOffice looks in the first column of a table, or in the first row of a wide one.
            let keys = if g.is_line() { g.cells.to_vec() } else if g.cols > g.rows { (0..g.cols).map(|c| g.at(0, c).clone()).collect() } else { (0..g.rows).map(|r| g.at(r, 0).clone()).collect() };
            (keys, rg.cells.to_vec())
        }
        None if g.cols > g.rows => {
            ((0..g.cols).map(|c| g.at(0, c).clone()).collect(), (0..g.cols).map(|c| g.at(g.rows - 1, c).clone()).collect())
        }
        None => ((0..g.rows).map(|r| g.at(r, 0).clone()).collect(), (0..g.rows).map(|r| g.at(r, g.cols - 1).clone()).collect()),
    };
    lift1(v, &|x| {
        if let Val::Err(c) = x {
            return Err(c.clone());
        }
        match super::search::last_not_above(keys.len(), x, &|i| keys[i].clone()) {
            Some(i) if i < res.len() => Ok(cell_out(&res[i])),
            _ => err("#N/A"),
        }
    })
}

// ---------------------------------------------------------------------------------------------------------------------------
// Dynamic arrays

/// The rows (or columns) of `g` in the order `pick` gives.
fn lines(g: &Grid, by_col: bool, pick: &[usize]) -> Grid {
    if by_col {
        make(g.rows, pick.len(), |r, c| g.at(r, pick[c]).clone())
    } else {
        make(pick.len(), g.cols, |r, c| g.at(pick[r], c).clone())
    }
}

/// UNIQUE(array, [by_col], [exactly_once]): the distinct rows (columns), in the order first seen; text compares without case.
fn unique(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let by_col = opt_bool(args, 1, false)?;
    let once = opt_bool(args, 2, false)?;
    let (n, m) = if by_col { (g.cols, g.rows) } else { (g.rows, g.cols) };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut key = String::new();
    for i in 0..n {
        key.clear();
        for j in 0..m {
            push_key(if by_col { g.at(j, i) } else { g.at(i, j) }, &mut key);
        }
        match seen.get(&key) {
            Some(&k) => found[k].1 += 1,
            None => {
                seen.insert(key.clone(), found.len());
                found.push((i, 1));
            }
        }
    }
    let keep: Vec<usize> = found.iter().filter(|(_, count)| !once || *count == 1).map(|(i, _)| *i).collect();
    if keep.is_empty() {
        return err("#CALC!");
    }
    Ok(out(lines(&g, by_col, &keep)))
}

/// FILTER(array, include, [if_empty]): the rows (include is a column as tall as array) or columns (include is a row as wide)
/// where include is TRUE or non-zero; none is if_empty, or #CALC! without it.
fn filter(args: &[Val], cx: &Ctx) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let inc = grid(arg(args, 1)?)?;
    let by_col = if inc.cols == 1 && inc.rows == g.rows {
        false
    } else if inc.rows == 1 && inc.cols == g.cols {
        true
    } else {
        return err("#VALUE!");
    };
    let mut keep = Vec::new();
    for (i, c) in inc.cells.iter().enumerate() {
        let yes = match c {
            None | Some(Val::Blank) => false,
            Some(Val::Err(e)) => return Err(e.clone()),
            Some(Val::Text(_)) => return err("#VALUE!"),
            Some(v) => boolean(v)?,
        };
        if yes {
            keep.push(i);
        }
    }
    if keep.is_empty() {
        return given(args, 2, cx).cloned().ok_or_else(|| "#CALC!".to_string());
    }
    Ok(out(lines(&g, by_col, &keep)))
}

/// The order of `n` lines sorted by `keys` (each a key per line and whether it sorts down); stable.
fn sorted(n: usize, keys: &[(Vec<Key>, bool)]) -> Vec<usize> {
    let mut p: Vec<usize> = (0..n).collect();
    p.sort_by(|&a, &b| {
        for (k, desc) in keys {
            let o = key_cmp(&k[a], &k[b], *desc);
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    p
}

/// A sort order argument: 1 up, -1 down.
fn desc_of(k: i64) -> R<bool> {
    match k {
        1 => Ok(false),
        -1 => Ok(true),
        _ => err("#VALUE!"),
    }
}

/// SORT(array, [sort_index], [sort_order], [by_col]): sort_index and sort_order may be arrays for several keys
/// (=SORT(A1:C9, {2,1}, {-1,1})); one sort_order serves every key.
fn sort(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let by_col = opt_bool(args, 3, false)?;
    let idx = opt(args, 1).map_or(Ok(vec![1]), ints)?;
    let ord = opt(args, 2).map_or(Ok(vec![1]), ints)?;
    let (n, width) = if by_col { (g.cols, g.rows) } else { (g.rows, g.cols) };
    if ord.len() != 1 && ord.len() != idx.len() {
        return err("#VALUE!");
    }
    let mut keys = Vec::new();
    for (k, &i) in idx.iter().enumerate() {
        if i < 1 || i as usize > width {
            return err("#VALUE!");
        }
        let desc = desc_of(ord[if ord.len() == 1 { 0 } else { k }])?;
        let i = i as usize - 1;
        keys.push(((0..n).map(|l| key_of((if by_col { g.at(i, l) } else { g.at(l, i) }).as_ref())).collect(), desc));
    }
    Ok(out(lines(&g, by_col, &sorted(n, &keys))))
}

/// SORTBY(array, by_array1, [sort_order1], ...): each by_array is a column as tall as array (sorts rows) or a row as wide
/// (sorts columns), all the same way.
fn sortby(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    arg(args, 1)?;
    let mut keys = Vec::new();
    let mut by_col = None;
    for k in (1..args.len()).step_by(2) {
        let b = grid(&args[k])?;
        let desc = desc_of(opt_int(args, k + 1, 1)?)?;
        let col = if b.cols == 1 && b.rows == g.rows {
            false
        } else if b.rows == 1 && b.cols == g.cols {
            true
        } else {
            return err("#VALUE!");
        };
        if by_col.is_some_and(|x| x != col) {
            return err("#VALUE!");
        }
        by_col = Some(col);
        keys.push((b.cells.iter().map(|c| key_of(c.as_ref())).collect(), desc));
    }
    let by_col = by_col.unwrap_or(false);
    let n = if by_col { g.cols } else { g.rows };
    Ok(out(lines(&g, by_col, &sorted(n, &keys))))
}

fn transpose(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    Ok(out(make(g.cols, g.rows, |r, c| g.at(c, r).clone())))
}

/// SEQUENCE(rows, [columns], [start], [step]): numbers row by row.
fn sequence(args: &[Val]) -> R<Val> {
    arg(args, 0)?;
    let rows = opt_int(args, 0, 1)?;
    let cols = opt_int(args, 1, 1)?;
    let start = opt(args, 2).map_or(Ok(1.0), Parser::num)?;
    let step = opt(args, 3).map_or(Ok(1.0), Parser::num)?;
    let (rows, cols) = size(rows, cols)?;
    Ok(out(Grid::build(rows, cols, |r, c| Val::Num(start + step * (r * cols + c) as f64))))
}

/// A random number in [0, 1) (xorshift64*, seeded from the clock once per thread).
fn random() -> f64 {
    thread_local! {
        static SEED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    SEED.with(|s| {
        let mut x = s.get();
        if x == 0 {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
            x = (t ^ 0x9E37_79B9_7F4A_7C15) | 1;
        }
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        s.set(x);
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// RANDARRAY([rows], [columns], [min], [max], [integer]): min > max, or whole numbers asked with min / max not whole, is #VALUE!.
fn randarray(args: &[Val]) -> R<Val> {
    let rows = opt_int(args, 0, 1)?;
    let cols = opt_int(args, 1, 1)?;
    let lo = opt(args, 2).map_or(Ok(0.0), Parser::num)?;
    let hi = opt(args, 3).map_or(Ok(1.0), Parser::num)?;
    let whole = opt_bool(args, 4, false)?;
    if lo > hi || (whole && (lo.fract() != 0.0 || hi.fract() != 0.0)) {
        return err("#VALUE!");
    }
    let (rows, cols) = size(rows, cols)?;
    Ok(out(Grid::build(rows, cols, |_, _| {
        Val::Num(if whole { lo + (random() * (hi - lo + 1.0)).floor() } else { lo + random() * (hi - lo) })
    })))
}

/// VSTACK / HSTACK: arrays one below the other (side by side); a shorter one is filled with #N/A.
fn stack(args: &[Val], vertical: bool) -> R<Val> {
    arg(args, 0)?;
    let gs: Vec<Grid> = args.iter().map(as_grid).collect();
    let (along, across): (usize, usize) = if vertical {
        (gs.iter().map(|g| g.rows).sum(), gs.iter().map(|g| g.cols).max().unwrap_or(0))
    } else {
        (gs.iter().map(|g| g.cols).sum(), gs.iter().map(|g| g.rows).max().unwrap_or(0))
    };
    if (along * across) as i64 > MAX_CELLS {
        return err("#NUM!");
    }
    let mut cells: Vec<Option<Val>> = Vec::with_capacity(along * across);
    let na = || Some(Val::Err("#N/A".into()));
    if vertical {
        for g in &gs {
            for r in 0..g.rows {
                cells.extend((0..across).map(|c| if c < g.cols { g.at(r, c).clone() } else { na() }));
            }
        }
        Ok(out(Grid { rows: along, cols: across, cells: cells.into() }))
    } else {
        for r in 0..across {
            for g in &gs {
                cells.extend((0..g.cols).map(|c| if r < g.rows { g.at(r, c).clone() } else { na() }));
            }
        }
        Ok(out(Grid { rows: across, cols: along, cells: cells.into() }))
    }
}

/// TOCOL / TOROW(array, [ignore], [scan_by_column]): ignore 1 skips empty cells, 2 errors, 3 both.
fn to_line(args: &[Val], col: bool) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let ignore = opt_int(args, 1, 0)?;
    let by_col = opt_bool(args, 2, false)?;
    if !(0..=3).contains(&ignore) {
        return err("#VALUE!");
    }
    let (outer, inner) = if by_col { (g.cols, g.rows) } else { (g.rows, g.cols) };
    let mut items = Vec::new();
    for i in 0..outer {
        for j in 0..inner {
            let c = if by_col { g.at(j, i) } else { g.at(i, j) };
            if (ignore & 1 != 0 && is_blank(c)) || (ignore & 2 != 0 && matches!(c, Some(Val::Err(_)))) {
                continue;
            }
            items.push(c.clone());
        }
    }
    if items.is_empty() {
        return err("#CALC!");
    }
    let n = items.len();
    Ok(out(if col { Grid { rows: n, cols: 1, cells: items.into() } } else { Grid { rows: 1, cols: n, cells: items.into() } }))
}

/// A pad_with argument: #N/A when left out.
fn pad(args: &[Val], k: usize, cx: &Ctx) -> Option<Val> {
    Some(match given(args, k, cx) {
        None => Val::Err("#N/A".into()),
        Some(v) => first(v),
    })
}

/// WRAPROWS / WRAPCOLS(vector, wrap_count, [pad_with]): a row or column cut into rows (columns) of wrap_count values.
fn wrap(args: &[Val], cx: &Ctx, rows: bool) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let n = int(arg(args, 1)?)?;
    if !g.is_line() {
        return err("#VALUE!");
    }
    if n < 1 {
        return err("#NUM!");
    }
    let n = n as usize;
    let len = g.cells.len();
    let m = len.div_ceil(n);
    if (m * n) as i64 > MAX_CELLS {
        return err("#NUM!");
    }
    let fill = pad(args, 2, cx);
    let item = |k: usize| if k < len { g.cells[k].clone() } else { fill.clone() };
    Ok(out(if rows { make(m, n, |r, c| item(r * n + c)) } else { make(n, m, |r, c| item(c * n + r)) }))
}

/// TAKE / DROP(array, rows, [columns]): the first rows (last ones when negative) / all but them. Taking 0 or dropping all is
/// #CALC!.
fn take_drop(args: &[Val], take: bool) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    arg(args, 1)?;
    let span = |k: usize, len: usize| -> R<(usize, usize)> {
        let Some(v) = opt(args, k) else { return Ok((0, len)) };
        let n = int(v)?;
        let m = (n.unsigned_abs() as usize).min(len);
        Ok(match (take, n) {
            (true, 0) => return err("#CALC!"),
            (true, n) if n > 0 => (0, m),
            (true, _) => (len - m, len),
            (false, _) if m == len => return err("#CALC!"),
            (false, n) if n >= 0 => (m, len),
            (false, _) => (0, len - m),
        })
    };
    let (r1, r2) = span(1, g.rows)?;
    let (c1, c2) = span(2, g.cols)?;
    Ok(out(make(r2 - r1, c2 - c1, |r, c| g.at(r1 + r, c1 + c).clone())))
}

/// CHOOSEROWS / CHOOSECOLS(array, n1, [n2], ...): the given rows (columns), negative numbers counting from the end; numbers may
/// be arrays.
fn choose_lines(args: &[Val], rows: bool) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    arg(args, 1)?;
    let len = (if rows { g.rows } else { g.cols }) as i64;
    let mut pick = Vec::new();
    for v in &args[1..] {
        for k in ints(v)? {
            if k == 0 || k.abs() > len {
                return err("#VALUE!");
            }
            pick.push((if k > 0 { k - 1 } else { len + k }) as usize);
        }
    }
    Ok(out(lines(&g, !rows, &pick)))
}

/// EXPAND(array, rows, [columns], [pad_with]): the array in a bigger one, new cells being pad_with (#N/A when left out).
fn expand(args: &[Val], cx: &Ctx) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    arg(args, 1)?;
    let rows = opt_int(args, 1, g.rows as i64)?;
    let cols = opt_int(args, 2, g.cols as i64)?;
    if rows < g.rows as i64 || cols < g.cols as i64 {
        return err("#VALUE!");
    }
    let (rows, cols) = size(rows, cols)?;
    let fill = pad(args, 3, cx);
    Ok(out(make(rows, cols, |r, c| if r < g.rows && c < g.cols { g.at(r, c).clone() } else { fill.clone() })))
}

/// FLATTEN(range1, ...) (Google Sheets): every value of the arguments, row by row, in one column; empty cells stay.
fn flatten(args: &[Val]) -> R<Val> {
    arg(args, 0)?;
    let mut items = Vec::new();
    for v in args {
        items.extend(as_grid(v).cells.iter().cloned());
    }
    let n = items.len();
    Ok(out(Grid { rows: n, cols: 1, cells: items.into() }))
}

// ---------------------------------------------------------------------------------------------------------------------------
// Matrices

/// An array of numbers as (rows, cols, values row by row): an empty cell, text or TRUE / FALSE is #VALUE!, an error is itself.
fn matrix(v: &Val) -> R<(usize, usize, Vec<f64>)> {
    let g = grid(v)?;
    let mut m = Vec::with_capacity(g.cells.len());
    for c in g.cells.iter() {
        match c {
            Some(Val::Num(n)) => m.push(*n),
            Some(Val::Err(e)) => return Err(e.clone()),
            _ => return err("#VALUE!"),
        }
    }
    Ok((g.rows, g.cols, m))
}

fn num_grid(rows: usize, cols: usize, m: &[f64]) -> Val {
    out(Grid::build(rows, cols, |r, c| Val::Num(m[r * cols + c])))
}

/// MMULT(a, b): the matrix product; a's columns must match b's rows.
fn mmult(args: &[Val]) -> R<Val> {
    let (ar, ac, a) = matrix(arg(args, 0)?)?;
    let (br, bc, b) = matrix(arg(args, 1)?)?;
    if ac != br {
        return err("#VALUE!");
    }
    if (ar * bc) as i64 > MAX_CELLS {
        return err("#NUM!");
    }
    let mut m = vec![0.0; ar * bc];
    for i in 0..ar {
        for k in 0..ac {
            let x = a[i * ac + k];
            for j in 0..bc {
                m[i * bc + j] += x * b[k * bc + j];
            }
        }
    }
    Ok(num_grid(ar, bc, &m))
}

/// A square matrix argument.
fn square(v: &Val) -> R<(usize, Vec<f64>)> {
    let (r, c, m) = matrix(v)?;
    if r != c {
        return err("#VALUE!");
    }
    Ok((r, m))
}

/// The row from `k` down with the largest value in column `k` (partial pivoting).
fn pivot(a: &[f64], n: usize, k: usize) -> usize {
    (k..n).max_by(|&x, &y| a[x * n + k].abs().partial_cmp(&a[y * n + k].abs()).unwrap_or(Ordering::Equal)).unwrap_or(k)
}

/// MDETERM: the determinant, by LU decomposition with partial pivoting (as Excel, so =MDETERM({1,2,3;4,5,6;7,8,9}) is a tiny
/// rounding residue, not 0).
fn mdeterm(args: &[Val]) -> R<Val> {
    let (n, mut a) = square(arg(args, 0)?)?;
    let mut det = 1.0;
    for k in 0..n {
        let p = pivot(&a, n, k);
        if a[p * n + k] == 0.0 {
            return Ok(Val::Num(0.0));
        }
        if p != k {
            for j in 0..n {
                a.swap(k * n + j, p * n + j);
            }
            det = -det;
        }
        let piv = a[k * n + k];
        det *= piv;
        for i in k + 1..n {
            let f = a[i * n + k] / piv;
            for j in k..n {
                a[i * n + j] -= f * a[k * n + j];
            }
        }
    }
    Ok(Val::Num(det))
}

/// MINVERSE: the inverse, by Gauss-Jordan elimination with partial pivoting; a singular matrix is #NUM!.
fn minverse(args: &[Val]) -> R<Val> {
    let (n, mut a) = square(arg(args, 0)?)?;
    let mut inv = vec![0.0; n * n];
    for i in 0..n {
        inv[i * n + i] = 1.0;
    }
    for k in 0..n {
        let p = pivot(&a, n, k);
        if a[p * n + k] == 0.0 {
            return err("#NUM!");
        }
        if p != k {
            for j in 0..n {
                a.swap(k * n + j, p * n + j);
                inv.swap(k * n + j, p * n + j);
            }
        }
        let piv = a[k * n + k];
        for j in 0..n {
            a[k * n + j] /= piv;
            inv[k * n + j] /= piv;
        }
        for i in 0..n {
            let f = a[i * n + k];
            if i == k || f == 0.0 {
                continue;
            }
            for j in 0..n {
                a[i * n + j] -= f * a[k * n + j];
                inv[i * n + j] -= f * inv[k * n + j];
            }
        }
    }
    if inv.iter().any(|x| !x.is_finite()) {
        return err("#NUM!");
    }
    Ok(num_grid(n, n, &inv))
}

/// MUNIT(n): the n x n identity matrix.
fn munit(args: &[Val]) -> R<Val> {
    let n = int(arg(args, 0)?)?;
    if n < 1 {
        return err("#VALUE!");
    }
    let (n, _) = size(n, n)?;
    Ok(out(Grid::build(n, n, |r, c| Val::Num(if r == c { 1.0 } else { 0.0 }))))
}

// ---------------------------------------------------------------------------------------------------------------------------
// LAMBDA helpers

/// The LAMBDA argument, with `params` parameters when given.
fn lambda(v: Option<&Val>, params: Option<usize>) -> R<&Lambda> {
    match v {
        Some(Val::Lambda(l)) if params.is_none_or(|n| l.params.len() == n) => Ok(l.as_ref()),
        Some(Val::Err(c)) => Err(c.clone()),
        None => err("#ERR!"),
        _ => err("#VALUE!"),
    }
}

/// A LAMBDA result as one cell of an array: an array of more than one value there is #CALC! (Excel's nested array error).
fn single(v: R<Val>) -> Val {
    match v {
        Ok(Val::Grid(g)) if g.rows * g.cols == 1 => cell_in_array(&g.cells[0]),
        Ok(Val::Grid(_)) | Ok(Val::Lambda(_)) => Val::Err("#CALC!".into()),
        Ok(x) => x,
        Err(e) => Val::Err(e),
    }
}

/// MAP(array1, [array2], ..., lambda): the LAMBDA on the values at each place (arrays of different sizes spread as in array
/// arithmetic; a place outside a smaller one is #N/A).
fn map(args: &[Val], cx: &Ctx) -> R<Val> {
    let n = args.len().saturating_sub(1);
    let l = lambda(args.last(), None)?;
    let arrays = &args[..n];
    if n == 0 || l.params.len() != n {
        return err("#VALUE!");
    }
    if let Some(Val::Err(c)) = arrays.iter().find(|a| matches!(a, Val::Err(_))) {
        return Err(c.clone());
    }
    let refs: Vec<&Val> = arrays.iter().collect();
    let (rows, cols) = spread_size(&refs).unwrap_or((1, 1));
    let mut vals = Vec::with_capacity(n);
    Ok(out(Grid::build(rows, cols, |r, c| {
        vals.clear();
        vals.extend(arrays.iter().map(|a| spread(a, r, c)));
        single(cx.invoke(l, &vals))
    })))
}

/// REDUCE / SCAN([initial_value], array, lambda): the accumulator through every value, row by row; SCAN returns each step.
fn reduce(args: &[Val], cx: &Ctx, scan: bool) -> R<Val> {
    let l = lambda(args.last(), Some(2))?;
    let (init, arr) = match args.len() {
        3 => (args[0].clone(), &args[1]),
        2 => (Val::Blank, &args[0]),
        _ => return err("#ERR!"),
    };
    let g = grid(arr)?;
    let mut acc = init;
    let mut steps = Vec::with_capacity(if scan { g.cells.len() } else { 0 });
    for r in 0..g.rows {
        for c in 0..g.cols {
            acc = cx.invoke(l, &[acc, g.get(r, c)]).unwrap_or_else(Val::Err);
            if scan {
                steps.push(Some(single(Ok(acc.clone()))));
            }
        }
    }
    if scan {
        return Ok(out(Grid { rows: g.rows, cols: g.cols, cells: steps.into() }));
    }
    match acc {
        Val::Err(c) => Err(c),
        Val::Lambda(_) => err("#CALC!"),
        v => Ok(v),
    }
}

/// BYROW / BYCOL(array, lambda): the LAMBDA on each row (column) as an array; one value per row (column).
fn by_line(args: &[Val], cx: &Ctx, rows: bool) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let l = lambda(args.get(1), Some(1))?;
    if rows {
        Ok(out(Grid::build(g.rows, 1, |r, _| {
            let line = Grid { rows: 1, cols: g.cols, cells: g.cells[r * g.cols..(r + 1) * g.cols].to_vec().into() };
            single(cx.invoke(l, &[Val::Grid(line)]))
        })))
    } else {
        Ok(out(Grid::build(1, g.cols, |_, c| {
            let line = make(g.rows, 1, |r, _| g.at(r, c).clone());
            single(cx.invoke(l, &[Val::Grid(line)]))
        })))
    }
}

/// MAKEARRAY(rows, columns, lambda): the LAMBDA on each (row, column), counted from 1.
fn make_array(args: &[Val], cx: &Ctx) -> R<Val> {
    let rows = int(arg(args, 0)?)?;
    let cols = int(arg(args, 1)?)?;
    let l = lambda(args.get(2), Some(2))?;
    if rows < 1 || cols < 1 {
        return err("#VALUE!");
    }
    let (rows, cols) = size(rows, cols)?;
    Ok(out(Grid::build(rows, cols, |r, c| single(cx.invoke(l, &[Val::Num(r as f64 + 1.0), Val::Num(c as f64 + 1.0)])))))
}

/// ISOMITTED(argument): the engine gives a LAMBDA parameter that was left out the empty value, so a parameter given an empty
/// cell also counts as left out (a written reference to an empty cell does not).
fn isomitted(args: &[Val], cx: &Ctx) -> R<Val> {
    Ok(Val::Bool(matches!(args.first(), None | Some(Val::Blank)) && cx.area(0).is_none()))
}

/// The block of filled cells around `a` (Excel's "current region"), at most 5,000 rows by 200 columns.
fn current_region(sheet: &crate::sheet::Sheet, a: &Area) -> Area {
    let (mut r1, mut c1, mut r2, mut c2) = (a.r1, a.c1, a.r2, a.c2);
    let filled_row = |r: u32, c1: u32, c2: u32| (c1..=c2).any(|c| sheet.has(r, c));
    let filled_col = |c: u32, r1: u32, r2: u32| (r1..=r2).any(|r| sheet.has(r, c));
    loop {
        let (lc, rc) = (c1.saturating_sub(1), (c2 + 1).min(MAX_COL as u32 - 1));
        let mut grew = false;
        if r1 > 0 && filled_row(r1 - 1, lc, rc) {
            r1 -= 1;
            grew = true;
        }
        if r2 + 1 < MAX_ROW as u32 && filled_row(r2 + 1, lc, rc) {
            r2 += 1;
            grew = true;
        }
        if c1 > 0 && filled_col(c1 - 1, r1.saturating_sub(1), r2 + 1) {
            c1 -= 1;
            grew = true;
        }
        if c2 + 1 < MAX_COL as u32 && filled_col(c2 + 1, r1.saturating_sub(1), r2 + 1) {
            c2 += 1;
            grew = true;
        }
        if !grew || r2 - r1 >= 5_000 || c2 - c1 >= 200 {
            break;
        }
    }
    Area { sheet: a.sheet.clone(), r1, c1, r2, c2, beyond: (0, 0) }
}

/// GETPIVOTDATA(data_field, pivot_table, [field1, item1], ...): the engine has no pivot model, so the value is read from the
/// pivot table's cells, as Excel and LibreOffice show them. `pivot_table` is any cell of the table; the table is the block of
/// filled cells around it. A value cell belongs to the labels on its row (left of the values) and above it (the header rows);
/// the result is the one value cell whose labels hold every item, under a header that names `data_field` ("Sales" or
/// "Sum of Sales"), with only totals ("Grand Total", "East Total") for the fields not named. No such cell, or more than one,
/// is #REF!, as in Excel.
fn getpivotdata(args: &[Val], cx: &Ctx) -> R<Val> {
    let field = Parser::text(arg(args, 0)?)?.trim().to_lowercase();
    let a = reference(args, cx, 1)?.clone();
    if args.len() % 2 != 0 {
        return err("#REF!");
    }
    let mut items = Vec::new();
    for k in (3..args.len()).step_by(2) {
        items.push(Parser::text(arg(args, k)?)?.trim().to_lowercase());
    }
    let sheet = cx.area_sheet(&a)?;
    let region = current_region(sheet, &a);
    let Val::Grid(g) = cx.area_val(&region)? else { return err("#REF!") };
    let text = |r: usize, c: usize| -> Option<String> {
        match g.at(r, c) {
            Some(Val::Text(t)) if !t.trim().is_empty() => Some(t.trim().to_lowercase()),
            _ => None,
        }
    };
    let num = |r: usize, c: usize| matches!(g.at(r, c), Some(Val::Num(_)));
    // Header rows: the rows above the first row with a number.
    let Some(first) = (0..g.rows).find(|&r| (0..g.cols).any(|c| num(r, c))) else { return err("#REF!") };
    // Each column's header labels; a label fills the empty header cells to its right (merged headers).
    let mut heads: Vec<Vec<String>> = vec![Vec::new(); g.cols];
    for r in 0..first {
        let mut carry: Option<String> = None;
        for (c, h) in heads.iter_mut().enumerate() {
            if let Some(t) = text(r, c) {
                carry = Some(t);
            }
            if let Some(t) = &carry {
                h.push(t.clone());
            }
        }
    }
    let names = |t: &str| t == field || t.ends_with(&format!(" of {field}")) || t.ends_with(&format!(" - {field}"));
    let named_anywhere = heads.iter().flatten().any(|t| names(t)) || (0..first).any(|r| (0..g.cols).any(|c| text(r, c).is_some_and(|t| names(&t))));
    if !named_anywhere {
        return err("#REF!");
    }
    // Several data fields ("Sum of Sales", "Sum of Units" over the columns): only the columns under this one.
    let mut data_heads: Vec<&String> = heads.iter().flatten().filter(|t| t.contains(" of ")).collect();
    data_heads.sort();
    data_heads.dedup();
    let several = data_heads.len() > 1;
    let total = |t: &str| t == "grand total" || t == "total" || t.ends_with(" total") || t == "row labels" || t == "column labels" || t == "values" || t == "(blank)";
    let matches_item = |t: &str| items.iter().any(|i| t == i || *t == format!("{i} total"));
    let mut found: Vec<Val> = Vec::new();
    for r in first..g.rows {
        // The row's labels: its text cells left of its first number; an empty first cell takes the label above (repeated items).
        let Some(fc) = (0..g.cols).find(|&c| num(r, c)) else { continue };
        let mut labels: Vec<String> = (0..fc).filter_map(|c| text(r, c)).collect();
        if labels.is_empty() {
            continue;
        }
        if text(r, 0).is_none() {
            if let Some(up) = (first..r).rev().find_map(|k| text(k, 0)) {
                labels.insert(0, up);
            }
        }
        for c in fc..g.cols {
            if !num(r, c) {
                continue;
            }
            let h = &heads[c];
            if several && !h.iter().any(|t| names(t)) {
                continue;
            }
            let keys: Vec<&String> = labels.iter().chain(h.iter()).collect();
            let every_item = items.iter().all(|i| keys.iter().any(|t| *t == i || **t == format!("{i} total")));
            let rest_are_totals = keys.iter().all(|t| matches_item(t) || total(t) || names(t));
            if every_item && rest_are_totals {
                found.push(g.at(r, c).clone().unwrap_or(Val::Blank));
            }
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        _ => err("#REF!"),
    }
}
