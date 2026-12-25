//! What floats over the cells of an Excel 97 to 2003 workbook (.xls): shapes, text boxes, groups, pictures and the text of
//! notes. They become the drawing part that an .xlsx file has, and are read from there.

use crate::escher::{self, i32_at, records, u16_at, Props, Rec};
use crate::sheet::{Place, Sheet, SheetPic};
use crate::xls_chart::Chart;
use crate::xls_look::Looks;
use crate::xml::esc;
use std::collections::HashMap;

/// The records of one sheet that say what is over its cells.
#[derive(Default)]
struct Over {
    shapes: Vec<u8>,
    /// Kind and number of each object, in the order of the shapes that have data of the program.
    objects: Vec<(u16, u16)>,
    texts: Vec<Text>,
    /// The charts by the place of their object in the list.
    charts: HashMap<usize, Chart>,
    /// Row, column, number of the object, author.
    notes: Vec<(u32, u32, u16, String)>,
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
            (0x5D, _) => o.objects.push((u16_at(b, 4).unwrap_or(0), u16_at(b, 6).unwrap_or(0))),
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
    pub fn put(self, sheets: &mut [Sheet], looks: &Looks) {
        let pictures = escher::pictures(&self.store);
        let mut usual = Props::default();
        if let Some(top) = records(&self.store, 0, self.store.len()).first() {
            for r in records(&self.store, top.body, top.end).iter().filter(|r| r.kind == 0xF00B) {
                usual.read(&self.store, r);
            }
        }
        for (i, over) in self.sheets {
            let Some(sheet) = sheets.get_mut(i) else { continue };
            let mut w = Writer { b: &over.shapes, over: &over, looks, usual: &usual, pictures: &pictures, objects: 0, texts: 0, id: 1, plain: Vec::new(), charts: Vec::new(), said: HashMap::new(), left: 20_000 };
            let list: String = {
                let sheet: &Sheet = sheet;
                records(w.b, 0, w.b.len()).into_iter().filter(|r| r.kind == 0xF002).flat_map(|r| records(w.b, r.body, r.end)).filter(|r| r.kind == 0xF003).map(|r| w.sheet(&r, sheet)).collect()
            };
            let (plain, said, charts) = (w.plain, w.said, w.charts);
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
        self.objects += usize::from(own.iter().any(|k| k.kind == 0xF011));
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
            self.over.objects.get(self.objects - 1).copied().unwrap_or_default()
        });
        let text = own.iter().any(|k| k.kind == 0xF00D).then(|| {
            self.texts += 1;
            self.over.texts.get(self.texts - 1)
        }).flatten();
        if let (Some(t), Some((_, id))) = (text, object) {
            self.said.insert(id, String::from_utf16_lossy(&t.units));
        }
        // The patriarch, deleted ones, the background; notes and the arrows of filters.
        let what = object.map_or(0, |o| o.0);
        if flags & 0x40C != 0 || matches!(what, 0x19 | 0x14) {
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
            if alone && crop.is_empty() && turn == 0.0 && flags & 0xC0 == 0 && !look {
                return Some(format!("plain:{}", &pic[1..]));
            }
            let line = if look { escher::fill_and_line(kind, &p, &|c| self.color(c), &|_| None).replacen("<a:noFill/>", "", 1) } else { String::new() };
            let pic = format!(
                "<xdr:pic><xdr:nvPicPr>{}<xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"{pic}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{line}</xdr:spPr></xdr:pic>",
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
                "<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr>{}<xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr><xdr:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\"/><a:p><a:pPr algn=\"ctr\"/><a:r><a:rPr sz=\"{:.0}\">{fill}{font}</a:rPr><a:t>{}</a:t></a:r></a:p></xdr:txBody></xdr:sp>",
                escher::names(self.id, &p, "WordArt"),
                (size * 100.0).clamp(100.0, 400_000.0),
                esc(&art)
            ));
        }
        let mark = match what {
            0x0B => "\u{2610} ",
            0x0C => "\u{25CB} ",
            _ => "",
        };
        let body = text.map(|t| self.body(t, &p, mark)).unwrap_or_default();
        Some(format!(
            "<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr>{}<xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr>{xfrm}{}{look}</xdr:spPr>{body}</xdr:sp>",
            escher::names(self.id, &p, "Shape"),
            escher::geometry(kind, &p)
        ))
    }

    fn body(&self, t: &Text, p: &Props, mark: &str) -> String {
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
        for (n, line) in t.units.split(|u| matches!(u, 10 | 13)).enumerate() {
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
                if words.is_empty() && mark.is_empty() {
                    continue;
                }
                let f = self.looks.text_font(*font);
                let color = if f.color == 0 { String::new() } else { format!("<a:solidFill><a:srgbClr val=\"{:06X}\"/></a:solidFill>", f.color & 0xFF_FFFF) };
                s += &format!(
                    "<a:r><a:rPr sz=\"{}\"{}{}{}{}>{color}<a:latin typeface=\"{}\"/></a:rPr><a:t>{}{}</a:t></a:r>",
                    u32::from(f.size.max(2)) * 50,
                    if f.bold { " b=\"1\"" } else { "" },
                    if f.italic { " i=\"1\"" } else { "" },
                    if f.underline { " u=\"sng\"" } else { "" },
                    if f.strike { " strike=\"sngStrike\"" } else { "" },
                    esc(f.font.as_deref().unwrap_or("Arial")),
                    if n == 0 && k == 0 { mark } else { "" },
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
