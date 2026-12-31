//! What floats over the cells of an Excel 97 to 2003 workbook (.xls): shapes, text boxes, groups, pictures and the text of
//! notes. They become the drawing part that an .xlsx file has, and are read from there.

use crate::escher::{self, i32_at, records, u16_at, Props, Rec};
use crate::macros::{press::Press, Project};
use crate::sheet::{Place, Sheet, SheetPic};
use crate::sheet_controls::{Control, Kind};
use crate::xls_chart::Chart;
use crate::xls_formula::Links;
use crate::xls_look::Looks;
use crate::xml::esc;
use std::cell::OnceCell;
use std::collections::HashMap;

/// The records of one sheet that say what is over its cells.
#[derive(Default)]
struct Over {
    shapes: Vec<u8>,
    /// The objects in the order of the shapes that have data of the program.
    objects: Vec<Object>,
    texts: Vec<Text>,
    /// The charts by the place of their object in the list.
    charts: HashMap<usize, Chart>,
    /// Row, column, number of the object, author.
    notes: Vec<(u32, u32, u16, String)>,
}

/// What the record of an object says.
#[derive(Clone, Debug, Default)]
struct Object {
    kind: u16,
    id: u16,
    flags: u16,
    /// The formula that names its macro, and the one of the cells of its list.
    call: Vec<u8>,
    list: Vec<u8>,
    /// The chosen line of the list, from 1.
    chosen: i64,
    /// Of a check box: 0 off, 1 on, 2 neither.
    on: u16,
    /// Value, least and most of a scroll bar.
    scroll: [i64; 3],
    /// An ActiveX control.
    active: bool,
}

impl Object {
    fn read(b: &[u8]) -> Object {
        let v = |k: usize| u16_at(b, k).unwrap_or(0);
        let mut o = Object { kind: v(4), id: v(6), flags: v(8), ..Default::default() };
        // A formula: the length of its tokens, four bytes, the tokens.
        let formula = |at: usize| -> Vec<u8> { b.get(at + 6..at + 6 + usize::from(v(at) & 0x7FFF)).unwrap_or(&[]).to_vec() };
        let mut at = 0;
        while at + 4 <= b.len() {
            let (part, len, d) = (v(at), usize::from(v(at + 2)), at + 4);
            match part {
                0x00 => break,
                0x04 if len > 6 => o.call = formula(d),
                0x08 => o.active = v(d) & 0x10 != 0,
                0x0C => o.scroll = [d + 4, d + 6, d + 8].map(|k| i64::from(v(k) as i16)),
                // Two parts have the state; the second one is that of Excel, and older programs write only the first.
                0x0A | 0x12 if len >= 2 && v(d) <= 2 => o.on = v(d),
                // The list is the last part, and its length is not to be trusted.
                0x13 => {
                    // Its formula has one more length before it.
                    if v(d) > 6 {
                        o.list = formula(d + 2);
                    }
                    let next = d + 2 + usize::from(v(d));
                    o.chosen = i64::from(v(next + 2));
                    break;
                }
                _ => {}
            }
            at = d + len;
        }
        o
    }

    /// The kind of control. The arrow of a filter is a list that the program made.
    fn control(&self) -> Option<Kind> {
        Some(match self.kind {
            0x07 => Kind::Button,
            0x0B => Kind::Check,
            0x0C => Kind::Option,
            0x0D => Kind::Edit,
            0x0E => Kind::Label,
            0x10 => Kind::Spin,
            0x11 => Kind::Scroll,
            0x12 => Kind::List,
            0x13 => Kind::Group,
            0x14 if self.flags & 0x100 == 0 => Kind::Drop,
            _ => return None,
        })
    }
}

#[derive(Default)]
struct Text {
    flags: u16,
    turn: u16,
    count: usize,
    units: Vec<u16>,
    /// Where each run starts, and its font.
    runs: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct XlsDraw {
    store: Vec<u8>,
    sheets: HashMap<usize, Over>,
    /// The record that a continuation belongs to.
    last: i32,
}

impl XlsDraw {
    /// Takes the next record. `sheet`: the sheet that it is in; None for the part of the whole workbook.
    pub fn record(&mut self, sheet: Option<usize>, op: i32, b: &[u8]) {
        if op != 0x3C {
            self.last = op;
        }
        let Some(sheet) = sheet else {
            if self.last == 0xEB && matches!(op, 0xEB | 0x3C) {
                self.store.extend_from_slice(b);
            }
            return;
        };
        if !matches!(op, 0xEC | 0x5D | 0x1B6 | 0x1C | 0x3C) {
            return;
        }
        let o = self.sheets.entry(sheet).or_default();
        match (op, self.last) {
            (0xEC, _) | (0x3C, 0xEC) => o.shapes.extend_from_slice(b),
            (0x5D, _) => o.objects.push(Object::read(b)),
            (0x1B6, _) => o.texts.push(Text { flags: u16_at(b, 0).unwrap_or(0), turn: u16_at(b, 2).unwrap_or(0), count: usize::from(u16_at(b, 10).unwrap_or(0)), ..Default::default() }),
            // The letters come first, and then the runs.
            (0x3C, 0x1B6) => {
                let Some(t) = o.texts.last_mut() else { return };
                if t.units.len() < t.count {
                    if b.first().is_some_and(|f| f & 1 != 0) {
                        t.units.extend(b[1..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
                    } else {
                        t.units.extend(b.iter().skip(1).map(|c| u16::from(*c)));
                    }
                    t.units.truncate(t.count);
                } else {
                    t.runs.extend(b.chunks_exact(8).filter_map(|c| Some((usize::from(u16_at(c, 0)?), usize::from(u16_at(c, 2)?)))));
                }
            }
            (0x1C, _) => {
                let v = |k: usize| u16_at(b, k * 2).unwrap_or(0);
                let n = usize::from(v(4));
                let wide = b.get(10).is_some_and(|f| f & 1 != 0);
                let author = if wide { String::from_utf16_lossy(&b.get(11..).unwrap_or(&[]).chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { b.get(11..).unwrap_or(&[]).iter().take(n).map(|c| char::from(*c)).collect() };
                o.notes.push((u32::from(v(0)), u32::from(v(1)), v(3), author));
            }
            _ => {}
        }
    }

    /// The chart that belongs to the last object of a sheet. `new`: it begins now.
    pub fn chart(&mut self, sheet: usize, new: bool) -> Option<&mut Chart> {
        let o = self.sheets.get_mut(&sheet)?;
        let at = o.objects.len().checked_sub(1)?;
        if new { Some(o.charts.entry(at).or_default()) } else { o.charts.get_mut(&at) }
    }

    /// Puts the objects in the sheets.
    pub fn put(self, sheets: &mut [Sheet], looks: &Looks, links: &Links, code: &dyn Fn() -> Option<Project>) {
        let pictures = escher::pictures(&self.store);
        let mut usual = Props::default();
        if let Some(top) = records(&self.store, 0, self.store.len()).first() {
            for r in records(&self.store, top.body, top.end).iter().filter(|r| r.kind == 0xF00B) {
                usual.read(&self.store, r);
            }
        }
        for (i, over) in self.sheets {
            let Some(sheet) = sheets.get_mut(i) else { continue };
            let (list, plain, said, charts) = {
                let mut w = Writer { b: &over.shapes, over: &over, looks, links, sheet, code, known: OnceCell::new(), usual: &usual, pictures: &pictures, objects: 0, texts: 0, id: 1, plain: Vec::new(), charts: Vec::new(), said: HashMap::new(), left: 20_000 };
                let list: String = records(w.b, 0, w.b.len()).into_iter().filter(|r| r.kind == 0xF002).flat_map(|r| records(w.b, r.body, r.end)).filter(|r| r.kind == 0xF003).map(|r| w.sheet(&r, sheet)).collect();
                (list, w.plain, w.said, w.charts)
            };
            for (r, c, id, author) in &over.notes {
                let text = said.get(id).map(|t| t.replace('\r', "\n")).unwrap_or_default();
                if !text.is_empty() || !author.is_empty() {
                    sheet.comments.insert((*r, *c), if text.is_empty() { author.clone() } else { text });
                }
            }
            sheet.pictures.extend(plain);
            for (at, place) in charts {
                if let Some(c) = over.charts.get(&at) {
                    c.put(sheet, place, looks);
                }
            }
            if list.is_empty() {
                continue;
            }
            // The parts that an .xlsx file has for these.
            const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
            const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
            let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
            let mut rels = String::new();
            let mut types = String::new();
            for (k, p) in pictures.iter().enumerate().filter(|(k, _)| list.contains(&format!("\"p{k}\""))) {
                let Some((data, ext)) = p else { continue };
                rels += &format!("<Relationship Id=\"p{k}\" Type=\"{R}/image\" Target=\"../media/p{k}.{ext}\"/>");
                parts.insert(format!("xl/media/p{k}.{ext}"), data.clone());
                let mime = match ext.as_str() { "emf" => "x-emf", "wmf" => "x-wmf", e => e };
                types += &format!("<Override PartName=\"/xl/media/p{k}.{ext}\" ContentType=\"image/{mime}\"/>");
            }
            for (name, text) in [
                ("[Content_Types].xml", format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{types}</Types>")),
                ("xl/worksheets/_rels/sheet1.xml.rels", format!("<Relationships xmlns=\"{RELS}\"><Relationship Id=\"rId1\" Type=\"{R}/drawing\" Target=\"../drawings/drawing1.xml\"/></Relationships>")),
                ("xl/drawings/_rels/drawing1.xml.rels", format!("<Relationships xmlns=\"{RELS}\">{rels}</Relationships>")),
                (
                    "xl/drawings/drawing1.xml",
                    format!("<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{R}\">{list}</xdr:wsDr>"),
                ),
            ] {
                parts.insert(name.into(), text.into_bytes());
            }
            let Ok(node) = crate::xml::parse(format!("<worksheet xmlns:r=\"{R}\"><drawing r:id=\"rId1\"/></worksheet>").as_bytes()) else { continue };
            crate::sheet_objects::read(&parts, "xl/worksheets/sheet1.xml", &node, sheet);
        }
    }
}

type Picture = Option<(Vec<u8>, String)>;

struct Writer<'a> {
    b: &'a [u8],
    over: &'a Over,
    looks: &'a Looks,
    links: &'a Links,
    sheet: &'a Sheet,
    /// Reads the macros of the file, when a control needs them.
    code: &'a dyn Fn() -> Option<Project>,
    known: OnceCell<Option<Project>>,
    usual: &'a Props,
    pictures: &'a [Picture],
    /// How many objects and texts the shapes before this one had.
    objects: usize,
    texts: usize,
    id: usize,
    plain: Vec<SheetPic>,
    /// The charts by their object, with their place.
    charts: Vec<(usize, Place)>,
    /// The text of each object by its number, for the notes.
    said: HashMap<u16, String>,
    left: usize,
}

/// Left, top, right, bottom.
type Edges = [f64; 4];

impl Writer<'_> {
    fn sheet(&mut self, top: &Rec, sheet: &Sheet) -> String {
        let mut out = String::new();
        for r in records(self.b, top.body, top.end) {
            let head = match r.kind {
                0xF004 => r,
                0xF003 => match records(self.b, r.body, r.end).into_iter().find(|k| k.kind == 0xF004) {
                    Some(h) => h,
                    None => continue,
                },
                _ => continue,
            };
            let anchor = records(self.b, head.body, head.end).into_iter().find(|k| k.kind == 0xF010 && k.end - k.body >= 18);
            let v = |k: usize| anchor.and_then(|a| u16_at(self.b, a.body + 2 + k * 2)).map_or(0u32, u32::from);
            // Places in a cell are shares of its size.
            let x = |c: u32, part: u32| crate::xlsx::col_emu(sheet, c) * i64::from(part.min(1024)) / 1024;
            let y = |r: u32, part: u32| crate::xlsx::row_emu(sheet, r) * i64::from(part.min(256)) / 256;
            let (c1, r1, c2, r2) = (v(0), v(2), v(4), v(6));
            let (dx1, dy1, dx2, dy2) = (x(c1, v(1)), y(r1, v(3)), x(c2, v(5)), y(r2, v(7)));
            let w: i64 = (c1..c2).map(|c| crate::xlsx::col_emu(sheet, c)).sum::<i64>() - dx1 + dx2;
            let h: i64 = (r1..r2).map(|r| crate::xlsx::row_emu(sheet, r)).sum::<i64>() - dy1 + dy2;
            let edges = [0.0, 0.0, w.max(0) as f64, h.max(0) as f64];
            let object = if r.kind == 0xF003 { self.group(&r, Some(edges), 0) } else { self.shape(&r, edges, true) };
            let Some(object) = object.filter(|_| anchor.is_some()) else { continue };
            if let Some(k) = object.strip_prefix("plain:") {
                if let Some((data, ext)) = k.parse::<usize>().ok().and_then(|k| self.pictures.get(k)?.clone()) {
                    self.plain.push(SheetPic { row: r1, col: c1, dx: dx1, dy: dy1, cx: w.max(1), cy: h.max(1), data, ext, file: None });
                }
            }
            let plain = object.strip_prefix("plain:").map(|k| {
                format!("<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{0}\" name=\"Picture {0}\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"p{k}\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>", self.id)
            });
            if object == "chart" {
                self.charts.push((self.objects - 1, Place { col: c1, dx: dx1, row: r1, dy: dy1, cx: w.max(1), cy: h.max(1) }));
            }
            let chart = "<xdr:graphicFrame><xdr:nvGraphicFramePr/><a:graphic><a:graphicData><c:chart/></a:graphicData></a:graphic></xdr:graphicFrame>";
            let object = plain.as_deref().unwrap_or(if object == "chart" { chart } else { &object });
            out += &format!(
                "<xdr:twoCellAnchor><xdr:from><xdr:col>{c1}</xdr:col><xdr:colOff>{dx1}</xdr:colOff><xdr:row>{r1}</xdr:row><xdr:rowOff>{dy1}</xdr:rowOff></xdr:from><xdr:to><xdr:col>{c2}</xdr:col><xdr:colOff>{dx2}</xdr:colOff><xdr:row>{r2}</xdr:row><xdr:rowOff>{dy2}</xdr:rowOff></xdr:to>{object}<xdr:clientData/></xdr:twoCellAnchor>"
            );
        }
        out
    }

    fn child_edges(&self, sp: &Rec) -> Option<Edges> {
        let a = records(self.b, sp.body, sp.end).into_iter().find(|k| k.kind == 0xF00F && k.end - k.body >= 16)?;
        let v = |k: usize| i32_at(self.b, a.body + k * 4).map(f64::from);
        Some([v(0)?, v(1)?, v(2)?, v(3)?])
    }

    /// `at`: where the group is; None: where its own record says.
    fn group(&mut self, g: &Rec, at: Option<Edges>, deep: usize) -> Option<String> {
        if deep > 12 {
            return None;
        }
        let kids = records(self.b, g.body, g.end);
        let head = kids.first().filter(|k| k.kind == 0xF004)?;
        let own = records(self.b, head.body, head.end);
        let space = own.iter().find(|k| k.kind == 0xF009 && k.end - k.body >= 16)?;
        let v = |k: usize| i32_at(self.b, space.body + k * 4).map(f64::from);
        let inner = [v(0)?, v(1)?, v(2)?, v(3)?];
        let at = at.or_else(|| self.child_edges(head))?;
        let mut p = Props::default();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| p.read(self.b, k));
        // The record of the group has its object too.
        let mut call = String::new();
        if own.iter().any(|k| k.kind == 0xF011) {
            self.objects += 1;
            call = self.over.objects.get(self.objects - 1).map(|o| self.call(o, &p)).unwrap_or_default();
        }
        self.id += 1;
        let names = escher::names(self.id, &p, "Group");
        let mut list = String::new();
        for k in kids.iter().skip(1) {
            let one = match k.kind {
                0xF003 => self.group(k, None, deep + 1),
                0xF004 => {
                    let e = self.child_edges(k).unwrap_or([0.0; 4]);
                    self.shape(k, e, false)
                }
                _ => None,
            };
            list += &one.unwrap_or_default();
        }
        if p.flag(0x3BF, 1) == Some(true) || list.is_empty() {
            return None;
        }
        let list = list.replace("macro=\"\"", &format!("macro=\"{}\"", esc(&call)));
        let part = |tag: &str, a: &str, b: &str, x: f64, y: f64| format!("<a:{tag} {a}=\"{x:.0}\" {b}=\"{y:.0}\"/>");
        let flips = records(self.b, head.body, head.end).iter().find(|k| k.kind == 0xF00A).and_then(|f| i32_at(self.b, f.body + 4)).unwrap_or(0);
        Some(format!(
            "<xdr:grpSp><xdr:nvGrpSpPr>{names}<xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm{}>{}{}{}{}</a:xfrm></xdr:grpSpPr>{list}</xdr:grpSp>",
            turned(p.turn(), flips),
            part("off", "x", "y", at[0], at[1]),
            part("ext", "cx", "cy", (at[2] - at[0]).max(1.0), (at[3] - at[1]).max(1.0)),
            part("chOff", "x", "y", inner[0], inner[1]),
            part("chExt", "cx", "cy", (inner[2] - inner[0]).max(1.0), (inner[3] - inner[1]).max(1.0))
        ))
    }

    /// The macro of an object as an .xlsx file names it. An ActiveX control calls the procedure with its name, if there is one.
    fn call(&self, o: &Object, p: &Props) -> String {
        if !o.call.is_empty() {
            return self.links.formula(&o.call, o.call.len(), (0, 0)).map(|t| if t.starts_with('[') { t } else { format!("[0]!{t}") }).unwrap_or_default();
        }
        let Some(name) = p.text(0x380).filter(|_| o.active) else { return String::new() };
        let project = self.known.get_or_init(self.code);
        let found = project.as_ref().and_then(|c| Press::Control(name).find(c, &self.sheet.code_name).ok());
        found.map(|f| format!("[0]!{}.{}", f.start.module, f.start.name)).unwrap_or_default()
    }

    fn color(&self, v: i32) -> u32 {
        let v = v as u32;
        match v >> 24 {
            f if f & 0x08 != 0 => match v & 0xFFFF {
                64 | 81 => 0,
                65 | 78 | 80 => 0xFF_FFFF,
                i => self.looks.color(i as usize) & 0xFF_FFFF,
            },
            // The colours of the system: a window is white and its text black, and changed ones start from these.
            f if f & 0x10 != 0 => match v & 0xFF {
                5 | 0xF0 | 0xF3 => 0xFF_FFFF,
                15 => 0xC0_C0C0,
                16 => 0x80_8080,
                24 => 0xFF_FFE1,
                _ => 0,
            },
            _ => (v & 0xFF) << 16 | v & 0xFF00 | v >> 16 & 0xFF,
        }
    }

    /// The element of a shape. `alone`: it is not in a group. "plain:3" is picture 3 with nothing changed.
    fn shape(&mut self, sp: &Rec, e: Edges, alone: bool) -> Option<String> {
        self.left = self.left.checked_sub(1)?;
        let own = records(self.b, sp.body, sp.end);
        let fsp = own.iter().find(|k| k.kind == 0xF00A)?;
        let (kind, flags) = (fsp.inst, i32_at(self.b, fsp.body + 4).unwrap_or(0));
        let object = own.iter().any(|k| k.kind == 0xF011).then(|| {
            self.objects += 1;
            self.over.objects.get(self.objects - 1).cloned().unwrap_or_default()
        });
        let text = own.iter().any(|k| k.kind == 0xF00D).then(|| {
            self.texts += 1;
            self.over.texts.get(self.texts - 1)
        }).flatten();
        if let (Some(t), Some(o)) = (text, &object) {
            self.said.insert(o.id, String::from_utf16_lossy(&t.units));
        }
        // The patriarch, deleted ones, the background; notes and the arrows of filters.
        let object = object.unwrap_or_default();
        let (what, control) = (object.kind, object.control());
        if flags & 0x40C != 0 || what == 0x19 || what == 0x14 && control.is_none() {
            return None;
        }
        if what == 5 {
            // A chart in a group has no place in the cells.
            return alone.then(|| "chart".into());
        }
        let mut p = self.usual.clone();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| p.read(self.b, k));
        if p.flag(0x3BF, 1) == Some(true) {
            return None;
        }
        let call = esc(&self.call(&object, &p));
        if let Some(kind) = control {
            let [min, most, now] = [object.scroll[1], object.scroll[2], object.scroll[0]];
            let mut c = Control { kind, text: text.map(|t| String::from_utf16_lossy(&t.units)).unwrap_or_default(), body: text.map(|t| self.body(t, &p)), on: (object.on != 2).then_some(object.on == 1), ..Default::default() };
            c.list(&self.links.formula(&object.list, object.list.len(), (0, 0)).unwrap_or_default(), object.chosen, self.sheet);
            c.scroll(now, min, most);
            self.id += 1;
            let v = e.map(|v| v as i64);
            let x = c.xml_at(v[0].min(v[2]), v[1].min(v[3]), (v[2] - v[0]).abs(), (v[3] - v[1]).abs());
            let name = escher::names(self.id, &p, "Control");
            return Some(x.replacen("<xdr:cNvPr id=\"2\" name=\"\"/>", &name, 1).replace("macro=\"\"", &format!("macro=\"{call}\"")));
        }
        let turn = p.turn();
        let [mut l, mut t, mut r, mut b] = [e[0].min(e[2]), e[1].min(e[3]), e[0].max(e[2]), e[1].max(e[3])];
        if (45.0..=135.0).contains(&turn) || (225.0..=315.0).contains(&turn) {
            // The box is that of the turned shape.
            let (cx, cy, hw, hh) = ((l + r) / 2.0, (t + b) / 2.0, (b - t) / 2.0, (r - l) / 2.0);
            [l, t, r, b] = [cx - hw, cy - hh, cx + hw, cy + hh];
        }
        self.id += 1;
        let xfrm = format!("<a:xfrm{}><a:off x=\"{l:.0}\" y=\"{t:.0}\"/><a:ext cx=\"{:.0}\" cy=\"{:.0}\"/></a:xfrm>", turned(turn, flags), r - l, b - t);
        let picture = |i: i32| -> Option<String> {
            let k = usize::try_from(i).ok()?.checked_sub(1)?;
            self.pictures.get(k)?.as_ref().map(|_| format!("p{k}"))
        };
        if kind == 75 || what == 8 {
            let pic = p.get(0x104).and_then(picture)?;
            let crop = escher::crop(&p);
            let look = p.flag(0x1FF, 3) == Some(true);
            if alone && crop.is_empty() && turn == 0.0 && flags & 0xC0 == 0 && !look && call.is_empty() {
                return Some(format!("plain:{}", &pic[1..]));
            }
            let line = if look { escher::fill_and_line(kind, &p, &|c| self.color(c), &|_| None).replacen("<a:noFill/>", "", 1) } else { String::new() };
            let pic = format!(
                "<xdr:pic macro=\"{call}\"><xdr:nvPicPr>{}<xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"{pic}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{line}</xdr:spPr></xdr:pic>",
                escher::names(self.id, &p, "Picture")
            );
            if !alone {
                return Some(pic);
            }
            // Alone it goes in a group, because a sheet has only plain pictures.
            return Some(format!("<xdr:grpSp><xdr:nvGrpSpPr>{4}<xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x=\"{0:.0}\" y=\"{1:.0}\"/><a:ext cx=\"{2:.0}\" cy=\"{3:.0}\"/><a:chOff x=\"{0:.0}\" y=\"{1:.0}\"/><a:chExt cx=\"{2:.0}\" cy=\"{3:.0}\"/></a:xfrm></xdr:grpSpPr>{pic}</xdr:grpSp>", e[0], e[1], (e[2] - e[0]).max(1.0), (e[3] - e[1]).max(1.0), escher::names(self.id, &p, "Picture")));
        }
        let look = escher::fill_and_line(kind, &p, &|c| self.color(c), &picture);
        // WordArt: its letters have the fill.
        if let Some(art) = p.text(0xC0).filter(|_| (24..32).contains(&kind) || (136..176).contains(&kind)) {
            let size = f64::from(p.get(0xC3).unwrap_or(36 << 16)) / 65536.0;
            let font = p.text(0xC5).map(|f| format!("<a:latin typeface=\"{}\"/>", esc(&f))).unwrap_or_default();
            let fill = look.split("<a:ln").next().unwrap_or("");
            return Some(format!(
                "<xdr:sp macro=\"{call}\" textlink=\"\"><xdr:nvSpPr>{}<xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr><xdr:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\"/><a:p><a:pPr algn=\"ctr\"/><a:r><a:rPr sz=\"{:.0}\">{fill}{font}</a:rPr><a:t>{}</a:t></a:r></a:p></xdr:txBody></xdr:sp>",
                escher::names(self.id, &p, "WordArt"),
                (size * 100.0).clamp(100.0, 400_000.0),
                esc(&art)
            ));
        }
        let body = text.map(|t| self.body(t, &p)).unwrap_or_default();
        Some(format!(
            "<xdr:sp macro=\"{call}\" textlink=\"\"><xdr:nvSpPr>{}<xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr>{xfrm}{}{look}</xdr:spPr>{body}</xdr:sp>",
            escher::names(self.id, &p, "Shape"),
            escher::geometry(kind, &p)
        ))
    }

    fn body(&self, t: &Text, p: &Props) -> String {
        let inset = |id: u16, usual: i32| p.get(id).unwrap_or(usual).clamp(0, 10_000_000);
        let mut s = format!(
            "<xdr:txBody><a:bodyPr wrap=\"{}\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{}\"{}/>",
            if p.get(0x85) == Some(2) { "none" } else { "square" },
            inset(0x81, 91_440),
            inset(0x82, 45_720),
            inset(0x83, 91_440),
            inset(0x84, 45_720),
            match t.flags >> 4 & 7 { 2 => "ctr", 3 => "b", _ => "t" },
            match t.turn { 1 => " vert=\"wordArtVert\"", 2 => " vert=\"vert270\"", 3 => " vert=\"vert\"", _ => "" }
        );
        let align = match t.flags >> 1 & 7 { 2 => "ctr", 3 => "r", 4 => "just", _ => "l" };
        let mut start = 0;
        for line in t.units.split(|u| matches!(u, 10 | 13)) {
            s += &format!("<a:p><a:pPr algn=\"{align}\"/>");
            let end = start + line.len();
            // The runs that begin before the end of the line.
            let mut cuts: Vec<(usize, usize)> = t.runs.iter().filter(|r| r.0 < end).copied().collect();
            let first = cuts.iter().rposition(|r| r.0 <= start).unwrap_or(0);
            cuts.drain(..first);
            if cuts.first().is_none_or(|c| c.0 > start) {
                cuts.insert(0, (start, t.runs.first().map_or(0, |r| r.1)));
            }
            for (k, (from, font)) in cuts.iter().enumerate() {
                let to = cuts.get(k + 1).map_or(end, |c| c.0);
                let part = t.units.get((*from).max(start)..to).unwrap_or(&[]);
                let words = String::from_utf16_lossy(part);
                if words.is_empty() {
                    continue;
                }
                let f = self.looks.text_font(*font);
                let color = if f.color == 0 { String::new() } else { format!("<a:solidFill><a:srgbClr val=\"{:06X}\"/></a:solidFill>", f.color & 0xFF_FFFF) };
                s += &format!(
                    "<a:r><a:rPr sz=\"{}\"{}{}{}{}>{color}<a:latin typeface=\"{}\"/></a:rPr><a:t>{}</a:t></a:r>",
                    u32::from(f.size.max(2)) * 50,
                    if f.bold { " b=\"1\"" } else { "" },
                    if f.italic { " i=\"1\"" } else { "" },
                    if f.underline { " u=\"sng\"" } else { "" },
                    if f.strike { " strike=\"sngStrike\"" } else { "" },
                    esc(f.font.as_deref().unwrap_or("Arial")),
                    esc(&words)
                );
            }
            s += "</a:p>";
            start = end + 1;
        }
        s + "</xdr:txBody>"
    }
}

/// The attributes for a turn in degrees and for the mirrored sides.
fn turned(degrees: f64, flags: i32) -> String {
    let mut s = String::new();
    if degrees != 0.0 {
        s += &format!(" rot=\"{:.0}\"", degrees * 60_000.0);
    }
    if flags & 0x40 != 0 {
        s += " flipH=\"1\"";
    }
    if flags & 0x80 != 0 {
        s += " flipV=\"1\"";
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ver: u16, inst: u16, kind: u16, body: &[u8]) -> Vec<u8> {
        let mut v = (inst << 4 | ver).to_le_bytes().to_vec();
        v.extend(kind.to_le_bytes());
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        v
    }

    /// A shape with its place in the cells, and an object.
    fn shape(id: u32, row: u16) -> Vec<u8> {
        let mut body = rec(2, 201, 0xF00A, &[id.to_le_bytes(), 0xA00u32.to_le_bytes()].concat());
        let place: Vec<u8> = [0, 1, 0, row, 0, 3, 0, row + 2, 0].iter().flat_map(|v: &u16| v.to_le_bytes()).collect();
        body.extend(rec(0, 0, 0xF010, &place));
        body.extend(rec(0, 0, 0xF011, &[]));
        rec(15, 0, 0xF004, &body)
    }

    fn object(kind: u16, id: u16, more: &[(u16, &[u8])]) -> Vec<u8> {
        let mut v = [0x15u16, 0x12, kind, id, 0x4011].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        v.resize(22, 0);
        for (part, body) in more.iter().chain(&[(0, &[][..])]) {
            v.extend(part.to_le_bytes());
            v.extend((body.len() as u16).to_le_bytes());
            v.extend(*body);
        }
        v
    }

    #[test]
    fn controls_know_their_macro_state_and_list() {
        let head = rec(15, 0, 0xF004, &rec(2, 0, 0xF00A, &[1024u32.to_le_bytes(), 5u32.to_le_bytes()].concat()));
        let group = rec(15, 0, 0xF003, &[head, shape(1025, 1), shape(1026, 4), shape(1027, 7), shape(1028, 10)].concat());
        let mut d = XlsDraw::default();
        d.record(Some(0), 0xEC, &rec(15, 0, 0xF002, &group));
        // The formula of a macro: 5 bytes of tokens, which name the second name.
        let call = [5, 0, 0, 0, 0, 0, 0x23, 2, 0, 0, 0, 0];
        d.record(Some(0), 0x5D, &object(7, 1, &[(4, &call)]));
        d.record(Some(0), 0x5D, &object(0x0B, 2, &[(0x0A, &[0; 12]), (0x12, &[1, 0, 0, 0, 0, 0, 0, 0])]));
        // A list on A1:A2, and its second row is chosen. The length of this part is wrong in all files.
        let list = [16, 0, 9, 0, 0, 0, 0, 0, 0x25, 0, 0, 1, 0, 0, 0xC0, 0, 0xC0, 0, 2, 0, 2, 0, 0, 0];
        d.record(Some(0), 0x5D, &object(0x14, 3, &[(0x0C, &[0; 20]), (0x13, &list)]));
        // The arrow of a filter does not show.
        let mut arrow = object(0x14, 4, &[]);
        arrow[9] |= 1;
        d.record(Some(0), 0x5D, &arrow);

        let mut links = Links::default();
        links.add_name("Rate".into(), false);
        links.add_name("Print_All".into(), false);
        let mut s = Sheet::default();
        s.set(0, 0, "Red");
        s.set(1, 0, "Green");
        let mut book = [s];
        d.put(&mut book, &Looks::default(), &links, &|| None);
        let o = &book[0].objects;
        let text = |k: usize| o[k].shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.trim().to_string())).collect::<String>();
        assert_eq!(o.len(), 3);
        assert_eq!(o[0].press, Some(Press::Named("[0]!Print_All".into())));
        assert_eq!((o[1].press.clone(), o[1].shapes.len()), (None, 2));
        assert_eq!(text(2), "Green");
    }
}
