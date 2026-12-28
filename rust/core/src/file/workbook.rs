//! Workbooks: the sheets of a file in one core `Book`, which holds the cells and calculates the formulas.

use super::Problem;
use crate::{core_more, csv, legacy, office_logic, office_more, ods, refs, xlsx, Book, ChartSpec, Sheet};

#[derive(Clone)]
pub struct Workbook {
    pub book: Book,
    /// The sheet that the user looks at. A CSV save writes this one.
    pub current: usize,
    /// The fonts that the file carries, for the program that draws it.
    pub fonts: std::sync::Arc<Vec<crate::doc::DocFont>>,
    /// How the CSV file that it came from is written.
    pub form: Option<csv::Form>,
}

impl Workbook {
    /// Lets the formulas use the functions of the macros in the file (`macros::cells::Functions`). None takes them away: the
    /// cells show the values that the file has for them.
    pub fn use_functions(&mut self, f: Option<crate::macros::cells::Functions>) {
        let f = f.map(std::sync::Arc::new);
        for s in &mut self.book.sheets {
            s.functions = f.clone();
        }
        self.book.changed();
    }

    pub fn from_sheets(mut sheets: Vec<Sheet>) -> Workbook {
        if sheets.is_empty() {
            sheets.push(Sheet::new());
        }
        for (i, s) in sheets.iter_mut().enumerate().filter(|x| x.1.name.is_empty()) {
            s.name = format!("Sheet{}", i + 1);
        }
        let names = sheets[0].names.as_ref().clone();
        let current = sheets.iter().position(|s| s.active && !s.hidden).or_else(|| sheets.iter().position(|s| !s.hidden)).unwrap_or(0);
        let mut book = Book::new(false);
        for (i, s) in sheets.into_iter().enumerate() {
            book.put(i, s);
        }
        if !names.is_empty() {
            book.set_names(names);
        }
        Workbook { book, current, fonts: Default::default(), form: None }
    }

    pub fn read(bytes: &[u8], format: &str) -> Result<Workbook, Problem> {
        let (mut fonts, mut form) = Default::default();
        let sheets = match office_more::read_sheet_kind(format) {
            0 => {
                let (s, f) = csv::read_form(&office_logic::decode_text(bytes));
                form = Some(csv::Form { text: office_logic::text_form(bytes) & !24 | f.text, ..f });
                vec![s]
            }
            1 => {
                let b = super::word::odf_package(bytes)?;
                fonts = std::sync::Arc::new(crate::font_file::in_zip(&b));
                ods::read(&b).map_err(Problem::core)?.sheets
            }
            2 => legacy::read_xls(bytes).map_err(Problem::core)?,
            _ => xlsx::read(bytes).map_err(Problem::core)?.sheets,
        };
        let mut sheets = sheets;
        sheets.iter_mut().for_each(Sheet::keep_in_range);
        Ok(Workbook { fonts, form, ..Workbook::from_sheets(sheets) })
    }

    /// A new workbook from one of the core's templates ("blank", "budget", ...); the sample dates are near today.
    pub fn template(id: &str) -> Workbook {
        let t = office_more::template_sheet_on(id, office_more::Day::today());
        let mut s = Sheet::named(&t.name);
        for c in &t.cells {
            s.set(c.row.max(0) as u32, c.col.max(0) as u32, &c.value);
        }
        for f in &t.fmts {
            let (r, c) = (f.row.max(0) as u32, f.col.max(0) as u32);
            let mut k = s.fmt_of(r, c);
            k.bold = f.bold;
            k.fill = f.fill as u32;
            k.num = f.num as u8;
            s.set_fmt(r, c, k);
        }
        s.charts = t
            .charts
            .iter()
            .map(|c| ChartSpec { kind: c.chart_type as u8, r1: c.r1 as u32, c1: c.c1 as u32, r2: c.r2 as u32, c2: c.c2 as u32, header: c.header, title: c.title.clone(), ..Default::default() })
            .collect();
        Workbook::from_sheets(vec![s])
    }

    pub fn write(&mut self, name: &str) -> Result<Vec<u8>, Problem> {
        // The writers store the value of each formula, so a deep chain of formulas needs the big stack here too.
        let kind = office_more::write_sheet_kind(name);
        let mut form = self.form.unwrap_or_default();
        if office_logic::format_ext(name) == "tsv" {
            form.delim = '\t';
        }
        let current = self.current.min(self.book.sheets.len().saturating_sub(1));
        self.book.sheets.iter_mut().enumerate().for_each(|(i, s)| s.active = i == current);
        self.book
            .deep(|b| match kind {
                0 => Ok(office_logic::encode_text(&csv_text(b, current, &form), form.text & !24)),
                1 => ods::write(&xlsx::Workbook { sheets: b.sheets.clone() }),
                _ => xlsx::write(&xlsx::Workbook { sheets: b.sheets.clone() }),
            })
            .map_err(Problem::core)
    }

    pub fn names(&self) -> Vec<String> {
        self.book.sheets.iter().map(|s| s.name.clone()).collect()
    }

    pub fn sheet(&self) -> &Sheet {
        &self.book.sheets[self.current.min(self.book.sheets.len() - 1)]
    }

    /// The text that a cell shows: its value with its number format.
    pub fn shown(&self, i: usize, r: u32, c: u32) -> String {
        self.book.sheets.get(i).map(|s| s.shown_in(r, c, &self.book.sheets)).unwrap_or_default()
    }

    /// Adds an empty sheet after the current one and makes it the current one.
    pub fn add_sheet(&mut self) {
        let names = self.names();
        let mut n = names.len() + 1;
        while names.iter().any(|x| x.eq_ignore_ascii_case(&format!("Sheet{n}"))) {
            n += 1;
        }
        let mut s = Sheet::named(&format!("Sheet{n}"));
        s.names = self.book.sheets[0].names.clone();
        s.usual_look = self.book.sheets[0].usual_look;
        s.linked = self.book.sheets[0].linked.clone();
        s.rules = self.book.sheets[0].rules.clone();
        let at = (self.current + 1).min(names.len());
        self.book.sheets.insert(at, s);
        self.current = at;
        self.book.changed();
    }

    pub fn duplicate_sheet(&mut self, i: usize) {
        let names = self.names();
        let Some(s) = self.book.sheets.get(i) else { return };
        let mut copy = s.clone();
        copy.name = core_more::duplicate_sheet_name(&s.name, &names);
        let (old, new) = (s.name.clone(), copy.name.clone());
        copy.charts_rename(&old, &new);
        copy.parts.copied();
        copy.code_name.clear();
        self.book.sheets.insert(i + 1, copy);
        self.current = i + 1;
        self.book.changed();
    }

    /// Deletes a sheet; the last visible one stays. Formulas that point to it show #REF!.
    pub fn delete_sheet(&mut self, i: usize) -> bool {
        let visible = self.book.sheets.iter().filter(|s| !s.hidden).count();
        let Some(s) = self.book.sheets.get(i) else { return false };
        if visible <= 1 && !s.hidden {
            return false;
        }
        self.book.sheets.remove(i);
        if self.current > i || self.current >= self.book.sheets.len() {
            self.current = self.current.saturating_sub(1);
        }
        if self.sheet().hidden {
            self.current = self.book.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
        }
        self.book.changed();
        true
    }

    pub fn move_sheet(&mut self, i: usize, to: usize) {
        let n = self.book.sheets.len();
        if i < n && to < n && i != to {
            let s = self.book.sheets.remove(i);
            self.book.sheets.insert(to, s);
            self.current = to;
            self.book.changed();
        }
    }

    pub fn can_rename(&self, i: usize, name: &str) -> bool {
        let others: Vec<String> = self.names().into_iter().enumerate().filter(|(k, _)| *k != i).map(|(_, n)| n).collect();
        core_more::sheet_name_ok(name, &others)
    }

    /// Renames a sheet. Formulas on every sheet and the workbook names follow.
    pub fn rename_sheet(&mut self, i: usize, name: &str) -> bool {
        if i >= self.book.sheets.len() || !self.can_rename(i, name) {
            return false;
        }
        let old = std::mem::replace(&mut self.book.sheets[i].name, name.to_string());
        for s in &mut self.book.sheets {
            s.charts_rename(&old, name);
            let fix = |f: &str| refs::rename_sheet_refs(f, &old, name);
            s.validations.iter_mut().for_each(|v| v.fix(&fix));
            s.cond.iter_mut().for_each(|c| c.fix(&fix));
            s.rename_links(&fix);
            for (r, c, raw) in s.entries() {
                if raw.starts_with('=') {
                    let new = refs::rename_sheet_refs(&raw, &old, name);
                    if new != raw {
                        s.set(r, c, &new);
                    }
                }
            }
        }
        let names: Vec<(String, String)> = self.book.sheets[0].names.iter().map(|(n, f)| (n.clone(), refs::rename_sheet_refs(f, &old, name))).collect();
        if !names.is_empty() {
            self.book.set_names(names);
        }
        self.book.changed();
        true
    }
}

/// The shown values of sheet `i` as CSV. The core's CSV writer calculates a sheet alone; here the values come from the
/// whole workbook, so a formula that reads another sheet writes its value and not #REF!.
fn csv_text(book: &Book, i: usize, form: &csv::Form) -> String {
    let Some(s) = book.sheets.get(i) else { return String::new() };
    let mut plain = Sheet::named(&s.name);
    for (r, c, raw) in s.entries() {
        if !raw.starts_with('=') {
            plain.set(r, c, &raw);
        }
        let f = s.fmt_of(r, c);
        if !f.is_plain() {
            plain.set_fmt(r, c, f);
        }
    }
    plain.num_fmt_text = s.num_fmt_text.clone();
    plain.rules = s.rules.clone();
    for (r, c, v) in book.formula_values(i) {
        match v {
            crate::Value::Number(n) => plain.set(r, c, &format!("{n}")),
            v => plain.set_text(r, c, &v.display()),
        }
    }
    csv::write_form(&plain, form)
}
