//! The tables of a text document for a macro in LibreOffice Basic: cells by their names ("B3"), rows, columns and the cursor that
//! goes from cell to cell.

use super::calc::{field_of, list, long, made, outside, unknown, whole, words, yes, MM};
use super::run::{Args, Machine};
use super::uno::ROOT;
use super::value::*;
use super::word::{fail, Held, List, Part, Span, What};
use super::word_look::{place_of, Of};
use super::writer::{later, Kind, Uno};
use super::writer_text::{color_for_word, millis};
use crate::edit::word::owner;
use std::cell::Cell;
use std::rc::Rc;

/// The letters of a column. LibreOffice counts A to Z and then a to z.
fn letters(c: usize) -> String {
    let one = |k: usize| char::from(if k < 26 { b'A' + k as u8 } else { b'a' + (k - 26) as u8 });
    if c < 52 { one(c).to_string() } else { format!("{}{}", letters(c / 52 - 1), one(c % 52)) }
}

/// "B3" as column and row.
fn cell_of(name: &str) -> Option<(usize, usize)> {
    let k = name.find(|c: char| c.is_ascii_digit())?;
    let (l, d) = name.split_at(k);
    if l.is_empty() || l.len() > 3 {
        return None;
    }
    let mut c = 0;
    for b in l.bytes() {
        let v = match b {
            b'A'..=b'Z' => usize::from(b - b'A'),
            b'a'..=b'z' => usize::from(b - b'a') + 26,
            _ => return None,
        };
        c = c * 52 + v + 1;
    }
    Some((c - 1, d.parse::<usize>().ok()?.checked_sub(1)?))
}

/// The lines of a table: the field of the structure, the one that says whether it counts, and Word's number.
const SIDES: [(&str, &str, i32); 6] =
    [("topline", "istoplinevalid", -1), ("leftline", "isleftlinevalid", -2), ("bottomline", "isbottomlinevalid", -3), ("rightline", "isrightlinevalid", -4), ("horizontalline", "ishorizontallinevalid", -5), ("verticalline", "isverticallinevalid", -6)];

impl Uno {
    /// The name of a table: the one that a macro gave it, or its number.
    pub fn table_name(&self, i: usize) -> String {
        let st = &self.st;
        let g = st.cut(Part::Tables, self.all())[i];
        let l = self.names.borrow();
        l.iter().find(|x| st.span(&x.0).s == g.s && st.table_of(&x.0).is_ok()).map_or_else(|| format!("Table{}", i + 1), |x| x.1.clone())
    }

    /// Gives each table the name that it has now, and a new table the next free one. LibreOffice keeps these names too.
    pub fn name_tables(&self, new: &Rc<Held>) -> Res<()> {
        let st = &self.st;
        let t = st.table_of(new)?;
        let all = st.cut(Part::Tables, self.all());
        let mut l = self.names.borrow().iter().filter(|x| st.table_of(&x.0).is_ok_and(|k| k != t)).cloned().collect::<Vec<_>>();
        let known = l.len();
        let mut i = 0;
        for g in all.iter() {
            let h = st.held(*g);
            let k = st.table_of(&h)?;
            if k == t || l[..known].iter().any(|x| st.table_of(&x.0).is_ok_and(|y| y == k)) {
                continue;
            }
            i += 1;
            while l.iter().any(|x| x.1 == format!("Table{i}")) {
                i += 1;
            }
            l.push((h, format!("Table{i}")));
        }
        let n = (1..).map(|i| format!("Table{i}")).find(|n| l.iter().all(|x| x.1 != *n)).unwrap_or_default();
        l.push((new.clone(), n));
        *self.names.borrow_mut() = l;
        Ok(())
    }

    fn table_index(&self, h: &Held) -> Res<usize> {
        let t = self.st.table_of(h)?;
        let s = self.st.table_span(t).s;
        self.st.cut(Part::Tables, self.all()).iter().position(|g| g.s == s).ok_or_else(outside)
    }

    fn size(&self, h: &Held) -> Res<(usize, usize)> {
        let t = self.st.table_of(h)?;
        self.st.read(t, |t| (t.rows.len(), t.col_count()))
    }

    /// The columns of the grid where the cells of a row start. A cell that one from above covers counts for the names.
    fn starts(&self, h: &Held, r: usize) -> Res<Vec<usize>> {
        let t = self.st.table_of(h)?;
        self.st.read(t, |t| (0..t.rows.get(r).map_or(0, Vec::len)).filter(|c| owner(t, r, *c).1 == *c).collect())
    }

    fn cell_name(&self, h: &Held, r: usize, c: usize) -> Res<String> {
        let i = self.starts(h, r)?.iter().position(|x| *x == c).unwrap_or(c);
        Ok(format!("{}{}", letters(i), r + 1))
    }

    /// The place in the grid of the cell with a name.
    fn named_cell(&self, h: &Held, name: &str) -> Res<Option<(usize, usize)>> {
        let Some((i, r)) = cell_of(name) else { return Ok(None) };
        Ok(self.starts(h, r)?.get(i).map(|c| (r, *c)))
    }

    fn owned(&self, h: &Held, r: usize, c: usize) -> Res<(usize, usize)> {
        let t = self.st.table_of(h)?;
        self.st.read(t, |t| owner(t, r, c))
    }

    fn cell_at(&self, h: &Held, r: usize, c: usize) -> Res<Value> {
        let t = self.st.table_of(h)?;
        let (r, c) = self.owned(h, r, c)?;
        self.st.cell_span(t, r, c).map_or_else(|| Err(outside()), |g| Ok(self.give(Kind::Cell(self.st.held(g)))))
    }

    fn block_of(&self, h: &Held, name: &str) -> Res<[usize; 4]> {
        let (a, b) = name.split_once(':').unwrap_or((name, name));
        match (self.named_cell(h, a)?, self.named_cell(h, b)?) {
            (Some(a), Some(b)) => Ok([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]),
            _ => fault_with(1, format!("The table has no cells \"{name}\"")),
        }
    }

    /// The text of the document that a block of cells covers.
    fn block_span(&self, h: &Held, b: [usize; 4]) -> Res<Rc<Held>> {
        let t = self.st.table_of(h)?;
        let (a, z) = (self.owned(h, b[0], b[1])?, self.owned(h, b[2], b[3])?);
        let (Some(x), Some(y)) = (self.st.cell_span(t, a.0, a.1), self.st.cell_span(t, z.0, z.1)) else { return Err(outside()) };
        Ok(self.st.held(Span { s: x.s.min(y.s), e: y.e.max(x.e) }))
    }

    /// The cells of a block that show, by rows.
    fn cells_in(&self, h: &Held, b: [usize; 4]) -> Res<Vec<Vec<Rc<Held>>>> {
        let t = self.st.table_of(h)?;
        (b[0]..=b[2])
            .map(|r| {
                let l = self.starts(h, r)?;
                l.into_iter().filter(|c| (b[1]..=b[3]).contains(c)).map(|c| {
                    let (r, c) = self.owned(h, r, c)?;
                    self.st.cell_span(t, r, c).map(|g| self.st.held(g)).ok_or_else(outside)
                }).collect()
            })
            .collect()
    }

    fn whole_table(&self, h: &Held) -> Res<[usize; 4]> {
        let (r, c) = self.size(h)?;
        Ok([0, 0, r.max(1) - 1, c.max(1) - 1])
    }

    /// Texts and numbers of cells. `numbers`: only numbers, and 0 for a text.
    fn data(&self, h: &Held, b: [usize; 4], numbers: bool) -> Res<Value> {
        let rows = self.cells_in(h, b)?.into_iter().map(|row| {
            list(row.iter().map(|c| {
                let t = self.string(self.inner(c));
                match (t.trim().parse::<f64>(), numbers) {
                    (Ok(x), _) => Value::Double(x),
                    (_, true) => Value::Double(0.0),
                    _ => Value::text(t),
                }
            }).collect())
        });
        Ok(list(rows.collect()))
    }

    fn put_data(&self, h: &Held, b: [usize; 4], v: &Value) -> Res<()> {
        let rows = |v: &Value| if let Value::Array(l) = v { Ok(l.borrow().items.clone()) } else { fault(13) };
        let (cells, new) = (self.cells_in(h, b)?, rows(v)?);
        if cells.len() != new.len() {
            return fault_with(5, "The list has another number of rows than the cells");
        }
        for (row, new) in cells.iter().zip(&new) {
            let new = rows(new)?;
            if row.len() != new.len() {
                return fault_with(5, "The list has another number of columns than the cells");
            }
            for (c, v) in row.iter().zip(new) {
                let k = self.st.held(self.inner(c));
                self.insert(&k, &v.to_text()?, true)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ members

    pub fn table_member(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        match &self.kind {
            Kind::Table(h) => self.table(m, h, n, a),
            Kind::Cell(h) => self.cell(m, h, n, a),
            Kind::Cells(h, b) => self.block(m, h, *b, n, a),
            Kind::TableCursor(h, k) => self.table_cursor(m, h, k, n, a),
            Kind::Lines(h, rows) => self.lines(m, h, *rows, n, a),
            Kind::Line(h, rows, i) => self.one_line(m, h, *rows, *i, n),
            _ => fault(423),
        }
    }

    fn table(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let t = st.table_of(h)?;
        let word = What::Table(h.clone());
        Ok(match n {
            "name" => Value::text(self.table_name(self.table_index(h)?)),
            "rows" => self.give(Kind::Lines(h.clone(), true)),
            "columns" => self.give(Kind::Lines(h.clone(), false)),
            "getcellbyname" => {
                let t = words(m, a, 0)?;
                match self.named_cell(h, &t)? {
                    Some((r, c)) => self.cell_at(h, r, c)?,
                    None => Value::Nothing,
                }
            }
            "getcellbyposition" => {
                let (c, r) = (whole(m, a, 0)?, whole(m, a, 1)?);
                let r = usize::try_from(r).map_err(|_| outside())?;
                let c = usize::try_from(c).ok().and_then(|c| self.starts(h, r).ok()?.get(c).copied()).ok_or_else(outside)?;
                self.cell_at(h, r, c)?
            }
            "getcellrangebyname" => {
                let t = words(m, a, 0)?;
                self.give(Kind::Cells(h.clone(), self.block_of(h, &t)?))
            }
            "getcellrangebyposition" => {
                let l = (0..4).map(|i| usize::try_from(whole(m, a, i)?).map_err(|_| outside())).collect::<Res<Vec<_>>>()?;
                let (rows, cols) = self.size(h)?;
                if l[0] > l[2] || l[1] > l[3] || l[2] >= cols || l[3] >= rows {
                    return Err(outside());
                }
                self.give(Kind::Cells(h.clone(), [l[1], l[0], l[3], l[2]]))
            }
            "cellnames" => {
                let mut l = Vec::new();
                for r in 0..self.size(h)?.0 {
                    for (i, c) in self.starts(h, r)?.into_iter().enumerate() {
                        if self.owned(h, r, c)? == (r, c) {
                            l.push(Value::text(format!("{}{}", letters(i), r + 1)));
                        }
                    }
                }
                list(l)
            }
            "createcursorbycellname" => {
                let t = words(m, a, 0)?;
                let Some((r, c)) = self.named_cell(h, &t)? else { return fault_with(5, format!("The table has no cell \"{t}\"")) };
                self.give(Kind::TableCursor(h.clone(), Rc::new(Cell::new([r, c, r, c]))))
            }
            "data" | "dataarray" => self.data(h, self.whole_table(h)?, n == "data")?,
            "anchor" => self.over(Span::at(st.table_span(t).s)),
            "dispose" => {
                self.remove(m, &self.kind)?;
                Value::Empty
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool([format!("{ROOT}text.texttable"), format!("{ROOT}text.textcontent")].contains(&t))
            }
            "implementationname" => Value::text("SwXTextTable"),
            "repeatheadline" => Value::Bool(st.read(t, |t| t.repeat_header)?),
            "headerrowcount" => Value::Long(i32::from(st.read(t, |t| t.repeat_header)?)),
            "width" => {
                let l = self.word(What::Doc).widths(t)?;
                Value::Long((f64::from(l.iter().sum::<f32>()) * MM).round() as i32)
            }
            "horiorient" => Value::Long(st.read(t, |t| match t.place.as_ref() {
                Some(p) if p.width > 0.0 => [0, 2, 1][p.align.clamp(0, 2) as usize],
                _ => 6,
            })?),
            "leftmargin" => millis(&self.ask(m, What::List(List::Part(Part::Rows), h.clone()), "leftindent", vec![])?),
            "topmargin" => Value::Long((f64::from(st.read(t, |t| t.place.as_ref().map_or(0.0, |p| p.over))?) * MM).round() as i32),
            "bottommargin" => Value::Long((f64::from(st.read(t, |t| t.place.as_ref().map_or(0.0, |p| p.under))?) * MM).round() as i32),
            "tablecolumnrelativesum" => Value::Long(10_000),
            "tablecolumnseparators" => {
                let l = st.read(t, crate::doc::Table::fractions)?;
                let mut sum = 0.0;
                let all: Vec<f64> = l.iter().take(l.len().max(1) - 1).map(|f| {
                    sum += f64::from(*f);
                    sum
                }).collect();
                list(all.into_iter().map(|x| made(m, "tablecolumnseparator", &[("position", Value::Long((x * 10_000.0).round() as i32)), ("isvisible", Value::Bool(true))])).collect())
            }
            "tableborder" | "tableborder2" => {
                let of = Of::Cells(self.block_span(h, self.whole_table(h)?)?);
                let line = if n == "tableborder" { "borderline" } else { "borderline2" };
                let mut l = Vec::new();
                for (k, valid, side) in SIDES {
                    l.push((k, self.line_at(m, &of, side, line)?));
                    l.push((valid, Value::Bool(true)));
                }
                made(m, n, &l)
            }
            "split" => Value::Bool(true),
            "backcolor" => return self.block(m, h, self.whole_table(h)?, n, a),
            "autoformat" | "sort" | "createsortdescriptor" => return later(&format!("TextTable.{n}")),
            _ => match self.word(word).kept(n) {
                Some(v) => v,
                None => return unknown("TextTable", n),
            },
        })
    }

    fn cell(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = self.inner(h);
        let of = Of::Cells(h.clone());
        let (t, r, c, ..) = self.word(What::Doc).block(h)?;
        Ok(match n {
            "string" => Value::text(self.string(g)),
            "value" => Value::Double(self.string(g).trim().parse::<f64>().unwrap_or(0.0)),
            "formula" => {
                let s = self.string(g);
                Value::text(s)
            }
            "type" => {
                let s = self.string(g);
                Value::Long(if s.is_empty() { 0 } else if s.trim().parse::<f64>().is_ok() { 1 } else { 2 })
            }
            "error" => Value::Long(0),
            "cellname" => Value::text(self.cell_name(&st.held(st.table_span(t)), r, c)?),
            "backcolor" => {
                let v = self.ask(m, What::Shading(of), "backgroundpatterncolor", vec![])?;
                match v.to_i32()? {
                    c if c >= 0 => Value::Long((c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF),
                    _ => Value::Long(-1),
                }
            }
            "backtransparent" => Value::Bool(self.cell(m, h, "backcolor", a)?.to_i32()? < 0),
            "vertorient" => Value::Long([0, 2, 3][st.read(t, |t| t.v_align.iter().find(|x| x.0 == (r as u32, c as u32)).map_or(0, |x| x.1))?.clamp(0, 2) as usize]),
            "leftborder" | "rightborder" | "topborder" | "bottomborder" => self.border(m, &of, n)?,
            "leftborderdistance" | "rightborderdistance" | "topborderdistance" | "bottomborderdistance" => {
                let k = n.trim_end_matches("borderdistance");
                millis(&self.ask(m, What::Cell(h.clone()), &format!("{k}padding"), vec![])?)
            }
            "isprotected" => Value::Bool(false),
            "text" => self.give(Kind::Text(Some(h.clone()))),
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(t == format!("{ROOT}text.celltext") || t == format!("{ROOT}text.text"))
            }
            "numberformat" => return later("Cell.NumberFormat"),
            // A cell is a text too.
            _ => return Uno { kind: Kind::Text(Some(h.clone())), ..self.clone() }.text_member(m, n, a),
        })
    }

    fn block(&self, m: &mut Machine, h: &Rc<Held>, b: [usize; 4], n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "data" | "dataarray" => self.data(h, b, n == "data")?,
            "rangename" => Value::text(self.range_name(h, b)?),
            "getcellbyposition" => {
                let (c, r) = (whole(m, a, 0)?, whole(m, a, 1)?);
                let l = self.cells_in(h, b)?;
                let k = usize::try_from(r).ok().and_then(|r| l.get(r)).and_then(|l| l.get(usize::try_from(c).ok()?)).ok_or_else(outside)?;
                self.give(Kind::Cell(k.clone()))
            }
            "supportsservice" => Value::Bool(words(m, a, 0)?.to_lowercase() == format!("{ROOT}text.cellrange")),
            "createsortdescriptor" | "sort" => return later(&format!("CellRange.{n}")),
            // The first cell tells the look.
            _ => {
                let l = self.cells_in(h, b)?;
                let Some(c) = l.first().and_then(|l| l.first()) else { return Err(outside()) };
                self.cell(m, c, n, a)?
            }
        })
    }

    fn range_name(&self, h: &Held, b: [usize; 4]) -> Res<String> {
        let a = self.cell_name(h, b[0], b[1])?;
        if (b[0], b[1]) == (b[2], b[3]) { Ok(a) } else { Ok(format!("{a}:{}", self.cell_name(h, b[2], b[3])?)) }
    }

    fn table_cursor(&self, m: &mut Machine, h: &Rc<Held>, k: &Rc<Cell<[usize; 4]>>, n: &str, a: &Args) -> Res<Value> {
        let [r, c, ar, ac] = k.get();
        let (rows, cols) = self.size(h)?;
        let t = self.st.table_of(h)?;
        let block = [r.min(ar), c.min(ac), r.max(ar), c.max(ac)];
        let go = |to: (usize, usize), expand: bool| k.set(if expand { [to.0, to.1, ar, ac] } else { [to.0, to.1, to.0, to.1] });
        // How many rows and columns the cell at a place has.
        let span = |r: usize, c: usize| -> Res<(usize, usize)> { self.st.read(t, |t| t.spans.iter().find(|s| s.0 == (r as u32, c as u32)).map_or((1, 1), |s| (s.1 .0 as usize, s.1 .1 as usize))) };
        Ok(match n {
            "rangename" => Value::text(self.range_name(h, block)?),
            "gotocellbyname" => {
                let t = words(m, a, 0)?;
                let expand = yes(m, a, 1)?;
                match self.named_cell(h, &t)? {
                    Some(to) => {
                        go(to, expand);
                        Value::Bool(true)
                    }
                    None => Value::Bool(false),
                }
            }
            "gotostart" => {
                go((0, 0), yes(m, a, 0)?);
                Value::Empty
            }
            "gotoend" => {
                go(self.owned(h, rows - 1, cols - 1)?, yes(m, a, 0)?);
                Value::Empty
            }
            "goleft" | "goright" | "goup" | "godown" => {
                let (count, expand) = (whole(m, a, 0)?, yes(m, a, 1)?);
                let (mut r, mut c) = (r, c);
                let mut done = 0;
                while done < count {
                    let size = span(r, c)?;
                    let to = match n {
                        "goleft" => match c.checked_sub(1) {
                            Some(c) => Some((r, c)),
                            None => r.checked_sub(1).map(|r| (r, cols - 1)),
                        },
                        "goright" if c + size.1 < cols => Some((r, c + size.1)),
                        "goright" => (r + 1 < rows).then_some((r + 1, 0)),
                        "goup" => r.checked_sub(1).map(|r| (r, c)),
                        _ => (r + size.0 < rows).then_some((r + size.0, c)),
                    };
                    let Some(to) = to else { break };
                    (r, c) = self.owned(h, to.0, to.1)?;
                    done += 1;
                }
                if done > 0 {
                    go((r, c), expand);
                }
                Value::Bool(done == count)
            }
            "mergerange" => {
                if (block[0], block[1]) != (block[2], block[3]) {
                    self.word(What::Doc).merge(t, (block[0], block[1]), (block[2], block[3]));
                    let to = self.owned(h, block[0], block[1])?;
                    go(to, false);
                }
                Value::Bool(true)
            }
            "splitrange" => return later("TextTableCursor.splitRange"),
            _ => return self.block(m, h, block, n, a),
        })
    }

    fn lines(&self, m: &mut Machine, h: &Rc<Held>, rows: bool, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let size = self.size(h)?;
        let count = if rows { size.0 } else { size.1 };
        let t = st.table_of(h)?;
        Ok(match n {
            "count" => long(count as i64),
            "haselements" => Value::Bool(true),
            "" | "getbyindex" => {
                let i = usize::try_from(whole(m, a, 0)?).ok().filter(|i| *i < count).ok_or_else(outside)?;
                self.give(Kind::Line(h.clone(), rows, i))
            }
            "insertbyindex" => {
                let (i, k) = (whole(m, a, 0)?, whole(m, a, 1)?);
                let i = usize::try_from(i).ok().filter(|i| *i <= count).ok_or_else(outside)?;
                if !(1..=32_767).contains(&k) || !rows && count + k as usize > 63 {
                    return fail("The number of rows or columns is not right");
                }
                for _ in 0..k {
                    let now = self.size(h)?;
                    let end = i == if rows { now.0 } else { now.1 };
                    let l = if rows {
                        if end { vec![] } else { vec![super::word::thing(st, What::Row(st.held(st.row_span(t, i))))] }
                    } else if end {
                        vec![]
                    } else {
                        vec![super::word::thing(st, What::Col(h.clone(), i, i))]
                    };
                    self.ask(m, What::List(if rows { List::Part(Part::Rows) } else { List::Cols }, h.clone()), "add", l)?;
                }
                Value::Empty
            }
            "removebyindex" => {
                let (i, k) = (whole(m, a, 0)?, whole(m, a, 1)?);
                let (Ok(i), Ok(k)) = (usize::try_from(i), usize::try_from(k)) else { return Err(outside()) };
                if k == 0 || i + k > count {
                    return Err(outside());
                }
                if k == count {
                    return fail("The table keeps at least one row and one column: the macro must delete the table");
                }
                let what = if rows { What::Row(st.held(Span { s: st.row_span(t, i).s, e: st.row_span(t, i + k - 1).e })) } else { What::Col(h.clone(), i, i + k - 1) };
                self.ask(m, what, "delete", vec![])?;
                Value::Empty
            }
            _ => return unknown(if rows { "Rows" } else { "Columns" }, n),
        })
    }

    fn one_line(&self, m: &mut Machine, h: &Rc<Held>, rows: bool, i: usize, n: &str) -> Res<Value> {
        let st = &self.st;
        let t = st.table_of(h)?;
        if !rows {
            return match n {
                "width" => Ok(Value::Long((f64::from(*self.word(What::Doc).widths(t)?.get(i).ok_or_else(outside)?) * MM).round() as i32)),
                _ => unknown("Column", n),
            };
        }
        let row = What::Row(st.held(st.row_span(t, i)));
        Ok(match n {
            "height" => millis(&self.ask(m, row, "height", vec![])?),
            "isautoheight" => Value::Bool(self.ask(m, row, "heightrule", vec![])?.to_i32()? != 2),
            "issplitallowed" => Value::Bool(self.ask(m, row, "allowbreakacrosspages", vec![])?.to_i32()? != 0),
            "backcolor" => {
                let c = self.size(h)?.1;
                self.block(m, h, [i, 0, i, c - 1], n, &Args::default())?
            }
            _ => return unknown("Row", n),
        })
    }

    // ------------------------------------------------------------ changes

    pub fn set_table(&self, m: &mut Machine, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let points = |v: &Value| Ok::<Value, Fault>(Value::Double(v.to_f64()? / MM));
        match &self.kind {
            Kind::Table(h) => {
                let t = st.table_of(h)?;
                match n {
                    "name" => {
                        let name = v.to_text()?.to_string();
                        let mut l = self.names.borrow_mut();
                        l.retain(|x| st.table_of(&x.0).is_ok_and(|k| k != t));
                        l.push((h.clone(), name));
                    }
                    "data" | "dataarray" => return self.put_data(h, self.whole_table(h)?, &v),
                    "repeatheadline" => {
                        let on = v.to_bool()?;
                        st.change_table(t, |t| t.repeat_header = on);
                    }
                    "headerrowcount" => {
                        let on = v.to_i32()? > 0;
                        st.change_table(t, |t| t.repeat_header = on);
                    }
                    "horiorient" => {
                        let k = v.to_i32()?;
                        let wide = self.word(What::Doc).widths(t)?.iter().sum::<f32>();
                        st.change_table(t, |t| {
                            let p = place_of(t);
                            if k == 6 {
                                (p.width, p.align, p.x) = (0.0, 0, 0.0);
                            } else {
                                p.align = match k {
                                    1 => 2,
                                    2 => 1,
                                    _ => 0,
                                };
                                if p.width <= 0.0 {
                                    p.width = wide;
                                }
                            }
                        });
                    }
                    "width" => {
                        let x = (v.to_f64()? / MM) as f32;
                        if !(1.0..=1584.0).contains(&x) {
                            return fail("The width is not right for a table");
                        }
                        // As in LibreOffice, a table over the whole width does not listen.
                        st.change_table(t, |t| {
                            let p = place_of(t);
                            if p.width > 0.0 {
                                p.width = x;
                            }
                        });
                    }
                    "leftmargin" => self.tell(m, What::List(List::Part(Part::Rows), h.clone()), "leftindent", points(&v)?)?,
                    "topmargin" | "bottommargin" => {
                        let x = ((v.to_f64()? / MM) as f32).clamp(0.0, 1584.0);
                        let over = n == "topmargin";
                        st.change_table(t, |t| if over { place_of(t).over = x } else { place_of(t).under = x });
                    }
                    "tablecolumnseparators" => {
                        let Value::Array(l) = &v else { return fault(13) };
                        let mut at = Vec::new();
                        for x in &l.borrow().items {
                            at.push(field_of(x, "position").map_or_else(|| fault(13), |v| v.to_f64())?);
                        }
                        at.push(10_000.0);
                        let cols = self.size(h)?.1;
                        if at.len() != cols || at.windows(2).any(|w| w[0] >= w[1]) || at[0] <= 0.0 {
                            return fault_with(5, "The places of the columns are not right");
                        }
                        let mut last = 0.0;
                        let w: Vec<f32> = at.iter().map(|x| (x - std::mem::replace(&mut last, *x)) as f32).collect();
                        st.change_table(t, |t| t.widths = w);
                    }
                    "tableborder" | "tableborder2" => {
                        let of = Of::Cells(self.block_span(h, self.whole_table(h)?)?);
                        for (field, valid, side) in SIDES {
                            if !field_of(&v, valid).map_or(Ok(false), |v| v.to_bool())? {
                                continue;
                            }
                            let Some(l) = field_of(&v, field) else { continue };
                            self.set_line(m, &of, side, &l)?;
                        }
                    }
                    "tableborderdistances" => {
                        for (field, valid, to) in [("topdistance", "istopdistancevalid", "topborderdistance"), ("bottomdistance", "isbottomdistancevalid", "bottomborderdistance"), ("leftdistance", "isleftdistancevalid", "leftborderdistance"), ("rightdistance", "isrightdistancevalid", "rightborderdistance")] {
                            if let (true, Some(x)) = (field_of(&v, valid).map_or(Ok(false), |v| v.to_bool())?, field_of(&v, field)) {
                                self.set_block(m, h, self.whole_table(h)?, to, x)?;
                            }
                        }
                    }
                    "backcolor" | "leftborder" | "rightborder" | "topborder" | "bottomborder" => return self.set_block(m, h, self.whole_table(h)?, n, v),
                    "breaktype" | "pagedescname" | "keeptogether" | "relativewidth" | "iswidthrelative" | "rightmargin" | "shadowformat" => return later(&format!("TextTable.{n}")),
                    "split" | "headerisrepeated" | "collapsingborders" | "backtransparent" | "chartrowaslabel" | "chartcolumnaslabel" => self.word(What::Table(h.clone())).keep(n, v),
                    _ => return self.set_block(m, h, self.whole_table(h)?, n, v),
                }
                Ok(())
            }
            Kind::Cell(h) => self.set_cell(m, h, n, v),
            Kind::Cells(h, b) => self.set_block(m, h, *b, n, v),
            Kind::TableCursor(h, k) => {
                let [r, c, ar, ac] = k.get();
                self.set_block(m, h, [r.min(ar), c.min(ac), r.max(ar), c.max(ac)], n, v)
            }
            Kind::Line(h, rows, i) => {
                let t = st.table_of(h)?;
                if !rows {
                    return match n {
                        "width" => self.tell(m, What::Col(h.clone(), *i, *i), "width", points(&v)?),
                        _ => unknown("Column", n),
                    };
                }
                let row = What::Row(st.held(st.row_span(t, *i)));
                match n {
                    "height" => {
                        self.tell(m, row.clone(), "height", points(&v)?)?;
                        // The macro said before that the height is exact.
                        let exact = self.word(What::Quiet("Row")).kept("exact").is_some_and(|k| k.whole() == Some(*i as i64));
                        if exact { self.tell(m, row, "heightrule", Value::Long(2)) } else { Ok(()) }
                    }
                    "isautoheight" => {
                        // The height is then the least one.
                        let k = if v.to_bool()? { 1 } else { 2 };
                        self.word(What::Quiet("Row")).keep("exact", if k == 2 { long(*i as i64) } else { Value::Empty });
                        self.tell(m, row, "heightrule", Value::Long(k))
                    }
                    "issplitallowed" => self.tell(m, row, "allowbreakacrosspages", v),
                    "backcolor" => self.set_block(m, h, [*i, 0, *i, self.size(h)?.1 - 1], n, v),
                    _ => unknown("Row", n),
                }
            }
            _ => fault(423),
        }
    }

    fn set_line(&self, m: &mut Machine, of: &Of, side: i32, v: &Value) -> Res<()> {
        // The names say the side: the two inner ones have none in LibreOffice.
        match side {
            -5 | -6 => {
                let part = |n: &str| field_of(v, n).map_or(Ok(0.0), |v| v.to_f64());
                let one = part("linewidth")?;
                let width = if one > 0.0 { one } else { part("innerlinewidth")? + part("outerlinewidth")? };
                let b = What::Border(of.clone(), side);
                if width <= 0.0 {
                    return self.tell(m, b, "linestyle", Value::Long(0));
                }
                let c = color_for_word(&Value::Long(part("color")? as i32))?;
                self.tell(m, b.clone(), "linestyle", Value::Long(1))?;
                self.tell(m, b.clone(), "linewidth", Value::Long((width / MM * 8.0).round().max(1.0) as i32))?;
                self.tell(m, b, "color", c)
            }
            s => self.set_border(m, of, ["top", "left", "bottom", "right"][(-1 - s) as usize], v),
        }
    }

    fn set_block(&self, m: &mut Machine, h: &Rc<Held>, b: [usize; 4], n: &str, v: Value) -> Res<()> {
        if matches!(n, "data" | "dataarray") {
            return self.put_data(h, b, &v);
        }
        for c in self.cells_in(h, b)?.into_iter().flatten() {
            self.set_cell(m, &c, n, v.clone())?;
        }
        Ok(())
    }

    fn set_cell(&self, m: &mut Machine, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        let of = Of::Cells(h.clone());
        match n {
            "string" | "value" => {
                let v = m.plain(v)?;
                let v = if n == "value" { Value::Double(v.to_f64()?) } else { v };
                let k = self.st.held(self.inner(h));
                self.insert(&k, &v.to_text()?, true)?;
                Ok(())
            }
            "formula" => {
                let t = v.to_text()?;
                if t.starts_with('=') || t.contains('<') {
                    return fail("Macros in Voffice cannot put formulas in the tables of a document yet");
                }
                self.set_cell(m, h, "string", v)
            }
            "backcolor" => {
                let c = color_for_word(&v)?;
                self.tell(m, What::Shading(of), "backgroundpatterncolor", c)
            }
            "backtransparent" => if v.to_bool()? { self.set_cell(m, h, "backcolor", Value::Long(-1)) } else { Ok(()) },
            "vertorient" => {
                let k = match v.to_i32()? {
                    2 => 1,
                    3 => 3,
                    _ => 0,
                };
                self.tell(m, What::Cell(h.clone()), "verticalalignment", Value::Long(k))
            }
            "leftborder" | "rightborder" | "topborder" | "bottomborder" => self.set_border(m, &of, n, &v),
            "borderdistance" | "leftborderdistance" | "rightborderdistance" | "topborderdistance" | "bottomborderdistance" => {
                let x = Value::Double(v.to_f64()? / MM);
                let side = n.trim_end_matches("borderdistance");
                for s in ["left", "right", "top", "bottom"].iter().filter(|s| side.is_empty() || **s == side) {
                    self.tell(m, What::Cell(h.clone()), &format!("{s}padding"), x.clone())?;
                }
                Ok(())
            }
            "isprotected" | "numberformat" | "writingmode" => later(&format!("Cell.{n}")),
            _ => Uno { kind: Kind::Text(Some(h.clone())), ..self.clone() }.set_text(m, n, v),
        }
    }
}
