//! The function library. `base.rs` holds the first functions (ported from the Kotlin engine) and the shared helpers; each other
//! file holds one group of functions and answers `None` for a name it does not know. The groups are asked in order, so a group may
//! also give a better version of a function in `base.rs`.

pub(crate) mod base;
mod help;
pub(crate) mod date;
mod extra;
mod fin;
mod info;
mod keys;
mod lookup;
mod math;
mod stat;
pub(crate) mod text;
mod libre;
pub(crate) mod search;
pub(crate) mod text_regex;

pub(crate) use date::ymd;

use crate::parser::{Area, Grid, Lambda, Parser, Val, R};
use crate::sheet::Sheet;

/// What a function can see beyond its argument values: the cell it is in, the sheet and workbook, and which arguments were written
/// as plain references (ROW(B5), OFFSET(A1, ...)), with their areas.
pub(crate) struct Ctx<'p, 'a> {
    pub(crate) p: &'p Parser<'a>,
    pub(crate) refs: &'p [Option<Area>],
    /// The arguments that are more than one area, as (A1:A3,C1:C3).
    pub(crate) unions: &'p [(usize, Vec<Area>)],
}

impl<'p, 'a> Ctx<'p, 'a> {
    /// The formula's own cell.
    pub(crate) fn row(&self) -> u32 {
        self.p.row
    }
    pub(crate) fn col(&self) -> u32 {
        self.p.col
    }
    pub(crate) fn sheet(&self) -> &'a Sheet {
        self.p.sheet
    }
    pub(crate) fn book(&self) -> Option<&'a [Sheet]> {
        self.p.book
    }
    /// The area of argument `k` when it was written as a reference.
    pub(crate) fn area(&self, k: usize) -> Option<&Area> {
        self.refs.get(k).and_then(|a| a.as_ref())
    }
    /// The areas of argument `k` when it is references joined with commas.
    pub(crate) fn areas(&self, k: usize) -> Option<&[Area]> {
        self.unions.iter().find(|u| u.0 == k).map(|u| u.1.as_slice())
    }
    /// The value of the function is this area, so the function can stand where a reference has to: A1:INDEX(A:A,9).
    pub(crate) fn gives(&self, a: Area) {
        *self.p.place.borrow_mut() = Some(a);
    }
    /// The values in an area (a cell's value, or a grid).
    pub(crate) fn area_val(&self, a: &Area) -> R<Val> {
        self.p.area_val(a)
    }
    /// The sheet an area is on.
    pub(crate) fn area_sheet(&self, a: &Area) -> R<&'a Sheet> {
        self.p.area_sheet(a)
    }
    /// The sheet called `name`.
    pub(crate) fn find_sheet(&self, name: &str) -> Option<&'a Sheet> {
        self.p.find_sheet(name)
    }
    /// Calls a LAMBDA.
    pub(crate) fn invoke(&self, l: &Lambda, args: &[Val]) -> R<Val> {
        self.p.invoke(l, args)
    }
}

/// A function group: the value of `name(args)`, or None when the group has no function called `name`.
type Group = fn(&str, &[Val], &Ctx) -> Option<R<Val>>;

/// The groups, asked in this order before `base`.
const GROUPS: &[Group] = &[libre::call, math::call, stat::call, text::call, date::call, fin::call, lookup::call, info::call, extra::call];

/// Functions that work on single values and so are applied cell by cell when an argument is a range (=ABS(A1:A3) gives three values,
/// as in Excel 365). Each group lists its own in its `ELEMENTWISE`.
pub(crate) fn elementwise(name: &str) -> bool {
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    const BASE: &[&str] = &[
        "ABS", "SQRT", "ROUND", "ROUNDUP", "ROUNDDOWN", "TRUNC", "INT", "CEILING", "FLOOR", "SIGN", "EXP", "LN", "LOG10", "LOG",
        "POWER", "MOD", "IF", "IFERROR", "IFNA", "NOT", "ISBLANK", "ISNUMBER", "ISTEXT", "ISLOGICAL", "ISERROR", "ISNA", "LEN",
        "UPPER", "LOWER", "PROPER", "TRIM", "LEFT", "RIGHT", "MID", "FIND", "SEARCH", "SUBSTITUTE", "REPT", "EXACT", "VALUE", "DATE",
        "YEAR", "MONTH", "DAY", "WEEKDAY", "DATEVALUE", "EOMONTH",
    ];
    BASE.contains(&name) || LISTS.iter().any(|l| l.contains(&name))
}

/// The ELEMENTWISE lists of the groups.
const LISTS: &[&[&str]] = &[libre::ELEMENTWISE, math::ELEMENTWISE, stat::ELEMENTWISE, text::ELEMENTWISE, date::ELEMENTWISE, fin::ELEMENTWISE, lookup::ELEMENTWISE, info::ELEMENTWISE, extra::ELEMENTWISE];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> R<Val> {
    // The empty rows and columns behind the data of a whole column or row count too.
    if let ("ROWS" | "COLUMNS" | "COUNTBLANK", Some(a)) = (name, cx.area(0)) {
        let (rows, cols) = (f64::from(a.r2 - a.r1 + 1), f64::from(a.c2 - a.c1 + 1));
        let more = (f64::from(a.beyond.0), f64::from(a.beyond.1));
        match name {
            "ROWS" | "COLUMNS" => {
                cx.area_sheet(a)?;
                return Ok(Val::Num(if name == "ROWS" { rows + more.0 } else { cols + more.1 }));
            }
            _ if more != (0.0, 0.0) => return Ok(Val::Num(Parser::num(&one_call(name, args, cx)?)? + more.0 * cols + more.1 * rows)),
            _ => {}
        }
    }
    if elementwise(name) && args.iter().any(|a| matches!(a, Val::Grid(g) if g.rows * g.cols > 1)) {
        let refs: Vec<&Val> = args.iter().collect();
        let (rows, cols) = crate::parser::spread_size(&refs).unwrap_or((1, 1));
        return Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
            let one: Vec<Val> = args.iter().map(|a| crate::parser::spread(a, r, c)).collect();
            one_call(name, &one, cx).unwrap_or_else(Val::Err)
        })));
    }
    if let Some((first, step)) = search::conditions(name) {
        // SUMIF(A1:A9,">5",B1): the cells to add have the size of the first range.
        if let (true, Some(Val::Grid(g)), Some(b)) = (matches!(name, "SUMIF" | "AVERAGEIF"), args.first(), cx.area(2)) {
            let (r2, c2) = (b.r1 as u64 + g.rows as u64 - 1, b.c1 as u64 + g.cols as u64 - 1);
            if (r2, c2) != (b.r2 as u64, b.c2 as u64) && r2 < 1_048_576 && c2 < 16_384 {
                let whole = Area { r2: r2 as u32, c2: c2 as u32, ..b.clone() };
                let mut args = args.to_vec();
                args[2] = cx.area_val(&whole)?;
                return call(name, &args, &Ctx { p: cx.p, refs: &[], unions: &[] });
            }
        }
        // More conditions in one argument give more results: =SUM(COUNTIF(A1:A9,{"a","b"})).
        let list: Vec<usize> = (first..args.len()).step_by(step).collect();
        if list.iter().any(|&k| matches!(&args[k], Val::Grid(g) if g.cells.len() > 1)) {
            let refs: Vec<&Val> = list.iter().map(|&k| &args[k]).collect();
            let (rows, cols) = crate::parser::spread_size(&refs).unwrap_or((1, 1));
            let mut one = args.to_vec();
            return Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
                for &k in &list {
                    one[k] = crate::parser::spread(&args[k], r, c);
                }
                one_call(name, &one, cx).unwrap_or_else(Val::Err)
            })));
        }
    }
    one_call(name, args, cx)
}

/// Functions for which TRUE in a range is 1 in an OpenDocument file; in Excel it is no number there.
const WITH_TRUTH: &[&str] = &[
    "SUM", "SUMPRODUCT", "AVERAGE", "COUNT", "MAX", "MIN", "PRODUCT", "MEDIAN", "STDEV", "STDEVP", "STDEV.S", "STDEV.P", "VAR", "VARP", "VAR.S", "VAR.P",
    "SUMSQ", "LARGE", "SMALL", "MMULT",
];

fn one_call(name: &str, args: &[Val], cx: &Ctx) -> R<Val> {
    let truth = |v: &Val| matches!(v, Val::Grid(g) if g.cells.iter().any(|c| matches!(c, Some(Val::Bool(_)))));
    if search::rules().odf && WITH_TRUTH.contains(&name) && args.iter().any(truth) {
        let number = |c: &Option<Val>| match c {
            Some(Val::Bool(b)) => Some(Val::Num(*b as u8 as f64)),
            c => c.clone(),
        };
        let args: Vec<Val> = args.iter().map(|v| match v { Val::Grid(g) if truth(v) => Val::Grid(Grid { cells: g.cells.iter().map(number).collect(), ..*g }), v => v.clone() }).collect();
        return one_call(name, &args, cx);
    }
    for g in GROUPS {
        if let Some(v) = g(name, args, cx) {
            return v;
        }
    }
    base::call(name, args)
}

/// Whether there is a function with this name (in capitals).
pub(crate) fn known(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<std::collections::HashSet<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| catalog().into_iter().map(|f| f.0).collect()).contains(name)
}

/// Every function with its signature and a short description, sorted by name. A group's entry wins over base's.
pub(crate) fn catalog() -> Vec<(&'static str, &'static str, &'static str)> {
    let lists: [&[(&str, &str, &str)]; 10] =
        [libre::HELP, math::HELP, stat::HELP, text::HELP, date::HELP, fin::HELP, lookup::HELP, info::HELP, extra::HELP, help::HELP];
    let mut out: Vec<(&str, &str, &str)> = Vec::new();
    for l in lists {
        for e in l {
            if !out.iter().any(|o| o.0 == e.0) {
                out.push(*e);
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(b.0));
    out
}
