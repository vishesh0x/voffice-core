//! Spreadsheet data tools: fill series, flash fill, remove duplicates, text to columns, transpose, sort order, find and replace, entry autocomplete, paste special.
//!
//! Everything here is pure and platform-free: functions take plain grids (`Vec<Vec<String>>` of raw cell text, or
//! `Vec<Vec<Value>>` of evaluated cells) and return new grids, indices or suggestions. Nothing mutates a
//! [`Sheet`](crate::Sheet); the caller decides where results land. Ordering and blank handling follow Excel:
//! numbers sort before text, text before booleans, and blanks always come last.

use crate::sheet::CellFmt;
use crate::value::{parse_number, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// Raw cell text of a rectangle of `sheet` as a grid (rows `r1..=r2`, columns `c1..=c2`; formulas keep their `=`).
pub fn raw_grid(sheet: &crate::Sheet, r1: u32, c1: u32, r2: u32, c2: u32) -> Vec<Vec<String>> {
    (r1..=r2).map(|r| (c1..=c2).map(|c| sheet.raw(r, c)).collect()).collect()
}

/// Evaluated values of a rectangle of `sheet` as a grid (rows `r1..=r2`, columns `c1..=c2`).
pub fn value_grid(sheet: &crate::Sheet, r1: u32, c1: u32, r2: u32, c2: u32) -> Vec<Vec<Value>> {
    (r1..=r2).map(|r| (c1..=c2).map(|c| sheet.value(r, c)).collect()).collect()
}

fn cell<'a>(row: &'a [String], col: usize) -> &'a str {
    row.get(col).map(String::as_str).unwrap_or("")
}

/// Title-case text the way Excel's `PROPER` does: the first letter of each word (a run of letters) is upper-cased,
/// the rest lower-cased. `"o'brien-smith"` becomes `"O'Brien-Smith"`.
pub fn proper_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word_start = true;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if word_start {
                out.extend(ch.to_uppercase());
            } else {
                out.extend(ch.to_lowercase());
            }
            word_start = false;
        } else {
            out.push(ch);
            word_start = true;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Fill series
// ---------------------------------------------------------------------------

/// Built-in custom lists, Monday first.
pub const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// Built-in custom lists, Monday first.
pub const WEEKDAYS_LONG: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// Built-in custom lists, January first.
pub const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Built-in custom lists, January first.
pub const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

/// How a fill series advances. `fill_series` infers this from the seeds; `fill_series_with` takes it explicitly.
#[derive(Debug, Clone, PartialEq)]
pub enum SeriesKind {
    /// Add a constant step each time (numbers, or the trailing number of text like `Item 1`).
    Linear,
    /// Multiply by a constant factor each time.
    Growth,
    /// Excel serial dates (`YYYY-MM-DD` text, or bare serial numbers when the step is given), stepping in days.
    DateDays,
    /// Serial dates stepping in days but skipping Saturdays and Sundays.
    Weekdays,
    /// Serial dates stepping in whole months (the day clamps to the end of shorter months).
    Months,
    /// Serial dates stepping in whole years (29 Feb clamps to 28 Feb).
    Years,
    /// Cycle through a fixed list (weekday/month names, or a user list), matching the seed's casing style.
    CustomList(Vec<String>),
    /// Repeat the seeds as they are.
    Copy,
}

/// `count` numbers starting at `start`, adding `step` each time.
pub fn linear_series(start: f64, step: f64, count: usize) -> Vec<f64> {
    (0..count).map(|i| start + step * i as f64).collect()
}

/// `count` numbers starting at `start`, multiplying by `factor` each time.
pub fn growth_series(start: f64, factor: f64, count: usize) -> Vec<f64> {
    let mut v = start;
    (0..count)
        .map(|_| {
            let cur = v;
            v *= factor;
            cur
        })
        .collect()
}

/// Weekday of an Excel serial day, Monday = 0 .. Sunday = 6. Serial 2 is 1900-01-01, a Monday.
pub fn weekday_of_serial(serial: f64) -> usize {
    (serial.floor() as i64 - 2).rem_euclid(7) as usize
}

/// `count` serial dates from `start`, stepping `step_days` (negative steps go backwards). With `weekdays_only`,
/// Saturdays and Sundays are skipped: a step of 1 from a Friday lands on Monday. A zero step repeats `start`.
pub fn date_series(start: f64, step_days: i64, count: usize, weekdays_only: bool) -> Vec<f64> {
    let mut out = Vec::with_capacity(count);
    let mut cur = start;
    for i in 0..count {
        if i > 0 && step_days != 0 {
            if weekdays_only {
                let dir = step_days.signum();
                let mut left = step_days.abs();
                while left > 0 {
                    cur += dir as f64;
                    if weekday_of_serial(cur) < 5 {
                        left -= 1;
                    }
                }
            } else {
                cur += step_days as f64;
            }
        }
        out.push(cur);
    }
    out
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Adds `months` whole months to a serial date, clamping the day to the target month's length
/// (31 Jan + 1 month = 28/29 Feb). The time-of-day fraction is kept.
pub fn add_months(serial: f64, months: i64) -> f64 {
    let Some(text) = crate::numfmt::date_text(serial) else { return serial };
    let (y, m, d) = (
        text[0..4].parse::<i64>().unwrap_or(1900),
        text[5..7].parse::<i64>().unwrap_or(1),
        text[8..10].parse::<i64>().unwrap_or(1),
    );
    let total = y * 12 + (m - 1) + months;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let nd = d.min(days_in_month(ny, nm));
    let frac = serial - serial.floor();
    crate::numfmt::date_serial(&format!("{ny:04}-{nm:02}-{nd:02}")).map_or(serial, |s| s + frac)
}

/// `count` serial dates from `start`, stepping `step_months` whole months each time. Each step is taken from
/// `start` (not from the clamped previous value), so 31 Jan, +1mo, +2mo gives 28 Feb then 31 Mar, as in Excel.
pub fn month_series(start: f64, step_months: i64, count: usize) -> Vec<f64> {
    (0..count).map(|i| add_months(start, step_months * i as i64)).collect()
}

/// Copies `seeds` cyclically to `count` entries.
fn copy_series(seeds: &[String], count: usize) -> Vec<String> {
    if seeds.is_empty() {
        return vec![String::new(); count];
    }
    (0..count).map(|i| seeds[i % seeds.len()].clone()).collect()
}

/// Matches the casing style of `sample` onto `word`: all-upper, all-lower, or capitalised.
fn match_case(sample: &str, word: &str) -> String {
    let letters: Vec<char> = sample.chars().filter(|c| c.is_alphabetic()).collect();
    if !letters.is_empty() && letters.iter().all(|c| c.is_uppercase()) {
        word.to_uppercase()
    } else if !letters.is_empty() && letters.iter().all(|c| c.is_lowercase()) {
        word.to_lowercase()
    } else {
        proper_case(word)
    }
}

/// Fills `count` entries by cycling `list`, starting at the seed's position and stepping by the gap between the
/// first two seeds (1 when there is only one seed, or when seeds are not in the list). Matching is
/// case-insensitive; the seed's casing style is kept. Returns `None` when no seed is in the list.
pub fn fill_custom_list(list: &[String], seeds: &[String], count: usize) -> Option<Vec<String>> {
    if list.is_empty() || seeds.is_empty() {
        return None;
    }
    let pos = |s: &str| list.iter().position(|x| x.eq_ignore_ascii_case(s.trim()));
    let start = pos(&seeds[0])? as i64;
    let step = match seeds.get(1).and_then(|s| pos(s)) {
        Some(second) => {
            let n = list.len() as i64;
            let mut d = (second as i64 - start).rem_euclid(n);
            if d > n / 2 {
                d -= n; // the short way round: Fri, Thu steps -1, not +6
            }
            if d == 0 {
                n // same entry twice: a full cycle each step, i.e. repeat
            } else {
                d
            }
        }
        None => 1,
    };
    let n = list.len() as i64;
    Some(
        (0..count)
            .map(|i| match_case(&seeds[0], &list[(start + step * i as i64).rem_euclid(n) as usize]))
            .collect(),
    )
}

/// Splits text into a prefix and a trailing integer (`"Item 007"` -> `("Item ", 7, 3)`); `None` without one.
fn trailing_number(s: &str) -> Option<(String, i64, usize)> {
    let digits: usize = s.chars().rev().take_while(|c| c.is_ascii_digit()).map(char::len_utf8).sum();
    if digits == 0 || digits == s.len() {
        return None;
    }
    let (prefix, num) = s.split_at(s.len() - digits);
    // A sign directly before the digits belongs to the number only at the very start, which the digits==len case
    // already excluded; "Item-3" keeps its hyphen in the prefix and counts up from 3.
    Some((prefix.to_string(), num.parse().ok()?, digits))
}

fn fmt_number(v: f64) -> String {
    crate::numfmt::fmt(v)
}

/// Fills a series of `count` entries (the seeds included) from `seeds`, inferring the pattern the way Excel's
/// fill handle does:
///
/// - two or more numbers: linear with the step between the first two (one number steps by 1);
/// - ISO dates (`YYYY-MM-DD`): stepping by the day gap between the first two (one date steps by 1 day);
/// - weekday or month names (short or long, any casing): cycling the list, stepping by the seed gap;
/// - text ending in a number (`Item 1`, `Q3`): counting the number up, keeping zero padding;
/// - anything else: the seeds repeat.
///
/// `count` may be smaller than the number of seeds. An empty seed list yields empty strings.
pub fn fill_series(seeds: &[String], count: usize) -> Vec<String> {
    fill_series_custom(seeds, count, &[])
}

/// Like [`fill_series`], but `custom_lists` (user-defined lists such as `["Low", "Medium", "High"]`) are tried
/// before the built-in weekday/month lists.
pub fn fill_series_custom(seeds: &[String], count: usize, custom_lists: &[Vec<String>]) -> Vec<String> {
    let count = count.min(1_048_576);   // no more than a sheet has rows
    if seeds.is_empty() || count == 0 {
        return vec![String::new(); count];
    }
    for list in custom_lists {
        if let Some(v) = fill_custom_list(list, seeds, count) {
            return v;
        }
    }
    // Numbers.
    if let Some(first) = parse_number(&seeds[0]) {
        let step = seeds.get(1).and_then(|s| parse_number(s)).map_or(1.0, |second| second - first);
        return linear_series(first, step, count).iter().map(|v| fmt_number(*v)).collect();
    }
    // ISO dates.
    if let Some(first) = crate::numfmt::date_serial(seeds[0].trim()) {
        let step = seeds
            .get(1)
            .and_then(|s| crate::numfmt::date_serial(s.trim()))
            .map_or(1.0, |second| second - first);
        return linear_series(first, step, count)
            .iter()
            .map(|v| crate::numfmt::date_text(*v).unwrap_or_else(|| fmt_number(*v)))
            .collect();
    }
    // Weekday / month names.
    for list in [
        WEEKDAYS_SHORT.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        WEEKDAYS_LONG.iter().map(|s| s.to_string()).collect(),
        MONTHS_SHORT.iter().map(|s| s.to_string()).collect(),
        MONTHS_LONG.iter().map(|s| s.to_string()).collect(),
    ] {
        if let Some(v) = fill_custom_list(&list, seeds, count) {
            return v;
        }
    }
    // Text with a trailing number.
    if let Some((prefix, first, width)) = trailing_number(seeds[0].trim_end()) {
        let same_prefix = seeds.get(1).and_then(|s| trailing_number(s.trim_end())).filter(|(p, _, _)| *p == prefix);
        let step = same_prefix.map_or(1, |(_, second, _)| second - first);
        return (0..count)
            .map(|i| {
                let v = first + step * i as i64;
                if v < 0 {
                    format!("{prefix}{v}")
                } else {
                    format!("{prefix}{v:0width$}")
                }
            })
            .collect();
    }
    copy_series(seeds, count)
}

/// Fills `count` entries of an explicit `kind`. `step` overrides the step/factor inferred from the first two
/// seeds (for [`SeriesKind::Growth`] it is the factor; for date kinds it is in days/months/years). Returns
/// `None` when the seeds do not fit the kind (e.g. growth from text, a custom list the seed is not in).
///
/// Date kinds accept ISO date text or bare serial numbers; the output keeps the seed's form. `Linear` also
/// counts up the trailing number of text seeds. `Copy` never fails.
pub fn fill_series_with(seeds: &[String], count: usize, kind: &SeriesKind, step: Option<f64>) -> Option<Vec<String>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let first = seeds.first()?;
    match kind {
        SeriesKind::Copy => Some(copy_series(seeds, count)),
        SeriesKind::CustomList(list) => fill_custom_list(list, seeds, count),
        SeriesKind::Linear => {
            if let Some(start) = parse_number(first) {
                let st = step.or_else(|| seeds.get(1).and_then(|s| parse_number(s)).map(|s| s - start)).unwrap_or(1.0);
                Some(linear_series(start, st, count).iter().map(|v| fmt_number(*v)).collect())
            } else if let Some((prefix, start, width)) = trailing_number(first.trim_end()) {
                let inferred = seeds
                    .get(1)
                    .and_then(|s| trailing_number(s.trim_end()))
                    .filter(|(p, _, _)| *p == prefix)
                    .map(|(_, second, _)| (second - start) as f64);
                let st = step.or(inferred).unwrap_or(1.0) as i64;
                Some(
                    (0..count)
                        .map(|i| {
                            let v = start + st * i as i64;
                            if v < 0 { format!("{prefix}{v}") } else { format!("{prefix}{v:0width$}") }
                        })
                        .collect(),
                )
            } else {
                None
            }
        }
        SeriesKind::Growth => {
            let start = parse_number(first)?;
            let factor = step
                .or_else(|| seeds.get(1).and_then(|s| parse_number(s)).and_then(|s| if start != 0.0 { Some(s / start) } else { None }))
                .unwrap_or(2.0);
            Some(growth_series(start, factor, count).iter().map(|v| fmt_number(*v)).collect())
        }
        SeriesKind::DateDays | SeriesKind::Weekdays | SeriesKind::Months | SeriesKind::Years => {
            let iso = crate::numfmt::date_serial(first.trim());
            let start = iso.or_else(|| parse_number(first))?;
            let second = seeds.get(1).and_then(|s| crate::numfmt::date_serial(s.trim()).or_else(|| parse_number(s)));
            let inferred = second.map(|s| match kind {
                SeriesKind::Months => {
                    // Whole months between the seeds, ignoring the day of month.
                    let a = crate::numfmt::date_text(start)?;
                    let b = crate::numfmt::date_text(s)?;
                    let months = (b[0..4].parse::<i64>().ok()? - a[0..4].parse::<i64>().ok()?) * 12
                        + (b[5..7].parse::<i64>().ok()? - a[5..7].parse::<i64>().ok()?);
                    Some(months as f64)
                }
                SeriesKind::Years => {
                    let a = crate::numfmt::date_text(start)?;
                    let b = crate::numfmt::date_text(s)?;
                    Some((b[0..4].parse::<i64>().ok()? - a[0..4].parse::<i64>().ok()?) as f64)
                }
                _ => Some(s - start),
            });
            let st = step.or_else(|| inferred.flatten()).unwrap_or(1.0) as i64;
            let serials = match kind {
                SeriesKind::DateDays => date_series(start, st, count, false),
                SeriesKind::Weekdays => date_series(start, st, count, true),
                SeriesKind::Months => month_series(start, st, count),
                _ => month_series(start, st * 12, count),
            };
            Some(
                serials
                    .iter()
                    .map(|v| {
                        if iso.is_some() {
                            crate::numfmt::date_text(*v).unwrap_or_else(|| fmt_number(*v))
                        } else {
                            fmt_number(*v)
                        }
                    })
                    .collect(),
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Flash fill
// ---------------------------------------------------------------------------

/// A case transform applied to an extracted piece of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    AsIs,
    Upper,
    Lower,
    Proper,
}

impl Case {
    fn apply(self, s: &str) -> String {
        match self {
            Case::AsIs => s.to_string(),
            Case::Upper => s.to_uppercase(),
            Case::Lower => s.to_lowercase(),
            Case::Proper => proper_case(s),
        }
    }
}

/// One reusable way of pulling a piece out of an input cell. Indices count from the end when negative
/// (`-1` is the last word/part).
#[derive(Debug, Clone, PartialEq)]
enum Extract {
    Whole { col: usize, case: Case },
    Word { col: usize, index: i32, case: Case },
    /// The `index`-th field when splitting on `delim` (empty fields dropped).
    Part { col: usize, delim: char, index: i32, case: Case },
    /// Text before (`after` false) or after the first/last occurrence of `delim`.
    Side { col: usize, delim: char, after: bool, last: bool, case: Case },
    /// First number, last number, or all digits concatenated (`which`: 0, -1, 1).
    Number { col: usize, which: i32 },
    /// First letter of each word, upper-cased ("John Smith" -> "JS").
    Initials { col: usize },
    Prefix { col: usize, chars: usize, case: Case },
    Suffix { col: usize, chars: usize, case: Case },
    /// Fixed character window; `start` counts from the end when negative.
    Slice { col: usize, start: i32, len: usize, case: Case },
}

impl Extract {
    /// Lower is more "meaningful" and preferred when several extractions explain the examples equally well:
    /// words/parts before fixed character positions, which rarely generalise.
    fn rank(&self) -> u8 {
        match self {
            Extract::Word { .. } | Extract::Part { .. } | Extract::Side { .. } | Extract::Whole { .. } => 0,
            Extract::Number { .. } | Extract::Initials { .. } => 1,
            Extract::Prefix { .. } | Extract::Suffix { .. } => 2,
            Extract::Slice { .. } => 3,
        }
    }

    fn apply(&self, inputs: &[String]) -> Option<String> {
        let text = inputs.get(match self {
            Extract::Whole { col, .. }
            | Extract::Word { col, .. }
            | Extract::Part { col, .. }
            | Extract::Side { col, .. }
            | Extract::Number { col, .. }
            | Extract::Initials { col }
            | Extract::Prefix { col, .. }
            | Extract::Suffix { col, .. }
            | Extract::Slice { col, .. } => *col,
        })?;
        let pick = |items: Vec<&str>, index: i32| -> Option<String> {
            let i = if index < 0 { items.len() as i32 + index } else { index };
            items.get(usize::try_from(i).ok()?).map(|s| s.to_string())
        };
        match self {
            Extract::Whole { case, .. } => Some(case.apply(text.trim())),
            Extract::Word { index, case, .. } => pick(text.split_whitespace().collect(), *index).map(|s| case.apply(&s)),
            Extract::Part { delim, index, case, .. } => {
                // Without the delimiter there is only a first field: "the part after @" of a cell with no @
                // is missing, not the whole cell.
                if *index != 0 && !text.contains(*delim) {
                    return None;
                }
                pick(text.split(*delim).map(str::trim).filter(|s| !s.is_empty()).collect(), *index).map(|s| case.apply(&s))
            }
            Extract::Side { delim, after, last, case, .. } => {
                let at = if *last { text.rfind(*delim) } else { text.find(*delim) }?;
                let s = if *after { &text[at + delim.len_utf8()..] } else { &text[..at] };
                Some(case.apply(s.trim()))
            }
            Extract::Number { which, .. } => {
                let numbers = numbers_in(text);
                match which {
                    1 => {
                        let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                        (!digits.is_empty()).then_some(digits)
                    }
                    -1 => numbers.last().cloned(),
                    _ => numbers.first().cloned(),
                }
            }
            Extract::Initials { .. } => {
                let s: String = text.split_whitespace().filter_map(|w| w.chars().next()).collect::<String>().to_uppercase();
                (!s.is_empty()).then_some(s)
            }
            Extract::Prefix { chars, case, .. } => {
                let s: String = text.chars().take(*chars).collect();
                (s.chars().count() == *chars).then(|| case.apply(&s))
            }
            Extract::Suffix { chars, case, .. } => {
                let all: Vec<char> = text.chars().collect();
                (all.len() >= *chars).then(|| case.apply(&all[all.len() - chars..].iter().collect::<String>()))
            }
            Extract::Slice { start, len, case, .. } => {
                let all: Vec<char> = text.chars().collect();
                let from = if *start < 0 { all.len() as i32 + start } else { *start };
                let from = usize::try_from(from).ok()?;
                (from + len <= all.len()).then(|| case.apply(&all[from..from + len].iter().collect::<String>()))
            }
        }
    }
}

/// Number tokens in text: runs of digits with an optional decimal part ("a1.5b2" -> ["1.5", "2"]).
fn numbers_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(chars[start..i].iter().collect());
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Literal(String),
    Extract(Extract),
}

/// A flash-fill transformation inferred from examples: a template of literal text and pieces extracted from the
/// input columns. Build one with [`infer_flash_fill`], then [`FlashPattern::apply`] it to further rows.
#[derive(Debug, Clone, PartialEq)]
pub struct FlashPattern {
    pieces: Vec<Piece>,
}

impl FlashPattern {
    /// Applies the pattern to one input row. `None` when a piece cannot be extracted (a missing word, a
    /// delimiter that is not there, a too-short cell).
    pub fn apply(&self, inputs: &[String]) -> Option<String> {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Literal(s) => out.push_str(s),
                Piece::Extract(e) => out.push_str(&e.apply(inputs)?),
            }
        }
        Some(out)
    }
}

/// Word/part indices in preference order: first, last, second, second-last, ... — "the last word" is a far
/// more common intent than "the second word" when a name gains a middle name.
fn index_order(count: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for i in 0..count {
        out.push(i);
        if i + 1 < count {
            out.push(-(i + 1));
        }
    }
    if count > 0 {
        out.push(-count);
    }
    out
}

/// Every extraction worth trying on the first example, paired with what it produces there.
fn candidate_extracts(inputs: &[String]) -> Vec<(Extract, String)> {
    let mut out: Vec<(Extract, String)> = Vec::new();
    let push = |e: Extract, out: &mut Vec<(Extract, String)>| {
        if let Some(v) = e.apply(inputs) {
            if !v.is_empty() && !out.iter().any(|(x, _)| *x == e) {
                out.push((e, v));
            }
        }
    };
    for (col, text) in inputs.iter().enumerate() {
        for case in [Case::AsIs, Case::Upper, Case::Lower, Case::Proper] {
            push(Extract::Whole { col, case }, &mut out);
            let words = text.split_whitespace().count() as i32;
            for index in index_order(words) {
                push(Extract::Word { col, index, case }, &mut out);
            }
            let mut delims: Vec<char> = Vec::new();
            for ch in text.chars() {
                if !ch.is_alphanumeric() && ch != ' ' && !delims.contains(&ch) {
                    delims.push(ch);
                }
            }
            for delim in delims {
                let parts = text.split(delim).filter(|s| !s.trim().is_empty()).count() as i32;
                for index in index_order(parts) {
                    push(Extract::Part { col, delim, index, case }, &mut out);
                }
                for after in [false, true] {
                    for last in [false, true] {
                        push(Extract::Side { col, delim, after, last, case }, &mut out);
                    }
                }
            }
            let n = text.chars().count();
            for chars in 1..=n.min(12) {
                push(Extract::Prefix { col, chars, case }, &mut out);
                push(Extract::Suffix { col, chars, case }, &mut out);
            }
            // Fixed windows, bounded so candidate generation stays cheap on long cells.
            if n <= 64 {
                for start in 0..n {
                    for len in 1..=(n - start).min(24) {
                        push(Extract::Slice { col, start: start as i32, len, case }, &mut out);
                        push(Extract::Slice { col, start: start as i32 - n as i32, len, case }, &mut out);
                    }
                }
            }
        }
        for which in [0, -1, 1] {
            push(Extract::Number { col, which }, &mut out);
        }
        push(Extract::Initials { col }, &mut out);
    }
    out
}

/// Infers a flash-fill pattern from 1–3 examples of `(input row, desired output)`. Recognised transformations,
/// alone or concatenated with literal text between them: whole-cell / word / delimiter-part extraction (from
/// either end), text before/after a delimiter, number extraction, initials, fixed prefix/suffix/substring, and
/// upper/lower/proper case on any of those — across one or several input columns.
///
/// Returns `None` when no single pattern reproduces every example's output (or when there are no examples, or
/// an output is empty). With one example the most "meaningful" explanation wins (words and delimiter parts
/// before fixed character positions); further examples rule out patterns that do not generalise.
pub fn infer_flash_fill(examples: &[(Vec<String>, String)]) -> Option<FlashPattern> {
    let (first_inputs, first_output) = examples.first()?;
    if first_output.is_empty() || examples.iter().any(|(_, o)| o.is_empty()) {
        return None;
    }
    let mut candidates = candidate_extracts(first_inputs);
    // Prefer meaningful extractions, then longer matches, then earlier columns.
    candidates.sort_by_key(|(e, v)| (e.rank(), std::cmp::Reverse(v.len())));
    // Many extractions coincide on the first example (the first word is also a prefix and a slice). Keep the
    // best few per produced value — enough for later examples to tell them apart — and index by first character
    // so the search below only tries extractions that can match at each position.
    let mut per_value: HashMap<String, usize> = HashMap::new();
    candidates.retain(|(_, v)| {
        let n = per_value.entry(v.clone()).or_insert(0);
        *n += 1;
        *n <= 8
    });
    let mut by_first: HashMap<char, Vec<(Extract, Vec<char>)>> = HashMap::new();
    for (extract, value) in candidates {
        let v: Vec<char> = value.chars().collect();
        if let Some(&first) = v.first() {
            by_first.entry(first).or_default().push((extract, v));
        }
    }
    let target: Vec<char> = first_output.chars().collect();
    let mut budget = 20_000usize; // complete templates to test against all examples
    let mut pieces: Vec<Piece> = Vec::new();
    fn search(
        pos: usize,
        target: &[char],
        candidates: &HashMap<char, Vec<(Extract, Vec<char>)>>,
        examples: &[(Vec<String>, String)],
        pieces: &mut Vec<Piece>,
        budget: &mut usize,
    ) -> Option<FlashPattern> {
        if *budget == 0 {
            return None;
        }
        if pos == target.len() {
            if !pieces.iter().any(|p| matches!(p, Piece::Extract(_))) {
                return None;
            }
            *budget -= 1;
            let pattern = FlashPattern { pieces: pieces.clone() };
            return examples.iter().all(|(inputs, want)| pattern.apply(inputs).as_deref() == Some(want.as_str())).then_some(pattern);
        }
        // Meaningful extractions first, then a literal character, then fixed-window slices: "John" is
        // read as the first word rather than typed text, but a separator space is literal rather than a slice
        // of the input that happens to contain one.
        for phase in 0..2 {
            for (extract, v) in candidates.get(&target[pos]).map(Vec::as_slice).unwrap_or(&[]) {
                if (extract.rank() <= 2) != (phase == 0) {
                    continue;
                }
                if pos + v.len() <= target.len() && target[pos..pos + v.len()] == v[..] {
                    pieces.push(Piece::Extract(extract.clone()));
                    if let Some(p) = search(pos + v.len(), target, candidates, examples, pieces, budget) {
                        return Some(p);
                    }
                    pieces.pop();
                    if *budget == 0 {
                        return None;
                    }
                }
            }
            if phase == 0 {
                if let Some(p) = literal_step(pos, target, candidates, examples, pieces, budget) {
                    return Some(p);
                }
                if *budget == 0 {
                    return None;
                }
            }
        }
        None
    }
    fn literal_step(
        pos: usize,
        target: &[char],
        candidates: &HashMap<char, Vec<(Extract, Vec<char>)>>,
        examples: &[(Vec<String>, String)],
        pieces: &mut Vec<Piece>,
        budget: &mut usize,
    ) -> Option<FlashPattern> {
        // One literal character (merged into the previous literal piece).
        let ch = target[pos].to_string();
        match pieces.last_mut() {
            Some(Piece::Literal(s)) => {
                s.push_str(&ch);
                let found = search(pos + 1, target, candidates, examples, pieces, budget);
                if found.is_none() {
                    if let Some(Piece::Literal(s)) = pieces.last_mut() {
                        s.truncate(s.len() - ch.len());
                    }
                }
                found
            }
            _ => {
                pieces.push(Piece::Literal(ch));
                let found = search(pos + 1, target, candidates, examples, pieces, budget);
                if found.is_none() {
                    pieces.pop();
                }
                found
            }
        }
    }
    search(0, &target, &by_first, examples, &mut pieces, &mut budget)
}

/// Infers a pattern from `examples` (see [`infer_flash_fill`]) and applies it to `rows`. `None` when no pattern
/// fits every example; a row the pattern cannot extract from yields an empty string.
pub fn flash_fill(examples: &[(Vec<String>, String)], rows: &[Vec<String>]) -> Option<Vec<String>> {
    let pattern = infer_flash_fill(examples)?;
    Some(rows.iter().map(|r| pattern.apply(r).unwrap_or_default()).collect())
}

// ---------------------------------------------------------------------------
// Remove duplicates
// ---------------------------------------------------------------------------

/// Outcome of [`remove_duplicates`]: the surviving rows in their original order, and where the removed rows were.
#[derive(Debug, Clone, PartialEq)]
pub struct DedupResult {
    pub rows: Vec<Vec<String>>,
    /// Indices into the original grid of the rows that were removed, ascending.
    pub removed_indices: Vec<usize>,
}

impl DedupResult {
    pub fn removed_count(&self) -> usize {
        self.removed_indices.len()
    }
}

/// Removes duplicate rows, keeping the first occurrence. Rows are compared on `key_cols` only (empty means every
/// column; a missing cell counts as blank). With `has_header`, row 0 is kept as-is and never counts as a
/// duplicate or makes another row one. Comparison is exact unless `case_sensitive` is false.
pub fn remove_duplicates(rows: &[Vec<String>], key_cols: &[usize], has_header: bool, case_sensitive: bool) -> DedupResult {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let cols: Vec<usize> = if key_cols.is_empty() { (0..width).collect() } else { key_cols.to_vec() };
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if has_header && i == 0 {
            kept.push(row.clone());
            continue;
        }
        let key: Vec<String> = cols
            .iter()
            .map(|&c| {
                let v = cell(row, c);
                if case_sensitive { v.to_string() } else { v.to_lowercase() }
            })
            .collect();
        if seen.insert(key) {
            kept.push(row.clone());
        } else {
            removed.push(i);
        }
    }
    DedupResult { rows: kept, removed_indices: removed }
}

// ---------------------------------------------------------------------------
// Text to columns
// ---------------------------------------------------------------------------

/// Options for [`text_to_columns`].
#[derive(Debug, Clone, PartialEq)]
pub struct TextToColumnsOptions {
    /// Characters that separate fields. Any of them splits.
    pub delimiters: Vec<char>,
    /// Quote character: a field starting with it runs to the matching quote (delimiters inside are literal, a
    /// doubled quote is one literal quote). `None` disables quoting.
    pub quote: Option<char>,
    /// Trim spaces around each field (quoted fields keep their inner spaces).
    pub trim: bool,
    /// Treat a run of delimiters (and spaces, when `trim`) as one separator, dropping empty fields.
    pub consecutive_as_one: bool,
}

impl Default for TextToColumnsOptions {
    fn default() -> Self {
        TextToColumnsOptions { delimiters: vec![','], quote: Some('"'), trim: true, consecutive_as_one: false }
    }
}

/// Splits one line on any of `delimiters`, honouring `quote` at the start of a field (`""` inside a quoted field
/// is a literal quote; an unterminated quote runs to the end of the line). Fields are returned untrimmed.
pub fn split_delimited(text: &str, delimiters: &[char], quote: Option<char>) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut fields = Vec::new();
    let mut i = 0;
    loop {
        let mut field = String::new();
        // A quote only opens a quoted field when it is the field's first non-space character.
        let mut j = i;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        if quote.is_some() && j < chars.len() && Some(chars[j]) == quote {
            field.extend(&chars[i..j]); // leading spaces stay; `trim` removes them later
            i = j + 1;
            while i < chars.len() {
                if Some(chars[i]) == quote {
                    if i + 1 < chars.len() && Some(chars[i + 1]) == quote {
                        field.push(chars[i]);
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    field.push(chars[i]);
                    i += 1;
                }
            }
            // Anything between the closing quote and the delimiter is kept literally.
            while i < chars.len() && !delimiters.contains(&chars[i]) {
                field.push(chars[i]);
                i += 1;
            }
        } else {
            while i < chars.len() && !delimiters.contains(&chars[i]) {
                field.push(chars[i]);
                i += 1;
            }
        }
        fields.push(field);
        if i >= chars.len() {
            break;
        }
        i += 1; // the delimiter
        if i == chars.len() {
            fields.push(String::new()); // trailing delimiter: a last empty field
            break;
        }
    }
    fields
}

/// Splits each value into columns per `opts`. Rows keep their natural length (ragged); pad if a rectangle is
/// needed.
pub fn text_to_columns(values: &[String], opts: &TextToColumnsOptions) -> Vec<Vec<String>> {
    values
        .iter()
        .map(|v| {
            let mut fields = split_delimited(v, &opts.delimiters, opts.quote);
            if opts.trim {
                fields = fields.iter().map(|f| f.trim().to_string()).collect();
            }
            if opts.consecutive_as_one {
                fields.retain(|f| !f.is_empty());
                if fields.is_empty() {
                    fields.push(String::new());
                }
            }
            fields
        })
        .collect()
}

/// Splits text into fixed-width fields of `widths` characters each; any remainder is a final field. Widths are
/// in characters, not bytes, so multi-byte text is never cut in half.
pub fn split_fixed_width(text: &str, widths: &[usize]) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut fields = Vec::new();
    let mut at = 0;
    for &w in widths {
        if at >= chars.len() {
            fields.push(String::new());
        } else {
            let end = (at + w).min(chars.len());
            fields.push(chars[at..end].iter().collect());
            at = end;
        }
    }
    if at < chars.len() {
        fields.push(chars[at..].iter().collect());
    }
    if fields.is_empty() {
        fields.push(String::new());
    }
    fields
}

/// Splits text at the given character positions (Excel's fixed-width break lines). Positions are sorted,
/// de-duplicated, and clamped to the text; position 0 and positions past the end are ignored.
pub fn split_at_positions(text: &str, positions: &[usize]) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut cuts: Vec<usize> = positions.iter().copied().filter(|&p| p > 0 && p < chars.len()).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut fields = Vec::new();
    let mut at = 0;
    for cut in cuts {
        fields.push(chars[at..cut].iter().collect());
        at = cut;
    }
    fields.push(chars[at..].iter().collect());
    fields
}

/// Fixed-width [`text_to_columns`]: splits each value by `widths`, optionally trimming each field.
pub fn text_to_columns_fixed(values: &[String], widths: &[usize], trim: bool) -> Vec<Vec<String>> {
    values
        .iter()
        .map(|v| {
            let fields = split_fixed_width(v, widths);
            if trim { fields.iter().map(|f| f.trim().to_string()).collect() } else { fields }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Transpose and paste special
// ---------------------------------------------------------------------------

/// Transposes a grid. Ragged rows are padded with `T::default()` to the widest row, so the result is always
/// rectangular.
pub fn transpose<T: Clone + Default>(grid: &[Vec<T>]) -> Vec<Vec<T>> {
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    (0..width).map(|c| grid.iter().map(|row| row.get(c).cloned().unwrap_or_default()).collect()).collect()
}

/// [`transpose`] for evaluated values (which have no `Default`): ragged rows pad with blank text.
pub fn transpose_values(grid: &[Vec<Value>]) -> Vec<Vec<Value>> {
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .map(|c| grid.iter().map(|row| row.get(c).cloned().unwrap_or(Value::Text(String::new()))).collect())
        .collect()
}

/// What paste-special copies from each source cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteMode {
    /// Raw text (formulas included), value and format.
    All,
    /// The evaluated value only, as literal text; the destination format is kept.
    ValuesOnly,
    /// The evaluated value and the source format.
    ValuesAndFormats,
    /// Raw text (formulas included); the destination format is kept.
    FormulasOnly,
    /// The source format only; destination content is untouched.
    FormatsOnly,
}

/// Arithmetic paste-special applies between destination and source numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteOperation {
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl PasteOperation {
    fn apply(self, dest: f64, src: f64) -> Option<f64> {
        match self {
            PasteOperation::None => Some(src),
            PasteOperation::Add => Some(dest + src),
            PasteOperation::Subtract => Some(dest - src),
            PasteOperation::Multiply => Some(dest * src),
            PasteOperation::Divide => {
                if src == 0.0 {
                    None
                } else {
                    Some(dest / src)
                }
            }
        }
    }
}

/// Options for [`paste_special`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteOptions {
    pub mode: PasteMode,
    pub operation: PasteOperation,
    /// Blank source cells leave the destination untouched.
    pub skip_blanks: bool,
    /// Paste the source transposed.
    pub transpose: bool,
}

impl Default for PasteOptions {
    fn default() -> Self {
        PasteOptions { mode: PasteMode::All, operation: PasteOperation::None, skip_blanks: false, transpose: false }
    }
}

/// One cell for paste-special: its raw text (a formula when it starts with `=`), its evaluated value, and its
/// format. The default is a blank, plain cell.
#[derive(Debug, Clone, PartialEq)]
pub struct PasteCell {
    pub raw: String,
    pub value: Value,
    pub fmt: CellFmt,
}

impl Default for PasteCell {
    fn default() -> Self {
        PasteCell { raw: String::new(), value: Value::Text(String::new()), fmt: CellFmt::default() }
    }
}

impl PasteCell {
    /// A literal cell from raw text (the value is the number/boolean it parses as, else the text itself).
    pub fn literal(raw: &str) -> Self {
        let value = if let Some(n) = parse_number(raw) {
            Value::Number(n)
        } else if raw.eq_ignore_ascii_case("true") {
            Value::Bool(true)
        } else if raw.eq_ignore_ascii_case("false") {
            Value::Bool(false)
        } else {
            Value::Text(raw.to_string())
        };
        PasteCell { raw: raw.to_string(), value, fmt: CellFmt::default() }
    }

    pub fn is_blank(&self) -> bool {
        self.raw.is_empty() && matches!(&self.value, Value::Text(t) if t.is_empty())
    }
}

/// Pastes `src` over `dest` (aligned at the top-left) under `opts`, returning the new grid, sized to cover both.
/// Cells outside the source keep their destination content; the destination is padded with blanks as needed.
///
/// With an arithmetic `operation` (ignored for [`PasteMode::FormatsOnly`]), a numeric source combines with the
/// destination number (a blank destination counts as 0, dividing by a zero source gives `#DIV/0!`), and the
/// result replaces the cell as a literal value. A non-numeric source, or a text destination, is left unchanged,
/// as in Excel. Formulas are copied verbatim — adjusting relative references for the paste offset is the
/// caller's job, since only it knows where the paste lands.
pub fn paste_special(dest: &[Vec<PasteCell>], src: &[Vec<PasteCell>], opts: &PasteOptions) -> Vec<Vec<PasteCell>> {
    let src_owned;
    let src: &[Vec<PasteCell>] = if opts.transpose {
        src_owned = transpose(src);
        &src_owned
    } else {
        src
    };
    let rows = dest.len().max(src.len());
    let cols = dest.iter().chain(src.iter()).map(Vec::len).max().unwrap_or(0);
    let mut out: Vec<Vec<PasteCell>> = (0..rows)
        .map(|r| (0..cols).map(|c| dest.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default()).collect())
        .collect();
    for (r, src_row) in src.iter().enumerate() {
        for (c, s) in src_row.iter().enumerate() {
            if opts.skip_blanks && s.is_blank() {
                continue;
            }
            let d = out[r][c].clone();
            out[r][c] = paste_one(&d, s, opts);
        }
    }
    out
}

fn paste_one(dest: &PasteCell, src: &PasteCell, opts: &PasteOptions) -> PasteCell {
    if opts.mode == PasteMode::FormatsOnly {
        return PasteCell { fmt: src.fmt, ..dest.clone() };
    }
    if opts.operation != PasteOperation::None {
        let Value::Number(sv) = src.value else { return dest.clone() };
        let dv = match &dest.value {
            Value::Number(n) => *n,
            Value::Text(t) if t.is_empty() => 0.0,
            _ => return dest.clone(),
        };
        let fmt = if matches!(opts.mode, PasteMode::All | PasteMode::ValuesAndFormats) { src.fmt } else { dest.fmt };
        return match opts.operation.apply(dv, sv) {
            Some(v) => PasteCell { raw: fmt_number(v), value: Value::Number(v), fmt },
            None => PasteCell { raw: "#DIV/0!".to_string(), value: Value::Error("#DIV/0!".to_string()), fmt },
        };
    }
    match opts.mode {
        PasteMode::All => src.clone(),
        PasteMode::FormulasOnly => PasteCell { fmt: dest.fmt, ..src.clone() },
        PasteMode::ValuesOnly | PasteMode::ValuesAndFormats => PasteCell {
            raw: src.value.display(),
            value: src.value.clone(),
            fmt: if opts.mode == PasteMode::ValuesAndFormats { src.fmt } else { dest.fmt },
        },
        PasteMode::FormatsOnly => unreachable!("handled above"),
    }
}

/// String-grid paste-special for the common values case: pastes `src` over `dest` with an optional arithmetic
/// operation, skip-blanks and transpose. A blank source clears the destination unless `skip_blanks`; with an
/// operation, non-numeric sources and text destinations are left unchanged (a blank destination counts as 0).
pub fn paste_special_values(
    dest: &[Vec<String>],
    src: &[Vec<String>],
    operation: PasteOperation,
    skip_blanks: bool,
    transpose_src: bool,
) -> Vec<Vec<String>> {
    let to_cells = |grid: &[Vec<String>]| -> Vec<Vec<PasteCell>> {
        grid.iter().map(|row| row.iter().map(|s| PasteCell::literal(s)).collect()).collect()
    };
    let opts = PasteOptions { mode: PasteMode::ValuesOnly, operation, skip_blanks, transpose: transpose_src };
    paste_special(&to_cells(dest), &to_cells(src), &opts)
        .iter()
        .map(|row| row.iter().map(|c| c.raw.clone()).collect())
        .collect()
}

// ---------------------------------------------------------------------------
// Multi-key sort
// ---------------------------------------------------------------------------

/// One sort key: a column, a direction, and whether text compares case-sensitively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey {
    pub col: usize,
    pub ascending: bool,
    pub case_sensitive: bool,
}

impl SortKey {
    pub fn asc(col: usize) -> Self {
        SortKey { col, ascending: true, case_sensitive: false }
    }
    pub fn desc(col: usize) -> Self {
        SortKey { col, ascending: false, case_sensitive: false }
    }
}

fn is_blank_value(v: &Value) -> bool {
    matches!(v, Value::Text(t) if t.is_empty())
}

/// Excel's value ordering: numbers (by value) before text (lexicographically, case-insensitively unless
/// `case_sensitive`), text before booleans (`FALSE` < `TRUE`), booleans before errors, blanks last. Note the
/// blank-last rule is direction-independent in a sort; [`sort_rows`] applies it before the direction, so use
/// that rather than reversing this comparison for descending order.
pub fn compare_values(a: &Value, b: &Value, case_sensitive: bool) -> Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Number(_) => 0,
            Value::Text(t) if t.is_empty() => 4,
            Value::Text(_) => 1,
            Value::Bool(_) => 2,
            Value::Error(_) => 3,
        }
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Text(x), Value::Text(y)) if !x.is_empty() && !y.is_empty() => {
            if case_sensitive {
                x.cmp(y)
            } else {
                x.to_lowercase().cmp(&y.to_lowercase())
            }
        }
        _ => rank(a).cmp(&rank(b)).then_with(|| a.display().cmp(&b.display())),
    }
}

/// [`compare_values`] for raw cell text: text that parses as a number or `TRUE`/`FALSE` compares as that value,
/// a formula compares as its text, and `""` is blank.
pub fn compare_cell_text(a: &str, b: &str, case_sensitive: bool) -> Ordering {
    compare_values(&PasteCell::literal(a).value, &PasteCell::literal(b).value, case_sensitive)
}

fn sort_by_keys<T: Clone>(rows: &[Vec<T>], keys: &[SortKey], has_header: bool, key_of: impl Fn(&[T], usize) -> Value) -> Vec<Vec<T>> {
    let start = usize::from(has_header && !rows.is_empty());
    let mut body: Vec<Vec<T>> = rows[start..].to_vec();
    // Stable sort: rows equal on every key keep their original order.
    body.sort_by(|a, b| {
        for key in keys {
            let (va, vb) = (key_of(a, key.col), key_of(b, key.col));
            // Blanks last in both directions.
            match (is_blank_value(&va), is_blank_value(&vb)) {
                (true, false) => return Ordering::Greater,
                (false, true) => return Ordering::Less,
                _ => {}
            }
            let ord = compare_values(&va, &vb, key.case_sensitive);
            if ord != Ordering::Equal {
                return if key.ascending { ord } else { ord.reverse() };
            }
        }
        Ordering::Equal
    });
    let mut out: Vec<Vec<T>> = rows[..start].to_vec();
    out.extend(body);
    out
}

/// Sorts grid rows by `keys` in order (first key primary). With `has_header`, row 0 stays put. Cell text that
/// parses as a number or boolean sorts as that value; blanks are last in both directions; the sort is stable.
pub fn sort_rows(rows: &[Vec<String>], keys: &[SortKey], has_header: bool) -> Vec<Vec<String>> {
    sort_by_keys(rows, keys, has_header, |row, col| PasteCell::literal(cell(row, col)).value)
}

/// [`sort_rows`] over evaluated values.
pub fn sort_value_rows(rows: &[Vec<Value>], keys: &[SortKey], has_header: bool) -> Vec<Vec<Value>> {
    sort_by_keys(rows, keys, has_header, |row, col| {
        row.get(col).cloned().unwrap_or(Value::Text(String::new()))
    })
}

// ---------------------------------------------------------------------------
// Find and replace
// ---------------------------------------------------------------------------

/// Where find/replace looks: literal cell contents, or the text of formulas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchIn {
    /// Cells that are not formulas.
    Values,
    /// Formula cells only, searching the formula text (including the leading `=`).
    Formulas,
    /// Every cell's raw text.
    All,
}

/// Options for [`find_all`] / [`replace_all`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    /// The whole cell must equal the needle.
    pub whole_cell: bool,
    pub search_in: SearchIn,
}

impl Default for FindOptions {
    fn default() -> Self {
        FindOptions { case_sensitive: false, whole_cell: false, search_in: SearchIn::Values }
    }
}

/// One find match: the cell, and the byte range of the match inside its raw text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindMatch {
    pub row: usize,
    pub col: usize,
    pub start: usize,
    pub end: usize,
}

/// Byte ranges of non-overlapping occurrences of `needle` in `haystack`. Case-insensitive matching compares
/// lower-cased characters, so ranges stay valid byte offsets into `haystack` even for multi-byte text.
fn occurrences(haystack: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let h: Vec<(usize, char)> = haystack.char_indices().collect();
    let n: Vec<char> = needle.chars().collect();
    let eq = |a: char, b: char| {
        if case_sensitive {
            a == b
        } else {
            a.to_lowercase().eq(b.to_lowercase())
        }
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + n.len() <= h.len() {
        if (0..n.len()).all(|k| eq(h[i + k].1, n[k])) {
            let start = h[i].0;
            let end = if i + n.len() < h.len() { h[i + n.len()].0 } else { haystack.len() };
            out.push((start, end));
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

fn searchable(raw: &str, search_in: SearchIn) -> bool {
    match search_in {
        SearchIn::Values => !raw.starts_with('='),
        SearchIn::Formulas => raw.starts_with('='),
        SearchIn::All => true,
    }
}

/// Every occurrence of `needle` in the grid, in row-major order. An empty needle matches nothing.
pub fn find_all(grid: &[Vec<String>], needle: &str, opts: &FindOptions) -> Vec<FindMatch> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (row, cells) in grid.iter().enumerate() {
        for (col, raw) in cells.iter().enumerate() {
            if !searchable(raw, opts.search_in) {
                continue;
            }
            if opts.whole_cell {
                let hit = if opts.case_sensitive { raw == needle } else { raw.eq_ignore_ascii_case(needle) };
                if hit {
                    out.push(FindMatch { row, col, start: 0, end: raw.len() });
                }
            } else {
                out.extend(occurrences(raw, needle, opts.case_sensitive).into_iter().map(|(start, end)| FindMatch { row, col, start, end }));
            }
        }
    }
    out
}

/// Replaces every occurrence of `needle` with `replacement`, returning the new grid and how many replacements
/// were made. The input grid is not modified.
pub fn replace_all(grid: &[Vec<String>], needle: &str, replacement: &str, opts: &FindOptions) -> (Vec<Vec<String>>, usize) {
    let matches = find_all(grid, needle, opts);
    let mut out = grid.to_vec();
    // Apply back-to-front within each cell so earlier byte ranges stay valid.
    for m in matches.iter().rev() {
        out[m.row][m.col].replace_range(m.start..m.end, replacement);
    }
    (out, matches.len())
}

// ---------------------------------------------------------------------------
// Entry autocomplete
// ---------------------------------------------------------------------------

/// Completion suggestions for `prefix` from the values already in a column (top to bottom), like Excel's
/// AutoComplete: case-insensitive prefix matches, excluding the prefix itself and blanks, ranked by frequency
/// then by recency (the lowest, most recently typed occurrence wins ties). At most `limit` are returned, each
/// in the casing of its most recent occurrence. An empty prefix suggests nothing.
pub fn autocomplete(column_values: &[String], prefix: &str, limit: usize) -> Vec<String> {
    if prefix.is_empty() || limit == 0 {
        return Vec::new();
    }
    let lower_prefix = prefix.to_lowercase();
    // lowercase value -> (count, last index, display casing)
    let mut stats: HashMap<String, (usize, usize, String)> = HashMap::new();
    for (i, v) in column_values.iter().enumerate() {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        let key = v.to_lowercase();
        if key == lower_prefix || !key.starts_with(&lower_prefix) {
            continue;
        }
        let entry = stats.entry(key).or_insert_with(|| (0, i, v.to_string()));
        entry.0 += 1;
        entry.1 = i;
        entry.2 = v.to_string();
    }
    let mut ranked: Vec<(usize, usize, String)> = stats.into_values().collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    ranked.into_iter().take(limit).map(|(_, _, v)| v).collect()
}
