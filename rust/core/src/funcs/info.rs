//! Logical, information and database functions.

use super::base::{err, grid, sample};
use super::search::{crit, Crit};
use super::Ctx;
use crate::parser::{spread, spread_size, Area, Grid, Parser, Val, R};
use crate::refs::{col_name, sheet_ref_name};
use crate::sheet::Sheet;

/// The functions of this group that work on single values (see `super::elementwise`).
pub(crate) const ELEMENTWISE: &[&str] = &["ISERR", "ISEVEN", "ISODD", "ISNONTEXT", "ERROR.TYPE", "ISBETWEEN"];

/// Autocomplete help: name, signature, description.
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("AND", "AND(logical1, [logical2], ...)", "TRUE when every argument is TRUE."),
    ("OR", "OR(logical1, [logical2], ...)", "TRUE when at least one argument is TRUE."),
    ("XOR", "XOR(logical1, [logical2], ...)", "TRUE when an odd number of arguments are TRUE."),
    ("IFS", "IFS(condition1, value1, [condition2, value2], ...)", "The value of the first condition that is TRUE."),
    (
        "SWITCH",
        "SWITCH(expression, case1, value1, [case2, value2], ..., [default])",
        "The value of the first case that equals the expression.",
    ),
    ("ISERR", "ISERR(value)", "TRUE when the value is an error other than #N/A."),
    ("ISEVEN", "ISEVEN(number)", "TRUE when the number is even."),
    ("ISODD", "ISODD(number)", "TRUE when the number is odd."),
    ("ISNONTEXT", "ISNONTEXT(value)", "TRUE when the value is not text."),
    ("ISREF", "ISREF(value)", "TRUE when the value is a cell reference."),
    ("ERROR.TYPE", "ERROR.TYPE(error_val)", "The number of an error value (1 for #NULL!, 7 for #N/A...)."),
    ("NA", "NA()", "The #N/A error value."),
    ("TYPE", "TYPE(value)", "The type of a value: 1 number, 2 text, 4 logical, 16 error, 64 array."),
    ("SHEET", "SHEET([value])", "The number of a sheet, from a reference or a sheet name."),
    ("SHEETS", "SHEETS([reference])", "The number of sheets in the workbook or in a reference."),
    ("CELL", "CELL(info_type, [reference])", "Information about a cell: address, row, col, contents, type..."),
    ("INFO", "INFO(type_text)", "Information about the environment, such as the number of sheets."),
    ("ISBETWEEN", "ISBETWEEN(value, lower, upper, [lower_inclusive], [upper_inclusive])", "TRUE when the value is between two numbers."),
    ("DAVERAGE", "DAVERAGE(database, field, criteria)", "The average of a field over the records that meet the criteria."),
    ("DCOUNT", "DCOUNT(database, [field], criteria)", "The count of numbers in a field over the matching records."),
    ("DCOUNTA", "DCOUNTA(database, [field], criteria)", "The count of filled cells in a field over the matching records."),
    ("DGET", "DGET(database, field, criteria)", "The field of the one record that meets the criteria."),
    ("DMAX", "DMAX(database, field, criteria)", "The largest number in a field over the matching records."),
    ("DMIN", "DMIN(database, field, criteria)", "The smallest number in a field over the matching records."),
    ("DPRODUCT", "DPRODUCT(database, field, criteria)", "The product of a field over the records that meet the criteria."),
    ("DSTDEV", "DSTDEV(database, field, criteria)", "The sample standard deviation of a field over the matching records."),
    ("DSTDEVP", "DSTDEVP(database, field, criteria)", "The population standard deviation of a field over the matching records."),
    ("DSUM", "DSUM(database, field, criteria)", "The sum of a field over the records that meet the criteria."),
    ("DVAR", "DVAR(database, field, criteria)", "The sample variance of a field over the records that meet the criteria."),
    ("DVARP", "DVARP(database, field, criteria)", "The population variance of a field over the matching records."),
];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    Some(match name {
        "AND" | "OR" | "XOR" => logical(name, args, cx),
        "IFS" => ifs(args),
        "SWITCH" => switch(args),
        "ISERR" => arg(args, 0).map(|v| Val::Bool(matches!(v, Val::Err(c) if c != "#N/A"))),
        "ISEVEN" | "ISODD" => arg(args, 0).and_then(whole).map(|n| Val::Bool((n % 2.0 == 0.0) == (name == "ISEVEN"))),
        "ISNONTEXT" => arg(args, 0).map(|v| Val::Bool(!matches!(v, Val::Text(_)))),
        "ISREF" => arg(args, 0).map(|_| Val::Bool(cx.area(0).is_some())),
        "ERROR.TYPE" => arg(args, 0).and_then(error_type),
        "NA" => err("#N/A"),
        "TYPE" => arg(args, 0).map(|v| Val::Num(type_of(v))),
        "SHEET" => sheet(args, cx),
        "SHEETS" => sheets(args, cx),
        "CELL" => cell(args, cx),
        "INFO" => info(args, cx),
        "ISBETWEEN" => isbetween(args),
        "DAVERAGE" | "DCOUNT" | "DCOUNTA" | "DGET" | "DMAX" | "DMIN" | "DPRODUCT" | "DSTDEV" | "DSTDEVP" | "DSUM" | "DVAR" | "DVARP" => {
            database(name, args)
        }
        _ => return None,
    })
}

/// Argument `k`, or #ERR! when the call has too few arguments (as in base.rs).
fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}

/// Whether `v` is an array of more than one value.
fn multi(v: &Val) -> bool {
    matches!(v, Val::Grid(g) if g.rows * g.cols > 1)
}

/// A one-cell array as its value.
fn scalar(v: &Val) -> Val {
    match v {
        Val::Grid(g) if g.rows == 1 && g.cols == 1 => g.get(0, 0),
        x => x.clone(),
    }
}

/// `f` applied element by element over `args` spread to one size (for IFS and SWITCH with array conditions).
fn lifted(args: &[Val], f: impl Fn(&[Val]) -> R<Val>) -> R<Val> {
    let refs: Vec<&Val> = args.iter().collect();
    let (rows, cols) = spread_size(&refs).unwrap_or((1, 1));
    let mut one: Vec<Val> = Vec::with_capacity(args.len());
    Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
        one.clear();
        one.extend(args.iter().map(|a| spread(a, r, c)));
        match f(&one) {
            Ok(Val::Blank) => Val::Num(0.0),
            Ok(v) => v,
            Err(e) => Val::Err(e),
        }
    })))
}

/// A condition as TRUE / FALSE: numbers are TRUE when not 0, the text "TRUE" / "FALSE" counts, other text is #VALUE!.
fn condition(v: &Val) -> R<bool> {
    match scalar(v) {
        Val::Bool(b) => Ok(b),
        Val::Num(n) => Ok(n != 0.0),
        Val::Blank => Ok(false),
        Val::Err(c) => Err(c),
        Val::Text(t) if t.eq_ignore_ascii_case("TRUE") => Ok(true),
        Val::Text(t) if t.eq_ignore_ascii_case("FALSE") => Ok(false),
        _ => err("#VALUE!"),
    }
}

/// AND, OR, XOR. As in Excel, text and empty cells inside ranges and arrays (and in a cell given by reference) are skipped; a
/// value typed in the formula counts, the text "TRUE" / "FALSE" too; with no logical value at all the result is #VALUE!.
fn logical(name: &str, args: &[Val], cx: &Ctx) -> R<Val> {
    if args.is_empty() {
        return err("#ERR!");
    }
    let (mut seen, mut trues) = (0usize, 0usize);
    let mut add = |b: bool| {
        seen += 1;
        trues += b as usize;
    };
    for (k, v) in args.iter().enumerate() {
        match v {
            Val::Grid(g) => {
                for c in g.cells.iter().flatten() {
                    match c {
                        Val::Bool(b) => add(*b),
                        Val::Num(n) => add(*n != 0.0),
                        Val::Err(e) => return Err(e.clone()),
                        _ => {}
                    }
                }
            }
            Val::Err(e) => return Err(e.clone()),
            Val::Bool(b) => add(*b),
            Val::Num(n) => add(*n != 0.0),
            _ if cx.area(k).is_some() => {}
            Val::Blank => add(false),
            v => add(condition(v)?),
        }
    }
    if seen == 0 {
        return err("#VALUE!");
    }
    Ok(Val::Bool(match name {
        "AND" => trues == seen,
        "OR" => trues > 0,
        _ => trues % 2 == 1,
    }))
}

/// IFS: the value after the first TRUE condition, #N/A when none is TRUE. An array condition gives an array.
fn ifs(args: &[Val]) -> R<Val> {
    if args.len() < 2 || args.len() % 2 == 1 {
        return err("#ERR!");
    }
    let one = |a: &[Val]| -> R<Val> {
        for p in a.chunks(2) {
            if condition(&p[0])? {
                return Ok(p[1].clone());
            }
        }
        err("#N/A")
    };
    if args.iter().step_by(2).any(multi) {
        lifted(args, one)
    } else {
        one(args)
    }
}

/// SWITCH: the value after the first case equal to the expression (same type, text without case), else the default or #N/A.
/// An array expression or case gives an array.
fn switch(args: &[Val]) -> R<Val> {
    if args.len() < 3 {
        return err("#ERR!");
    }
    let pairs = (args.len() - 1) / 2;
    let one = |a: &[Val]| -> R<Val> {
        let x = scalar(&a[0]);
        if let Val::Err(c) = x {
            return Err(c);
        }
        for k in 0..pairs {
            let case = scalar(&a[1 + 2 * k]);
            if let Val::Bool(true) = Parser::compare(&x, &case, "=")? {
                return Ok(a[2 + 2 * k].clone());
            }
        }
        if a.len() % 2 == 0 {
            Ok(a[a.len() - 1].clone())
        } else {
            err("#N/A")
        }
    };
    if multi(&args[0]) || (0..pairs).any(|k| multi(&args[1 + 2 * k])) {
        lifted(args, one)
    } else {
        one(args)
    }
}

/// A number for ISEVEN / ISODD, cut to a whole number. TRUE / FALSE are #VALUE! as in Excel (LibreOffice takes them as 1 / 0).
fn whole(v: &Val) -> R<f64> {
    match v {
        Val::Bool(_) => err("#VALUE!"),
        v => {
            let n = Parser::num(v)?;
            if !n.is_finite() {
                return err("#NUM!");
            }
            Ok(n.trunc())
        }
    }
}

/// ERROR.TYPE: Excel's number for each error value; #N/A for a value that is no error.
fn error_type(v: &Val) -> R<Val> {
    const CODES: [(&str, f64); 10] = [
        ("#NULL!", 1.0),
        ("#DIV/0!", 2.0),
        ("#VALUE!", 3.0),
        ("#REF!", 4.0),
        ("#NAME?", 5.0),
        ("#NUM!", 6.0),
        ("#N/A", 7.0),
        ("#GETTING_DATA", 8.0),
        ("#SPILL!", 9.0),
        ("#CALC!", 14.0),
    ];
    match v {
        Val::Err(c) => CODES.iter().find(|(k, _)| k == c).map(|(_, n)| Val::Num(*n)).ok_or_else(|| "#N/A".to_string()),
        _ => err("#N/A"),
    }
}

/// TYPE: 1 number (and empty), 2 text, 4 logical, 16 error, 64 array, 128 LAMBDA.
fn type_of(v: &Val) -> f64 {
    match v {
        Val::Num(_) | Val::Blank => 1.0,
        Val::Text(_) => 2.0,
        Val::Bool(_) => 4.0,
        Val::Err(_) => 16.0,
        Val::Grid(_) => 64.0,
        Val::Lambda(_) => 128.0,
    }
}

/// The 1-based place of sheet `s` in the workbook (1 for a sheet on its own).
fn sheet_number(cx: &Ctx, s: &Sheet) -> f64 {
    cx.book().and_then(|b| b.iter().position(|x| std::ptr::eq(x, s))).map_or(1.0, |i| (i + 1) as f64)
}

/// SHEET: the number of the formula's sheet, of a reference's sheet, or of the sheet named by a text (#N/A when there is none).
fn sheet(args: &[Val], cx: &Ctx) -> R<Val> {
    let Some(v) = args.first() else { return Ok(Val::Num(sheet_number(cx, cx.sheet()))) };
    if let Some(a) = cx.area(0) {
        return Ok(Val::Num(sheet_number(cx, cx.area_sheet(a)?)));
    }
    match v {
        Val::Err(c) => Err(c.clone()),
        Val::Grid(_) | Val::Lambda(_) => err("#N/A"),
        v => {
            let name = Parser::text(v)?;
            match cx.find_sheet(&name) {
                Some(s) => Ok(Val::Num(sheet_number(cx, s))),
                None if cx.book().is_none() && name.eq_ignore_ascii_case(&cx.sheet().name) => Ok(Val::Num(1.0)),
                None => err("#N/A"),
            }
        }
    }
}

/// SHEETS: the number of sheets in the workbook, or in a reference (always 1: there are no 3-D references). A text that names a
/// sheet counts as a reference to it; other values are #REF!.
fn sheets(args: &[Val], cx: &Ctx) -> R<Val> {
    let Some(v) = args.first() else { return Ok(Val::Num(cx.book().map_or(1, |b| b.len()) as f64)) };
    if cx.area(0).is_some() {
        return Ok(Val::Num(1.0));
    }
    match v {
        Val::Err(c) => Err(c.clone()),
        Val::Text(t) if cx.find_sheet(t).is_some() || t.eq_ignore_ascii_case(&cx.sheet().name) => Ok(Val::Num(1.0)),
        _ => err("#REF!"),
    }
}

/// CELL: information about the top-left cell of a reference (the formula's own cell when there is none). The file name, number
/// format code, prefix, protection, parentheses and color are fixed values: the engine keeps no such information for formulas.
fn cell(args: &[Val], cx: &Ctx) -> R<Val> {
    let kind = Parser::text(arg(args, 0)?)?.to_lowercase();
    let own = args.len() < 2;
    let area = if own {
        Area { sheet: None, r1: cx.row(), c1: cx.col(), r2: cx.row(), c2: cx.col(), beyond: (0, 0) }
    } else {
        match cx.area(1) {
            Some(a) => Area { r2: a.r1, c2: a.c1, beyond: (0, 0), ..a.clone() },
            None => {
                return match &args[1] {
                    Val::Err(c) => Err(c.clone()),
                    _ => err("#VALUE!"),
                }
            }
        }
    };
    let on = cx.area_sheet(&area)?;
    let (r, c) = (area.r1, area.c1);
    Ok(match kind.as_str() {
        "address" => {
            let a = format!("${}${}", col_name(c), r + 1);
            if std::ptr::eq(on, cx.sheet()) {
                Val::Text(a)
            } else {
                Val::Text(if super::search::rules().odf { format!("${}.{a}", sheet_ref_name(&on.name)) } else { format!("{}!{a}", sheet_ref_name(&on.name)) })
            }
        }
        "col" => Val::Num((c + 1) as f64),
        "row" => Val::Num((r + 1) as f64),
        // The formula's own cell would read itself; it holds a value.
        "contents" if own => Val::Num(0.0),
        "type" if own => Val::Text("v".into()),
        "contents" => cx.area_val(&area)?,
        "type" => Val::Text(
            match cx.area_val(&area)? {
                Val::Blank => "b",
                Val::Text(_) => "l",
                _ => "v",
            }
            .into(),
        ),
        "width" => Val::Num(on.col_width(c).map_or(8.0, |w| w.floor() as f64)),
        "filename" | "prefix" => Val::Text(String::new()),
        "format" => Val::Text("G".into()),
        "protect" => Val::Num(1.0),
        "parentheses" | "color" => Val::Num(0.0),
        _ => return err("#VALUE!"),
    })
}

/// INFO: fixed values that describe the environment as Excel for Windows does; the removed memory types are #N/A.
fn info(args: &[Val], cx: &Ctx) -> R<Val> {
    let kind = Parser::text(arg(args, 0)?)?.to_lowercase();
    Ok(match kind.as_str() {
        "numfile" => Val::Num(cx.book().map_or(1, |b| b.len()) as f64),
        "recalc" => Val::Text("Automatic".into()),
        "system" => Val::Text("pcdos".into()),
        "osversion" => Val::Text("Windows (64-bit) NT 10.00".into()),
        "release" => Val::Text("16.0".into()),
        "directory" => Val::Text(String::new()),
        "origin" => Val::Text("$A:$A$1".into()),
        "memavail" | "memused" | "totmem" => return err("#N/A"),
        _ => return err("#VALUE!"),
    })
}

/// ISBETWEEN (Google Sheets): whether a number lies between two others, each end included unless its flag is FALSE.
fn isbetween(args: &[Val]) -> R<Val> {
    if args.len() < 3 {
        return err("#ERR!");
    }
    let x = Parser::num(&args[0])?;
    let lo = Parser::num(&args[1])?;
    let hi = Parser::num(&args[2])?;
    let flag = |k: usize| -> R<bool> {
        match args.get(k) {
            None | Some(Val::Blank) => Ok(true),
            Some(v) => condition(v),
        }
    };
    let (lo_in, hi_in) = (flag(3)?, flag(4)?);
    Ok(Val::Bool((if lo_in { x >= lo } else { x > lo }) && (if hi_in { x <= hi } else { x < hi })))
}

/// The lower-case header text of a table cell.
fn header(v: &Option<Val>) -> String {
    match v {
        Some(v) => Parser::text(v).unwrap_or_default().to_lowercase(),
        None => String::new(),
    }
}

/// One test of a criteria row: a database column and its criterion (None when the criteria header names no column, which then
/// matches no record: computed criteria are not supported).
type Test = (Option<usize>, Crit);

/// DAVERAGE, DCOUNT, DCOUNTA, DGET, DMAX, DMIN, DPRODUCT, DSTDEV, DSTDEVP, DSUM, DVAR, DVARP. The database and the criteria start
/// with a header row; the field is a header (without case) or a column number. In the criteria the cells of one row must all
/// match (AND) and any row may match (OR); an empty criteria cell is no test.
fn database(name: &str, args: &[Val]) -> R<Val> {
    if args.len() < 3 {
        return err("#ERR!");
    }
    let db = grid(&args[0])?;
    let cr = grid(&args[2])?;
    let heads: Vec<String> = (0..db.cols).map(|c| header(db.at(0, c))).collect();
    let counting = matches!(name, "DCOUNT" | "DCOUNTA");
    let field = match scalar(&args[1]) {
        Val::Err(c) => return Err(c),
        Val::Blank if counting => None,
        // LibreOffice takes 0 as no field too.
        Val::Num(n) if counting && n == 0.0 => None,
        Val::Num(n) => {
            let k = n.trunc();
            if k < 1.0 || k > db.cols as f64 {
                return err("#VALUE!");
            }
            Some(k as usize - 1)
        }
        Val::Text(t) => {
            let t = t.to_lowercase();
            match heads.iter().position(|h| *h == t) {
                Some(k) => Some(k),
                None => return err("#VALUE!"),
            }
        }
        _ => return err("#VALUE!"),
    };
    let odf = super::search::rules().odf;
    let mut rows: Vec<Vec<Test>> = Vec::with_capacity(cr.rows.saturating_sub(1));
    for r in 1..cr.rows {
        let mut tests = Vec::new();
        for c in 0..cr.cols {
            match cr.at(r, c) {
                None => {}
                Some(Val::Text(t)) if t.is_empty() => {}
                Some(v) => {
                    let h = header(cr.at(0, c));
                    tests.push((heads.iter().position(|x| *x == h), crit(v, true)?));
                }
            }
        }
        // LibreOffice passes over a row with no condition; in Excel it takes every record.
        if !(odf && tests.is_empty() && cr.rows > 2) {
            rows.push(tests);
        }
    }
    let pass = |rec: usize| -> bool {
        rows.is_empty() || rows.iter().any(|t| t.iter().all(|(col, c)| col.is_some_and(|k| match db.at(rec, k) {
            // An empty text is an empty cell there.
            Some(Val::Text(t)) if odf && t.is_empty() => c.meets(&None),
            v => c.meets(v),
        })))
    };
    let records = (1..db.rows).filter(|&r| pass(r));
    let Some(f) = field else { return Ok(Val::Num(records.count() as f64)) };
    match name {
        "DCOUNT" => return Ok(Val::Num(records.filter(|&r| matches!(db.at(r, f), Some(Val::Num(_)))).count() as f64)),
        "DCOUNTA" => return Ok(Val::Num(records.filter(|&r| db.at(r, f).is_some()).count() as f64)),
        "DGET" => {
            let mut it = records;
            let Some(r) = it.next() else { return err("#VALUE!") };
            if it.next().is_some() {
                return err("#NUM!");
            }
            return Ok(db.get(r, f));
        }
        _ => {}
    }
    let mut ns = Vec::new();
    for r in records {
        match db.at(r, f) {
            Some(Val::Num(n)) => ns.push(*n),
            Some(Val::Err(c)) => return Err(c.clone()),
            _ => {}
        }
    }
    Ok(Val::Num(match name {
        "DSUM" => ns.iter().sum(),
        "DPRODUCT" if ns.is_empty() => 0.0,
        "DPRODUCT" => ns.iter().product(),
        "DMAX" => ns.into_iter().reduce(f64::max).unwrap_or(0.0),
        "DMIN" => ns.into_iter().reduce(f64::min).unwrap_or(0.0),
        "DAVERAGE" if ns.is_empty() => return err("#DIV/0!"),
        "DAVERAGE" => ns.iter().sum::<f64>() / ns.len() as f64,
        "DSTDEV" => sample(&ns, false)?.sqrt(),
        "DSTDEVP" => sample(&ns, true)?.sqrt(),
        "DVAR" => sample(&ns, false)?,
        _ => sample(&ns, true)?,
    }))
}
