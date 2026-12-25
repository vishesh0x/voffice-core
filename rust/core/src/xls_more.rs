//! The rest of a sheet of an .xls file: its view, protection, tab colour, links, conditional formats, validations and filters.
//! They are written as the elements that an .xlsx file has for them, so the readers of that format read them.

use crate::escher::{i32_at, u16_at};
use crate::refs::ref_name;
use crate::sheet::Sheet;
use crate::xls_formula::Links;
use crate::xls_look::Looks;
use crate::xml::esc;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Default)]
struct Page {
    /// WINDOW2, SCL, PANE and the active cells by pane.
    window: Vec<u8>,
    zoom: Option<(u16, u16)>,
    pane: Option<[u16; 5]>,
    selections: Vec<(u8, u32, u32)>,
    protected: bool,
    tab: Option<usize>,
    links: Vec<([u32; 4], String)>,
    rels: HashMap<String, String>,
    tips: Vec<([u32; 4], String)>,
    /// The place of the last conditional format, and its rules.
    at: Option<(String, (u32, u32))>,
    rules: String,
    checks: String,
    /// The columns of the filter.
    filter: String,
    filtered: bool,
}

/// The records of all sheets, by the number of the sheet.
#[derive(Default)]
pub(crate) struct XlsMore {
    pages: HashMap<usize, Page>,
    /// The formats of the rules, one <dxf> for each.
    formats: Vec<String>,
    active: usize,
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    i32_at(b, o).map(|v| v as u32)
}

/// First row, last row, first column, last column.
fn area(b: &[u8], o: usize) -> Option<[u32; 4]> {
    let v = |k: usize| u16_at(b, o + k * 2).map(u32::from);
    let a = [v(0)?, v(1)?, v(2)?, v(3)?];
    (a[0] <= a[1] && a[2] <= a[3] && a[3] < 256).then_some(a)
}

fn area_name(a: [u32; 4]) -> String {
    let (one, two) = (ref_name(a[0], a[2]), ref_name(a[1], a[3]));
    if one == two { one } else { format!("{one}:{two}") }
}

/// A list of areas: their number, and each one.
fn areas(b: &[u8], o: usize) -> Option<String> {
    let n = usize::from(u16_at(b, o)?);
    let l: Vec<String> = (0..n).map_while(|k| area(b, o + 2 + k * 8)).map(area_name).collect();
    (!l.is_empty()).then(|| l.join(" "))
}

fn wide(b: &[u8]) -> String {
    let l: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&l)
}

/// A text with its length in two bytes, and the place after it.
fn text(b: &[u8], o: usize) -> Option<(String, usize)> {
    crate::xls_formula::text(b, o + 2, usize::from(u16_at(b, o)?))
}

impl XlsMore {
    pub fn record(&mut self, sheet: usize, op: i32, b: &[u8], links: &Links, looks: &Looks) {
        if !matches!(op, 0x12 | 0x1D | 0x41 | 0x9D | 0x9E | 0xA0 | 0x1B0 | 0x1B1 | 0x1B8 | 0x1BE | 0x23E | 0x800 | 0x862) {
            return;
        }
        let count = self.formats.len();
        let p = self.pages.entry(sheet).or_default();
        match op {
            0x12 => p.protected |= u16_at(b, 0).is_some_and(|v| v != 0),
            0x1D => {
                if let (Some(k), Some(r), Some(c)) = (b.first(), u16_at(b, 1), u16_at(b, 3)) {
                    p.selections.push((*k, u32::from(r), u32::from(c)));
                }
            }
            0x41 => p.pane = (|| Some([u16_at(b, 0)?, u16_at(b, 2)?, u16_at(b, 4)?, u16_at(b, 6)?, u16::from(*b.get(8)?)]))(),
            0x9D => p.filtered = true,
            0xA0 => p.zoom = u16_at(b, 0).zip(u16_at(b, 2)),
            0x23E => p.window = b.to_vec(),
            0x862 => p.tab = b.get(16).map(|c| usize::from(c & 0x7F)).filter(|c| (8..64).contains(c)),
            0x800 => p.tips.extend(area(b, 2).zip(b.get(10..).map(wide))),
            0x1B8 => {
                let _ = p.link(b);
            }
            0x9E => {
                let _ = p.column(b);
            }
            0x1B0 => p.at = areas(b, 12).zip(area(b, 4)).map(|(l, a)| (l, (a[0], a[2]))),
            0x1B1 => {
                if let Some(format) = p.rule(b, count, links, looks) {
                    self.formats.push(format);
                }
            }
            _ => {
                let _ = p.check(b, links);
            }
        }
    }

    /// WINDOW1: the sheet that shows.
    pub fn window(&mut self, b: &[u8]) {
        self.active = usize::from(u16_at(b, 10).unwrap_or(0));
    }

    pub fn put(self, sheets: &mut [Sheet], bound_of: &[Option<usize>], links: &Links, looks: &Looks) {
        let colors = crate::cell_look::Palette::default();
        let dxfs: Vec<crate::xml::Node> = self.formats.iter().map(|f| crate::xml::parse(f.as_bytes()).unwrap_or_default()).collect();
        for (k, s) in sheets.iter_mut().enumerate() {
            let bound = bound_of.get(k).copied().flatten();
            s.active = bound == Some(self.active);
            let Some(p) = self.pages.get(&k) else { continue };
            if let Some(c) = p.tab {
                s.tab_color = looks.color(c);
            }
            s.protected = p.protected;
            let mut x = String::from("<worksheet>");
            p.view(&mut x, s);
            if p.protected {
                x += "<sheetProtection sheet=\"1\" objects=\"1\" scenarios=\"1\"/>";
            }
            let hidden: Vec<u32> = s.hidden_rows.iter().copied().collect();
            let filter = bound.filter(|_| p.filtered).and_then(|b| links.filter_area(b));
            if let Some(a) = filter {
                let _ = write!(x, "<autoFilter ref=\"{}\">{}</autoFilter>", area_name(a), p.filter);
            }
            let _ = write!(x, "{}<dataValidations>{}</dataValidations><hyperlinks>", p.rules, p.checks);
            for (a, l) in &p.links {
                let tip = p.tips.iter().find(|t| t.0 == *a).map_or("", |t| t.1.as_str());
                let _ = write!(x, "<hyperlink ref=\"{}\"{l} tooltip=\"{}\"/>", area_name(*a), esc(tip));
            }
            x += "</hyperlinks></worksheet>";
            let Ok(doc) = crate::xml::parse(x.as_bytes()) else { continue };
            crate::sheet_kept::read(&doc, s);
            crate::sheet_rules::read(&doc, &dxfs, &colors, s);
            crate::sheet_extra::read_links(&doc, &|id| p.rels.get(id).cloned(), s);
            if let (Some(n), Some(a)) = (doc.child("autoFilter"), filter) {
                let mut f = crate::sheet::AutoFilter::read(n, [a[0], a[2], a[1], a[3]], &|_| None);
                f.settle(s);
                // A row that the filter hides already is not one that a person hid.
                for r in hidden {
                    if r > f.row && r <= a[1] && !f.passes(s, r) {
                        s.hidden_rows.remove(&r);
                    }
                }
                s.filter = Some(f);
            }
        }
    }
}

impl Page {
    fn view(&self, x: &mut String, s: &mut Sheet) {
        let flags = u16_at(&self.window, 0).unwrap_or(0x36);
        s.hide_gridlines = flags & 2 == 0;
        let mut a = String::new();
        for (bit, name, usual) in [(1, "showFormulas", false), (2, "showGridLines", true), (4, "showRowColHeaders", true), (0x10, "showZeros", true), (0x40, "rightToLeft", false), (0x80, "showOutlineSymbols", true)] {
            if (flags & bit != 0) != usual && self.window.len() >= 2 {
                let _ = write!(a, " {name}=\"{}\"", u8::from(!usual));
            }
        }
        if flags & 0x800 != 0 {
            a += " view=\"pageBreakPreview\"";
        }
        if let Some((n, d)) = self.zoom.filter(|z| z.1 != 0) {
            let z = (u32::from(n) * 100 + u32::from(d) / 2) / u32::from(d);
            if (10..=400).contains(&z) && z != 100 {
                let _ = write!(a, " zoomScale=\"{z}\"");
            }
        }
        const PANES: [&str; 4] = ["bottomRight", "topRight", "bottomLeft", "topLeft"];
        let _ = write!(x, "<sheetViews><sheetView{a} workbookViewId=\"0\">");
        if let Some([cols, rows, top, left, act]) = self.pane {
            let frozen = flags & 8 != 0;
            if frozen {
                (s.freeze_rows, s.freeze_cols) = (u32::from(rows), u32::from(cols));
            }
            let _ = write!(
                x,
                "<pane xSplit=\"{cols}\" ySplit=\"{rows}\" topLeftCell=\"{}\" activePane=\"{}\" state=\"{}\"/>",
                ref_name(u32::from(top), u32::from(left)),
                PANES[usize::from(act & 3)],
                if frozen { "frozen" } else { "split" }
            );
        }
        for (k, r, c) in self.selections.iter().filter(|_| self.selections.len() <= 4) {
            let c = ref_name(*r, (*c).min(255));
            let _ = write!(x, "<selection pane=\"{}\" activeCell=\"{c}\" sqref=\"{c}\"/>", PANES[usize::from(k & 3)]);
        }
        *x += "</sheetView></sheetViews>";
    }

    /// HLINK: an area, and the link as Office keeps it.
    fn link(&mut self, b: &[u8]) -> Option<()> {
        let at = area(b, 0)?;
        let flags = u32_at(b, 28)?;
        let mut o = 32;
        let string = |o: &mut usize| {
            let n = usize::try_from(u32_at(b, *o)?).ok()?.checked_mul(2)?;
            let t = wide(b.get(*o + 4..(*o + 4).checked_add(n)?)?);
            *o += 4 + n;
            Some(t)
        };
        if flags & 0x10 != 0 {
            string(&mut o)?;
        }
        if flags & 0x80 != 0 {
            string(&mut o)?;
        }
        let mut address = String::new();
        if flags & 1 != 0 {
            if flags & 0x100 != 0 {
                address = string(&mut o)?;
            } else {
                match b.get(o..o + 4)? {
                    // An address of the web.
                    [0xE0, 0xC9, 0xEA, 0x79] => {
                        let n = usize::try_from(u32_at(b, o + 16)?).ok()?;
                        address = wide(b.get(o + 20..(o + 20).checked_add(n)?)?);
                        o += 20 + n;
                    }
                    // A file.
                    [0x03, 0x03, 0, 0] => {
                        let up = usize::from(u16_at(b, o + 16)?);
                        let n = usize::try_from(u32_at(b, o + 18)?).ok()?;
                        let short = b.get(o + 22..(o + 22).checked_add(n)?)?;
                        o += 22 + n + 24;
                        let size = usize::try_from(u32_at(b, o)?).ok()?;
                        let name = if size > 6 { wide(b.get(o + 10..(o + 4).checked_add(size)?)?) } else { short.iter().take_while(|c| **c != 0).map(|c| crate::office_logic::cp1252(*c)).collect() };
                        o += 4 + size;
                        address = "..\\".repeat(up.min(32)) + &name;
                    }
                    _ => return None,
                }
            }
        }
        let place = if flags & 8 != 0 { string(&mut o)? } else { String::new() };
        if address.is_empty() && place.is_empty() {
            return None;
        }
        let id = format!("l{}", self.rels.len() + 1);
        let mut l = String::new();
        if !address.is_empty() {
            let _ = write!(l, " r:id=\"{id}\"");
        }
        if !place.is_empty() {
            let _ = write!(l, " location=\"{}\"", esc(&place));
        }
        self.links.push((at, l));
        self.rels.insert(id, address);
        Some(())
    }

    /// AUTOFILTER: the conditions of one column.
    fn column(&mut self, b: &[u8]) -> Option<()> {
        let (col, flags) = (u16_at(b, 0)?, u16_at(b, 2)?);
        let _ = write!(self.filter, "<filterColumn colId=\"{col}\">");
        if flags & 0x10 != 0 {
            let _ = write!(self.filter, "<top10 top=\"{}\" percent=\"{}\" val=\"{}\"/>", flags >> 5 & 1, flags >> 6 & 1, flags >> 7);
        } else {
            let mut o = 24;
            let mut tests = String::new();
            let mut blanks = false;
            for k in 0..2 {
                let d = b.get(4 + k * 10..14 + k * 10)?;
                let value = match d[0] {
                    2 => crate::numfmt::fmt_full(crate::legacy::rk(i32_at(d, 2)?)),
                    4 => crate::numfmt::fmt_full(f64::from_le_bytes(d[2..10].try_into().ok()?)),
                    6 => {
                        let (t, end) = crate::xls_formula::text(b, o, usize::from(d[6]))?;
                        o = end;
                        t
                    }
                    8 => if d[3] != 0 { crate::legacy::xls_error(i32::from(d[2]))?.to_string() } else if d[2] != 0 { "TRUE".into() } else { "FALSE".into() },
                    0x0C => {
                        blanks = true;
                        continue;
                    }
                    0x0E => " ".into(),
                    _ => continue,
                };
                let how = if d[0] == 0x0E { "notEqual" } else { ["equal", "lessThan", "equal", "lessThanOrEqual", "greaterThan", "notEqual", "greaterThanOrEqual"].get(usize::from(d[1])).copied().unwrap_or("equal") };
                let _ = write!(tests, "<customFilter operator=\"{how}\" val=\"{}\"/>", esc(&value));
            }
            if blanks {
                self.filter += "<filters blank=\"1\"/>";
            } else if !tests.is_empty() {
                let _ = write!(self.filter, "<customFilters{}>{tests}</customFilters>", if flags & 3 == 0 { " and=\"1\"" } else { "" });
            }
        }
        self.filter += "</filterColumn>";
        Some(())
    }

    /// CF: one rule; gives its format.
    fn rule(&mut self, b: &[u8], count: usize, links: &Links, looks: &Looks) -> Option<String> {
        let (at, base) = self.at.as_ref()?;
        let (kind, how) = (*b.first()?, *b.get(1)?);
        let (n1, n2) = (usize::from(u16_at(b, 2)?), usize::from(u16_at(b, 4)?));
        let from = b.len().checked_sub(n1 + n2).filter(|f| *f >= 12)?;
        let one = links.formula(b.get(from..)?, n1, *base)?;
        let two = if n2 > 0 { Some(links.formula(b.get(from + n1..)?, n2, *base)?) } else { None };
        let test = match kind {
            1 => format!("type=\"cellIs\" operator=\"{}\"", ["between", "notBetween", "equal", "notEqual", "greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual"].get(usize::from(how).checked_sub(1)?)?),
            2 => "type=\"expression\"".to_string(),
            _ => return None,
        };
        let _ = write!(
            self.rules,
            "<conditionalFormatting sqref=\"{at}\"><cfRule {test} priority=\"{}\" dxfId=\"{count}\" stopIfTrue=\"1\"><formula>{}</formula>{}</cfRule></conditionalFormatting>",
            count + 1,
            esc(&one),
            two.map(|t| format!("<formula>{}</formula>", esc(&t))).unwrap_or_default()
        );
        let flags = u32_at(b, 6)?;
        let mut o = 12;
        let mut d = String::from("<dxf>");
        let color = |i: u32| format!("rgb=\"{:08X}\"", looks.color(i as usize));
        if flags & 0x0200_0000 != 0 {
            o += if u16_at(b, 10)? & 1 != 0 { usize::from(u16_at(b, o)?) } else { 2 };
        }
        if flags & 0x0400_0000 != 0 {
            let f = b.get(o..o + 118)?;
            let v = |k: usize| u32_at(f, k).unwrap_or(0);
            d += "<font>";
            if v(100) == 0 {
                let _ = write!(d, "<b val=\"{}\"/>", u8::from(u16_at(f, 72)? >= 600));
            }
            for (bit, name) in [(2, "i"), (0x80, "strike")] {
                if v(88) & bit == 0 {
                    let _ = write!(d, "<{name} val=\"{}\"/>", u8::from(v(68) & bit != 0));
                }
            }
            if v(96) == 0 && f[76] != 0 {
                d += if f[76] & 3 == 2 { "<u val=\"double\"/>" } else { "<u/>" };
            }
            if v(80) < 64 {
                let _ = write!(d, "<color {}/>", color(v(80)));
            }
            d += "</font>";
            o += 118;
        }
        if flags & 0x0800_0000 != 0 {
            o += 8;
        }
        let mut border = String::new();
        if flags & 0x1000_0000 != 0 {
            let (a, c) = (u32_at(b, o)?, u32_at(b, o + 4)?);
            for (side, kind, col) in [("left", a & 15, a >> 16 & 0x7F), ("right", a >> 4 & 15, a >> 23 & 0x7F), ("top", a >> 8 & 15, c & 0x7F), ("bottom", a >> 12 & 15, c >> 7 & 0x7F)] {
                const KINDS: [&str; 14] = ["none", "thin", "medium", "dashed", "dotted", "thick", "double", "hair", "mediumDashed", "dashDot", "mediumDashDot", "dashDotDot", "mediumDashDotDot", "slantDashDot"];
                if kind != 0 {
                    let col = if col < 64 { color(col) } else { "auto=\"1\"".into() };
                    let _ = write!(border, "<{side} style=\"{}\"><color {col}/></{side}>", KINDS[(kind as usize).min(13)]);
                }
            }
            o += 8;
        }
        if flags & 0x2000_0000 != 0 {
            let (style, col) = (u16_at(b, o)? >> 10, u32::from(u16_at(b, o + 2)?));
            let (front, back) = (col & 0x7F, col >> 7 & 0x7F);
            let (has_front, has_back) = (flags & 0x2_0000 == 0 && front < 64, flags & 0x4_0000 == 0 && back < 64);
            // A plain fill has its colour as the back one here.
            let plain = flags & 0x1_0000 != 0 || style <= 1;
            if plain && (has_back || has_front) {
                let _ = write!(d, "<fill><patternFill><bgColor {}/></patternFill></fill>", color(if has_back { back } else { front }));
            } else if !plain {
                let (front, back) = (if has_front { looks.color(front as usize) } else { 0 }, if has_back { looks.color(back as usize) } else { 0 });
                let _ = write!(d, "<fill><patternFill><bgColor rgb=\"{:08X}\"/></patternFill></fill>", crate::xls_look::blend(style as u8, front, back));
            }
        }
        if !border.is_empty() {
            let _ = write!(d, "<border>{border}</border>");
        }
        Some(d + "</dxf>")
    }

    /// DV: a validation.
    fn check(&mut self, b: &[u8], links: &Links) -> Option<()> {
        let flags = u32_at(b, 0)?;
        let mut o = 4;
        let mut words = [const { String::new() }; 4];
        for w in &mut words {
            let (t, end) = text(b, o)?;
            *w = t.trim_end_matches('\0').to_string();
            o = end;
        }
        let mut tests = [const { String::new() }; 2];
        let mut raw: [&[u8]; 2] = [&[]; 2];
        for t in &mut raw {
            let n = usize::from(u16_at(b, o)?);
            *t = b.get(o + 4..o + 4 + n)?;
            o += 4 + n;
        }
        let at = areas(b, o)?;
        let first = area(b, o + 2)?;
        for (t, r) in tests.iter_mut().zip(raw).filter(|(_, r)| !r.is_empty()) {
            *t = links.formula(r, r.len(), (first[0], first[2]))?.replace('\0', ",");
        }
        let kind = ["none", "whole", "decimal", "list", "date", "time", "textLength", "custom"].get((flags & 15) as usize)?;
        let _ = write!(self.checks, "<dataValidation type=\"{kind}\"");
        let bit = |b: u32| u8::from(flags & b != 0);
        let _ = write!(self.checks, " allowBlank=\"{}\" showDropDown=\"{}\" showInputMessage=\"{}\" showErrorMessage=\"{}\"", bit(0x100), bit(0x200), bit(0x4_0000), bit(0x8_0000));
        if let Some(s) = ["", "warning", "information"].get((flags >> 4 & 7) as usize).filter(|s| !s.is_empty()) {
            let _ = write!(self.checks, " errorStyle=\"{s}\"");
        }
        if let Some(s) = ["", "notBetween", "equal", "notEqual", "greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual"].get((flags >> 20 & 15) as usize).filter(|s| !s.is_empty()) {
            let _ = write!(self.checks, " operator=\"{s}\"");
        }
        for (name, w) in ["promptTitle", "errorTitle", "prompt", "error"].iter().zip(&words).filter(|(_, w)| !w.is_empty()) {
            let _ = write!(self.checks, " {name}=\"{}\"", esc(w).replace('\n', "&#10;"));
        }
        let _ = write!(self.checks, " sqref=\"{at}\">");
        for (k, t) in tests.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
            let _ = write!(self.checks, "<formula{0}>{1}</formula{0}>", k + 1, esc(t));
        }
        self.checks += "</dataValidation>";
        Some(())
    }
}
