//! Tables, sections, headers and footers, and the other texts beside the body of a document, for a macro.

use super::excel::{bool_at, int_at, plain_at, text_at};
use super::run::{Args, Machine};
use super::value::*;
use super::word::{fail, missing, yes, End, Held, Item, List, Part, Side, Span, State, What};
use super::word_find::{swapped, swaps, Finder};
use super::word_look::{place_of, Of};
use crate::doc::{hf, PageSetup, Para, Table};
use crate::edit::place::{Addr, Pos};
use crate::edit::word::{owner, split_runs, Kind, WordEdit};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

impl State {
    /// The paragraph of the body that holds the table of a part of the text.
    pub fn table_of(&self, h: &Held) -> Res<usize> {
        let g = self.span(h);
        self.with(|m| m.units.get(m.index(g.s)).filter(|u| u.addr.cell.is_some()).map(|u| u.addr.para)).map_or_else(|| fault_with(5825, "The table is not there any more"), Ok)
    }

    pub fn read<T>(&self, para: usize, f: impl FnOnce(&Table) -> T) -> Res<T> {
        let ed = self.ed.borrow();
        ed.doc.paras.get(para).and_then(|p| p.table.as_ref()).map(f).map_or_else(missing, Ok)
    }

    pub fn table_span(&self, para: usize) -> Span {
        self.with(|m| {
            let a = m.units.partition_point(|u| u.addr.para < para);
            let b = m.units.partition_point(|u| u.addr.para <= para);
            Span { s: m.units.get(a).map_or(m.total, |u| u.at), e: m.units.get(b).map_or(m.total, |u| u.at) }
        })
    }

    /// A row with its end. The place where it would be when there is none.
    pub fn row_span(&self, para: usize, r: usize) -> Span {
        self.with(|m| {
            let a = m.units.partition_point(|u| u.addr.para < para || u.addr.para == para && u.addr.cell.is_some_and(|c| c.0 < r));
            let b = m.units.partition_point(|u| u.addr.para < para || u.addr.para == para && u.addr.cell.is_some_and(|c| c.0 <= r));
            Span { s: m.units.get(a).map_or(m.total, |u| u.at), e: m.units.get(b).map_or(m.total, |u| u.at) }
        })
    }

    /// The cell at a place of the grid, with its end.
    pub fn cell_span(&self, para: usize, r: usize, c: usize) -> Option<Span> {
        self.with(|m| {
            let of = |a: &Addr| (a.para, a.cell);
            let a = m.units.partition_point(|u| of(&u.addr) < (para, Some((r, c))));
            let l = m.units[a..].iter().take_while(|u| of(&u.addr) == (para, Some((r, c))) && u.end != End::Row);
            l.fold(None, |g: Option<Span>, u| Some(Span { s: g.map_or(u.at, |g| g.s), e: u.at + u.len }))
        })
    }

    /// The cells of a row that show, as columns of the grid.
    pub fn cells_of_row(&self, para: usize, r: usize) -> Res<Vec<usize>> {
        self.read(para, |t| (0..t.rows.get(r).map_or(0, Vec::len)).filter(|c| owner(t, r, *c) == (r, *c)).collect())
    }

    /// Changes a table with the editor, whose selection goes from one cell to another one.
    pub fn on_cells(&self, para: usize, from: (usize, usize), to: (usize, usize), at: u32, f: impl FnOnce(&mut WordEdit)) {
        self.table(para, at, |ed| {
            let old = (ed.anchor, ed.head);
            let p = |c: (usize, usize)| Pos::new(Addr::cell(para, c.0, c.1, 0), 0);
            ed.select(p(from), p(to));
            f(ed);
            let (a, b) = (ed.fit(old.0), ed.fit(old.1));
            (ed.anchor, ed.head) = (a, b);
        });
    }

    pub fn change_table(&self, para: usize, f: impl FnOnce(&mut Table)) {
        self.ed.borrow_mut().change_para(para, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                f(t);
            }
        });
    }

    /// The page of a section. None: that of the whole document.
    pub fn page(&self, section: Option<usize>) -> PageSetup {
        let ed = self.ed.borrow();
        let mut l = ed.doc.section_pages();
        match section {
            Some(i) if i < l.len() => l.swap_remove(i),
            _ => ed.doc.looks.page.clone(),
        }
    }

    pub fn side_finder(&self, s: Side) -> Rc<RefCell<Finder>> {
        let mut l = self.finders.borrow_mut();
        if let Some(f) = l.iter().find(|f| f.0 == s) {
            return f.1.clone();
        }
        let f: Rc<RefCell<Finder>> = Rc::default();
        l.push((s, f.clone()));
        f
    }
}

/// Deletes the table with this number, and gives an empty paragraph only where the document would have none.
fn drop_table(ed: &mut WordEdit, para: usize) {
    let alone = ed.doc.paras.len() == 1;
    let sel = (ed.anchor, ed.head);
    ed.replace(para, 1, if alone { vec![Para::default()] } else { Vec::new() }, sel, Kind::Other);
}

impl Item {
    pub fn columns(&self, h: &Rc<Held>) -> Res<usize> {
        let t = self.st.table_of(h)?;
        self.st.read(t, Table::col_count)
    }

    pub fn add_table(&self, m: &mut Machine, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.inside(self.range_arg(a, 0, "range")?);
        let rows = int_at(m, a, 1, "numrows")?.unwrap_or(1);
        let cols = int_at(m, a, 2, "numcolumns")?.unwrap_or(1);
        if !(1..=32_767).contains(&rows) || !(1..=63).contains(&cols) {
            return fail("A table has from 1 to 32767 rows and from 1 to 63 columns");
        }
        // Without wdWord9TableBehavior a table has no lines.
        let lines = int_at(m, a, 3, "defaulttablebehavior")?.unwrap_or(0) != 0;
        if self.in_table(g) {
            return fail("Macros in Voffice cannot put a table in a table yet");
        }
        let from = st.with(|m| m.unit(g.s).addr.para);
        st.change(g, |ed| {
            if ed.has_selection() {
                ed.delete_selection();
            }
            ed.insert_table(rows as usize, cols as usize);
        })?;
        let at = {
            let ed = st.ed.borrow();
            (from..ed.doc.paras.len()).find(|i| ed.doc.paras[*i].table.is_some())
        };
        let Some(at) = at else { return missing() };
        st.change_table(at, |t| t.borders = lines);
        Ok(self.give(What::Table(st.held(st.table_span(at)))))
    }

    pub fn table(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let t = st.table_of(h)?;
        let whole = || st.held(st.table_span(t));
        Ok(match n {
            "range" => self.over(st.table_span(t)),
            "rows" => self.list_of(m, List::Part(Part::Rows), &whole(), a)?,
            "columns" => self.list_of(m, List::Cols, &whole(), a)?,
            "cell" => {
                let (r, c) = (int_at(m, a, 0, "row")?.unwrap_or(1), int_at(m, a, 1, "column")?.unwrap_or(1));
                let (Ok(r), Ok(c)) = (usize::try_from(i64::from(r) - 1), usize::try_from(i64::from(c) - 1)) else { return missing() };
                match st.cells_of_row(t, r)?.get(c).and_then(|c| st.cell_span(t, r, *c)) {
                    Some(g) => self.give(What::Cell(st.held(g))),
                    None => return missing(),
                }
            }
            "delete" => {
                let g = st.table_span(t);
                let before = st.total();
                drop_table(&mut st.ed.borrow_mut(), t);
                st.afresh(g, before);
                Value::Empty
            }
            "borders" => {
                let l = self.give(What::Borders(Of::Cells(whole())));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "shading" => self.give(What::Shading(Of::Cells(whole()))),
            "select" => {
                st.put(&st.sel, st.table_span(t));
                Value::Empty
            }
            "toppadding" | "leftpadding" | "bottompadding" | "rightpadding" => {
                let k = ["toppadding", "leftpadding", "bottompadding", "rightpadding"].iter().position(|x| *x == n).unwrap_or(0);
                Value::Single(st.read(t, |t| t.place.as_ref().map_or(t.cell_pad, |p| p.pads[k]))?)
            }
            "uniform" => Value::Bool(st.read(t, |t| t.spans.is_empty())?),
            "nestinglevel" => Value::Long(1),
            "tables" => self.give(What::Quiet("Object")),
            "title" | "descr" => self.kept(n).unwrap_or_else(|| Value::text("")),
            "style" => self.kept(n).unwrap_or_else(|| Value::text(if st.read(t, |t| t.borders).unwrap_or(false) { "Table Grid" } else { "Table Normal" })),
            "applystyleheadingrows" | "applystylelastrow" | "applystylefirstcolumn" | "applystylelastcolumn" | "applystylerowbands" | "applystylecolumnbands" => self.kept(n).unwrap_or(Value::Bool(false)),
            "autofitbehavior" | "autoformat" | "updateautoformat" | "allowautofit" | "allowpagebreaks" | "spacing" | "preferredwidthtype" => self.kept(n).unwrap_or(Value::Empty),
            "preferredwidth" => Value::Single(st.read(t, |t| t.place.as_ref().map_or(0.0, |p| p.width))?),
            "sort" | "sortascending" | "sortdescending" => {
                let header = n == "sort" && bool_at(m, a, 0, "excludeheader")?.unwrap_or(false);
                let col = match plain_at(m, a, 1, "fieldnumber")?.filter(|_| n == "sort") {
                    Some(v) => v.to_text()?.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(1),
                    None => 1,
                };
                let back = n == "sortdescending" || n == "sort" && int_at(m, a, 3, "sortorder")?.unwrap_or(0) == 1;
                self.sort_table(t, col, back, header)?;
                Value::Empty
            }
            "converttotext" => {
                let sep = match plain_at(m, a, 0, "separator")? {
                    Some(Value::Text(t)) => t.to_string(),
                    Some(v) => [("\r"), "\t", ","].get(v.to_i32()? as usize).unwrap_or(&"\t").to_string(),
                    None => "\t".into(),
                };
                let g = st.table_span(t);
                let lines: Vec<String> = st.read(t, |t| t.rows.iter().map(|r| r.iter().map(|c| c.replace('\n', " ")).collect::<Vec<_>>().join(&sep)).collect())?;
                let new: Vec<Para> = lines.iter().flat_map(|l| l.split('\r')).map(|l| Para::text_para(crate::doc::PStyle::Body, l)).collect();
                let before = st.total();
                {
                    let mut ed = st.ed.borrow_mut();
                    let sel = (ed.anchor, ed.head);
                    ed.replace(t, 1, new, sel, Kind::Other);
                }
                st.afresh(g, before);
                self.over(Span { s: g.s, e: g.e + st.total() - before.min(st.total()) })
            }
            "split" => return fail("Macros in Voffice cannot split a table yet"),
            "parent" => self.give(What::Doc),
            _ => match self.kept(n) {
                Some(v) => v,
                None => return fault(438),
            },
        })
    }

    fn sort_table(&self, t: usize, col: usize, back: bool, header: bool) -> Res<()> {
        let st = &self.st;
        if !st.read(t, |t| t.spans.is_empty())? {
            return fail("Voffice cannot sort a table with merged cells");
        }
        let g = st.table_span(t);
        let rows = st.read(t, |t| t.rows.clone())?;
        let order = crate::core_more::table_sort_order(&rows, col as i32 - 1, !back, header);
        st.table(t, g.s, |ed| {
            ed.change_para(t, Kind::Other, |p| {
                let Some(t) = &mut p.table else { return };
                let to: std::collections::HashMap<u32, u32> = order.iter().enumerate().map(|(new, old)| (*old as u32, new as u32)).collect();
                t.rows = order.iter().filter_map(|i| rows.get(*i as usize).cloned()).collect();
                let mv = |k: (u32, u32)| (to.get(&k.0).copied().unwrap_or(k.0), k.1);
                t.rich.iter_mut().for_each(|x| x.0 = mv(x.0));
                t.rich.sort_by_key(|x| x.0);
                for l in [&mut t.shading, &mut t.text_dir, &mut t.v_align] {
                    l.iter_mut().for_each(|x| x.0 = mv(x.0));
                    l.sort_unstable();
                }
                if let Some(p) = &mut t.place {
                    Arc::make_mut(p).remap(&|r, c| Some(mv((r, c))));
                }
            });
        });
        Ok(())
    }

    pub fn set_table(&self, m: &mut Machine, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let t = st.table_of(h)?;
        match n {
            "toppadding" | "leftpadding" | "bottompadding" | "rightpadding" => {
                let k = ["toppadding", "leftpadding", "bottompadding", "rightpadding"].iter().position(|x| *x == n).unwrap_or(0);
                let x = (v.to_f64()? as f32).clamp(0.0, 1584.0);
                st.change_table(t, |t| {
                    let p = place_of(t);
                    p.pads[k] = x;
                    p.cell_pads.iter_mut().for_each(|c| c.1[k] = x);
                });
                Ok(())
            }
            "preferredwidth" => {
                let x = v.to_f64()? as f32;
                // As a part of the text column, when the kind of the width says so.
                let x = if self.kept("preferredwidthtype").and_then(|k| k.whole()) == Some(2) { st.page(None).text_width() * x / 100.0 } else { x };
                st.change_table(t, |t| place_of(t).width = x.clamp(0.0, 1584.0));
                Ok(())
            }
            "style" => {
                // Only the lines of the simplest style are known.
                let name = m.plain(v)?;
                if let Value::Text(s) = &name {
                    let grid = s.to_lowercase().replace(' ', "") == "tablegrid";
                    if grid {
                        st.change_table(t, |t| t.borders = true);
                    }
                }
                self.keep(n, name);
                Ok(())
            }
            "range" => fault(438),
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    pub fn rows(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let t = st.table_of(h)?;
        match n {
            "add" => {
                let before = match a.at(0, "beforerow").and_then(super::word::what_of) {
                    Some(What::Row(r)) => Some(self.block(&r)?.1),
                    _ => None,
                };
                let count = st.read(t, |t| t.rows.len())?;
                let at = before.unwrap_or(count);
                let place = st.row_span(t, at).s;
                let near = if at == count { count.saturating_sub(1) } else { at };
                st.on_cells(t, (near, 0), (near, 0), place, |ed| ed.insert_row(at == count));
                Ok(self.give(What::Row(st.held(st.row_span(t, at)))))
            }
            _ => self.row(m, h, n, a),
        }
    }

    pub fn row(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let (t, r1, _, r2, _) = self.block(h)?;
        let g = Span { s: st.row_span(t, r1).s, e: st.row_span(t, r2).e };
        Ok(match n {
            "index" => Value::Long(r1 as i32 + 1),
            "range" => self.over(g),
            "cells" => self.list_of(m, List::Part(Part::Cells), &st.held(g), a)?,
            "islast" => Value::Bool(r2 + 1 == st.read(t, |t| t.rows.len())?),
            "isfirst" => Value::Bool(r1 == 0),
            "next" | "previous" => {
                let count = st.read(t, |t| t.rows.len())?;
                let r = if n == "next" { Some(r1 + 1).filter(|r| *r < count) } else { r1.checked_sub(1) };
                r.map_or(Value::Nothing, |r| self.give(What::Row(st.held(st.row_span(t, r)))))
            }
            "delete" => {
                let whole = r1 == 0 && r2 + 1 == st.read(t, |t| t.rows.len())?;
                if whole {
                    return self.table(m, &st.held(g), "delete", &Args::default());
                }
                st.on_cells(t, (r1, 0), (r2, 0), g.s, WordEdit::delete_rows);
                Value::Empty
            }
            "select" => {
                st.put(&st.sel, g);
                Value::Empty
            }
            "headingformat" => yes(st.read(t, |t| t.repeat_header)? && r1 == 0),
            "height" => Value::Single(st.read(t, |t| t.place.as_ref().and_then(|p| p.heights.iter().find(|x| x.0 == r1 as u32)).map_or(0.0, |x| x.1))?),
            "heightrule" => Value::Long(st.read(t, |t| t.place.as_ref().and_then(|p| p.heights.iter().find(|x| x.0 == r1 as u32)).map_or(0, |x| if x.2 { 2 } else { 1 }))?),
            "allowbreakacrosspages" => yes(st.read(t, |t| !t.place.as_ref().is_some_and(|p| p.whole.contains(&(r1 as u32))))?),
            "alignment" => Value::Long(st.read(t, |t| t.place.as_ref().map_or(0, |p| p.align))?),
            "leftindent" => Value::Single(st.read(t, |t| t.place.as_ref().map_or(0.0, |p| p.x))?),
            "borders" => {
                let l = self.give(What::Borders(Of::Cells(st.held(g))));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "shading" => self.give(What::Shading(Of::Cells(st.held(g)))),
            "setheight" => {
                self.set_cells(m, h, "height", a.need(0, "rowheight")?.clone())?;
                if let Some(v) = a.at(1, "heightrule") {
                    self.set_cells(m, h, "heightrule", v.clone())?;
                }
                Value::Empty
            }
            "distributeheight" | "spacebetweencolumns" | "wraparoundtext" => self.kept(n).unwrap_or(Value::Long(0)),
            "converttotext" => return fail("Macros in Voffice cannot make text of single rows yet"),
            _ => return fault(438),
        })
    }

    pub fn cells(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        Ok(match n {
            "merge" => {
                let (t, r1, c1, r2, c2) = self.block(h)?;
                self.merge(t, (r1, c1), (r2, c2));
                Value::Empty
            }
            "split" => return fail("Macros in Voffice cannot split cells yet"),
            "distributewidth" | "distributeheight" | "autofit" => Value::Empty,
            "delete" => {
                let g = st.span(h);
                st.delete(g)?;
                Value::Empty
            }
            _ => return self.cell(m, h, n, a),
        })
    }

    pub fn merge(&self, t: usize, a: (usize, usize), b: (usize, usize)) {
        let st = &self.st;
        let at = st.cell_span(t, a.0, a.1).unwrap_or_default().s;
        st.on_cells(t, a, b, at, WordEdit::merge_cells);
    }

    pub fn cell(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let (t, r, c, r2, c2) = self.block(h)?;
        let g = st.span(h);
        Ok(match n {
            "range" => self.over(g),
            "rowindex" => Value::Long(r as i32 + 1),
            "columnindex" => Value::Long(st.cells_of_row(t, r)?.iter().position(|x| *x == c).unwrap_or(c) as i32 + 1),
            "row" => self.give(What::Row(st.held(st.row_span(t, r)))),
            "column" => self.give(What::Col(st.held(st.table_span(t)), c, c)),
            "next" | "previous" => {
                let all = st.cut(Part::Cells, st.table_span(t));
                let i = all.partition_point(|x| x.s < g.s);
                let k = if n == "next" { Some(i + 1) } else { i.checked_sub(1) };
                match k.and_then(|k| all.get(k)) {
                    Some(x) => self.give(What::Cell(st.held(*x))),
                    None => Value::Nothing,
                }
            }
            "select" => {
                st.put(&st.sel, g);
                Value::Empty
            }
            "merge" => {
                let Some(What::Cell(o)) = a.need(0, "mergeto").map(super::word::what_of)? else { return fault(13) };
                let (t2, r3, c3, ..) = self.block(&o)?;
                if t2 != t {
                    return fail("The two cells are in different tables");
                }
                self.merge(t, (r.min(r3), c.min(c3)), (r2.max(r3), c2.max(c3)));
                Value::Empty
            }
            "split" => return fail("Macros in Voffice cannot split cells yet"),
            "delete" => return fail("Macros in Voffice can delete rows and columns, not single cells"),
            "shading" => self.give(What::Shading(Of::Cells(h.clone()))),
            "borders" => {
                let l = self.give(What::Borders(Of::Cells(h.clone())));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "verticalalignment" => Value::Long(match st.read(t, |t| t.v_align.iter().find(|x| x.0 == (r as u32, c as u32)).map_or(0, |x| x.1))? {
                2 => 3,
                k => k,
            }),
            "width" => {
                let l = self.widths(t)?;
                let span = st.read(t, |t| t.spans.iter().find(|s| s.0 == (r as u32, c as u32)).map_or(1, |s| s.1 .1 as usize))?;
                Value::Single(l.iter().skip(c).take(span).sum())
            }
            "height" | "heightrule" => return self.row(m, h, n, a),
            "toppadding" | "leftpadding" | "bottompadding" | "rightpadding" => {
                let k = ["toppadding", "leftpadding", "bottompadding", "rightpadding"].iter().position(|x| *x == n).unwrap_or(0);
                Value::Single(st.read(t, |t| t.place.as_ref().map_or(t.cell_pad, |p| p.pads_at(r, c)[k]))?)
            }
            "tables" => self.give(What::Quiet("Object")),
            "setwidth" => {
                self.set_col(h, (c, c2), "width", a.need(0, "columnwidth")?.clone())?;
                Value::Empty
            }
            "setheight" => return self.row(m, h, n, a),
            "wordwrap" | "fittext" | "preferredwidthtype" => self.kept(n).unwrap_or(Value::Long(0)),
            "preferredwidth" => return self.cell(m, h, "width", a),
            "formula" | "autosum" => return fail("Macros in Voffice cannot put formulas in the tables of a document yet"),
            _ => return fault(438),
        })
    }

    /// The widths of the columns in points.
    pub fn widths(&self, t: usize) -> Res<Vec<f32>> {
        let page = self.st.page(Some(self.st.ed.borrow().section_of(t))).text_width();
        self.st.read(t, |t| {
            let all = t.place.as_ref().map(|p| p.width).filter(|w| *w > 0.0).unwrap_or(page);
            t.fractions().into_iter().map(|f| f * all).collect()
        })
    }

    pub fn set_cells(&self, m: &mut Machine, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let (t, r1, c1, r2, c2) = self.block(h)?;
        let on = matches!(v, Value::Bool(true)) || !v.is_object() && v.to_i32().is_ok_and(|x| x != 0);
        let rows = r1 as u32..=r2 as u32;
        match n {
            "range" => return self.set_range(m, h, "text", &Args::default(), v),
            "headingformat" => st.change_table(t, |t| t.repeat_header = if r1 == 0 { on } else { t.repeat_header }),
            "height" | "heightrule" => {
                let x = v.to_f64()? as f32;
                st.change_table(t, |t| {
                    let l = &mut place_of(t).heights;
                    for r in rows {
                        let old = l.iter().find(|x| x.0 == r).copied();
                        l.retain(|x| x.0 != r);
                        match (n, old) {
                            ("height", o) => l.push((r, x.clamp(0.0, 1584.0), o.is_some_and(|o| o.2))),
                            (_, Some(o)) if x > 0.0 => l.push((r, o.1, x == 2.0)),
                            _ => {}
                        }
                    }
                    l.sort_by_key(|x| x.0);
                });
            }
            "allowbreakacrosspages" => st.change_table(t, |t| {
                let l = &mut place_of(t).whole;
                l.retain(|r| !rows.contains(r));
                if !on {
                    l.extend(rows);
                    l.sort_unstable();
                }
            }),
            "alignment" => {
                let k = v.to_i32()?.clamp(0, 2);
                st.change_table(t, |t| place_of(t).align = k);
            }
            "leftindent" => {
                let x = v.to_f64()? as f32;
                st.change_table(t, |t| place_of(t).x = x.clamp(-1584.0, 1584.0));
            }
            "verticalalignment" => {
                let k = match v.to_i32()? {
                    3 => 2,
                    k => k.clamp(0, 1),
                };
                st.on_cells(t, (r1, c1), (r2, c2), st.span(h).s, |ed| ed.set_cells(None, Some(k)));
            }
            "width" | "preferredwidth" => return self.set_col(h, (c1, c2), "width", v),
            "toppadding" | "leftpadding" | "bottompadding" | "rightpadding" => {
                let k = ["toppadding", "leftpadding", "bottompadding", "rightpadding"].iter().position(|x| *x == n).unwrap_or(0);
                let x = (v.to_f64()? as f32).clamp(0.0, 1584.0);
                st.change_table(t, |t| {
                    let p = place_of(t);
                    for key in rows.flat_map(|r| (c1 as u32..=c2 as u32).map(move |c| (r, c))) {
                        let mut pads = p.pads_at(key.0 as usize, key.1 as usize);
                        pads[k] = x;
                        p.cell_pads.retain(|c| c.0 != key);
                        p.cell_pads.push((key, pads));
                    }
                    p.cell_pads.sort_by_key(|c| c.0);
                });
            }
            "borders" => return fault(438),
            _ => self.keep(n, v),
        }
        Ok(())
    }

    pub fn col(&self, m: &mut Machine, h: &Rc<Held>, (a1, b): (usize, usize), n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let t = st.table_of(h)?;
        let cols = st.read(t, Table::col_count)?;
        let b = b.min(cols.saturating_sub(1));
        if a1 >= cols {
            return missing();
        }
        Ok(match n {
            "index" => Value::Long(a1 as i32 + 1),
            "cells" => {
                let mut l = Vec::new();
                for r in 0..st.read(t, |t| t.rows.len())? {
                    l.extend((a1..=b).filter_map(|c| st.cell_span(t, r, c)));
                }
                let l: Vec<Value> = l.into_iter().map(|g| self.give(What::Cell(st.held(g)))).collect();
                if a.is_empty() {
                    let list = m.collection();
                    let list = Value::Object(list);
                    for v in l {
                        m.member(&list, "add", &Args::of(vec![v]))?;
                    }
                    list
                } else {
                    let i = int_at(m, a, 0, "index")?.unwrap_or(1);
                    return usize::try_from(i64::from(i) - 1).ok().and_then(|i| l.into_iter().nth(i)).map_or_else(missing, Ok);
                }
            }
            "width" | "preferredwidth" => Value::Single(self.widths(t)?[a1]),
            "add" => {
                let before = match a.at(0, "beforecolumn").and_then(super::word::what_of) {
                    Some(What::Col(_, c, _)) => Some(c),
                    _ => None,
                };
                let g = st.table_span(t);
                let near = before.unwrap_or(cols - 1);
                self.wide(t, g, |ed| {
                    ed.go_cell(t, 0, near);
                    ed.insert_col(before.is_none());
                });
                let c = before.unwrap_or(cols);
                self.give(What::Col(st.held(st.table_span(t)), c, c))
            }
            "delete" => {
                let g = st.table_span(t);
                if a1 == 0 && b + 1 == cols {
                    return self.table(m, h, n, a);
                }
                self.wide(t, g, |ed| {
                    let p = |c: usize| Pos::new(Addr::cell(t, 0, c, 0), 0);
                    ed.select(p(a1), p(b));
                    ed.delete_cols();
                });
                Value::Empty
            }
            "setwidth" => {
                self.set_col(h, (a1, b), "width", a.need(0, "columnwidth")?.clone())?;
                Value::Empty
            }
            "autofit" | "distributewidth" => {
                if n == "distributewidth" {
                    st.change_table(t, |t| t.widths = Vec::new());
                }
                Value::Empty
            }
            "isfirst" => Value::Bool(a1 == 0),
            "islast" => Value::Bool(b + 1 == cols),
            "next" => if a1 + 1 < cols { self.give(What::Col(h.clone(), a1 + 1, a1 + 1)) } else { Value::Nothing },
            "previous" => a1.checked_sub(1).map_or(Value::Nothing, |c| self.give(What::Col(h.clone(), c, c))),
            "borders" | "shading" | "select" => return fail(format!("Macros in Voffice cannot use \"Column.{n}\" yet: they use the cells of the column")),
            _ => return fault(438),
        })
    }

    /// Changes the columns of a table: the parts that the macro holds in it go to its start.
    fn wide(&self, t: usize, g: Span, f: impl FnOnce(&mut WordEdit)) {
        let st = &self.st;
        let before = st.total();
        {
            let mut ed = st.ed.borrow_mut();
            let old = (ed.anchor, ed.head);
            f(&mut ed);
            let (a, b) = (ed.fit(old.0), ed.fit(old.1));
            (ed.anchor, ed.head) = (a, b);
        }
        let _ = t;
        st.afresh(g, before);
    }

    pub fn set_col(&self, h: &Rc<Held>, (a, b): (usize, usize), n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let t = st.table_of(h)?;
        match n {
            "width" | "preferredwidth" => {
                let x = (v.to_f64()? as f32).clamp(1.0, 1584.0);
                let mut l = self.widths(t)?;
                let b = b.min(l.len().saturating_sub(1));
                let n = (b + 1).saturating_sub(a).max(1) as f32;
                // Merged cells share the width.
                let each = if b.saturating_sub(a) + 1 == l.len() { x } else { x / n };
                l.iter_mut().skip(a).take(b + 1 - a.min(b + 1)).for_each(|w| *w = each);
                let all = l.iter().sum();
                st.change_table(t, |t| {
                    t.widths = l;
                    place_of(t).width = all;
                });
                Ok(())
            }
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    /// Puts rows or columns beside the selected cells.
    pub fn grow(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        if !self.in_table(st.span(h)) {
            return fail("The selection is not in a table");
        }
        let (t, r1, c1, r2, c2) = self.block(h)?;
        if n.starts_with("insertrow") {
            let count = int_at(m, a, 0, "numrows")?.unwrap_or((r2 - r1) as i32 + 1).clamp(1, 32_767);
            let below = n == "insertrowsbelow";
            let at = if below { r2 + 1 } else { r1 };
            let place = st.row_span(t, at).s;
            let near = if below { r2 } else { r1 };
            for _ in 0..count {
                st.on_cells(t, (near, 0), (near, 0), place, |ed| ed.insert_row(below));
            }
            st.put(h, Span { s: st.row_span(t, at).s, e: st.row_span(t, at + count as usize - 1).e });
            return Ok(Value::Empty);
        }
        if n == "splittable" {
            return fail("Macros in Voffice cannot split a table yet");
        }
        let right = n == "insertcolumnsright";
        let g = st.table_span(t);
        for _ in c1..=c2 {
            self.wide(t, g, |ed| {
                ed.go_cell(t, 0, if right { c2 } else { c1 });
                ed.insert_col(right);
            });
        }
        if let Some(g) = st.cell_span(t, 0, if right { c2 + 1 } else { c1 }) {
            st.put(h, g);
        }
        Ok(Value::Empty)
    }

    /// Makes a table of paragraphs.
    pub fn to_table(&self, m: &mut Machine, h: &Rc<Held>, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        let sep = match plain_at(m, a, 0, "separator")? {
            Some(Value::Text(t)) => t.to_string(),
            Some(v) => match v.to_i32()? {
                0 => "\r".into(),
                2 => ",".into(),
                _ => "\t".into(),
            },
            None => "\t".into(),
        };
        if self.in_table(g) {
            return fail("The range is a table");
        }
        let units: Vec<_> = st.with(|m| m.touched(st.inside(g)).to_vec());
        let (Some(x), Some(y)) = (units.first(), units.last()) else { return missing() };
        let (lo, hi) = (x.addr.para, y.addr.para + 1);
        let texts: Vec<String> = st.ed.borrow().doc.paras[lo..hi].iter().map(Para::text).collect();
        let cols = int_at(m, a, 2, "numcolumns")?;
        let mut rows: Vec<Vec<String>> = if sep == "\r" {
            texts.chunks(cols.unwrap_or(1).max(1) as usize).map(<[String]>::to_vec).collect()
        } else {
            texts.iter().map(|t| t.split(sep.as_str()).map(|s| s.trim().to_string()).collect()).collect()
        };
        let n = rows.iter().map(Vec::len).max().unwrap_or(1).max(cols.unwrap_or(1).max(1) as usize);
        rows.iter_mut().for_each(|r| r.resize(n, String::new()));
        let area = Span { s: x.at, e: y.at + y.len };
        let before = st.total();
        {
            let mut ed = st.ed.borrow_mut();
            let mut new = vec![Para { table: Some(Table::new(rows, false, None)), ..Para::default() }];
            if hi == ed.doc.paras.len() || ed.doc.paras[hi].table.is_some() {
                new.push(Para::default());
            }
            let sel = (ed.anchor, ed.head);
            ed.replace(lo, hi - lo, new, sel, Kind::Other);
        }
        st.afresh(area, before);
        Ok(self.give(What::Table(st.held(st.table_span(lo)))))
    }

    // ---------------------------------------------------------------- sections and pages

    pub fn section(&self, m: &mut Machine, i: usize, n: &str, a: &Args) -> Res<Value> {
        let ends = self.st.section_ends();
        let Some(e) = ends.get(i).copied() else { return missing() };
        let g = Span { s: i.checked_sub(1).map_or(0, |k| ends[k]), e };
        Ok(match n {
            "range" => self.over(g),
            "index" => Value::Long(i as i32 + 1),
            "pagesetup" => self.give(What::Page(Some(i))),
            "headers" | "footers" => {
                let l = self.give(What::Heads(i, n == "footers"));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "borders" => self.give(What::Quiet("Object")),
            "protectedforforms" => Value::Bool(false),
            _ => return fault(438),
        })
    }

    pub fn page(&self, s: Option<usize>, n: &str) -> Res<Value> {
        let p = self.st.page(s);
        let ed = self.st.ed.borrow();
        let first = match s.and_then(|s| s.checked_sub(1)).and_then(|k| ed.doc.sections.get(k)).and_then(|s| s.heads.as_deref()) {
            Some(h) => h.first_page,
            None => ed.doc.first_page,
        };
        Ok(match n {
            "topmargin" => Value::Single(p.top),
            "bottommargin" => Value::Single(p.bottom),
            "leftmargin" => Value::Single(p.left),
            "rightmargin" => Value::Single(p.right),
            "pagewidth" => Value::Single(p.w),
            "pageheight" => Value::Single(p.h),
            "headerdistance" => Value::Single(p.head_at),
            "footerdistance" => Value::Single(p.foot_at),
            "orientation" => Value::Long(i32::from(p.w > p.h)),
            "differentfirstpageheaderfooter" => yes(first),
            "oddandevenpagesheaderfooter" => yes(ed.doc.even_odd),
            "textcolumns" => self.give(What::Columns(s)),
            "papersize" => Value::Long(PAPERS.iter().find(|x| (x.1 - p.w.min(p.h)).abs() < 2.0 && (x.2 - p.w.max(p.h)).abs() < 2.0).map_or(41, |x| x.0)),
            "linenumbering" => self.give(What::Quiet("LineNumbering")),
            "gutter" => Value::Single(0.0),
            "sectionstart" => self.kept(n).unwrap_or(Value::Long(2)),
            "verticalalignment" | "mirrormargins" | "twopagesonone" | "gutterpos" | "suppressendnotes" | "firstpagetray" | "otherpagestray" | "sectiondirection" | "layoutmode" | "bookfoldprinting" => self.kept(n).unwrap_or(Value::Long(0)),
            "toggleportrait" => {
                drop(ed);
                self.set_page(s, "orientation", Value::Long(i32::from(p.w <= p.h)))?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    pub fn set_page(&self, s: Option<usize>, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let mut p = st.page(s);
        let on = matches!(v, Value::Bool(true)) || !v.is_object() && v.to_i32().is_ok_and(|x| x != 0);
        let length = |v: &Value| -> Res<f32> {
            let x = v.to_f64()?;
            if (0.0..=1584.0).contains(&x) { Ok(((x * 20.0).round() / 20.0) as f32) } else { fail("The length is from 0 to 1584 points") }
        };
        match n {
            "topmargin" => p.top = length(&v)?,
            "bottommargin" => p.bottom = length(&v)?,
            "leftmargin" => p.left = length(&v)?,
            "rightmargin" => p.right = length(&v)?,
            "pagewidth" => p.w = length(&v)?.max(7.2),
            "pageheight" => p.h = length(&v)?.max(7.2),
            "headerdistance" => p.head_at = length(&v)?,
            "footerdistance" => p.foot_at = length(&v)?,
            "orientation" => {
                if on != (p.w > p.h) {
                    // The margins turn with the paper, as in Word.
                    (p.w, p.h) = (p.h, p.w);
                    (p.top, p.right, p.bottom, p.left) = if on { (p.left, p.top, p.right, p.bottom) } else { (p.right, p.bottom, p.left, p.top) };
                }
            }
            "papersize" => {
                let k = v.to_i32()?;
                let Some(x) = PAPERS.iter().find(|x| x.0 == k) else { return fail("Voffice does not know this paper size") };
                (p.w, p.h) = if p.w > p.h { (x.2, x.1) } else { (x.1, x.2) };
            }
            "columns" => p.cols = v.to_i32()?.clamp(1, 45),
            "differentfirstpageheaderfooter" => {
                st.ed.borrow_mut().set_rest(Kind::Other, |d| match s.and_then(|s| s.checked_sub(1)).and_then(|k| d.sections.get_mut(k)).and_then(|s| s.heads.as_mut()) {
                    Some(h) => Arc::make_mut(h).first_page = on,
                    None => d.first_page = on,
                });
                return Ok(());
            }
            "oddandevenpagesheaderfooter" => {
                st.ed.borrow_mut().set_rest(Kind::Other, |d| d.even_odd = on);
                return Ok(());
            }
            _ => {
                self.keep(n, v);
                return Ok(());
            }
        }
        let at = s.and_then(|i| i.checked_sub(1)).map_or(0, |k| st.section_ends().get(k).copied().unwrap_or(0));
        let pos = st.sides(Span::at(at)).0;
        let mut ed = st.ed.borrow_mut();
        let old = (ed.anchor, ed.head);
        ed.select(pos, pos);
        ed.set_page(p, s.is_none());
        (ed.anchor, ed.head) = old;
        Ok(())
    }

    // ---------------------------------------------------------------- headers, footers and notes

    pub fn has_head(&self, s: usize, footer: bool, kind: i32) -> bool {
        self.head_shows(s, kind) && !self.side_text(Side::Head(s, footer, kind)).is_empty()
    }

    /// Whether pages of this kind have a header of their own.
    fn head_shows(&self, s: usize, kind: i32) -> bool {
        let ed = self.st.ed.borrow();
        match kind {
            2 => s.checked_sub(1).and_then(|k| ed.doc.sections.get(k)).and_then(|s| s.heads.as_deref()).map_or(ed.doc.first_page, |h| h.first_page),
            3 => ed.doc.even_odd,
            _ => true,
        }
    }

    pub fn head(&self, s: usize, footer: bool, kind: i32, n: &str) -> Res<Value> {
        Ok(match n {
            "range" => self.give(What::Text(Side::Head(s, footer, kind))),
            "exists" => Value::Bool(self.head_shows(s, kind)),
            "index" => Value::Long(kind),
            "isheader" => Value::Bool(!footer),
            "linktoprevious" => Value::Bool(s > 0 && self.st.ed.borrow().doc.sections.get(s - 1).is_some_and(|p| p.heads.is_none() && p.header.is_empty() && p.footer.is_empty())),
            "pagenumbers" => return fail("Macros in Voffice add page numbers with Fields.Add"),
            "shapes" => return fail("Macros in Voffice cannot change the shapes of a header yet"),
            _ => return fault(438),
        })
    }

    pub fn side_text(&self, s: Side) -> String {
        let ed = self.st.ed.borrow();
        match s {
            // Without a tab the text of a header is in the centre here; Word puts it there with a tab before it.
            Side::Head(s, f, k) => hf::text_of(&ed.doc, f, [hf::DEFAULT, hf::DEFAULT, hf::FIRST, hf::EVEN][k.clamp(0, 3) as usize], s).to_string(),
            Side::Note(e, i) => (if e { &ed.doc.endnotes } else { &ed.doc.footnotes }).get(i).cloned().unwrap_or_default(),
            Side::Notes(e) => (if e { &ed.doc.endnotes } else { &ed.doc.footnotes }).join("\n"),
            Side::Comment(i) => ed.doc.comments.get(i).map(|c| c.text.clone()).unwrap_or_default(),
        }
    }

    /// Puts a text into a header, a note or a comment.
    pub fn put_side(&self, s: Side, t: &str) -> Res<()> {
        let t = t.replace("\r\n", "\n").replace(['\r', '\u{b}'], "\n");
        let t = t.strip_suffix('\n').unwrap_or(&t).to_string();
        let mut ed = self.st.ed.borrow_mut();
        match s {
            Side::Head(s, f, k) => {
                let f = usize::from(f);
                ed.set_rest(Kind::Other, |d| {
                    if let Some(own) = s.checked_sub(1) {
                        while d.sections.len() <= own {
                            d.sections.push(Default::default());
                        }
                        let p = &mut d.sections[own];
                        match k {
                            2 => Arc::make_mut(p.heads.get_or_insert_with(Default::default)).first[f] = t,
                            3 => Arc::make_mut(p.heads.get_or_insert_with(Default::default)).even[f] = t,
                            _ => *[&mut p.header, &mut p.footer][f] = t,
                        }
                        return;
                    }
                    let of = match k {
                        2 => [&mut d.first_header, &mut d.first_footer],
                        3 => [&mut d.even_header, &mut d.even_footer],
                        _ => [&mut d.header, &mut d.footer],
                    };
                    for (i, h) in of.into_iter().enumerate() {
                        if i == f {
                            *h = t.clone();
                        }
                    }
                });
            }
            Side::Note(e, i) => ed.set_note(e, i + 1, &t),
            Side::Comment(i) => ed.set_rest(Kind::Other, |d| {
                if let Some(c) = d.comments.get_mut(i) {
                    c.text = t;
                }
            }),
            Side::Notes(_) => return fail("A macro changes the notes one by one"),
        }
        Ok(())
    }

    pub fn side(&self, m: &mut Machine, s: Side, n: &str, a: &Args) -> Res<Value> {
        let t = self.side_text(s);
        let end = if t.is_empty() || !matches!(s, Side::Head(..)) { "" } else { "\r" };
        Ok(match n {
            "" | "text" => Value::text(format!("{}{end}", t.replace('\n', "\r"))),
            "insertbefore" => {
                let x = text_at(m, a, 0, "text")?.unwrap_or_default();
                self.put_side(s, &format!("{x}{t}"))?;
                Value::Empty
            }
            "insertafter" | "typetext" => {
                let x = text_at(m, a, 0, "text")?.unwrap_or_default();
                self.put_side(s, &format!("{t}{x}"))?;
                Value::Empty
            }
            "delete" => {
                self.put_side(s, "")?;
                Value::Empty
            }
            "find" => self.give(What::TextFind(s)),
            "storytype" => Value::Long(match s {
                Side::Head(_, f, k) => [[7, 9], [10, 11], [6, 8]][(k.clamp(1, 3) - 1) as usize][usize::from(f)],
                Side::Note(e, _) | Side::Notes(e) => 2 + i32::from(e),
                Side::Comment(_) => 4,
            }),
            "nextstoryrange" => match s {
                Side::Head(i, f, k) => {
                    let count = self.st.section_ends().len();
                    let own = |s: usize| self.st.ed.borrow().doc.sections.get(s - 1).is_some_and(|p| p.heads.is_some() || ![&p.header, &p.footer][usize::from(f)].is_empty());
                    match (i + 1..count).find(|s| own(*s) && self.has_head(*s, f, k)) {
                        Some(s) => self.give(What::Text(Side::Head(s, f, k))),
                        None => Value::Nothing,
                    }
                }
                _ => Value::Nothing,
            },
            "duplicate" | "range" => self.give(What::Text(s)),
            "start" => Value::Long(0),
            "end" | "storylength" => Value::Long(t.encode_utf16().count() as i32 + 1),
            "fields" => self.give(What::Text(s)),
            // Fields.Add of a header: the number of the page and the count of pages.
            "add" => {
                let kind = int_at(m, a, 1, "type")?.unwrap_or(-1);
                let words = text_at(m, a, 2, "text")?.unwrap_or_default().to_uppercase();
                let f = match (kind, words.split_whitespace().next()) {
                    (33, _) | (-1, Some("PAGE")) => crate::doc::notes::PAGE,
                    (26, _) | (-1, Some("NUMPAGES")) => crate::doc::notes::PAGES,
                    _ => return fail("Macros in Voffice can add only page numbers to a header"),
                };
                self.put_side(s, &format!("{t}{f}"))?;
                Value::Empty
            }
            "update" | "select" | "collapse" => Value::Empty,
            _ => return fail(format!("Macros in Voffice cannot use \"{n}\" of a header, a note or a comment yet")),
        })
    }

    pub fn side_find(&self, m: &mut Machine, s: Side, n: &str, a: &Args) -> Res<Value> {
        let f = self.st.side_finder(s);
        match n {
            "replacement" => return Ok(self.give(What::TextWith(s))),
            "execute" => {}
            _ => return self.finder_value(&f, n),
        }
        let all = self.settings(m, &f, a)?;
        let k = f.borrow().clone();
        let one = |t: &str| -> Res<(String, bool)> {
            let mut l = swaps(&k, t)?;
            if all == 1 {
                l.truncate(1);
            }
            Ok((swapped(t, &l), !l.is_empty()))
        };
        let mut found = false;
        let sides: Vec<Side> = match s {
            Side::Notes(e) => (0..{
                let ed = self.st.ed.borrow();
                if e { ed.doc.endnotes.len() } else { ed.doc.footnotes.len() }
            })
                .map(|i| Side::Note(e, i))
                .collect(),
            s => vec![s],
        };
        for s in sides {
            let old = self.side_text(s);
            let (new, hit) = one(&old)?;
            found |= hit;
            if !hit || all == 0 || new == old {
                continue;
            }
            // The paragraphs that the file has for the header take the same change, so that their look stays.
            let mut body = None;
            if let Side::Head(sec, footer, kind) = s {
                let ed = self.st.ed.borrow();
                let kind = [hf::DEFAULT, hf::DEFAULT, hf::FIRST, hf::EVEN][kind.clamp(0, 3) as usize];
                if let Some(b) = hf::body_of(&ed.doc, footer, kind, sec) {
                    let i = ed.doc.hf_bodies.iter().position(|x| std::ptr::eq(x, b));
                    let mut b = b.clone();
                    for p in b.paras.iter_mut().filter(|p| !p.is_block()) {
                        let t = p.text();
                        let mut l = swaps(&k, &t)?;
                        if all == 1 {
                            l.truncate(1);
                        }
                        for (x, y, with) in l.into_iter().rev() {
                            let (a, rest) = split_runs(&p.runs, x);
                            let (hit, c) = split_runs(&rest, y - x);
                            let look = hit.first().cloned().unwrap_or_default();
                            p.runs = crate::doc::runs::norm(a.into_iter().chain([crate::doc::Run { text: with, ..look }]).chain(c).collect());
                        }
                    }
                    b.text = new.clone();
                    body = i.map(|i| (i, b));
                }
            }
            if let Some((i, b)) = body {
                self.st.ed.borrow_mut().set_rest(Kind::Other, |d| {
                    // Another section can still show the old text.
                    if i < d.hf_bodies.len() {
                        d.hf_bodies.push(b);
                    }
                });
            }
            self.put_side(s, &new)?;
        }
        f.borrow_mut().found = found;
        Ok(Value::Bool(found))
    }
}

/// Word's paper sizes: the number, the width and the height in points.
const PAPERS: [(i32, f32, f32); 9] = [(2, 612.0, 792.0), (4, 612.0, 1008.0), (5, 522.0, 756.0), (6, 841.9, 1190.55), (7, 595.3, 841.9), (9, 419.55, 595.3), (11, 498.9, 708.65), (12, 362.85, 515.9), (23, 792.0, 1224.0)];
