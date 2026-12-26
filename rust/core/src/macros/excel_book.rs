//! The members of the application, the workbook, its sheets and names for a macro.

use super::excel::*;
use super::excel_look::to_long;
use super::run::{no_files, Args, Machine};
use super::syntax::{low, ProcKind, Type};
use super::value::*;
use crate::edit::sheet::{Paste, Range};
use crate::sheet_grid::{COLS, ROWS};
use crate::Sheet;

impl Item {
    /// The members of the application, which are also names without an object before them.
    pub fn app(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let active = st.active();
        Ok(match n {
            "" | "name" => Value::text("Microsoft Excel"),
            "activesheet" => self.give(What::Sheet(active)),
            "activeworkbook" | "thisworkbook" => self.give(What::Book),
            "activecell" => {
                let at = st.ed.borrow().0.active;
                self.cells(Cells::one(active, Range::cell(at.0, at.1)))
            }
            "selection" => self.cells(st.selection()),
            "sheets" | "worksheets" => self.list(m, What::Sheets, a)?,
            "workbooks" => self.list(m, What::Books, a)?,
            "names" => self.list(m, What::Names(None), a)?,
            "charts" => self.list(m, What::Shapes(active, "Charts"), a)?,
            "range" => self.cells(range(st, m, active, a)?),
            "cells" => self.cells(cell_at(m, &Cells::all(active), a)?),
            "rows" | "columns" => self.cells(lines(m, &Cells::all(active), a, n == "rows")?),
            "worksheetfunction" => self.give(What::Function),
            "activewindow" | "windows" => self.give(What::Window),
            "union" | "intersect" => self.together(a, n == "union")?,
            "evaluate" => {
                let t = m.plain(a.need(0, "name")?.clone())?.to_text()?;
                self.evaluate(active, &t)?
            }
            "run" => {
                let name = m.plain(a.need(0, "macro")?.clone())?.to_text()?;
                let name = low(name.rsplit('!').next().unwrap_or(&name));
                let (module, name) = name.rsplit_once('.').map_or((None, &*name), |(x, n)| (x.rsplit('.').next(), n));
                let kinds = [ProcKind::Sub, ProcKind::Function];
                let of = |u: &usize| module.is_none_or(|x| m.units[*u].name.eq_ignore_ascii_case(x));
                match (0..m.units.len()).filter(of).find_map(|u| m.find(u, name, &kinds).map(|p| (u, p))) {
                    Some((u, p)) => m.call_in(u, p, a.items.get(1..).unwrap_or(&[]).to_vec())?,
                    None => return fail(format!("There is no macro with the name \"{name}\"")),
                }
            }
            "goto" => {
                let c = match a.need(0, "reference")? {
                    v @ Value::Object(_) => need_cells(v)?,
                    v => {
                        let t = m.plain(v.clone())?.to_text()?;
                        let r1c1 = crate::spreadsheetml::r1c1_to_a1(&format!("={}", &*t), 0, 0);
                        st.parse(active, &t).or_else(|e| r1c1.map_or(Err(e), |t| st.parse(active, &t)))?
                    }
                };
                self.range(m, &c, "goto", &Args::default())?
            }
            "inputbox" => {
                let kind = int_at(m, a, 7, "type")?.unwrap_or(2);
                let words = text_at(m, a, 0, "prompt")?.unwrap_or_default();
                let title = text_at(m, a, 1, "title")?.unwrap_or_default();
                let now = match a.at(2, "default") {
                    Some(v) => match cells_of(v) {
                        Some(c) => c.address(true, true),
                        None => m.plain(v.clone())?.to_text()?.to_string(),
                    },
                    None => String::new(),
                };
                let start = std::time::Instant::now();
                let t = m.screen.ask(&words, &title, &now);
                m.waited += start.elapsed();
                let Some(t) = t else { return Ok(Value::Bool(false)) };
                if kind & 8 != 0 {
                    return Ok(self.cells(st.parse(active, &t)?));
                }
                match number_of(&t) {
                    Some(x) if kind & 1 != 0 => Value::Double(x),
                    None if kind & 3 == 1 => return fail("The answer is no number"),
                    _ if kind & 6 == 4 => Value::Bool(Value::text(t).to_bool()?),
                    _ => Value::text(t),
                }
            }
            "calculate" | "calculatefull" | "calculatefullrebuild" => {
                st.changed.set(true);
                Value::Empty
            }
            "volatile" => {
                st.volatile.set(a.at(0, "volatile").is_none_or(|v| v.to_bool().unwrap_or(true)));
                Value::Empty
            }
            "wait" => Value::Bool(true),
            "version" => Value::text("16.0"),
            "build" | "calculationstate" => Value::Long(0),
            "operatingsystem" => Value::text("Voffice"),
            // The name of the person stays private.
            "username" | "organizationname" => self.kept(n).unwrap_or_else(|| Value::text("")),
            "path" | "defaultfilepath" | "startuppath" | "templatespath" | "librarypath" | "userlibrarypath" | "networktemplatespath" | "altstartuppath" | "international" => Value::text(""),
            "pathseparator" => Value::text("/"),
            "decimalseparator" => Value::text("."),
            "thousandsseparator" => Value::text(","),
            "displayalerts" => Value::Bool(st.alerts.get()),
            "screenupdating" | "enableevents" | "displaystatusbar" | "displayformulabar" | "visible" | "interactive" | "ready" => self.kept(n).unwrap_or(Value::Bool(true)),
            "calculation" => self.kept(n).unwrap_or(Value::Long(-4105)),
            "referencestyle" => self.kept(n).unwrap_or(Value::Long(1)),
            "statusbar" | "cutcopymode" => self.kept(n).unwrap_or(Value::Bool(false)),
            "caller" => match st.caller.get() {
                Some((s, r, c)) => self.cells(Cells::one(s, Range::cell(r, c))),
                None => return fail("No cell started this macro"),
            },
            "activechart" => Value::Nothing,
            "convertformula" => {
                let f = text_at(m, a, 0, "formula")?.unwrap_or_default();
                let from = int_at(m, a, 1, "fromreferencestyle")?.unwrap_or(1);
                let to = int_at(m, a, 2, "toreferencestyle")?.unwrap_or(from);
                let at = st.ed.borrow().0.active;
                Value::text(match (from, to) {
                    (1, -4150) => super::excel_range::to_r1c1(&f, at.0, at.1),
                    (-4150, 1) => crate::spreadsheetml::r1c1_to_a1(&f, at.0, at.1).unwrap_or(f),
                    _ => f,
                })
            }
            "onkey" | "ontime" | "sendkeys" | "undo" | "onundo" | "onrepeat" | "quit" => return fail(format!("\"Application.{n}\" does not work in Voffice")),
            "getopenfilename" | "getsaveasfilename" | "filedialog" | "dialogs" => return no_files(&format!("Application.{n}")),
            "commandbars" => self.give(What::Quiet("CommandBars")),
            "parent" => self.give(What::App),
            _ => match self.kept(n) {
                Some(v) => v,
                // Application.Sum: like WorksheetFunction, but an error comes back as a value.
                None if crate::funcs::known(&n.replace('_', ".").to_uppercase()) => self.function(m, n, a, false)?,
                None => return fault_with(438, format!("Voffice does not know \"Application.{n}\"")),
            },
        })
    }

    /// Union and Intersect.
    fn together(&self, a: &Args, union: bool) -> Res<Value> {
        let mut l: Vec<Cells> = Vec::new();
        for v in a.items.iter().filter(|v| !matches!(v, Value::Missing)) {
            l.push(cells_of(v).ok_or(Fault { number: 5, text: error_text(5).into() })?);
        }
        let Some(first) = l.first().cloned() else { return fault(449) };
        if union {
            if l.iter().any(|c| c.sheet != first.sheet) {
                return fail("The ranges are on different sheets");
            }
            // A loop that adds cell after cell gets a block early.
            return Ok(self.cells(first.with(tidy(l.iter().flat_map(|c| c.areas.iter().copied()).collect()))));
        }
        let mut areas = first.areas.to_vec();
        for c in &l[1..] {
            if c.sheet != first.sheet {
                return Ok(Value::Nothing);
            }
            areas = areas.iter().flat_map(|x| c.areas.iter().filter_map(|y| cross(*x, *y))).collect();
        }
        Ok(if areas.is_empty() { Value::Nothing } else { self.cells(first.with(tidy(areas))) })
    }

    /// A function of the sheet, with cells or values.
    pub fn function(&self, m: &mut Machine, n: &str, a: &Args, strict: bool) -> Res<Value> {
        let name = n.replace('_', ".").to_uppercase();
        let array = |i: usize| matches!(a.items.get(i), Some(Value::Array(_)));
        if name == "TRANSPOSE" || name == "INDEX" && a.items.len() < 3 && array(0) {
            return transposed(m, a, name == "TRANSPOSE");
        }
        if !crate::funcs::known(&name) {
            return fault_with(438, format!("Voffice does not know the function {name}"));
        }
        let id = self.st.active();
        let mut l = Vec::new();
        for v in &a.items {
            l.push(match cells_of(v) {
                Some(c) => {
                    let name = self.st.prefix(c.sheet)?;
                    let t: Vec<String> = c.areas.iter().map(|g| format!("{name}{}", g.name())).collect();
                    if t.len() == 1 { t.concat() } else { format!("({})", t.join(",")) }
                }
                None => {
                    let v = m.plain(v.clone())?;
                    literal(m, &v)?
                }
            });
        }
        // The formula stands where no cell is that it could read itself.
        match self.st.calc(id, &format!("={name}({})", l.join(",")), ROWS - 1, COLS - 1)? {
            crate::Value::Error(e) if strict => fail(format!("The function {name} gives the error {e}")),
            v => Ok(result(v)),
        }
    }

    pub fn books(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        match n {
            "count" => Ok(Value::Long(1)),
            "" | "item" => match which(m, a.need(0, "index")?)? {
                Which::Number(1) => Ok(self.give(What::Book)),
                Which::Name(t) if t.eq_ignore_ascii_case(&self.st.name) || self.st.name.rsplit_once('.').is_some_and(|x| x.0.eq_ignore_ascii_case(&t)) => Ok(self.give(What::Book)),
                _ => fault(9),
            },
            "open" | "add" | "opentext" | "openxml" => no_files(&format!("Workbooks.{n}")),
            _ => fault(438),
        }
    }

    pub fn book(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        Ok(match n {
            "" | "name" | "fullname" => Value::text(&*st.name),
            "path" => Value::text(""),
            "sheets" | "worksheets" | "names" | "activesheet" | "charts" | "windows" => self.app(m, n, a)?,
            "activate" | "refreshall" | "unprotect" | "protect" => Value::Empty,
            "save" => {
                st.save.set(true);
                Value::Empty
            }
            "saved" => Value::Bool(st.save.get()),
            "close" | "saveas" | "savecopyas" | "exportasfixedformat" | "sendmail" | "printout" | "followhyperlink" => return no_files(&format!("Workbook.{n}")),
            "codename" => Value::text(&*st.module),
            "hasvbproject" => Value::Bool(true),
            "readonly" | "protectstructure" | "protectwindows" | "date1904" => Value::Bool(false),
            "fileformat" => Value::Long(52),
            "colors" => {
                let l = st.colors.borrow();
                match int_at(m, a, 0, "index")? {
                    Some(i) => return usize::try_from(i64::from(i) - 1).ok().and_then(|i| l.get(i)).map_or_else(|| fault(9), |c| Ok(Value::Long(to_long(*c)))),
                    None => Value::array(Array::list(Type::Variant, 1, l.iter().map(|c| Value::Long(to_long(*c))).collect())),
                }
            }
            "resetcolors" => {
                st.colors.replace(crate::xls_look::PALETTE[8..].to_vec());
                Value::Empty
            }
            "parent" => self.give(What::App),
            _ => match self.kept(n) {
                Some(v) => v,
                None => match self.own_member(m, &st.module, n, a) {
                    Some(v) => v?,
                    None => return fault_with(438, format!("Voffice does not know \"Workbook.{n}\"")),
                },
            },
        })
    }

    /// A public procedure of the module that belongs to the workbook or to a sheet.
    fn own_member(&self, m: &mut Machine, module: &str, n: &str, a: &Args) -> Option<Res<Value>> {
        let u = m.units.iter().position(|u| !module.is_empty() && u.name.eq_ignore_ascii_case(module))?;
        let p = m.find(u, n, &[ProcKind::Sub, ProcKind::Function, ProcKind::Get])?;
        Some(m.call_in(u, p, a.items.clone()))
    }

    /// Where Before and After say.
    fn place(&self, a: &Args) -> Res<Option<usize>> {
        Ok(match (a.at(0, "before").and_then(sheet_of), a.at(1, "after").and_then(sheet_of)) {
            (Some(b), _) => Some(self.st.index(b)?),
            (_, Some(b)) => Some(self.st.index(b)? + 1),
            _ => None,
        })
    }

    fn new_id(&self, at: usize) -> u32 {
        let id = self.st.next.get();
        self.st.next.set(id + 1);
        self.st.ids.borrow_mut().insert(at, id);
        self.st.changed.set(true);
        id
    }

    pub fn sheets(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        match n {
            "count" => Ok(Value::Long(st.ids.borrow().len() as i32)),
            "" | "item" => {
                let v = a.need(0, "index")?;
                if let Value::Array(_) = v {
                    return fail("Voffice cannot select many sheets");
                }
                let id = match which(m, v)? {
                    Which::Number(i) => usize::try_from(i64::from(i) - 1).ok().and_then(|i| st.ids.borrow().get(i).copied()),
                    Which::Name(t) => st.sheet_named(&t),
                };
                id.map_or_else(|| fault(9), |id| Ok(self.give(What::Sheet(id))))
            }
            "add" => {
                let many = int_at(m, a, 2, "count")?.unwrap_or(1).clamp(1, 255);
                let at = self.place(a)?.unwrap_or(st.ed.borrow().0.wb.current);
                let mut id = 0;
                for _ in 0..many {
                    {
                        let mut ed = st.ed.borrow_mut();
                        let e = &mut ed.0;
                        e.wb.add_sheet();
                        let s = e.wb.book.sheets.remove(e.wb.current);
                        e.wb.book.sheets.insert(at, s);
                        e.wb.current = at;
                        (e.active, e.corner) = ((0, 0), (0, 0));
                    }
                    id = self.new_id(at);
                }
                Ok(self.give(What::Sheet(id)))
            }
            "select" => Ok(Value::Empty),
            "parent" => Ok(self.give(What::Book)),
            _ => fault_with(438, format!("Voffice does not know \"Sheets.{n}\"")),
        }
    }

    /// Goes to a sheet, and to its first cell when it was not open.
    pub fn open_sheet(&self, id: u32) -> Res<()> {
        let i = self.st.index(id)?;
        if self.st.sheet(id, |s| s.hidden)? {
            return fail("A hidden sheet cannot be selected");
        }
        let mut ed = self.st.ed.borrow_mut();
        if ed.0.wb.current != i {
            ed.0.wb.current = i;
            (ed.0.active, ed.0.corner) = ((0, 0), (0, 0));
        }
        Ok(())
    }

    pub fn sheet(&self, m: &mut Machine, id: u32, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let i = st.index(id)?;
        let get = |f: fn(&Sheet) -> Value| st.sheet(id, f);
        match n {
            "" => fault(438),
            "name" => get(|s| Value::text(&*s.name)),
            "codename" => get(|s| Value::text(&*s.code_name)),
            "index" => Ok(Value::Long(i as i32 + 1)),
            "type" => Ok(Value::Long(-4167)),
            "range" => Ok(self.cells(range(st, m, id, a)?)),
            "cells" => Ok(self.cells(cell_at(m, &Cells::all(id), a)?)),
            "rows" | "columns" => Ok(self.cells(lines(m, &Cells::all(id), a, n == "rows")?)),
            "usedrange" => Ok(self.cells(Cells::one(id, st.used(id)?))),
            "evaluate" => {
                let t = m.plain(a.need(0, "name")?.clone())?.to_text()?;
                self.evaluate(id, &t)
            }
            "activate" | "select" => {
                let old = st.active();
                self.open_sheet(id)?;
                if old != id {
                    self.fire(m, old, "deactivate", None)?;
                    self.fire(m, id, "activate", None)?;
                }
                Ok(Value::Empty)
            }
            "calculate" => {
                st.changed.set(true);
                Ok(Value::Empty)
            }
            "delete" => self.delete_sheet(m, id),
            "copy" | "move" => {
                // Without a place the sheet would go to a new workbook.
                let Some(to) = self.place(a)? else { return no_files(&format!("Worksheet.{n}")) };
                if n == "copy" {
                    {
                        let mut ed = st.ed.borrow_mut();
                        let wb = &mut ed.0.wb;
                        wb.duplicate_sheet(i);
                        let s = wb.book.sheets.remove(i + 1);
                        wb.book.sheets.insert(to, s);
                        wb.current = to;
                    }
                    self.new_id(to);
                } else {
                    let to = if to > i { to - 1 } else { to };
                    st.ed.borrow_mut().0.wb.move_sheet(i, to);
                    let mut ids = st.ids.borrow_mut();
                    ids.remove(i);
                    ids.insert(to, id);
                    st.changed.set(true);
                }
                Ok(Value::Empty)
            }
            "next" | "previous" => {
                let k = if n == "next" { Some(i + 1) } else { i.checked_sub(1) };
                let id = k.and_then(|k| st.ids.borrow().get(k).copied());
                Ok(id.map_or(Value::Nothing, |id| self.give(What::Sheet(id))))
            }
            "visible" => get(|s| Value::Long(if !s.hidden { -1 } else if s.very_hidden { 2 } else { 0 })),
            "protect" | "unprotect" => {
                st.change(id, |s| s.protected = n == "protect")?;
                Ok(Value::Empty)
            }
            "enablecalculation" | "displayautomaticpagebreaks" => Ok(self.kept(n).unwrap_or(Value::Bool(true))),
            "enableautofilter" | "enableoutlining" | "enablepivottable" | "displaypagebreaks" => Ok(self.kept(n).unwrap_or(Value::Bool(false))),
            "enableselection" => Ok(self.kept(n).unwrap_or(Value::Long(0))),
            "scrollarea" => Ok(self.kept(n).unwrap_or_else(|| Value::text(""))),
            "protectcontents" => get(|s| Value::Bool(s.protected)),
            "protectdrawingobjects" | "protectscenarios" | "protectionmode" => Ok(Value::Bool(false)),
            "standardwidth" => get(|s| Value::Double(s.usual_col.map_or(8.43, f64::from))),
            "standardheight" => get(|s| Value::Double(s.usual_row.map_or(15.0, f64::from))),
            "hpagebreaks" | "vpagebreaks" => self.list(m, What::Breaks(id, n == "hpagebreaks"), a),
            "resetallpagebreaks" => {
                self.set_breaks(id, true, Vec::new())?;
                self.set_breaks(id, false, Vec::new())?;
                Ok(Value::Empty)
            }
            "sort" => Ok(self.give(What::Sorter(id, false))),
            "tab" => Ok(self.give(What::Tab(id))),
            "autofiltermode" => get(|s| Value::Bool(s.filter.is_some())),
            "filtermode" => get(|s| Value::Bool(s.filter.as_ref().is_some_and(|f| !(f.cols.is_empty() && f.more.is_empty() && f.color_cols.is_empty())))),
            "showalldata" => {
                st.change(id, |s| {
                    if let Some(f) = &mut s.filter {
                        f.cols.clear();
                        f.more.clear();
                        f.color_cols.clear();
                    }
                })?;
                Ok(Value::Empty)
            }
            "autofilter" => {
                let on = st.sheet(id, |s| s.filter.is_some())?;
                Ok(if on { self.give(What::Quiet("AutoFilter")) } else { Value::Nothing })
            }
            "paste" => {
                let to = match a.at(0, "destination") {
                    Some(v) => need_cells(v)?,
                    None => st.selection(),
                };
                self.paste(&to, Paste::All)?;
                Ok(Value::Empty)
            }
            "names" => self.list(m, What::Names(Some(id)), a),
            "hyperlinks" => Ok(self.give(What::Links(id))),
            "shapes" | "chartobjects" | "pictures" | "buttons" | "drawingobjects" | "oleobjects" | "listobjects" | "pivottables" | "comments" => self.list(m, What::Shapes(id, "Shapes"), a),
            "pagesetup" => Ok(self.give(What::Page(id))),
            "parent" => Ok(self.give(What::Book)),
            "printout" | "printpreview" | "saveas" | "exportasfixedformat" => no_files(&format!("Worksheet.{n}")),
            _ => {
                if let Some(v) = self.kept(n) {
                    return Ok(v);
                }
                let name = st.sheet(id, |s| s.code_name.clone())?;
                if let Some(v) = self.own_member(m, &name, n, a) {
                    return v;
                }
                // Sheets("x").[a1]
                match st.parse(id, n) {
                    Ok(c) if a.is_empty() => Ok(self.cells(c)),
                    _ => fault_with(438, format!("Voffice does not know \"Worksheet.{n}\"")),
                }
            }
        }
    }

    fn delete_sheet(&self, m: &mut Machine, id: u32) -> Res<Value> {
        let st = &self.st;
        let i = st.index(id)?;
        let visible = st.ed.borrow().0.wb.book.sheets.iter().filter(|s| !s.hidden).count();
        if visible < 2 && !st.sheet(id, |s| s.hidden)? {
            return fail("A workbook needs one sheet in view");
        }
        if st.alerts.get() {
            let name = st.sheet(id, |s| s.name.clone())?;
            let start = std::time::Instant::now();
            let q = super::Message { text: format!("Delete the sheet \"{name}\"?"), title: String::new(), buttons: super::Buttons::OkCancel, sign: super::Sign::Warning, first: 0 };
            let yes = matches!(m.screen.message(&q), super::Answer::Ok | super::Answer::Yes);
            m.waited += start.elapsed();
            if !yes {
                return Ok(Value::Bool(false));
            }
        }
        st.ed.borrow_mut().0.wb.delete_sheet(i);
        st.ids.borrow_mut().remove(i);
        st.changed.set(true);
        Ok(Value::Bool(true))
    }

    pub fn set_sheet(&self, id: u32, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        match n {
            "name" => {
                let i = st.index(id)?;
                let t = v.to_text()?;
                st.changed.set(true);
                if !st.ed.borrow_mut().0.wb.rename_sheet(i, &t) {
                    return fail(format!("A sheet cannot have the name \"{}\"", &*t));
                }
            }
            "visible" => {
                let k = v.to_i32()?;
                let i = st.index(id)?;
                let others = st.ed.borrow().0.wb.book.sheets.iter().enumerate().filter(|(k, s)| *k != i && !s.hidden).count();
                if (k == 0 || k == 2) && others == 0 {
                    return fail("A workbook needs one sheet in view");
                }
                st.change(id, |s| (s.hidden, s.very_hidden) = (k == 0 || k == 2, k == 2))?;
                let mut ed = st.ed.borrow_mut();
                let e = &mut ed.0;
                if e.wb.book.sheets[e.wb.current].hidden {
                    e.wb.current = e.wb.book.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
                    (e.active, e.corner) = ((0, 0), (0, 0));
                }
            }
            "autofiltermode" => {
                if !v.to_bool()? {
                    st.change(id, |s| s.filter = None)?;
                }
            }
            "enablecalculation" | "enableautofilter" | "enableoutlining" | "enableselection" | "enablepivottable" | "displaypagebreaks" | "displayautomaticpagebreaks" | "scrollarea" | "standardwidth" | "transitionexpeval"
            | "transitionformentry" | "autoupdate" => self.keep(n, v),
            _ => return fault_with(438, format!("Voffice does not know \"Worksheet.{n}\"")),
        }
        Ok(())
    }

    // ------------------------------------------------------------ names, links, the window

    /// Gives a name to a formula, or takes it away.
    pub fn set_name(&self, of: Option<u32>, name: &str, to: Option<String>) -> Res<()> {
        let to = to.map(|t| t.trim_start_matches('=').to_string());
        let put = |l: &mut Vec<(String, String)>| {
            l.retain(|n| !n.0.eq_ignore_ascii_case(name));
            l.extend(to.map(|t| (name.to_string(), t)));
        };
        if let Some(id) = of {
            return self.st.change(id, |s| put(&mut s.own_names));
        }
        self.st.changed.set(true);
        let mut ed = self.st.ed.borrow_mut();
        let mut l = ed.0.wb.book.names().to_vec();
        put(&mut l);
        ed.0.wb.book.set_names(l);
        Ok(())
    }

    /// The names with the sheets that they belong to. The workbook has those of its sheets too.
    pub fn name_list(&self, of: Option<u32>) -> Res<Vec<(Option<u32>, String)>> {
        let st = &self.st;
        let own = |id: u32| st.sheet(id, |s| s.own_names.iter().map(|n| (Some(id), n.0.clone())).collect::<Vec<_>>());
        if let Some(id) = of {
            return own(id);
        }
        let mut l: Vec<(Option<u32>, String)> = st.ed.borrow().0.wb.book.names().iter().map(|n| (None, n.0.clone())).collect();
        let ids = st.ids.borrow().clone();
        for id in ids {
            l.extend(own(id)?);
        }
        Ok(l)
    }

    pub fn names(&self, m: &mut Machine, of: Option<u32>, n: &str, a: &Args) -> Res<Value> {
        let list = self.name_list(of)?;
        match n {
            "count" => Ok(Value::Long(list.len() as i32)),
            "" | "item" => {
                let hit = match which(m, a.need(0, "index")?)? {
                    Which::Number(i) => usize::try_from(i64::from(i) - 1).ok().and_then(|i| list.get(i)),
                    Which::Name(t) => {
                        let (sheet, t) = self.name_place(&t);
                        list.iter().find(|n| n.1.eq_ignore_ascii_case(&t) && (sheet.is_none() || n.0 == sheet))
                    }
                };
                hit.map_or_else(|| fail("There is no such name"), |n| Ok(self.give(What::Name(n.0, n.1.clone()))))
            }
            "add" => {
                let name = text_at(m, a, 0, "name")?.unwrap_or_default();
                let to = match a.at(1, "refersto") {
                    Some(v) => match cells_of(v) {
                        Some(c) => self.full_address(&c)?,
                        None => m.plain(v.clone())?.to_text()?.to_string(),
                    },
                    None => {
                        let r = text_at(m, a, 9, "referstor1c1")?.unwrap_or_default();
                        crate::spreadsheetml::r1c1_to_a1(&r, 0, 0).unwrap_or(r)
                    }
                };
                let (sheet, name) = self.name_place(&name);
                self.add_name(sheet.or(of), &name, to)?;
                Ok(self.give(What::Name(sheet.or(of), name)))
            }
            "parent" => Ok(self.give(What::Book)),
            _ => fault(438),
        }
    }

    /// "Sheet1!Name" -> the sheet and the name.
    fn name_place(&self, t: &str) -> (Option<u32>, String) {
        match t.rsplit_once('!') {
            Some((s, n)) => (self.st.sheet_named(&s.trim_matches('\'').replace("''", "'")), n.to_string()),
            None => (None, t.to_string()),
        }
    }

    pub fn add_name(&self, of: Option<u32>, name: &str, to: String) -> Res<()> {
        let good = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?');
        let start = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '\\');
        if !start || !name.chars().all(good) || name.chars().count() > 255 || crate::refs::parse_ref(name).is_some() {
            return fail(format!("Cells cannot have the name \"{name}\""));
        }
        self.set_name(of, name, Some(to))
    }

    /// The address with the sheet before each area.
    pub fn full_address(&self, c: &Cells) -> Res<String> {
        let p = self.st.prefix(c.sheet)?;
        Ok(c.areas.iter().map(|g| format!("{p}{}", Cells::one(c.sheet, *g).address(true, true))).collect::<Vec<_>>().join(","))
    }

    pub fn name(&self, of: Option<u32>, name: &str, n: &str) -> Res<Value> {
        let find = |l: &[(String, String)]| l.iter().find(|x| x.0.eq_ignore_ascii_case(name)).map(|x| x.1.clone());
        let t = match of {
            Some(id) => self.st.sheet(id, |s| find(&s.own_names))?,
            None => find(self.st.ed.borrow().0.wb.book.names()),
        };
        let t = t.ok_or(Fault { number: 1004, text: "There is no such name".into() })?;
        match n {
            "" | "value" | "refersto" | "referstolocal" => Ok(Value::text(format!("={t}"))),
            "referstor1c1" | "referstor1c1local" => Ok(Value::text(super::excel_range::to_r1c1(&format!("={t}"), 0, 0))),
            "name" | "namelocal" => Ok(Value::text(match of {
                Some(id) => self.st.prefix(id)? + name,
                None => name.to_string(),
            })),
            "referstorange" => Ok(self.cells(self.st.parse(self.st.active(), &t)?)),
            "delete" => {
                self.set_name(of, name, None)?;
                Ok(Value::Empty)
            }
            "visible" => Ok(Value::Bool(true)),
            "parent" => Ok(self.give(of.map_or(What::Book, What::Sheet))),
            "comment" => Ok(Value::text("")),
            _ => fault(438),
        }
    }

    pub fn change_name(&self, of: Option<u32>, name: &str, n: &str, v: Value) -> Res<()> {
        let t = v.to_text()?.to_string();
        match n {
            "refersto" | "" | "value" | "referstolocal" => self.set_name(of, name, Some(t)),
            "referstor1c1" | "referstor1c1local" => self.set_name(of, name, Some(crate::spreadsheetml::r1c1_to_a1(&t, 0, 0).unwrap_or(t))),
            "name" => {
                let old = self.name(of, name, "")?.to_text()?.to_string();
                self.add_name(of, &t, old)?;
                if !t.eq_ignore_ascii_case(name) {
                    self.set_name(of, name, None)?;
                }
                Ok(())
            }
            "visible" | "comment" => Ok(()),
            _ => fault(438),
        }
    }

    pub fn links(&self, m: &mut Machine, id: u32, n: &str, a: &Args) -> Res<Value> {
        match n {
            "add" => {
                let c = need_cells(a.need(0, "anchor")?)?;
                self.st.guard(&c)?;
                let to = text_at(m, a, 1, "address")?.unwrap_or_default();
                let sub = text_at(m, a, 2, "subaddress")?.unwrap_or_default();
                let g = c.first();
                let target = if sub.is_empty() { to } else { format!("{to}#{sub}") };
                let shown = match text_at(m, a, 4, "texttodisplay")? {
                    Some(w) => w,
                    None => match self.st.value(id, g.r1, g.c1, true)? {
                        Value::Empty => target.trim_start_matches('#').to_string(),
                        v => v.to_text()?.to_string(),
                    },
                };
                let q = |t: &str| t.replace('"', "\"\"");
                self.st.put_raw(c.sheet, g.r1, g.c1, &format!("=HYPERLINK(\"{}\",\"{}\")", q(&target), q(&shown)), None)?;
                Ok(Value::Empty)
            }
            "count" => Ok(Value::Long(0)),
            "delete" => Ok(Value::Empty),
            _ => fault(438),
        }
    }

    pub fn window(&self, n: &str) -> Res<Value> {
        let st = &self.st;
        let sheet = |f: fn(&Sheet) -> Value| st.sheet(st.active(), f);
        let ice = st.sheet(st.active(), |s| (s.freeze_rows, s.freeze_cols))?;
        let split = if ice == (0, 0) { st.split.get() } else { ice };
        let or = |v: Value| Ok(self.kept(n).unwrap_or(v));
        match n {
            "freezepanes" => Ok(Value::Bool(ice != (0, 0))),
            "split" => Ok(Value::Bool(split != (0, 0))),
            "splitrow" => Ok(Value::Long(split.0 as i32)),
            "splitcolumn" => Ok(Value::Long(split.1 as i32)),
            "displaygridlines" => sheet(|s| Value::Bool(!s.hide_gridlines)),
            "displayzeros" => sheet(|s| Value::Bool(!s.hide_zeros)),
            "displayrighttoleft" => sheet(|s| Value::Bool(s.right_to_left)),
            "displayheadings" | "displayoutline" | "displayworkbooktabs" | "displayhorizontalscrollbar" | "displayverticalscrollbar" | "visible" | "enableresize" => or(Value::Bool(true)),
            "displayformulas" => or(Value::Bool(false)),
            "zoom" => or(Value::Long(100)),
            "scrollrow" | "scrollcolumn" | "view" | "windownumber" | "index" => or(Value::Long(1)),
            // The size of a window that nobody sees.
            "left" | "top" => or(Value::Double(0.0)),
            "width" | "usablewidth" => or(Value::Double(1200.0)),
            "height" | "usableheight" => or(Value::Double(700.0)),
            "windowstate" => or(Value::Long(-4137)),
            "splitvertical" | "splithorizontal" => or(Value::Double(0.0)),
            "caption" => or(Value::text(&*st.name)),
            "count" => Ok(Value::Long(1)),
            "selectedsheets" => Ok(self.give(What::Sheets)),
            "activesheet" => Ok(self.give(What::Sheet(st.active()))),
            "activecell" => {
                let at = st.ed.borrow().0.active;
                Ok(self.cells(Cells::one(st.active(), Range::cell(at.0, at.1))))
            }
            "selection" | "rangeselection" => Ok(self.cells(st.selection())),
            "visiblerange" => Ok(self.cells(Cells::one(st.active(), st.used(st.active())?))),
            "activate" | "activatenext" | "activateprevious" | "smallscroll" | "largescroll" | "scrollintoview" | "scrollworkbooktabs" => Ok(Value::Empty),
            "" | "item" | "activepane" | "panes" => Ok(self.give(What::Window)),
            "parent" => Ok(self.give(What::Book)),
            n => self.quiet(n),
        }
    }

    pub fn set_window(&self, m: &mut Machine, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let id = st.active();
        let ice = st.sheet(id, |s| (s.freeze_rows, s.freeze_cols))?;
        if n == "activecell" {
            let Some(c) = cells_of(&v) else { return Ok(()) };
            return self.range(m, &c, "activate", &Args::default()).map(|_| ());
        }
        let v = m.plain(v)?;
        match n {
            "freezepanes" => {
                let on = v.to_bool()?;
                let g = st.selection().first();
                let at = if !on { (0, 0) } else if ice != (0, 0) { ice } else if st.split.get() != (0, 0) { st.split.get() } else { (g.r1, g.c1) };
                st.change(id, |s| (s.freeze_rows, s.freeze_cols) = (at.0.min(100), at.1.min(50)))
            }
            "splitrow" | "splitcolumn" => {
                let k = v.to_i32()?.max(0) as u32;
                let with = |p: (u32, u32)| if n == "splitrow" { (k, p.1) } else { (p.0, k) };
                if ice != (0, 0) {
                    let at = with(ice);
                    return st.change(id, |s| (s.freeze_rows, s.freeze_cols) = (at.0.min(100), at.1.min(50)));
                }
                st.split.set(with(st.split.get()));
                Ok(())
            }
            "split" => {
                let at = st.ed.borrow().0.active;
                st.split.set(if v.to_bool()? { at } else { (0, 0) });
                if !v.to_bool()? {
                    st.change(id, |s| (s.freeze_rows, s.freeze_cols) = (0, 0))?;
                }
                Ok(())
            }
            "displaygridlines" => {
                let k = v.to_bool()?;
                st.change(id, |s| s.hide_gridlines = !k)
            }
            "displayzeros" => {
                let k = v.to_bool()?;
                st.change(id, |s| s.hide_zeros = !k)
            }
            "displayrighttoleft" => {
                let k = v.to_bool()?;
                st.change(id, |s| s.right_to_left = k)
            }
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }
}

/// A value as it stands in a formula.
fn literal(m: &mut Machine, v: &Value) -> Res<String> {
    Ok(match v {
        Value::Text(t) => format!("\"{}\"", t.replace('"', "\"\"")),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Error(n) => error_name(*n).into(),
        Value::Missing | Value::Empty | Value::Null => String::new(),
        Value::Array(l) => {
            let l = l.borrow();
            let (rows, cols) = match l.dims.as_slice() {
                [d] => (1, d.1 - d.0 + 1),
                [d, e] => (d.1 - d.0 + 1, e.1 - e.0 + 1),
                _ => return fault(13),
            };
            let mut out = Vec::new();
            for r in 0..rows {
                let mut row = Vec::new();
                for c in 0..cols {
                    let v = m.plain(l.items[(c * rows + r) as usize].clone())?;
                    row.push(match &v {
                        Value::Empty | Value::Missing | Value::Null => "\"\"".to_string(),
                        Value::Array(_) => return fault(13),
                        v => literal(m, v)?,
                    });
                }
                out.push(row.join(","));
            }
            format!("{{{}}}", out.join(";"))
        }
        v => format!("{}", v.to_f64()?),
    })
}

/// Rows as columns; a list becomes one column. `turn` false: a row of the array, for Index with one number.
fn transposed(m: &mut Machine, a: &Args, turn: bool) -> Res<Value> {
    let v = m.plain(a.need(0, "arg1")?.clone())?;
    let Value::Array(l) = &v else { return Ok(v) };
    let l = l.borrow();
    let size = |d: &(i32, i32)| (d.1 - d.0 + 1).max(0) as usize;
    let outside = || Fault { number: 1004, text: "The number is outside the list".into() };
    if !turn {
        let k = m.plain(a.need(1, "arg2")?.clone())?.to_i32()?;
        let k = usize::try_from(i64::from(k) - 1).map_err(|_| outside())?;
        return match l.dims.as_slice() {
            [_] => l.items.get(k).cloned().ok_or_else(outside),
            [d, e] if k < size(d) => Ok(Value::array(Array::list(Type::Variant, 1, (0..size(e)).map(|c| l.items[c * size(d) + k].clone()).collect()))),
            _ => Err(outside()),
        };
    }
    match l.dims.as_slice() {
        [d] => {
            let mut out = Array::new(Type::Variant, vec![(1, size(d) as i32), (1, 1)], || Value::Empty)?;
            out.items.clone_from_slice(&l.items);
            Ok(Value::array(out))
        }
        // One column gives a list.
        [_, e] if size(e) == 1 => Ok(Value::array(Array::list(Type::Variant, 1, l.items.clone()))),
        [d, e] => {
            let (rows, cols) = (size(d), size(e));
            let mut out = Array::new(Type::Variant, vec![(1, cols as i32), (1, rows as i32)], || Value::Empty)?;
            for r in 0..rows {
                for c in 0..cols {
                    out.items[r * cols + c] = l.items[c * rows + r].clone();
                }
            }
            Ok(Value::array(out))
        }
        _ => fault(13),
    }
}
