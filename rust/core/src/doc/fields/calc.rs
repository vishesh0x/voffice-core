//! The calculations that a Word field can do: `=SUM(ABOVE)`, `=B2*C2`, `=IF(A1>5,1,0)`.

use super::Cell;

/// How the numbers that came in are written: the result is written so too.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shape {
    before: String,
    after: String,
    groups: bool,
    /// The decimal mark is a comma.
    comma: bool,
    decimals: usize,
}

impl Shape {
    fn join(&mut self, o: &Shape) {
        if self.before.is_empty() && self.after.is_empty() {
            (self.before, self.after) = (o.before.clone(), o.after.clone());
        }
        self.groups |= o.groups;
        self.comma |= o.comma;
        self.decimals = self.decimals.max(o.decimals);
    }

    /// Two decimals at most, unless the numbers that came in have more; no zeros at the end that they do not have.
    /// `old`, the last result, says whether decimals stand after a comma when no number of the calculation does.
    pub(super) fn text(&self, v: f64, old: &str) -> String {
        let of_old = |c: char| old.trim().rsplit_once(c).is_some_and(|(a, b)| !a.contains(['.', ',']) && (1..3).contains(&b.len()) && b.bytes().all(|b| b.is_ascii_digit()));
        let comma = self.comma || of_old(',');
        let t = crate::numfmt::fixed(v.abs(), self.decimals.max(2));
        let (whole, mut part) = t.split_once('.').map_or((t.as_str(), String::new()), |(a, b)| (a, b.to_string()));
        while part.len() > self.decimals && part.ends_with('0') {
            part.pop();
        }
        let (point, group) = if comma { (",", '.') } else { (".", ',') };
        let mut out = String::new();
        for (i, c) in whole.chars().enumerate() {
            if self.groups && i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push(group);
            }
            out.push(c);
        }
        if !part.is_empty() {
            out = format!("{out}{point}{part}");
        }
        let zero = !out.contains(|c: char| ('1'..='9').contains(&c));
        format!("{}{}{out}{}", if v < 0.0 && !zero { "-" } else { "" }, self.before, self.after)
    }
}

enum Num {
    /// No number: the calculation goes past it.
    Not,
    Is(f64, Shape),
}

/// The number that a cell shows: "$1,200.50", "(5)", "12 €", "1.234,56".
/// `european`: the calculation has its decimals after a comma, so "2,345" is not two thousand.
fn number_in(t: &str, european: bool) -> Num {
    let t = t.trim();
    let (t, minus) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')).map_or((t, false), |x| (x.trim(), true));
    let Some(from) = t.find(|c: char| c.is_ascii_digit()) else { return Num::Not };
    let mut sign = minus;
    let mut before = t[..from].to_string();
    if let Some(i) = before.find(['-', '\u{2212}']) {
        sign = !sign;
        before.remove(i);
    }
    let point = before.ends_with('.');
    if point {
        before.pop();
    }
    // Words before the number ("Item 1") make a text of it; a sign of money, or its letters, do not.
    if before.trim().chars().count() > 3 || before.contains('/') {
        return Num::Not;
    }
    let body = &t[from..];
    let to = body.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(body.len());
    let (digits, after) = body.split_at(to);
    let cut = digits.trim_end_matches(['.', ',']);
    if after.contains(|c: char| c.is_ascii_digit()) || after.trim().chars().count() > 3 {
        return Num::Not;
    }
    let (after, hundred) = if after.contains('%') { ("", 100.0) } else { (after, 1.0) };
    let (dot, com) = (cut.rfind('.'), cut.rfind(','));
    let thousands = |c: char| cut.split(c).skip(1).all(|g| g.len() == 3) && !cut.starts_with('0') && cut.find(c).is_some_and(|i| i < 4);
    let comma = !point
        && match (dot, com) {
            (Some(d), Some(c)) => c > d,
            (None, Some(_)) => european || !thousands(','),
            (Some(_), None) => cut.matches('.').count() > 1 || european && thousands('.'),
            _ => false,
        };
    let (dec, group) = if comma { (',', '.') } else { ('.', ',') };
    let plain = format!("{}{}", if point { "0." } else { "" }, cut.replace(group, "").replace(dec, "."));
    let Ok(v) = plain.parse::<f64>() else { return Num::Not };
    let shape = Shape { before, after: after.to_string(), groups: cut.contains(group), comma, decimals: plain.split_once('.').map_or(0, |p| p.1.len()) };
    Num::Is(if sign { -v } else { v } / hundred, shape)
}

/// A number as a picture says it: `#,##0.00`, `$#,##0;($#,##0)`, `# ##0,00 'Ft'`. A percent sign is only a letter here.
pub(super) fn picture(v: f64, pic: &str) -> String {
    let parts: Vec<&str> = pic.split(';').collect();
    let (pic, own) = match (v, parts.len()) {
        (v, 2..) if v < 0.0 => (parts[1], true),
        (0.0, 3..) => (parts[2], true),
        _ => (parts[0], false),
    };
    // The letters in quotes are text; the places of the digits go from the first one to the last one.
    let mut b: Vec<(char, bool)> = Vec::new();
    let (mut quoted, mut chars) = (false, pic.chars());
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' => b.extend(chars.next().map(|c| (c, true))),
            _ => b.push((c, quoted)),
        }
    }
    let place = |x: &(char, bool)| !x.1 && matches!(x.0, '0' | '#' | 'x');
    let text = |l: &[(char, bool)]| l.iter().map(|x| x.0).collect::<String>();
    let Some(from) = b.iter().position(place) else { return text(&b) };
    let to = b.iter().rposition(place).unwrap_or(from) + 1;
    let zone = &b[from..to];
    let of = |c: char| zone.iter().rposition(|x| x.0 == c);
    let places = |i: usize| zone[i..].iter().filter(|x| place(x)).count();
    let (dot, comma) = (of('.'), of(','));
    let mark = match (dot, comma) {
        (Some(d), Some(c)) => Some(d.max(c)),
        (None, Some(c)) if places(c) != 3 || zone.iter().any(|x| x.0 == ' ') => Some(c),
        (d, _) => d,
    };
    let (whole, part) = mark.map_or((zone, &zone[..0]), |m| (&zone[..m], &zone[m + 1..]));
    let point = mark.map_or('.', |m| zone[m].0);
    let group = whole.iter().map(|x| x.0).find(|c| matches!(c, ',' | '.' | ' ' | '\u{a0}')).map(|c| if c == ' ' { '\u{a0}' } else { c });
    let decimals = part.iter().filter(|x| place(x)).count();
    let least = part.iter().rposition(|x| x.0 == '0').map_or(0, |i| part[..=i].iter().filter(|x| place(x)).count());
    let digits = whole.iter().position(|x| x.0 == '0').map_or(0, |i| whole[i..].iter().filter(|x| place(x)).count());
    let t = crate::numfmt::fixed(v.abs(), decimals);
    let (w, p) = t.split_once('.').unwrap_or((&t, ""));
    let w = w.trim_start_matches('0');
    let w = format!("{}{w}", "0".repeat(digits.saturating_sub(w.len())));
    let mut out = String::new();
    for (i, c) in w.chars().enumerate() {
        if let Some(g) = group.filter(|_| i > 0 && (w.len() - i).is_multiple_of(3)) {
            out.push(g);
        }
        out.push(c);
    }
    let mut p = p.to_string();
    while p.len() > least && p.ends_with('0') {
        p.pop();
    }
    if !p.is_empty() {
        out = format!("{out}{point}{p}");
    }
    let (mut before, after) = (text(&b[..from]), text(&b[to..]));
    let minus = v < 0.0 && !own && out.contains(|c: char| ('1'..='9').contains(&c));
    // A sign in the picture is the place of the sign.
    if let Some(i) = b[..from].iter().position(|x| !x.1 && matches!(x.0, '+' | '-')).filter(|_| !own) {
        let sign = if minus { "-" } else if b[i].0 == '+' { "+" } else { "" };
        before = format!("{}{sign}{}", text(&b[..i]), text(&b[i + 1..from]));
    } else if minus {
        before = format!("-{before}");
    }
    format!("{before}{out}{after}")
}

/// The value of a calculation, and how its numbers are written.
pub(super) fn value(t: &str, cell: Option<Cell>, mark: &dyn Fn(&str) -> Option<String>) -> Option<(f64, Shape)> {
    let b: Vec<char> = t.chars().collect();
    let mut p = Parser { b: &b, at: 0, cell, mark, shape: Shape::default(), depth: 0, european: t.contains(';') || t.contains(',') && !t.contains('('), inside: 0 };
    let v = p.compare()?;
    p.space();
    (p.at == b.len() && v.is_finite()).then_some((v, p.shape))
}

struct Parser<'a> {
    b: &'a [char],
    at: usize,
    cell: Option<Cell<'a>>,
    mark: &'a dyn Fn(&str) -> Option<String>,
    shape: Shape,
    depth: usize,
    /// The decimals stand after a comma.
    european: bool,
    /// How many functions are open.
    inside: usize,
}

/// "B12" as row and column, from 0.
fn name_of_cell(t: &str) -> Option<(usize, usize)> {
    let up = t.to_ascii_uppercase();
    if let Some((r, c)) = up.strip_prefix('R').and_then(|x| x.split_once('C')) {
        if let (Ok(r), Ok(c)) = (r.parse::<usize>(), c.parse::<usize>()) {
            return Some((r.checked_sub(1)?, c.checked_sub(1)?));
        }
    }
    let n = up.find(|c: char| !c.is_ascii_uppercase())?;
    Some((up[n..].parse::<usize>().ok()?.checked_sub(1)?, column(&up[..n])?))
}

fn column(t: &str) -> Option<usize> {
    let ok = (1..3).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphabetic());
    ok.then(|| t.bytes().fold(0, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1) - 1)
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.b.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    fn take(&mut self, c: char) -> bool {
        self.space();
        let is = self.b.get(self.at) == Some(&c);
        self.at += usize::from(is);
        is
    }

    fn compare(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 60 {
            return None;
        }
        let mut v = self.sum()?;
        loop {
            let op = if self.take('=') { "=" } else if self.take('<') { if self.take('=') { "<=" } else if self.take('>') { "<>" } else { "<" } } else if self.take('>') { if self.take('=') { ">=" } else { ">" } } else { break };
            let w = self.sum()?;
            v = f64::from(u8::from(match op {
                "=" => v == w,
                "<=" => v <= w,
                "<>" => v != w,
                "<" => v < w,
                ">=" => v >= w,
                _ => v > w,
            }));
        }
        self.depth -= 1;
        Some(v)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.take('+') {
                v += self.product()?;
            } else if self.take('-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.take('*') {
                v *= self.power()?;
            } else if self.take('/') {
                let w = self.power()?;
                if w == 0.0 {
                    return None;
                }
                v /= w;
            } else {
                return Some(v);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        let mut v = self.one()?;
        while self.take('^') {
            v = v.powf(self.one()?);
        }
        Some(v)
    }

    fn one(&mut self) -> Option<f64> {
        let v = if self.take('-') {
            self.depth += 1;
            if self.depth > 60 {
                return None;
            }
            -self.one()?
        } else if self.take('+') {
            self.one()?
        } else if self.take('(') {
            let v = self.compare()?;
            self.take(')').then_some(v)?
        } else if self.b.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.digits()?
        } else {
            self.named()?
        };
        Some(if self.take('%') { v / 100.0 } else { v })
    }

    fn digits(&mut self) -> Option<f64> {
        let from = self.at;
        // "2,345" is one number where the comma does not stand between two arguments.
        let comma = self.inside == 0 || self.european;
        while self.b.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == '.' || *c == ',' && comma && self.b.get(self.at + 1).is_some_and(|d| d.is_ascii_digit())) {
            self.at += 1;
        }
        let t: String = self.b[from..self.at].iter().collect();
        self.shape.comma |= t.contains(',');
        t.replace(',', ".").parse().ok()
    }

    fn word(&mut self) -> String {
        self.space();
        let from = self.at;
        while self.b.get(self.at).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            self.at += 1;
        }
        self.b[from..self.at].iter().collect()
    }

    /// The number in a cell, with its shape. A cell outside the table has no answer.
    fn cell_value(&mut self, r: usize, c: usize, out: &mut Vec<f64>) -> Option<bool> {
        let t = self.cell?.0.get(r)?.get(c)?;
        match number_in(t, self.european) {
            Num::Not => Some(false),
            Num::Is(v, s) => {
                self.shape.join(&s);
                out.push(v);
                Some(true)
            }
        }
    }

    fn cells(&mut self, a: (usize, usize), b: (usize, usize)) -> Option<Vec<f64>> {
        let (rows, r0, c0) = self.cell?;
        let (top, bottom) = (a.0.min(b.0), a.0.max(b.0).min(rows.len().saturating_sub(1)));
        let (left, right) = (a.1.min(b.1), a.1.max(b.1));
        let mut out = Vec::new();
        for r in top..=bottom {
            for c in left..=right.min(rows[r].len().saturating_sub(1)) {
                if (r, c) != (r0, c0) {
                    self.cell_value(r, c, &mut out)?;
                }
            }
        }
        Some(out)
    }

    /// The numbers from the cell to an edge of the table, to a text or to an empty cell. Empty cells right beside do not count.
    fn side(&mut self, by: (isize, isize)) -> Option<Vec<f64>> {
        let (rows, r, c) = self.cell?;
        let mut out = Vec::new();
        let mut empty = true;
        let (mut r, mut c) = (r.checked_add_signed(by.0), c.checked_add_signed(by.1));
        while let (Some(y), Some(x)) = (r, c) {
            let Some(t) = rows.get(y).and_then(|l| l.get(x)) else { break };
            let beside = t.trim().is_empty() && empty;
            empty = beside;
            if !beside && !self.cell_value(y, x, &mut out)? {
                break;
            }
            (r, c) = (y.checked_add_signed(by.0), x.checked_add_signed(by.1));
        }
        Some(out)
    }

    /// One argument of a function: the numbers of cells, or a value.
    fn argument(&mut self, out: &mut Vec<f64>) -> Option<()> {
        let from = self.at;
        let w = self.word();
        let side = match w.to_uppercase().as_str() {
            "ABOVE" => Some((-1, 0)),
            "BELOW" => Some((1, 0)),
            "LEFT" => Some((0, -1)),
            "RIGHT" => Some((0, 1)),
            _ => None,
        };
        if let Some(by) = side {
            out.extend(self.side(by)?);
            return Some(());
        }
        if self.take(':') {
            let o = self.word();
            let whole = |t: &str| t.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let (a, b) = match (name_of_cell(&w), name_of_cell(&o), column(&w), column(&o), whole(&w), whole(&o)) {
                (Some(a), Some(b), ..) => (a, b),
                (_, _, Some(a), Some(b), ..) => ((0, a), (usize::MAX, b)),
                (.., Some(a), Some(b)) => ((a, 0), (b, usize::MAX)),
                _ => return None,
            };
            out.extend(self.cells(a, b)?);
            return Some(());
        }
        // A cell alone: without a number it does not count.
        self.space();
        if let Some((r, c)) = name_of_cell(&w).filter(|_| matches!(self.b.get(self.at), Some(',' | ';' | ')'))) {
            self.cell_value(r, c, out)?;
            return Some(());
        }
        self.at = from;
        out.push(self.compare()?);
        Some(())
    }

    fn named(&mut self) -> Option<f64> {
        let w = self.word();
        if w.is_empty() {
            return None;
        }
        let up = w.to_uppercase();
        if !self.take('(') {
            if matches!(up.as_str(), "TRUE" | "FALSE") {
                return Some(f64::from(u8::from(up == "TRUE")));
            }
            if let Some((r, c)) = name_of_cell(&w).filter(|_| self.cell.is_some()) {
                let mut l = Vec::new();
                self.cell_value(r, c, &mut l)?;
                return Some(l.first().copied().unwrap_or(0.0));
            }
            return match number_in(&(self.mark)(&w)?, self.european) {
                Num::Is(v, s) => {
                    self.shape.join(&s);
                    Some(v)
                }
                _ => None,
            };
        }
        let mut l = Vec::new();
        let mut args = 0;
        self.inside += 1;
        if !self.take(')') {
            loop {
                self.argument(&mut l)?;
                args += 1;
                if self.take(')') {
                    break;
                }
                if !self.take(',') && !self.take(';') {
                    return None;
                }
            }
        }
        self.inside -= 1;
        let exact = |n: usize| (args == n && l.len() == n).then_some(());
        let is = |b: bool| f64::from(u8::from(b));
        Some(match up.as_str() {
            "SUM" => l.iter().sum(),
            "PRODUCT" => l.iter().product(),
            "AVERAGE" if !l.is_empty() => l.iter().sum::<f64>() / l.len() as f64,
            "MIN" if !l.is_empty() => l.iter().copied().fold(f64::INFINITY, f64::min),
            "MAX" if !l.is_empty() => l.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "COUNT" => {
                self.shape = Shape::default();
                l.len() as f64
            }
            "ABS" => exact(1).map(|()| l[0].abs())?,
            "INT" => {
                self.shape.decimals = 0;
                exact(1).map(|()| l[0].floor())?
            }
            "SIGN" => exact(1).map(|()| if l[0] == 0.0 { 0.0 } else { l[0].signum() })?,
            "NOT" => exact(1).map(|()| is(l[0] == 0.0))?,
            "ROUND" => {
                exact(2)?;
                self.shape.decimals = self.shape.decimals.min(l[1].clamp(0.0, 15.0) as usize);
                let by = 10f64.powi(l[1].clamp(-15.0, 15.0) as i32);
                (l[0] * by).round() / by
            }
            "MOD" => exact(2).filter(|()| l[1] != 0.0).map(|()| l[0] - l[1] * (l[0] / l[1]).floor())?,
            "AND" => exact(2).map(|()| is(l[0] != 0.0 && l[1] != 0.0))?,
            "OR" => exact(2).map(|()| is(l[0] != 0.0 || l[1] != 0.0))?,
            "IF" => exact(3).map(|()| if l[0] != 0.0 { l[1] } else { l[2] })?,
            _ => return None,
        })
    }
}
