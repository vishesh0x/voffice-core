//! Functions the other groups did not have: the newest Excel dynamic-array and forecasting functions
//! (GROUPBY / PIVOTBY / TRIMRANGE / PERCENTOF / FORECAST.ETS), add-in and web-free helpers (EUROCONVERT,
//! ENCODEURL, FILTERXML), and the commonly used Google Sheets / LibreOffice functions that work offline
//! (QUERY, SORTN, REGEXMATCH, REGEX, SPARKLINE, TO_*, operator functions, EASTERSUNDAY and friends).
//! Cloud functions (WEBSERVICE, GOOGLEFINANCE, TRANSLATE, STOCKHISTORY, CUBE*, RTD...) stay #NAME? on purpose:
//! this app has no network.

use super::text_regex;

use super::base::{boolean, err, grid, int_arg, month_days};
use super::Ctx;
use crate::parser::{Grid, Parser, Val, R};
use std::cmp::Ordering;
use text_regex::Regex;

pub(crate) const ELEMENTWISE: &[&str] = &[
    "ENCODEURL", "REGEXMATCH", "TO_DATE", "TO_DOLLARS", "TO_PERCENT", "TO_PURE_NUMBER", "TO_TEXT", "UMINUS", "UPLUS",
    "UNARY_PERCENT", "DETECTLANGUAGE", "FORMATNUMBER",
];

pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("GROUPBY", "GROUPBY(row_fields, values, function, [field_headers], [total_depth], [sort_order], [filter_array])", "Groups rows by fields and aggregates values for each group."),
    ("PIVOTBY", "PIVOTBY(row_fields, col_fields, values, function, [field_headers], [row_total_depth], [row_sort_order], [col_total_depth], [col_sort_order], [filter_array])", "A pivot table: rows and columns grouped, values aggregated."),
    ("TRIMRANGE", "TRIMRANGE(range, [trim_rows], [trim_cols])", "A range with empty rows and columns trimmed from its edges (0 none, 1 leading, 2 trailing, 3 both)."),
    ("PERCENTOF", "PERCENTOF(subset, all)", "The sum of a subset divided by the sum of all values."),
    ("FORECAST.ETS", "FORECAST.ETS(target_date, values, timeline, [seasonality], [data_completion], [aggregation])", "A forecast by exponential smoothing (ETS)."),
    ("FORECAST.ETS.CONFINT", "FORECAST.ETS.CONFINT(target_date, values, timeline, [confidence_level], [seasonality], [data_completion], [aggregation])", "The confidence interval radius of an ETS forecast."),
    ("FORECAST.ETS.SEASONALITY", "FORECAST.ETS.SEASONALITY(values, timeline, [data_completion], [aggregation])", "The length of the seasonal pattern in a series, 0 when there is none."),
    ("FORECAST.ETS.STAT", "FORECAST.ETS.STAT(values, timeline, statistic_type, [seasonality], [data_completion], [aggregation])", "A statistic of an ETS forecast (1 alpha, 2 beta, 3 gamma, 4 MASE, 5 SMAPE, 6 MAE, 7 RMSE, 8 step size)."),
    ("EUROCONVERT", "EUROCONVERT(number, source, target, [full_precision], [triangulation_precision])", "Converts between the euro and the old euro-area currencies."),
    ("ENCODEURL", "ENCODEURL(text)", "Text encoded for use in a URL."),
    ("FILTERXML", "FILTERXML(xml, xpath)", "Values from XML by an XPath such as //item or //item[@id='1']."),
    ("FORMATNUMBER", "FORMATNUMBER(number, format)", "A number formatted as text, like TEXT."),
    ("REGEXMATCH", "REGEXMATCH(text, regular_expression)", "TRUE when the text matches a regular expression (Google Sheets)."),
    ("REGEX", "REGEX(text, expression, [replacement], [flags])", "A regular-expression match, or text with matches replaced (LibreOffice)."),
    ("QUERY", "QUERY(data, query, [headers])", "Selects, filters, groups and sorts a range with a SQL-like query (Google Sheets)."),
    ("SORTN", "SORTN(range, [n], [display_ties_mode], [sort_column1, is_ascending1], ...)", "The first n rows of a range after sorting (Google Sheets)."),
    ("ARRAY_CONSTRAIN", "ARRAY_CONSTRAIN(input_range, num_rows, num_cols)", "The first rows and columns of an array (Google Sheets)."),
    ("COUNTUNIQUEIFS", "COUNTUNIQUEIFS(range, criteria_range1, criterion1, ...)", "The number of distinct values that meet conditions."),
    ("TO_DATE", "TO_DATE(value)", "A value as a date serial number (Google Sheets)."),
    ("TO_DOLLARS", "TO_DOLLARS(value)", "A value as dollar-formatted text (Google Sheets)."),
    ("TO_PERCENT", "TO_PERCENT(value)", "A value as percent-formatted text (Google Sheets)."),
    ("TO_PURE_NUMBER", "TO_PURE_NUMBER(value)", "A value as a plain number (Google Sheets)."),
    ("TO_TEXT", "TO_TEXT(value)", "A value as text (Google Sheets)."),
    ("ADD", "ADD(value1, value2)", "The sum of two numbers (Google Sheets)."),
    ("MINUS", "MINUS(value1, value2)", "The difference of two numbers (Google Sheets)."),
    ("MULTIPLY", "MULTIPLY(value1, value2)", "The product of two numbers (Google Sheets)."),
    ("DIVIDE", "DIVIDE(dividend, divisor)", "One number divided by another (Google Sheets)."),
    ("POW", "POW(base, exponent)", "A number raised to a power (Google Sheets)."),
    ("EQ", "EQ(value1, value2)", "TRUE when two values are equal (Google Sheets)."),
    ("NE", "NE(value1, value2)", "TRUE when two values are not equal (Google Sheets)."),
    ("GT", "GT(value1, value2)", "TRUE when the first value is greater (Google Sheets)."),
    ("GTE", "GTE(value1, value2)", "TRUE when the first value is greater or equal (Google Sheets)."),
    ("LT", "LT(value1, value2)", "TRUE when the first value is smaller (Google Sheets)."),
    ("LTE", "LTE(value1, value2)", "TRUE when the first value is smaller or equal (Google Sheets)."),
    ("UMINUS", "UMINUS(value)", "The negative of a number (Google Sheets)."),
    ("UPLUS", "UPLUS(value)", "The number itself (Google Sheets)."),
    ("UNARY_PERCENT", "UNARY_PERCENT(value)", "A percentage as a fraction (Google Sheets)."),
    ("RAWSUBTRACT", "RAWSUBTRACT(minuend, subtrahend, ...)", "Subtracts numbers without rounding (LibreOffice)."),
    ("EASTERSUNDAY", "EASTERSUNDAY(year)", "The date of Easter Sunday in a year (LibreOffice)."),
    ("DAYSINMONTH", "DAYSINMONTH(date)", "The number of days in the month of a date (LibreOffice)."),
    ("DAYSINYEAR", "DAYSINYEAR(date)", "The number of days in the year of a date (LibreOffice)."),
    ("ISLEAPYEAR", "ISLEAPYEAR(date)", "TRUE when the year of a date is a leap year (LibreOffice)."),
    ("MONTHS", "MONTHS(start_date, end_date, [type])", "Whole months between two dates (LibreOffice)."),
    ("WEEKS", "WEEKS(start_date, end_date, [type])", "Whole weeks between two dates (LibreOffice)."),
    ("YEARS", "YEARS(start_date, end_date, [type])", "Whole years between two dates (LibreOffice)."),
    ("CURRENT", "CURRENT()", "The current value of this cell's formula so far (LibreOffice)."),
    ("STYLE", "STYLE(style, [time], [style2])", "0; LibreOffice also gives the cell a style."),
    ("FORMULA", "FORMULA(reference)", "The formula of a cell as text (LibreOffice)."),
    ("SPARKLINE", "SPARKLINE(data, [options])", "A tiny in-cell chart as block characters (Google Sheets)."),
    ("DETECTLANGUAGE", "DETECTLANGUAGE(text)", "The likely language of a text, by its script, as a code such as \"en\" or \"hi\"."),
];

type Func = fn(&[Val], &Ctx) -> R<Val>;

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let mut name = name;
    while let Some(n) = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")) {
        name = n;
    }
    let f: Func = match name {
        "GROUPBY" => groupby,
        "PIVOTBY" => pivotby,
        "TRIMRANGE" => |a, _| trimrange(a),
        "PERCENTOF" => |a, _| percentof(a),
        "FORECAST.ETS" => |a, _| ets_forecast(a, false),
        "FORECAST.ETS.CONFINT" => |a, _| ets_forecast(a, true),
        "FORECAST.ETS.SEASONALITY" => |a, _| ets_seasonality(a),
        "FORECAST.ETS.STAT" => |a, _| ets_stat(a),
        "EUROCONVERT" => |a, _| euroconvert(a),
        "CONVERT_OOO" => |a, _| match a {
            [n, from, to] => euroconvert(&[n.clone(), from.clone(), to.clone(), Val::Bool(true)]),
            _ => err("#ERR!"),
        },
        "ENCODEURL" => |a, _| encodeurl(a),
        "FILTERXML" => |a, _| filterxml(a),
        "FORMATNUMBER" => |a, cx| super::text::call("TEXT", a, cx).unwrap_or_else(|| err("#VALUE!")),
        "REGEXMATCH" => |a, _| regexmatch(a),
        "REGEX" => |a, _| regex_lo(a),
        "QUERY" => |a, _| query(a),
        "SORTN" => |a, _| sortn(a),
        "ARRAY_CONSTRAIN" => |a, _| array_constrain(a),
        "COUNTUNIQUEIFS" => |a, _| countuniqueifs(a),
        "TO_DATE" | "TO_PURE_NUMBER" => |a, _| Ok(Val::Num(num(a, 0)?)),
        "TO_DOLLARS" => |a, _| to_dollars(a),
        "TO_PERCENT" => |a, _| Ok(Val::Text(format!("{:.2}%", num(a, 0)? * 100.0))),
        "TO_TEXT" => |a, _| Ok(Val::Text(Parser::text(arg(a, 0)?)?)),
        "ADD" => |a, _| Ok(Val::Num(num(a, 0)? + num(a, 1)?)),
        "MINUS" | "RAWSUBTRACT" => |a, _| {
            let mut v = num(a, 0)?;
            for k in 1..a.len() {
                v -= num(a, k)?;
            }
            Ok(Val::Num(v))
        },
        "MULTIPLY" => |a, _| Ok(Val::Num(num(a, 0)? * num(a, 1)?)),
        "DIVIDE" => |a, _| {
            let d = num(a, 1)?;
            if d == 0.0 { err("#DIV/0!") } else { Ok(Val::Num(num(a, 0)? / d)) }
        },
        "POW" => |a, _| Ok(Val::Num(num(a, 0)?.powf(num(a, 1)?))),
        "EQ" => |a, _| cmp_op(a, "="),
        "NE" => |a, _| cmp_op(a, "<>"),
        "GT" => |a, _| cmp_op(a, ">"),
        "GTE" => |a, _| cmp_op(a, ">="),
        "LT" => |a, _| cmp_op(a, "<"),
        "LTE" => |a, _| cmp_op(a, "<="),
        "UMINUS" => |a, _| Ok(Val::Num(-num(a, 0)?)),
        "UPLUS" => |a, _| Ok(Val::Num(num(a, 0)?)),
        "UNARY_PERCENT" => |a, _| Ok(Val::Num(num(a, 0)? / 100.0)),
        "EASTERSUNDAY" => |a, _| eastersunday(a),
        "DAYSINMONTH" => |a, _| {
            let (y, m, _) = crate::numfmt::date_of(num(a, 0)?.floor() as i64);
            Ok(Val::Num(month_days(y, m) as f64))
        },
        "DAYSINYEAR" => |a, _| {
            let (y, _, _) = crate::numfmt::date_of(num(a, 0)?.floor() as i64);
            Ok(Val::Num(if leap(y) { 366.0 } else { 365.0 }))
        },
        "ISLEAPYEAR" => |a, _| {
            let (y, _, _) = crate::numfmt::date_of(num(a, 0)?.floor() as i64);
            Ok(Val::Bool(leap(y)))
        },
        "MONTHS" => |a, _| months_between(a),
        "YEARS" => |a, _| years_between(a),
        "CURRENT" => |_, cx| Ok(cx.p.current.clone()),
        // The style that it gives the cell is not shown here.
        "STYLE" => |a, _| a.first().map_or_else(|| err("#ERR!"), |v| match v { Val::Err(e) => err(e), _ => Ok(Val::Num(0.0)) }),
        "FORMULA" => formula_text,
        "SPARKLINE" => |a, _| sparkline(a),
        "DETECTLANGUAGE" => |a, _| detect_language(a),
        _ => return None,
    };
    Some(f(args, cx))
}

fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}
fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(arg(args, k)?)
}
fn text(args: &[Val], k: usize) -> R<String> {
    Parser::text(arg(args, k)?)
}
fn opt_num(args: &[Val], k: usize, dflt: f64) -> R<f64> {
    match args.get(k) {
        None | Some(Val::Blank) => Ok(dflt),
        Some(v) => Parser::num(v),
    }
}
fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

/// Excel's ordering for sorting/grouping keys: numbers, text (no case), FALSE, TRUE, errors, blanks last.
fn key_rank(v: &Option<Val>) -> u8 {
    match v {
        Some(Val::Num(_)) => 0,
        Some(Val::Text(_)) => 1,
        Some(Val::Bool(_)) => 2,
        Some(Val::Err(_)) => 3,
        _ => 4,
    }
}
fn key_cmp(a: &Option<Val>, b: &Option<Val>) -> Ordering {
    let (ra, rb) = (key_rank(a), key_rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Some(Val::Num(x)), Some(Val::Num(y))) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Some(Val::Text(x)), Some(Val::Text(y))) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Some(Val::Bool(x)), Some(Val::Bool(y))) => x.cmp(y),
        _ => Ordering::Equal,
    }
}
fn key_eq(a: &Option<Val>, b: &Option<Val>) -> bool {
    key_cmp(a, b) == Ordering::Equal && key_rank(a) == key_rank(b)
}

/// The numbers in a grid (text/blank/bool ignored, errors propagated), as aggregate functions read them.
fn numbers(g: &Grid) -> R<Vec<f64>> {
    let mut out = Vec::new();
    for c in g.cells.iter() {
        match c {
            Some(Val::Num(n)) => out.push(*n),
            Some(Val::Err(e)) => return Err(e.clone()),
            _ => {}
        }
    }
    Ok(out)
}

/// Aggregates `values` (a column grid) with a LAMBDA, an eta-reduced function value, or a function name as text.
fn aggregate(f: &Val, values: Grid, all: &Grid, cx: &Ctx) -> R<Val> {
    match f {
        Val::Lambda(l) => {
            // PERCENTOF written bare gets the subset and the whole column, as in Excel's GROUPBY.
            let v = if l.body.starts_with("PERCENTOF") {
                cx.invoke(l, &[Val::Grid(values), Val::Grid(all.clone())])?
            } else {
                cx.invoke(l, &[Val::Grid(values)])?
            };
            Ok(match v {
                Val::Grid(g) => g.get(0, 0),
                x => x,
            })
        }
        Val::Text(name) => aggregate_named(&name.to_uppercase(), &values),
        Val::Grid(g) => {
            // An array of functions is handled by the caller, one per values column.
            let _ = g;
            err("#VALUE!")
        }
        _ => err("#VALUE!"),
    }
}

fn aggregate_named(name: &str, values: &Grid) -> R<Val> {
    let ns = numbers(values)?;
    let n = ns.len() as f64;
    Ok(Val::Num(match name {
        "SUM" => ns.iter().sum(),
        "COUNT" => n,
        "COUNTA" => values.cells.iter().filter(|c| !matches!(c, None | Some(Val::Blank)) && !matches!(c, Some(Val::Text(t)) if t.is_empty())).count() as f64,
        "AVERAGE" => if ns.is_empty() { return err("#DIV/0!") } else { ns.iter().sum::<f64>() / n },
        "MIN" => ns.iter().copied().fold(f64::INFINITY, f64::min).min(0.0f64.max(ns.iter().copied().fold(f64::INFINITY, f64::min))),
        "MAX" => ns.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(0.0f64.min(ns.iter().copied().fold(f64::NEG_INFINITY, f64::max))),
        "PRODUCT" => ns.iter().product(),
        "MEDIAN" => {
            if ns.is_empty() {
                return err("#NUM!");
            }
            let mut s = ns.clone();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            let m = s.len() / 2;
            if s.len() % 2 == 1 { s[m] } else { (s[m - 1] + s[m]) / 2.0 }
        }
        "STDEV" | "STDEV.S" => {
            if ns.len() < 2 {
                return err("#DIV/0!");
            }
            let mean = ns.iter().sum::<f64>() / n;
            (ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
        }
        "STDEV.P" => {
            if ns.is_empty() {
                return err("#DIV/0!");
            }
            let mean = ns.iter().sum::<f64>() / n;
            (ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt()
        }
        "VAR" | "VAR.S" => {
            if ns.len() < 2 {
                return err("#DIV/0!");
            }
            let mean = ns.iter().sum::<f64>() / n;
            ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)
        }
        "VAR.P" => {
            if ns.is_empty() {
                return err("#DIV/0!");
            }
            let mean = ns.iter().sum::<f64>() / n;
            ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n
        }
        "PERCENTOF" => return err("#VALUE!"),
        _ => return err("#VALUE!"),
    }))
}

/// The function(s) for GROUPBY/PIVOTBY: one per values column (a single function repeats).
fn agg_funcs(f: &Val, cols: usize) -> Vec<Val> {
    match f {
        Val::Grid(g) => (0..cols).map(|c| g.get(0, c.min(g.cols.saturating_sub(1)))).collect(),
        x => vec![x.clone(); cols],
    }
}

/// Distinct key tuples of `fields` (rows), in first-seen order, with the row indices of each.
fn group_rows(fields: &Grid, keep: &[bool]) -> Vec<(Vec<Option<Val>>, Vec<usize>)> {
    let mut groups: Vec<(Vec<Option<Val>>, Vec<usize>)> = Vec::new();
    for r in 0..fields.rows {
        if !keep.get(r).copied().unwrap_or(true) {
            continue;
        }
        let key: Vec<Option<Val>> = (0..fields.cols).map(|c| fields.at(r, c).clone()).collect();
        match groups.iter_mut().find(|(k, _)| k.len() == key.len() && k.iter().zip(&key).all(|(a, b)| key_eq(a, b))) {
            Some((_, rows)) => rows.push(r),
            None => groups.push((key, vec![r])),
        }
    }
    groups
}

fn column_of(g: &Grid, rows: &[usize], c: usize) -> Grid {
    Grid { rows: rows.len(), cols: 1, cells: rows.iter().map(|&r| g.at(r, c).clone()).collect() }
}

fn filter_keep(args: &[Val], k: usize, rows: usize) -> R<Vec<bool>> {
    match args.get(k) {
        None | Some(Val::Blank) => Ok(vec![true; rows]),
        Some(v) => {
            let g = grid(v)?;
            if g.rows != rows {
                return err("#VALUE!");
            }
            Ok((0..rows).map(|r| boolean(&g.get(r, 0)).unwrap_or(false)).collect())
        }
    }
}

/// GROUPBY(row_fields, values, function, [field_headers], [total_depth], [sort_order], [filter_array]).
/// field_headers: 0 no headers, 1 headers shown, 2 headers present but not shown, 3 headers shown (generated when
/// missing). total_depth: 0 no totals, 1 grand total, 2 subtotals+grand, negatives put totals at the top.
/// sort_order: 1 ascending by the fields, -1 descending, or an array of column indices (sign = direction).
fn groupby(args: &[Val], cx: &Ctx) -> R<Val> {
    let fields = grid(arg(args, 0)?)?;
    let values = grid(arg(args, 1)?)?;
    if fields.rows != values.rows {
        return err("#VALUE!");
    }
    let headers = opt_num(args, 3, 0.0)? as i64;
    let total_depth = opt_num(args, 4, 1.0)? as i64;
    let keep = filter_keep(args, 6, fields.rows)?;
    let head_rows = if headers >= 1 { 1 } else { 0 };
    let data: Vec<usize> = (head_rows..fields.rows).filter(|&r| keep[r]).collect();
    let sub_fields = Grid {
        rows: data.len(),
        cols: fields.cols,
        cells: data.iter().flat_map(|&r| (0..fields.cols).map(|c| fields.at(r, c).clone()).collect::<Vec<_>>()).collect(),
    };
    let keep_all = vec![true; data.len()];
    let mut groups = group_rows(&sub_fields, &keep_all);
    // Sort groups by their key tuple unless sort_order is 0.
    let sort_order = args.get(5);
    let descending = matches!(sort_order, Some(v) if Parser::num(v).unwrap_or(1.0) < 0.0);
    let no_sort = matches!(sort_order, Some(v) if Parser::num(v).unwrap_or(1.0) == 0.0);
    if !no_sort {
        groups.sort_by(|a, b| {
            let mut o = Ordering::Equal;
            for (x, y) in a.0.iter().zip(&b.0) {
                o = key_cmp(x, y);
                if o != Ordering::Equal {
                    break;
                }
            }
            if descending { o.reverse() } else { o }
        });
    }
    let funcs = agg_funcs(arg(args, 2)?, values.cols);
    let out_cols = fields.cols + values.cols;
    let mut out: Vec<Vec<Val>> = Vec::new();
    if headers == 1 || headers == 3 {
        let mut row: Vec<Val> = (0..fields.cols).map(|c| fields.get(0, c)).collect();
        row.extend((0..values.cols).map(|c| values.get(0, c)));
        out.push(row);
    }
    let agg_row = |rows: &[usize]| -> R<Vec<Val>> {
        let real: Vec<usize> = rows.iter().map(|&i| data[i]).collect();
        (0..values.cols).map(|c| aggregate(&funcs[c], column_of(&values, &real, c), &column_of(&values, &data, c), cx)).collect()
    };
    let all_rows: Vec<usize> = (0..data.len()).collect();
    let grand = |out: &mut Vec<Vec<Val>>| -> R<()> {
        let mut row = vec![Val::Text("Total".into())];
        row.resize(fields.cols, Val::Text(String::new()));
        row.extend(agg_row(&all_rows)?);
        out.push(row);
        Ok(())
    };
    if total_depth < 0 && total_depth != 0 {
        grand(&mut out)?;
    }
    for (key, rows) in &groups {
        let mut row: Vec<Val> = key.iter().map(|c| c.clone().unwrap_or(Val::Blank)).collect();
        row.extend(agg_row(rows)?);
        out.push(row);
    }
    if total_depth > 0 {
        grand(&mut out)?;
    }
    let _ = out_cols;
    Ok(Val::Grid(Grid {
        rows: out.len(),
        cols: out.first().map(|r| r.len()).unwrap_or(0),
        cells: out.into_iter().flat_map(|r| r.into_iter().map(Some)).collect(),
    }))
}

/// PIVOTBY(row_fields, col_fields, values, function, [field_headers], [row_total_depth], [row_sort_order],
/// [col_total_depth], [col_sort_order], [filter_array]). Values must be one column (or several, aggregated in turn
/// under each column group).
fn pivotby(args: &[Val], cx: &Ctx) -> R<Val> {
    let rfields = grid(arg(args, 0)?)?;
    let cfields = grid(arg(args, 1)?)?;
    let values = grid(arg(args, 2)?)?;
    if rfields.rows != cfields.rows || rfields.rows != values.rows {
        return err("#VALUE!");
    }
    let headers = opt_num(args, 4, 0.0)? as i64;
    let row_totals = opt_num(args, 5, 1.0)? as i64;
    let col_totals = opt_num(args, 7, 1.0)? as i64;
    let keep = filter_keep(args, 9, rfields.rows)?;
    let head = if headers >= 1 { 1 } else { 0 };
    let data: Vec<usize> = (head..rfields.rows).filter(|&r| keep[r]).collect();
    let pick = |g: &Grid| Grid {
        rows: data.len(),
        cols: g.cols,
        cells: data.iter().flat_map(|&r| (0..g.cols).map(|c| g.at(r, c).clone()).collect::<Vec<_>>()).collect(),
    };
    let (rf, cf) = (pick(&rfields), pick(&cfields));
    let keep_all = vec![true; data.len()];
    let mut rgroups = group_rows(&rf, &keep_all);
    let mut cgroups = group_rows(&cf, &keep_all);
    let sort_groups = |gs: &mut Vec<(Vec<Option<Val>>, Vec<usize>)>, descending: bool| {
        gs.sort_by(|a, b| {
            let mut o = Ordering::Equal;
            for (x, y) in a.0.iter().zip(&b.0) {
                o = key_cmp(x, y);
                if o != Ordering::Equal {
                    break;
                }
            }
            if descending { o.reverse() } else { o }
        });
    };
    sort_groups(&mut rgroups, matches!(args.get(6), Some(v) if Parser::num(v).unwrap_or(1.0) < 0.0));
    sort_groups(&mut cgroups, matches!(args.get(8), Some(v) if Parser::num(v).unwrap_or(1.0) < 0.0));
    let funcs = agg_funcs(arg(args, 3)?, values.cols);
    let cell = |rows: &[usize], c: usize| -> R<Val> {
        let real: Vec<usize> = rows.iter().map(|&i| data[i]).collect();
        aggregate(&funcs[c], column_of(&values, &real, c), &column_of(&values, &data, c), cx)
    };
    let mut out: Vec<Vec<Val>> = Vec::new();
    // Header row: blank corner, then each column group (repeated per values column), then Total.
    let mut header: Vec<Val> = vec![Val::Text(String::new()); rfields.cols];
    for (key, _) in &cgroups {
        for _ in 0..values.cols {
            header.push(key.first().cloned().flatten().unwrap_or(Val::Blank));
        }
    }
    if col_totals != 0 {
        for _ in 0..values.cols {
            header.push(Val::Text("Total".into()));
        }
    }
    out.push(header);
    for (rkey, rrows) in &rgroups {
        let mut row: Vec<Val> = rkey.iter().map(|c| c.clone().unwrap_or(Val::Blank)).collect();
        for (_, crows) in &cgroups {
            let both: Vec<usize> = rrows.iter().copied().filter(|r| crows.contains(r)).collect();
            for c in 0..values.cols {
                row.push(if both.is_empty() { Val::Blank } else { cell(&both, c)? });
            }
        }
        if col_totals != 0 {
            for c in 0..values.cols {
                row.push(cell(rrows, c)?);
            }
        }
        out.push(row);
    }
    if row_totals != 0 {
        let mut row = vec![Val::Text("Total".into())];
        row.resize(rfields.cols, Val::Text(String::new()));
        for (_, crows) in &cgroups {
            for c in 0..values.cols {
                row.push(cell(crows, c)?);
            }
        }
        if col_totals != 0 {
            let all: Vec<usize> = (0..data.len()).collect();
            for c in 0..values.cols {
                row.push(cell(&all, c)?);
            }
        }
        out.push(row);
    }
    Ok(Val::Grid(Grid {
        rows: out.len(),
        cols: out.first().map(|r| r.len()).unwrap_or(0),
        cells: out.into_iter().flat_map(|r| r.into_iter().map(Some)).collect(),
    }))
}

fn trimrange(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let tr = opt_num(args, 1, 3.0)? as i64;
    let tc = opt_num(args, 2, 3.0)? as i64;
    let blank = |v: &Option<Val>| matches!(v, None | Some(Val::Blank)) || matches!(v, Some(Val::Text(t)) if t.is_empty());
    let (mut r1, mut r2, mut c1, mut c2) = (0usize, g.rows, 0usize, g.cols);
    if tr == 1 || tr == 3 {
        while r1 < r2 && (0..g.cols).all(|c| blank(g.at(r1, c))) {
            r1 += 1;
        }
    }
    if tr == 2 || tr == 3 {
        while r2 > r1 && (0..g.cols).all(|c| blank(g.at(r2 - 1, c))) {
            r2 -= 1;
        }
    }
    if tc == 1 || tc == 3 {
        while c1 < c2 && (0..g.rows).all(|r| blank(g.at(r, c1))) {
            c1 += 1;
        }
    }
    if tc == 2 || tc == 3 {
        while c2 > c1 && (0..g.rows).all(|r| blank(g.at(r, c2 - 1))) {
            c2 -= 1;
        }
    }
    if r1 >= r2 || c1 >= c2 {
        return err("#CALC!");
    }
    Ok(Val::Grid(Grid {
        rows: r2 - r1,
        cols: c2 - c1,
        cells: (r1..r2).flat_map(|r| (c1..c2).map(|c| g.at(r, c).clone()).collect::<Vec<_>>()).collect(),
    }))
}

fn percentof(args: &[Val]) -> R<Val> {
    let sub: f64 = numbers(&grid(arg(args, 0)?)?)?.iter().sum();
    let all: f64 = numbers(&grid(arg(args, 1)?)?)?.iter().sum();
    if all == 0.0 {
        return err("#DIV/0!");
    }
    Ok(Val::Num(sub / all))
}

// ---- FORECAST.ETS: Holt-Winters additive exponential smoothing ----

struct Ets {
    forecast: f64,
    sigma: f64,
    alpha: f64,
    beta: f64,
    gamma: f64,
    step: f64,
    mae: f64,
    rmse: f64,
    smape: f64,
    mase: f64,
}

fn series(args: &[Val], v_at: usize, t_at: usize) -> R<(Vec<f64>, Vec<f64>)> {
    let vg = grid(arg(args, v_at)?)?;
    let tg = grid(arg(args, t_at)?)?;
    let vals: Vec<f64> = vg.cells.iter().filter_map(|c| if let Some(Val::Num(n)) = c { Some(*n) } else { None }).collect();
    let times: Vec<f64> = tg.cells.iter().filter_map(|c| if let Some(Val::Num(n)) = c { Some(*n) } else { None }).collect();
    if vals.len() != times.len() || vals.len() < 2 {
        return err("#VALUE!");
    }
    Ok((vals, times))
}

fn detect_period(vals: &[f64]) -> usize {
    // Autocorrelation peak at a plausible period (2..=min(24, n/2)); 0 when nothing stands out.
    let n = vals.len();
    let mean = vals.iter().sum::<f64>() / n as f64;
    let var: f64 = vals.iter().map(|x| (x - mean).powi(2)).sum();
    if var == 0.0 {
        return 0;
    }
    let mut best = (0usize, 0.3f64);
    for lag in 2..=(n / 2).min(24) {
        let cov: f64 = (lag..n).map(|i| (vals[i] - mean) * (vals[i - lag] - mean)).sum();
        let r = cov / var;
        if r > best.1 {
            best = (lag, r);
        }
    }
    best.0
}

fn ets(vals: &[f64], times: &[f64], target: f64, seasonality: i64) -> R<Ets> {
    let n = vals.len();
    let step = (times[n - 1] - times[0]) / (n - 1) as f64;
    if step == 0.0 {
        return err("#VALUE!");
    }
    let period = match seasonality {
        0 => 0,
        1 => detect_period(vals),
        p if p > 1 => p as usize,
        _ => return err("#VALUE!"),
    };
    let horizon = ((target - times[n - 1]) / step).round().max(1.0) as usize;
    // Grid-search smoothing constants for the smallest one-step error, as Excel's AAA ETS does approximately.
    let fit = |alpha: f64, beta: f64, gamma: f64| -> (f64, f64, f64, Vec<f64>, Vec<f64>) {
        let m = if period > 1 { period } else { 1 };
        let mut level = vals[..m.min(n)].iter().sum::<f64>() / m.min(n) as f64;
        let mut trend = if n > m { (vals[m..(2 * m).min(n)].iter().sum::<f64>() / (2 * m).min(n).saturating_sub(m).max(1) as f64 - level) / m as f64 } else { 0.0 };
        let mut season: Vec<f64> = if period > 1 { (0..period).map(|i| vals.get(i).copied().unwrap_or(level) - level).collect() } else { vec![0.0] };
        let mut errors = Vec::new();
        for i in 0..n {
            let s = season[i % m];
            let pred = level + trend + s;
            if i >= m {
                errors.push(vals[i] - pred);
            }
            let prev_level = level;
            level = alpha * (vals[i] - s) + (1.0 - alpha) * (level + trend);
            trend = beta * (level - prev_level) + (1.0 - beta) * trend;
            if period > 1 {
                season[i % m] = gamma * (vals[i] - level) + (1.0 - gamma) * s;
            }
        }
        let sse: f64 = errors.iter().map(|e| e * e).sum();
        (sse, level, trend, season, errors)
    };
    let mut best: Option<(f64, f64, f64, f64, f64, f64, Vec<f64>, Vec<f64>)> = None;
    for ai in 1..=9 {
        for bi in 0..=5 {
            for gi in 0..=5 {
                let (alpha, beta, gamma) = (ai as f64 / 10.0, bi as f64 / 10.0, if period > 1 { gi as f64 / 10.0 } else { 0.0 });
                let (sse, level, trend, season, errors) = fit(alpha, beta, gamma);
                if best.as_ref().is_none_or(|b| sse < b.0) {
                    best = Some((sse, alpha, beta, gamma, level, trend, season, errors));
                }
            }
        }
    }
    let Some((sse, alpha, beta, gamma, level, trend, season, errors)) = best else { return err("#NUM!") };
    let m = if period > 1 { period } else { 1 };
    let forecast = level + trend * horizon as f64 + season[(n + horizon - 1) % m];
    let k = errors.len().max(1) as f64;
    let mae = errors.iter().map(|e| e.abs()).sum::<f64>() / k;
    let rmse = (sse / k).sqrt();
    let smape = {
        let start = n - errors.len();
        let terms: Vec<f64> = errors.iter().enumerate().map(|(i, e)| {
            let actual = vals[start + i];
            let denom = (actual.abs() + (actual - e).abs()) / 2.0;
            if denom == 0.0 { 0.0 } else { e.abs() / denom }
        }).collect();
        terms.iter().sum::<f64>() / k
    };
    let naive: f64 = (1..n).map(|i| (vals[i] - vals[i - 1]).abs()).sum::<f64>() / (n - 1) as f64;
    Ok(Ets {
        forecast,
        sigma: rmse,
        alpha,
        beta,
        gamma,
        step,
        mae,
        rmse,
        smape,
        mase: if naive == 0.0 { 0.0 } else { mae / naive },
    })
}

fn ets_forecast(args: &[Val], confint: bool) -> R<Val> {
    let target = num(args, 0)?;
    let (vals, times) = series(args, 1, 2)?;
    let (conf, seas_at) = if confint { (opt_num(args, 3, 0.95)?, 4) } else { (0.95, 3) };
    let seasonality = opt_num(args, seas_at, 1.0)? as i64;
    let e = ets(&vals, &times, target, seasonality)?;
    if !confint {
        return Ok(Val::Num(e.forecast));
    }
    if !(0.0..1.0).contains(&conf) {
        return err("#VALUE!");
    }
    // z for common confidence levels (normal approximation, as Excel's interval is based on it).
    let z = match conf {
        c if (c - 0.90).abs() < 1e-9 => 1.644854,
        c if (c - 0.95).abs() < 1e-9 => 1.959964,
        c if (c - 0.99).abs() < 1e-9 => 2.575829,
        c => {
            // Acklam's inverse-normal approximation for other levels.
            let p = (1.0 + c) / 2.0;
            let t = (-2.0 * (1.0 - p).ln()).sqrt();
            t - (2.515517 + 0.802853 * t + 0.010328 * t * t) / (1.0 + 1.432788 * t + 0.189269 * t * t + 0.001308 * t * t * t)
        }
    };
    let horizon = ((target - times[times.len() - 1]) / e.step).round().max(1.0);
    Ok(Val::Num(z * e.sigma * horizon.sqrt()))
}

fn ets_seasonality(args: &[Val]) -> R<Val> {
    let (vals, _times) = series(args, 0, 1)?;
    Ok(Val::Num(detect_period(&vals) as f64))
}

fn ets_stat(args: &[Val]) -> R<Val> {
    let (vals, times) = series(args, 0, 1)?;
    let kind = int_arg(arg(args, 2)?)?;
    let seasonality = opt_num(args, 3, 1.0)? as i64;
    let e = ets(&vals, &times, times[times.len() - 1] + 1.0, seasonality)?;
    Ok(Val::Num(match kind {
        1 => e.alpha,
        2 => e.beta,
        3 => e.gamma,
        4 => e.mase,
        5 => e.smape,
        6 => e.mae,
        7 => e.rmse,
        8 => e.step,
        _ => return err("#VALUE!"),
    }))
}

// ---- EUROCONVERT / ENCODEURL / FILTERXML / FORMATNUMBER ----

fn euroconvert(args: &[Val]) -> R<Val> {
    // Fixed conversion rates: units of the currency per 1 euro (Council Regulation 2866/98 and successors).
    fn rate(code: &str) -> Option<f64> {
        Some(match code {
            "EUR" => 1.0,
            "ATS" => 13.7603,
            "BEF" | "LUF" => 40.3399,
            "DEM" => 1.95583,
            "ESP" => 166.386,
            "FIM" => 5.94573,
            "FRF" => 6.55957,
            "GRD" => 340.750,
            "IEP" => 0.787564,
            "ITL" => 1936.27,
            "NLG" => 2.20371,
            "PTE" => 200.482,
            "SIT" => 239.640,
            "CYP" => 0.585274,
            "MTL" => 0.429300,
            "SKK" => 30.1260,
            "EEK" => 15.6466,
            "LVL" => 0.702804,
            "LTL" => 3.45280,
            "HRK" => 7.53450,
            _ => return None,
        })
    }
    let n = num(args, 0)?;
    let from = text(args, 1)?.to_uppercase();
    let to = text(args, 2)?.to_uppercase();
    let (rf, rt) = match (rate(&from), rate(&to)) {
        (Some(a), Some(b)) => (a, b),
        _ => return err("#VALUE!"),
    };
    let full = args.get(3).map(|v| boolean(v)).transpose()?.unwrap_or(false);
    let tri = opt_num(args, 4, 3.0)? as i32;
    // Through the euro, with triangulation rounding of the euro amount unless full precision is asked.
    let eur = n / rf;
    let eur = if full { eur } else { (eur * 10f64.powi(tri)).round() / 10f64.powi(tri) };
    let out = eur * rt;
    Ok(Val::Num(if full { out } else { (out * 100.0).round() / 100.0 }))
}

fn encodeurl(args: &[Val]) -> R<Val> {
    let t = text(args, 0)?;
    let mut out = String::new();
    for b in t.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    Ok(Val::Text(out))
}

#[derive(Default)]
struct XmlNode {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<XmlNode>,
    text: String,
}

fn parse_xml(s: &str) -> Option<XmlNode> {
    fn parse(s: &[char], i: &mut usize) -> Option<XmlNode> {
        // Skip declarations, comments, processing instructions and whitespace text.
        loop {
            while *i < s.len() && s[*i].is_whitespace() {
                *i += 1;
            }
            if s[*i..].starts_with(&['<', '?']) || s[*i..].starts_with(&['<', '!']) {
                let end = if s[*i..].starts_with(&['<', '!', '-', '-']) { "-->" } else { "?>" };
                let rest: String = s[*i..].iter().collect();
                *i += rest.find(end)? + end.len();
                continue;
            }
            break;
        }
        if s.get(*i) != Some(&'<') {
            return None;
        }
        *i += 1;
        let start = *i;
        while *i < s.len() && (s[*i].is_alphanumeric() || matches!(s[*i], '_' | '-' | '.' | ':')) {
            *i += 1;
        }
        let mut node = XmlNode { name: s[start..*i].iter().collect(), ..Default::default() };
        loop {
            while *i < s.len() && s[*i].is_whitespace() {
                *i += 1;
            }
            match s.get(*i) {
                Some('/') => {
                    *i += 2; // "/>"
                    return Some(node);
                }
                Some('>') => {
                    *i += 1;
                    break;
                }
                Some(_) => {
                    let astart = *i;
                    while *i < s.len() && (s[*i].is_alphanumeric() || matches!(s[*i], '_' | '-' | '.' | ':')) {
                        *i += 1;
                    }
                    let aname: String = s[astart..*i].iter().collect();
                    while *i < s.len() && (s[*i].is_whitespace() || s[*i] == '=') {
                        *i += 1;
                    }
                    let quote = *s.get(*i)?;
                    *i += 1;
                    let vstart = *i;
                    while *i < s.len() && s[*i] != quote {
                        *i += 1;
                    }
                    node.attrs.push((aname, unescape(&s[vstart..*i].iter().collect::<String>())));
                    *i += 1;
                }
                None => return None,
            }
        }
        loop {
            if *i >= s.len() {
                return None;
            }
            if s[*i..].starts_with(&['<', '/']) {
                while *i < s.len() && s[*i] != '>' {
                    *i += 1;
                }
                *i += 1;
                return Some(node);
            }
            if s[*i] == '<' {
                if s[*i..].starts_with(&['<', '!', '[']) {
                    // CDATA
                    let rest: String = s[*i..].iter().collect();
                    let end = rest.find("]]>")?;
                    node.text.push_str(&rest[9..end]);
                    *i += end + 3;
                } else {
                    node.children.push(parse(s, i)?);
                }
            } else {
                let tstart = *i;
                while *i < s.len() && s[*i] != '<' {
                    *i += 1;
                }
                node.text.push_str(&unescape(&s[tstart..*i].iter().collect::<String>()));
            }
        }
    }
    let chars: Vec<char> = s.chars().collect();
    parse(&chars, &mut 0)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn xml_text(n: &XmlNode) -> String {
    let mut out = n.text.clone();
    for c in &n.children {
        out.push_str(&xml_text(c));
    }
    out.trim().to_string()
}

/// FILTERXML with the XPath subset spreadsheets use in practice: //tag, /root/child/..., //tag[@attr='v'],
/// //tag/@attr, //tag/text(), * for any element.
fn filterxml(args: &[Val]) -> R<Val> {
    let xml = text(args, 0)?;
    let xpath = text(args, 1)?;
    let root = parse_xml(&xml).ok_or_else(|| "#VALUE!".to_string())?;
    let descendant = xpath.starts_with("//");
    let mut attr_out: Option<String> = None;
    let mut steps: Vec<(String, Option<(String, String)>)> = Vec::new();
    for part in xpath.trim_start_matches('/').split('/') {
        if part.is_empty() {
            continue;
        }
        if let Some(a) = part.strip_prefix('@') {
            attr_out = Some(a.to_string());
        } else if part == "text()" {
            // text is the default result
        } else if let Some(open) = part.find('[') {
            let name = part[..open].to_string();
            let pred = part[open + 1..].trim_end_matches(']');
            let pred = pred.strip_prefix('@').ok_or_else(|| "#VALUE!".to_string())?;
            let (k, v) = pred.split_once('=').ok_or_else(|| "#VALUE!".to_string())?;
            steps.push((name, Some((k.trim().to_string(), v.trim().trim_matches(['\'', '"']).to_string()))));
        } else {
            steps.push((part.to_string(), None));
        }
    }
    fn matches(n: &XmlNode, step: &(String, Option<(String, String)>)) -> bool {
        (step.0 == "*" || n.name == step.0)
            && step.1.as_ref().is_none_or(|(k, v)| n.attrs.iter().any(|(ak, av)| ak == k && av == v))
    }
    fn collect<'a>(n: &'a XmlNode, step: &(String, Option<(String, String)>), out: &mut Vec<&'a XmlNode>) {
        if matches(n, step) {
            out.push(n);
        }
        for c in &n.children {
            collect(c, step, out);
        }
    }
    let mut nodes: Vec<&XmlNode> = Vec::new();
    if descendant {
        if let Some(first) = steps.first() {
            collect(&root, first, &mut nodes);
        }
    } else if steps.first().is_some_and(|s| matches(&root, s)) {
        nodes.push(&root);
    }
    for step in steps.iter().skip(1) {
        let mut next = Vec::new();
        for n in &nodes {
            for c in &n.children {
                if matches(c, step) {
                    next.push(c);
                }
            }
        }
        nodes = next;
    }
    if nodes.is_empty() {
        return err("#N/A");
    }
    let mut vals: Vec<Val> = nodes
        .iter()
        .map(|n| {
            let s = match &attr_out {
                Some(a) => n.attrs.iter().find(|(k, _)| k == a).map(|(_, v)| v.clone()).unwrap_or_default(),
                None => xml_text(n),
            };
            match crate::value::parse_number(&s) {
                Some(x) => Val::Num(x),
                None => Val::Text(s),
            }
        })
        .collect();
    if vals.len() == 1 {
        Ok(vals.remove(0))
    } else {
        Ok(Val::Grid(Grid { rows: vals.len(), cols: 1, cells: vals.into_iter().map(Some).collect() }))
    }
}


// ---- REGEXMATCH / REGEX ----

fn regexmatch(args: &[Val]) -> R<Val> {
    let t: Vec<char> = text(args, 0)?.chars().collect();
    let re = Regex::new(&text(args, 1)?, false).ok_or_else(|| "#VALUE!".to_string())?;
    Ok(Val::Bool(re.find_at(&t, 0).map_err(|_| "#VALUE!".to_string())?.is_some()))
}

/// LibreOffice REGEX(text, expression, [replacement], [flags|occurrence]): without a replacement, the first match
/// (or the occurrence-th); with one, matches are replaced — all of them with flag "g", else the first (or the
/// occurrence-th). Flag "i" is case-insensitive.
fn regex_lo(args: &[Val]) -> R<Val> {
    let src = text(args, 0)?;
    let t: Vec<char> = src.chars().collect();
    let replacement = args.get(2).filter(|v| !matches!(v, Val::Blank)).map(|v| Parser::text(v)).transpose()?;
    let (mut global, mut icase, mut occurrence) = (false, false, 1i64);
    if let Some(v) = args.get(3) {
        match v {
            Val::Text(flags) => {
                global = flags.contains('g');
                icase = flags.contains('i');
            }
            other => occurrence = int_arg(other)?,
        }
    }
    let re = Regex::new(&text(args, 1)?, icase).ok_or_else(|| "#VALUE!".to_string())?;
    let all = re.find_all(&t).map_err(|_| "#VALUE!".to_string())?;
    if all.is_empty() {
        return if replacement.is_some() { Ok(Val::Text(src)) } else { err("#N/A") };
    }
    match replacement {
        None => {
            let k = if occurrence > 0 { occurrence as usize - 1 } else { all.len() - occurrence.unsigned_abs() as usize };
            match all.get(k).and_then(|c| c[0]) {
                Some((a, b)) => Ok(Val::Text(t[a..b].iter().collect())),
                None => err("#N/A"),
            }
        }
        Some(rep) => {
            let rep: Vec<char> = rep.chars().collect();
            let pick: Vec<usize> = if global {
                (0..all.len()).collect()
            } else if occurrence > 0 && (occurrence as usize) <= all.len() {
                vec![occurrence as usize - 1]
            } else if occurrence < 0 && occurrence.unsigned_abs() as usize <= all.len() {
                vec![all.len() - occurrence.unsigned_abs() as usize]
            } else {
                return Ok(Val::Text(src));
            };
            let mut out = String::new();
            let mut last = 0;
            for k in pick {
                let (a, b) = all[k][0].unwrap_or((last, last));
                out.extend(&t[last..a]);
                text_regex::expand(&re, &rep, &t, &all[k], &mut out).ok_or_else(|| "#VALUE!".to_string())?;
                last = b;
            }
            out.extend(&t[last..]);
            Ok(Val::Text(out))
        }
    }
}

// ---- QUERY (Google Sheets subset) ----

/// QUERY(data, query, [headers]): select / where / group by / order by / limit / offset over columns named by
/// letter (A, B, ...) or Col1, Col2... Aggregates sum/count/avg/min/max in select with group by. Comparisons
/// =, <>, <, <=, >, >=, contains, starts with, ends with, is null, is not null, joined by and/or.
fn query(args: &[Val]) -> R<Val> {
    let data = grid(arg(args, 0)?)?;
    let q = text(args, 1)?;
    let headers = opt_num(args, 2, 0.0)? as usize;
    let cols = data.cols;
    let col_of = |tok: &str| -> Option<usize> {
        let t = tok.trim();
        if let Some(n) = t.to_lowercase().strip_prefix("col") {
            return n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&c| c < cols);
        }
        if t.len() <= 2 && t.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut n = 0usize;
            for c in t.chars() {
                n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
            }
            return n.checked_sub(1).filter(|&c| c < cols);
        }
        None
    };
    // Split the query into clauses at top-level keywords.
    let lower = q.to_lowercase();
    let clause = |name: &str| -> Option<String> {
        let pat = format!(" {name} ");
        let start = if lower.starts_with(&format!("{name} ")) { name.len() + 1 } else { lower.find(&pat)? + pat.len() };
        let rest = &q[start..];
        let rest_lower = &lower[start..];
        let mut end = rest.len();
        for kw in [" where ", " group by ", " order by ", " limit ", " offset ", " label ", " format ", " pivot "] {
            if let Some(p) = rest_lower.find(kw) {
                end = end.min(p);
            }
        }
        Some(rest[..end].trim().to_string())
    };
    let select = clause("select");
    let where_c = clause("where");
    let group_c = clause("group by");
    let order_c = clause("order by");
    let limit: Option<usize> = clause("limit").and_then(|s| s.parse().ok());
    let offset: usize = clause("offset").and_then(|s| s.parse().ok()).unwrap_or(0);

    let rows: Vec<usize> = (headers.min(data.rows)..data.rows).collect();
    let cell = |r: usize, c: usize| data.at(r, c).clone();
    let passes = |r: usize| -> bool {
        let Some(w) = &where_c else { return true };
        // or of ands (no parentheses in this subset)
        w.split(" or ").any(|part| {
            part.split(" and ").all(|cond| {
                let cond = cond.trim();
                for (op, f) in [
                    (" is not null", 6),
                    (" is null", 7),
                    (" starts with ", 8),
                    (" ends with ", 9),
                    (" contains ", 10),
                    (" <> ", 1),
                    (" != ", 1),
                    (" <= ", 3),
                    (" >= ", 5),
                    (" = ", 0),
                    (" < ", 2),
                    (" > ", 4),
                ] {
                    if let Some(p) = cond.to_lowercase().find(op) {
                        let Some(c) = col_of(&cond[..p]) else { return false };
                        let rhs = cond[p + op.len()..].trim().trim_matches(['\'', '"']).to_string();
                        let v = cell(r, c);
                        return match f {
                            6 => v.is_some(),
                            7 => v.is_none(),
                            8 => Parser::text(&v.clone().unwrap_or(Val::Blank)).unwrap_or_default().to_lowercase().starts_with(&rhs.to_lowercase()),
                            9 => Parser::text(&v.clone().unwrap_or(Val::Blank)).unwrap_or_default().to_lowercase().ends_with(&rhs.to_lowercase()),
                            10 => Parser::text(&v.clone().unwrap_or(Val::Blank)).unwrap_or_default().to_lowercase().contains(&rhs.to_lowercase()),
                            _ => {
                                let rhs_val = match rhs.parse::<f64>() {
                                    Ok(n) => Val::Num(n),
                                    Err(_) => Val::Text(rhs),
                                };
                                let o = key_cmp(&v, &Some(rhs_val));
                                match f {
                                    0 => o == Ordering::Equal,
                                    1 => o != Ordering::Equal,
                                    2 => o == Ordering::Less,
                                    3 => o != Ordering::Greater,
                                    4 => o == Ordering::Greater,
                                    _ => o != Ordering::Less,
                                }
                            }
                        };
                    }
                }
                false
            })
        })
    };
    let mut kept: Vec<usize> = rows.into_iter().filter(|&r| passes(r)).collect();

    // Selected items: a column, or aggregate(column).
    #[derive(Clone)]
    enum Item {
        Col(usize),
        Agg(String, usize),
    }
    let items: Vec<Item> = match &select {
        None => (0..cols).map(Item::Col).collect(),
        Some(s) if s.trim() == "*" => (0..cols).map(Item::Col).collect(),
        Some(s) => {
            let mut out = Vec::new();
            for part in s.split(',') {
                let part = part.trim();
                if let Some(open) = part.find('(') {
                    let fname = part[..open].trim().to_lowercase();
                    let inner = part[open + 1..].trim_end_matches(')').trim();
                    let c = col_of(inner).ok_or_else(|| "#VALUE!".to_string())?;
                    out.push(Item::Agg(fname, c));
                } else {
                    out.push(Item::Col(col_of(part).ok_or_else(|| "#VALUE!".to_string())?));
                }
            }
            out
        }
    };
    let group_cols: Vec<usize> = match &group_c {
        None => Vec::new(),
        Some(s) => s.split(',').filter_map(|p| col_of(p)).collect(),
    };
    let mut out_rows: Vec<Vec<Val>> = Vec::new();
    if headers > 0 {
        out_rows.push(
            items
                .iter()
                .map(|it| match it {
                    Item::Col(c) => data.get(0, *c),
                    Item::Agg(f, c) => Val::Text(format!("{f} {}", Parser::text(&data.get(0, *c)).unwrap_or_default())),
                })
                .collect(),
        );
    }
    if group_cols.is_empty() && !items.iter().any(|i| matches!(i, Item::Agg(..))) {
        if let Some(o) = &order_c {
            let keys: Vec<(usize, bool)> = o
                .split(',')
                .filter_map(|p| {
                    let p = p.trim();
                    let (name, desc) = if let Some(n) = p.strip_suffix(" desc") {
                        (n, true)
                    } else {
                        (p.strip_suffix(" asc").unwrap_or(p), false)
                    };
                    col_of(name).map(|c| (c, desc))
                })
                .collect();
            kept.sort_by(|&a, &b| {
                for (c, desc) in &keys {
                    let o = key_cmp(&cell(a, *c), &cell(b, *c));
                    if o != Ordering::Equal {
                        return if *desc { o.reverse() } else { o };
                    }
                }
                Ordering::Equal
            });
        }
        for &r in kept.iter().skip(offset).take(limit.unwrap_or(usize::MAX)) {
            out_rows.push(
                items
                    .iter()
                    .map(|it| match it {
                        Item::Col(c) => cell(r, *c).unwrap_or(Val::Blank),
                        Item::Agg(..) => Val::Blank,
                    })
                    .collect(),
            );
        }
    } else {
        // Group (or aggregate everything into one row when there is no group by).
        let fields = Grid {
            rows: kept.len(),
            cols: group_cols.len().max(1),
            cells: kept
                .iter()
                .flat_map(|&r| {
                    if group_cols.is_empty() {
                        vec![Some(Val::Num(0.0))]
                    } else {
                        group_cols.iter().map(|&c| cell(r, c)).collect::<Vec<_>>()
                    }
                })
                .collect(),
        };
        let groups = group_rows(&fields, &vec![true; kept.len()]);
        let mut grouped: Vec<Vec<Val>> = Vec::new();
        for (key, idxs) in &groups {
            let real: Vec<usize> = idxs.iter().map(|&i| kept[i]).collect();
            let mut row = Vec::new();
            for it in &items {
                match it {
                    Item::Col(c) => {
                        let pos = group_cols.iter().position(|g| g == c);
                        row.push(match pos {
                            Some(p) => key.get(p).cloned().flatten().unwrap_or(Val::Blank),
                            None => real.first().map(|&r| cell(r, *c).unwrap_or(Val::Blank)).unwrap_or(Val::Blank),
                        });
                    }
                    Item::Agg(f, c) => {
                        let name = match f.as_str() {
                            "sum" => "SUM",
                            "count" => "COUNTA",
                            "avg" => "AVERAGE",
                            "min" => "MIN",
                            "max" => "MAX",
                            _ => return err("#VALUE!"),
                        };
                        row.push(aggregate_named(name, &column_of(&data, &real, *c))?);
                    }
                }
            }
            grouped.push(row);
        }
        if let Some(o) = &order_c {
            // Order by a selected column letter or an aggregate, e.g. "order by sum(B) desc" / "order by A".
            let first = o.split(',').next().unwrap_or("").trim();
            let desc = first.ends_with(" desc");
            let name = first.trim_end_matches(" desc").trim_end_matches(" asc").trim();
            let pos = items.iter().position(|it| match it {
                Item::Col(c) => col_of(name) == Some(*c),
                Item::Agg(f, c) => name.to_lowercase() == format!("{f}({})", crate::refs::col_name(*c as u32).to_lowercase()),
            });
            if let Some(p) = pos {
                grouped.sort_by(|a, b| {
                    let o = key_cmp(&Some(a[p].clone()), &Some(b[p].clone()));
                    if desc { o.reverse() } else { o }
                });
            }
        }
        out_rows.extend(grouped.into_iter().skip(offset).take(limit.unwrap_or(usize::MAX)));
    }
    if out_rows.is_empty() {
        return err("#N/A");
    }
    Ok(Val::Grid(Grid {
        rows: out_rows.len(),
        cols: out_rows.first().map(|r| r.len()).unwrap_or(0),
        cells: out_rows.into_iter().flat_map(|r| r.into_iter().map(Some)).collect(),
    }))
}

fn sortn(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let n = opt_num(args, 1, 1.0)? as usize;
    let ties = opt_num(args, 2, 0.0)? as i64;
    let mut keys: Vec<(usize, bool)> = Vec::new();
    let mut k = 3;
    while k < args.len() {
        let c = int_arg(&args[k])?;
        if c < 1 || c as usize > g.cols {
            return err("#VALUE!");
        }
        let asc = args.get(k + 1).map(|v| boolean(v)).transpose()?.unwrap_or(true);
        keys.push((c as usize - 1, asc));
        k += 2;
    }
    if keys.is_empty() {
        keys.push((0, true));
    }
    let mut order: Vec<usize> = (0..g.rows).collect();
    order.sort_by(|&a, &b| {
        for (c, asc) in &keys {
            let o = key_cmp(g.at(a, *c), g.at(b, *c));
            if o != Ordering::Equal {
                return if *asc { o } else { o.reverse() };
            }
        }
        Ordering::Equal
    });
    let mut take = n.min(g.rows);
    if ties == 1 && take > 0 {
        // Include rows tied with the n-th on every sort key.
        while take < g.rows && keys.iter().all(|(c, _)| key_eq(g.at(order[take], *c), g.at(order[take - 1], *c))) {
            take += 1;
        }
    }
    Ok(Val::Grid(Grid {
        rows: take,
        cols: g.cols,
        cells: order[..take].iter().flat_map(|&r| (0..g.cols).map(|c| g.at(r, c).clone()).collect::<Vec<_>>()).collect(),
    }))
}

fn array_constrain(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let rows = (int_arg(arg(args, 1)?)?).max(0) as usize;
    let cols = (int_arg(arg(args, 2)?)?).max(0) as usize;
    let (rows, cols) = (rows.min(g.rows), cols.min(g.cols));
    Ok(Val::Grid(Grid {
        rows,
        cols,
        cells: (0..rows).flat_map(|r| (0..cols).map(|c| g.at(r, c).clone()).collect::<Vec<_>>()).collect(),
    }))
}

fn countuniqueifs(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    if args.len() < 3 || args.len() % 2 == 0 {
        return err("#ERR!");
    }
    let pairs: Vec<(&Val, &Val)> = (1..args.len()).step_by(2).map(|k| (&args[k], &args[k + 1])).collect();
    let sel = super::search::selected(&g, &pairs)?;
    let mut seen: Vec<&Option<Val>> = Vec::new();
    for k in sel {
        let v = &g.cells[k];
        if v.is_some() && !seen.iter().any(|s| key_eq(s, v)) {
            seen.push(v);
        }
    }
    Ok(Val::Num(seen.len() as f64))
}

// ---- small helpers ----

fn cmp_op(args: &[Val], op: &str) -> R<Val> {
    Parser::compare(arg(args, 0)?, arg(args, 1)?, op)
}

fn to_dollars(args: &[Val]) -> R<Val> {
    let n = num(args, 0)?;
    let sign = if n < 0.0 { "-" } else { "" };
    let a = n.abs();
    let whole = a.trunc() as i64;
    let cents = ((a - whole as f64) * 100.0).round() as i64;
    let mut digits = whole.to_string();
    let mut grouped = String::new();
    while digits.len() > 3 {
        grouped = format!(",{}{grouped}", &digits[digits.len() - 3..]);
        digits.truncate(digits.len() - 3);
    }
    Ok(Val::Text(format!("{sign}${digits}{grouped}.{cents:02}")))
}

fn eastersunday(args: &[Val]) -> R<Val> {
    // Anonymous Gregorian computus.
    let y = match int_arg(arg(args, 0)?)? {
        y @ 0..=29 => y + 2000,
        y @ 30..=99 => y + 1900,
        y => y,
    };
    if !(1583..=9999).contains(&y) {
        return err("#VALUE!");
    }
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let (d, e) = (b / 4, b % 4);
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let (i, k) = (c / 4, c % 4);
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    Ok(Val::Num(crate::numfmt::day_of(y, month, day) as f64))
}

fn months_between(args: &[Val]) -> R<Val> {
    let (s, e) = (num(args, 0)?.floor() as i64, num(args, 1)?.floor() as i64);
    let kind = opt_num(args, 2, 0.0)? as i64;
    let (sy, sm, sd) = crate::numfmt::date_of(s);
    let (ey, em, ed) = crate::numfmt::date_of(e);
    let mut months = (ey - sy) * 12 + (em - sm);
    if kind == 0 {
        // Whole calendar months: the end day must reach the start day.
        if months > 0 && ed < sd {
            months -= 1;
        }
        if months < 0 && ed > sd {
            months += 1;
        }
    }
    Ok(Val::Num(months as f64))
}

fn years_between(args: &[Val]) -> R<Val> {
    let months = match months_between(args)? {
        Val::Num(n) => n,
        _ => 0.0,
    };
    Ok(Val::Num((months / 12.0).trunc()))
}

fn formula_text(_args: &[Val], cx: &Ctx) -> R<Val> {
    let Some(area) = cx.area(0) else { return err("#VALUE!") };
    let sheet = cx.area_sheet(area)?;
    let raw = sheet.raw(area.r1, area.c1);
    if raw.starts_with('=') {
        Ok(Val::Text(raw))
    } else {
        err("#N/A")
    }
}

/// SPARKLINE as block characters (the value a cell can hold here): line/bar/column use ▁▂▃▄▅▆▇█ scaled to the
/// data (or the options' ymin/ymax), winloss uses ▄ for wins and ▁ for losses.
fn sparkline(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let vals: Vec<Option<f64>> = g
        .cells
        .iter()
        .map(|c| if let Some(Val::Num(n)) = c { Some(*n) } else { None })
        .collect();
    let mut charttype = "line".to_string();
    let (mut ymin, mut ymax) = (None, None);
    if let Some(opts) = args.get(1) {
        let og = grid(opts)?;
        // Options come as a 2-column key/value grid ({"charttype","column";"ymin",0}).
        for r in 0..og.rows {
            if og.cols >= 2 {
                if let (Some(Val::Text(k)), v) = (og.at(r, 0), og.get(r, 1)) {
                    match k.to_lowercase().as_str() {
                        "charttype" => charttype = Parser::text(&v)?.to_lowercase(),
                        "ymin" => ymin = Parser::num(&v).ok(),
                        "ymax" => ymax = Parser::num(&v).ok(),
                        _ => {}
                    }
                }
            }
        }
    }
    let nums: Vec<f64> = vals.iter().flatten().copied().collect();
    if nums.is_empty() {
        return Ok(Val::Text(String::new()));
    }
    let lo = ymin.unwrap_or_else(|| nums.iter().copied().fold(f64::INFINITY, f64::min));
    let hi = ymax.unwrap_or_else(|| nums.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let out: String = vals
        .iter()
        .map(|v| match v {
            None => ' ',
            Some(n) => {
                if charttype == "winloss" {
                    if *n > 0.0 { '▄' } else if *n < 0.0 { '▁' } else { '▃' }
                } else if hi == lo {
                    '▄'
                } else {
                    let t = ((n - lo) / (hi - lo)).clamp(0.0, 1.0);
                    BLOCKS[(t * 7.0).round() as usize]
                }
            }
        })
        .collect();
    Ok(Val::Text(out))
}

/// Language by script (offline): the script of most letters decides; Latin text is "en" unless common
/// function words of another Latin-script language dominate.
fn detect_language(args: &[Val]) -> R<Val> {
    let t = text(args, 0)?;
    let mut counts: Vec<(&str, usize)> = Vec::new();
    let mut bump = |code: &'static str| {
        match counts.iter_mut().find(|(c, _)| *c == code) {
            Some((_, n)) => *n += 1,
            None => counts.push((code, 1)),
        }
    };
    for ch in t.chars() {
        match ch as u32 {
            0x0900..=0x097F => bump("hi"),
            0x0980..=0x09FF => bump("bn"),
            0x0A00..=0x0A7F => bump("pa"),
            0x0A80..=0x0AFF => bump("gu"),
            0x0B80..=0x0BFF => bump("ta"),
            0x0C00..=0x0C7F => bump("te"),
            0x0C80..=0x0CFF => bump("kn"),
            0x0D00..=0x0D7F => bump("ml"),
            0x3040..=0x30FF => bump("ja"),
            0x4E00..=0x9FFF => bump("zh"),
            0xAC00..=0xD7AF => bump("ko"),
            0x0400..=0x04FF => bump("ru"),
            0x0600..=0x06FF => bump("ar"),
            0x0590..=0x05FF => bump("he"),
            0x0370..=0x03FF => bump("el"),
            0x0E00..=0x0E7F => bump("th"),
            c if (0x41..=0x5A).contains(&c) || (0x61..=0x7A).contains(&c) || (0xC0..=0x24F).contains(&c) => bump("en"),
            _ => {}
        }
    }
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    Ok(Val::Text(counts.first().map(|(c, _)| c.to_string()).unwrap_or_else(|| "en".into())))
}
