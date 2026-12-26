//! How a sheet is printed, and where its pages end, for a macro.

use super::excel::*;
use super::run::{Args, Machine};
use super::value::*;
use crate::edit::sheet::Range;
use crate::sheet_grid::{COLS, ROWS};
use crate::sheet_print::{Banner, PageSetup, PAPERS};

/// The left, middle and right part of a header or a footer.
fn part(code: &str, side: char) -> String {
    let mut out = String::new();
    // Text without a side is in the middle.
    let mut now = 'C';
    let mut l = code.chars().peekable();
    while let Some(c) = l.next() {
        if c == '&' {
            match l.peek().map(char::to_ascii_uppercase) {
                Some(s @ ('L' | 'C' | 'R')) => {
                    l.next();
                    now = s;
                    continue;
                }
                Some(_) => {
                    let n = l.next().unwrap_or('&');
                    if now == side {
                        out.extend([c, n]);
                    }
                    continue;
                }
                None => {}
            }
        }
        if now == side {
            out.push(c);
        }
    }
    out
}

fn with_part(code: &str, side: char, text: &str) -> String {
    ['L', 'C', 'R'].iter().map(|s| (s, if *s == side { text.to_string() } else { part(code, *s) })).filter(|p| !p.1.is_empty()).map(|(s, t)| format!("&{s}{t}")).collect()
}

/// "leftheader" -> the header or the footer, and the side.
fn banner(n: &str) -> Option<(bool, char)> {
    let side = match n.get(..1)? {
        "l" => 'L',
        "c" => 'C',
        "r" => 'R',
        _ => return None,
    };
    match n {
        "leftheader" | "centerheader" | "rightheader" => Some((true, side)),
        "leftfooter" | "centerfooter" | "rightfooter" => Some((false, side)),
        _ => None,
    }
}

impl Item {
    pub fn page(&self, id: u32, n: &str) -> Res<Value> {
        let p = self.st.sheet(id, PageSetup::of)?;
        let lines = |l: Option<(u32, u32)>, rows: bool| {
            l.map_or(String::new(), |(a, b)| Cells::one(id, if rows { Range { r1: a, r2: b, c1: 0, c2: COLS - 1 } } else { Range { r1: 0, r2: ROWS - 1, c1: a, c2: b } }).address(true, true))
        };
        Ok(match n {
            "leftmargin" => Value::Double(p.margins[0]),
            "rightmargin" => Value::Double(p.margins[1]),
            "topmargin" => Value::Double(p.margins[2]),
            "bottommargin" => Value::Double(p.margins[3]),
            "headermargin" => Value::Double(p.edges.0),
            "footermargin" => Value::Double(p.edges.1),
            "orientation" => Value::Long(if p.landscape() { 2 } else { 1 }),
            "papersize" => Value::Long(p.paper().unwrap_or(256) as i32),
            "zoom" => if p.fit.is_some() { Value::Bool(false) } else { Value::Long((p.scale * 100.0).round() as i32) },
            "fittopageswide" | "fittopagestall" => match p.fit.unwrap_or((1, 1)) {
                (w, h) if (if n == "fittopageswide" { w } else { h }) == 0 => Value::Bool(false),
                (w, h) => Value::Long(if n == "fittopageswide" { w } else { h } as i32),
            },
            "order" => Value::Long(if p.across_first { 2 } else { 1 }),
            "firstpagenumber" => Value::Long(p.first.map_or(-4105, |n| n as i32)),
            "centerhorizontally" => Value::Bool(p.center.0),
            "centervertically" => Value::Bool(p.center.1),
            "printheadings" => Value::Bool(p.heads),
            "printgridlines" => Value::Bool(p.lines),
            "oddandevenpagesheaderfooter" => Value::Bool(p.even_differs),
            "differentfirstpageheaderfooter" => Value::Bool(p.first_differs),
            "scalewithdocheaderfooter" => Value::Bool(p.banner_scales),
            "printarea" => Value::text(Cells::all(id).with(p.areas.iter().map(|a| Range { r1: a[0], c1: a[1], r2: a[2], c2: a[3] }).collect()).address(true, true)),
            "printtitlerows" => Value::text(lines(p.rows, true)),
            "printtitlecolumns" => Value::text(lines(p.cols, false)),
            "parent" => self.give(What::Sheet(id)),
            n => match banner(n) {
                Some((head, side)) => Value::text(part(if head { &p.head.odd } else { &p.foot.odd }, side)),
                None => self.kept(n).unwrap_or(match n {
                    "blackandwhite" | "draft" => Value::Bool(false),
                    "alignmarginsheaderfooter" => Value::Bool(true),
                    "printcomments" => Value::Long(-4142),
                    "printerrors" => Value::Long(0),
                    "printquality" => Value::Long(600),
                    _ => return fault_with(438, format!("Voffice does not know \"PageSetup.{n}\"")),
                }),
            },
        })
    }

    pub fn set_page(&self, m: &mut Machine, id: u32, n: &str, v: Value) -> Res<()> {
        let v = m.plain(v)?;
        let mut p = self.st.sheet(id, PageSetup::of)?;
        let length = |v: &Value| v.to_f64().and_then(|v| if (0.0..=3600.0).contains(&v) { Ok(v) } else { fail("The margin is too large or too small") });
        match n {
            "leftmargin" => p.margins[0] = length(&v)?,
            "rightmargin" => p.margins[1] = length(&v)?,
            "topmargin" => p.margins[2] = length(&v)?,
            "bottommargin" => p.margins[3] = length(&v)?,
            "headermargin" => p.edges.0 = length(&v)?,
            "footermargin" => p.edges.1 = length(&v)?,
            "orientation" => {
                if (v.to_i32()? == 2) != p.landscape() {
                    p.size = (p.size.1, p.size.0);
                }
            }
            "papersize" => {
                let k = v.to_i32()?;
                let Some(k) = PAPERS.iter().find(|x| x.0 as i32 == k) else { return fail("Voffice does not know this paper") };
                let (w, h) = (k.2 * 72.0 / 25.4, k.3 * 72.0 / 25.4);
                p.size = if p.landscape() == (w > h) { (w, h) } else { (h, w) };
            }
            "zoom" => match &v {
                Value::Bool(_) => p.fit = p.fit.or(Some((1, 1))),
                v => {
                    let k = v.to_f64()?;
                    if !(10.0..=400.0).contains(&k) {
                        return fail("The zoom must be 10 to 400");
                    }
                    (p.scale, p.fit) = (k / 100.0, None);
                }
            },
            "fittopageswide" | "fittopagestall" => {
                let k = if let Value::Bool(_) = v { 0 } else { v.to_i32()?.clamp(0, 32_767) as u32 };
                // The zoom counts until the macro switches it off.
                let old = p.fit.unwrap_or((1, 1));
                let new = if n == "fittopageswide" { (k, old.1) } else { (old.0, k) };
                p.fit = Some(new);
            }
            "order" => p.across_first = v.to_i32()? == 2,
            "firstpagenumber" => p.first = u32::try_from(v.to_i32()?).ok(),
            "centerhorizontally" => p.center.0 = v.to_bool()?,
            "centervertically" => p.center.1 = v.to_bool()?,
            "printheadings" => p.heads = v.to_bool()?,
            "printgridlines" => p.lines = v.to_bool()?,
            "oddandevenpagesheaderfooter" => p.even_differs = v.to_bool()?,
            "differentfirstpageheaderfooter" => p.first_differs = v.to_bool()?,
            "scalewithdocheaderfooter" => p.banner_scales = v.to_bool()?,
            "printarea" | "printtitlerows" | "printtitlecolumns" => {
                let t = if let Value::Bool(_) = v { String::new() } else { v.to_text()?.to_string() };
                let areas: Vec<Range> = if t.is_empty() { Vec::new() } else { self.st.parse(id, &t)?.areas.to_vec() };
                match n {
                    "printarea" => p.areas = areas.iter().map(|g| [g.r1, g.c1, g.r2, g.c2]).collect(),
                    "printtitlerows" => p.rows = areas.first().map(|g| (g.r1, g.r2)),
                    _ => p.cols = areas.first().map(|g| (g.c1, g.c2)),
                }
            }
            n => match banner(n) {
                Some((head, side)) => {
                    let t = v.to_text()?;
                    let b: &mut Banner = if head { &mut p.head } else { &mut p.foot };
                    b.odd = with_part(&b.odd, side, &t);
                }
                None => {
                    self.keep(n, v);
                    return Ok(());
                }
            },
        }
        self.st.change(id, |s| p.put(s))
    }

    /// The rows (true) or columns that start a new page.
    pub fn break_list(&self, id: u32, rows: bool) -> Res<Vec<u32>> {
        self.st.sheet(id, |s| {
            let p = PageSetup::of(s);
            if rows { p.row_breaks } else { p.col_breaks }
        })
    }

    pub fn set_breaks(&self, id: u32, rows: bool, mut l: Vec<u32>) -> Res<()> {
        l.sort_unstable();
        l.dedup();
        if l.len() > 1026 {
            return fail("The sheet has too many page breaks");
        }
        self.st.change(id, |s| {
            let mut p = PageSetup::of(s);
            *if rows { &mut p.row_breaks } else { &mut p.col_breaks } = l;
            p.put(s);
        })
    }

    /// All rows (true) or columns that start a new page: those by hand, and those that the paper makes.
    fn all_breaks(&self, id: u32, rows: bool) -> Res<Vec<u32>> {
        let mut l = self.break_list(id, rows)?;
        self.st.fresh();
        let i = self.st.index(id)?;
        let ed = self.st.ed.borrow();
        let p = crate::sheet_print::paper(&ed.0.wb.book, &[i], &mut super::excel_range::guess);
        for q in &p.parts {
            l.push(if rows { q.r1 } else { q.c1 });
        }
        let first = p.parts.iter().map(|q| if rows { q.r1 } else { q.c1 }).min().unwrap_or(0);
        l.retain(|k| *k > first);
        l.sort_unstable();
        l.dedup();
        Ok(l)
    }

    pub fn breaks(&self, m: &mut Machine, id: u32, rows: bool, n: &str, a: &Args) -> Res<Value> {
        match n {
            "count" => Ok(Value::Long(self.all_breaks(id, rows)?.len() as i32)),
            "" | "item" => {
                let i = int_at(m, a, 0, "index")?.unwrap_or(1);
                usize::try_from(i64::from(i) - 1).ok().and_then(|i| self.all_breaks(id, rows).map(|l| l.get(i).copied()).transpose()).transpose()?.map_or_else(|| fault(9), |at| Ok(self.give(What::Break(id, rows, at))))
            }
            "add" => {
                let g = need_cells(a.need(0, "before")?)?.first();
                let at = if rows { g.r1 } else { g.c1 };
                if at == 0 {
                    return fail("No page can end before the first row or column");
                }
                let mut l = self.break_list(id, rows)?;
                l.push(at);
                self.set_breaks(id, rows, l)?;
                Ok(self.give(What::Break(id, rows, at)))
            }
            "parent" => Ok(self.give(What::Sheet(id))),
            _ => fault(438),
        }
    }

    pub fn one_break(&self, id: u32, rows: bool, at: u32, n: &str) -> Res<Value> {
        match n {
            "type" => Ok(Value::Long(if self.break_list(id, rows)?.contains(&at) { -4135 } else { -4105 })),
            "location" => Ok(self.cells(Cells::one(id, if rows { Range::cell(at, 0) } else { Range::cell(0, at) }))),
            "delete" => {
                let mut l = self.break_list(id, rows)?;
                l.retain(|k| *k != at);
                self.set_breaks(id, rows, l)?;
                Ok(Value::Empty)
            }
            "parent" => Ok(self.give(What::Sheet(id))),
            _ => fault(438),
        }
    }
}
