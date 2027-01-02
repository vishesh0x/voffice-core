//! Where the text of a paragraph stands, as its file says it: indents, tab stops, line heights, lines and colours around it, and
//! the number of a list. The app asks for the paragraphs that it shows.

use crate::doc_around::DocAround;
use crate::doc::{drawings_out, pieces_out, table_out, DocDrawing, DocEdge, DocKept, DocPiece, DocTable};
use documents_core::doc as d;
use documents_core::doc::geo;

/// A tab stop, in points from the left edge of the column.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocStop {
    pub at: f32,
    /// 0 left, 1 centre, 2 right, 3 decimal.
    pub kind: u8,
    /// What fills the space of the tab: one letter, or nothing.
    pub lead: String,
}

/// A line at one side of a paragraph; a width of 0 is no line.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocRule {
    pub width: f32,
    /// ARGB, 0 for the colour of the text.
    pub color: i32,
    /// From the line to the text.
    pub space: f32,
    /// 0 one line, 1 double, 2 dashed, 3 dotted.
    pub kind: u8,
}

/// How the number or the bullet of a list of the file looks, where that is not the look of the text ("" and 0: as the text).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocMark {
    /// What comes after it: 0 a tab, 1 a space, 2 nothing.
    pub after: u8,
    /// It stands with its start (0), its middle (1) or its end (2) on its place.
    pub align: i32,
    /// The least room between it and the text.
    pub gap: f32,
    pub font: String,
    pub size: f32,
    pub color: i32,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

/// The place of a paragraph after its style, its list and the paragraph itself had their say. Lengths are in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocParaPlace {
    /// From the edges of the column to the text.
    pub left: f32,
    pub right: f32,
    /// From `left` to the first line (below 0: a hanging indent). The number of a list stands there.
    pub first: f32,
    pub stops: Vec<DocStop>,
    /// A line height that does not follow the font: 0 none, 1 exactly `line`, 2 at least `line`.
    pub line_kind: u8,
    pub line: f32,
    /// Top, left, bottom, right.
    pub rules: Vec<DocRule>,
    /// The colour behind the paragraph, ARGB (0: none).
    pub shade: i32,
    /// The lines start at the right. None: the text says it.
    pub rtl: Option<bool>,
    /// The list of the file that gives the number. None: a list of the app, or no list.
    pub mark: Option<DocMark>,
    /// Its large first letters, where `DocPara::drop_cap` says that it has them.
    pub drop: DocDrop,
    /// Each line is as high as one or more lines of a grid of this height, in points, with its letters in the middle (0: no grid).
    pub grid: f32,
}

/// The large first letters of a paragraph. Those that the app makes are as `doc_drop` says.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocDrop {
    /// As high as so many lines.
    pub lines: u8,
    /// How many letters; 0: the first word.
    pub letters: u8,
    /// The room between them and the text, in points.
    pub gap: f32,
    /// They stand in the margin, and the lines keep their width.
    pub margin: bool,
}

fn drop_out(d: geo::DropCap) -> DocDrop {
    DocDrop { lines: d.lines, letters: d.letters, gap: d.gap, margin: d.margin }
}

/// The large first letters of a paragraph that no file gives.
#[uniffi::export]
pub fn doc_drop() -> DocDrop {
    drop_out(geo::DropCap::default())
}

/// How many UTF-16 units at the start of `text` are large.
#[uniffi::export]
pub fn doc_drop_len(drop: DocDrop, text: String) -> u32 {
    let n = geo::DropCap { letters: drop.letters, ..Default::default() }.len(&text);
    text.chars().take(n).map(|c| c.len_utf16() as u32).sum()
}

/// A paragraph as the app has it now.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocAsk {
    /// The paragraph of the file, from 1, as in `DocPara::kept`.
    pub kept: u32,
    pub style: u8,
    pub style_id: Option<String>,
    pub level: i32,
    pub indent: f32,
    pub first_line: f32,
    pub line: Option<f32>,
}

/// A cell of a table of the file, as far as it is not as the table says.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocCellPlace {
    pub row: u32,
    pub col: u32,
    /// The room around its text: top, left, bottom, right. Empty: that of the table.
    pub pads: Vec<f32>,
    /// Its own lines: top, left, bottom, right; one with a width below 0 is that of the table. Empty: all are.
    pub edges: Vec<DocEdge>,
    /// The places of its paragraphs, in step with `DocRichCell::paras`, and their numbers.
    pub paras: Vec<DocParaPlace>,
    pub labels: Vec<String>,
    /// The charts, shapes and groups in it.
    pub art: Vec<DocCellArt>,
}

/// What `DocPara` has in `drawings` and `piece`, for a paragraph of a cell. The left edge of the text of the cell is that of the
/// sheet, and a place on the sheet is one in the cell.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocCellArt {
    pub para: u32,
    pub drawings: Vec<DocDrawing>,
    pub piece: Option<DocPiece>,
}

/// A row with a height of its own.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocRowHeight {
    pub row: u32,
    pub height: f32,
    /// Not higher, also for more text.
    pub exact: bool,
}

/// Where a table of the file stands, and the room in its cells. Lengths are in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocTablePlace {
    /// The size that `cells` and `heights` count in.
    pub rows: u32,
    pub cols: u32,
    /// From the left edge of the text to the table (for `align` 0).
    pub x: f32,
    pub align: i32,
    /// 0: the width of the text.
    pub width: f32,
    /// The room in its cells: top, left, bottom, right.
    pub pads: Vec<f32>,
    /// `DocTable::cell_pad` of the file: with another one, the user has set the room.
    pub cell_pad: f32,
    /// The space over and under it.
    pub over: f32,
    pub under: f32,
    /// The first column is at the right.
    pub rtl: bool,
    pub heights: Vec<DocRowHeight>,
    /// Rows that do not go on over two pages.
    pub whole: Vec<u32>,
    pub cells: Vec<DocCellPlace>,
    /// The table stands on the page like a picture, and the text goes around it.
    #[uniffi(default = None)]
    pub around: Option<DocAround>,
}

/// A table in a cell. The cell itself has the text of it as paragraphs, for the editor.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocInnerTable {
    pub row: u32,
    pub col: u32,
    /// The first of `DocRichCell::paras` that is of this table, and how many are.
    pub at: u32,
    pub count: u32,
    pub table: DocTable,
    pub place: Option<DocTablePlace>,
    /// Leads to the tables in its own cells.
    pub path: Vec<u32>,
}

/// What holds for all paragraphs of a document.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocSpacing {
    /// The space between two paragraphs is that under the first and that over the second together; else the larger of both.
    pub add: bool,
    /// The distance of the tab stops that no paragraph sets.
    pub tab: f32,
    /// A page break leaves out the space over the first paragraph of its page.
    pub skip_top: bool,
    /// The first paragraph of the document, of a section and after a page break has no space over it.
    pub bare_top: bool,
}

/// Where a tab ends and what fills it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocTabEnd {
    pub to: f32,
    pub lead: String,
}

fn stop_out(s: &geo::Stop) -> DocStop {
    DocStop {
        at: s.at,
        kind: match s.kind { geo::StopKind::Left | geo::StopKind::Clear => 0, geo::StopKind::Centre => 1, geo::StopKind::Right => 2, geo::StopKind::Decimal => 3 },
        lead: s.lead.map(String::from).unwrap_or_default(),
    }
}

fn stop_in(s: &DocStop) -> geo::Stop {
    geo::Stop {
        at: s.at,
        kind: match s.kind { 1 => geo::StopKind::Centre, 2 => geo::StopKind::Right, 3 => geo::StopKind::Decimal, _ => geo::StopKind::Left },
        lead: s.lead.chars().next(),
    }
}

/// `grid`: that of the page.
fn place_out(p: geo::Place, drop: Option<geo::DropCap>, grid: f32) -> DocParaPlace {
    let (line_kind, line) = match p.line {
        None => (0, 0.0),
        Some(geo::LineRule::Exact(v)) => (1, v),
        Some(geo::LineRule::AtLeast(v)) => (2, v),
    };
    DocParaPlace {
        left: p.left,
        right: p.right,
        first: p.first,
        stops: p.stops.iter().map(stop_out).collect(),
        line_kind,
        line,
        rules: p.rules.iter().map(|r| DocRule { width: r.width, color: r.color, space: r.space, kind: r.kind }).collect(),
        shade: p.shade,
        rtl: p.rtl,
        mark: p.level.map(|l| DocMark { after: l.after, align: l.align, gap: l.gap, font: l.font, size: l.size, color: l.color, bold: l.bold, italic: l.italic }),
        drop: drop_out(drop.unwrap_or_default()),
        grid: if p.on_grid { grid } else { 0.0 },
    }
}

/// The paragraph of the file with what the app changed since.
fn now(old: &d::Para, ask: &DocAsk) -> d::Para {
    let mut p = d::Para { style: d::PStyle::from_index(ask.style), style_id: ask.style_id.clone(), level: ask.level, ..old.clone() };
    let mut g = old.geo.as_deref().cloned().unwrap_or_default();
    if ask.level != old.level && g.list.is_some() {
        // The new level of its list says where the item stands.
        (p.indent, p.first_line, g.left, g.first) = (0.0, 0.0, None, None);
    }
    if ask.indent != old.indent {
        (p.indent, g.left) = (ask.indent, Some(ask.indent));
    }
    if ask.first_line != old.first_line {
        (p.first_line, g.first) = (ask.first_line, Some(ask.first_line));
    }
    if ask.line != old.line {
        (p.line, g.line) = (ask.line, None);
    }
    p.geo = g.packed();
    p
}

impl DocKept {
    /// The mark of a bullet list at a level.
    fn bullet(&self, level: i32) -> String {
        self.doc.looks.bullets.get(level.max(0) as usize).filter(|m| !m.is_empty()).cloned().unwrap_or_else(|| d::lists::bullet(level).to_string())
    }
}

#[uniffi::export]
impl DocKept {
    /// The place of a paragraph of the file, or of a part of one, as the app has it now.
    pub fn place(&self, ask: DocAsk) -> Option<DocParaPlace> {
        let old = self.doc.paras.get((ask.kept as usize).wrapping_sub(1))?;
        let p = now(old, &ask);
        (!p.is_block()).then(|| place_out(geo::place(&p, &self.doc.looks.of(&p)), p.drop(), self.grid_at(ask.kept as usize - 1)))
    }

    /// The number or the bullet of each paragraph, "" where it has none. The lists go in step: the style, the level, whether it is a
    /// block, `DocPara::start` and `DocPara::kept` of each paragraph. Headings that the file numbers have their number too.
    pub fn labels(&self, styles: Vec<i32>, levels: Vec<i32>, blocks: Vec<bool>, starts: Vec<i32>, kepts: Vec<i32>) -> Vec<String> {
        let at = |v: &[i32], i: usize| v.get(i).copied().unwrap_or(0);
        let paras: Vec<d::Para> = styles
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut p = d::Para::new(d::PStyle::from_index((*s).clamp(0, 255) as u8), Vec::new());
                p.level = at(&levels, i);
                p.start = at(&starts, i);
                if blocks.get(i).copied().unwrap_or(false) {
                    // Any block will do: it only ends a list.
                    p.text_box = Some(d::TextBox { text: String::new(), shape: 0, fill: 0 });
                } else if let Some(o) = (at(&kepts, i) as usize).checked_sub(1).and_then(|k| self.doc.paras.get(k)) {
                    // A heading keeps its number only as the heading that it was.
                    if d::lists::is_list(&p) || o.style == p.style {
                        p.geo = o.geo.clone();
                    }
                }
                p
            })
            .collect();
        geo::labels(&paras, &|l| self.bullet(l))
    }

    /// The place of a table of the file (`DocPara::kept`). None: the rules of the app.
    pub fn table_place(&self, kept: u32) -> Option<DocTablePlace> {
        self.place_of(self.doc.paras.get((kept as usize).wrapping_sub(1))?.table.clone()?)
    }

    /// The tables in the cells of a table of the file, or in those of the table in a cell that `path` leads to.
    pub fn inner_tables(&self, kept: u32, path: Vec<u32>) -> Vec<DocInnerTable> {
        self.doc.paras.get((kept as usize).wrapping_sub(1)).and_then(|p| p.table.as_ref()).map_or(Vec::new(), |t| self.inner_of(t, &path))
    }

    pub fn spacing(&self) -> DocSpacing {
        let l = &self.doc.looks;
        DocSpacing { add: l.add_space, tab: if l.tab > 0.0 { l.tab } else { 36.0 }, skip_top: l.skip_top, bare_top: l.bare_top }
    }
}

impl DocKept {
    /// The charts, shapes and groups of paragraphs on this page.
    pub(crate) fn art_of(&self, ps: &[d::Para], page: d::PageSetup) -> Vec<DocCellArt> {
        if ps.iter().all(|p| p.geo.is_none() && p.objects.is_empty() && p.image.is_none() && p.text_box.is_none() && p.runs.iter().all(|r| r.art.is_none() && r.object.is_none())) {
            return Vec::new();
        }
        let inside = d::Looks { page, ..self.doc.looks.clone() };
        ps.iter()
            .zip(pieces_out(ps, &inside))
            .enumerate()
            .map(|(i, (p, piece))| DocCellArt { para: i as u32, drawings: drawings_out(p, &inside), piece })
            .filter(|a| !a.drawings.is_empty() || a.piece.is_some())
            .collect()
    }

    /// The height of the lines of the page that paragraph `i` of the file stands on (0: they have none).
    fn grid_at(&self, i: usize) -> f32 {
        let all = self.grids.get_or_init(|| {
            let pages = self.doc.section_pages();
            let ends = self.doc.paras.iter().enumerate().filter(|(_, p)| p.section_break).map(|(i, _)| i).chain([usize::MAX]);
            if pages.iter().all(|p| p.grid() == 0.0) { Vec::new() } else { ends.zip(pages.iter().map(|p| p.grid())).collect() }
        });
        all.iter().find(|(end, _)| i <= *end).map_or(0.0, |g| g.1)
    }

    /// The places of the paragraphs of a cell, without its objects.
    pub(crate) fn cell_of(&self, row: u32, col: u32, ps: &[d::Para]) -> DocCellPlace {
        DocCellPlace {
            row,
            col,
            pads: Vec::new(),
            edges: Vec::new(),
            paras: ps.iter().map(|p| place_out(geo::place(p, &self.doc.looks.of(p)), p.drop(), if self.doc.looks.grid_cells { self.grid_at(0) } else { 0.0 })).collect(),
            labels: geo::labels(ps, &|l| self.bullet(l)),
            art: Vec::new(),
        }
    }

    /// The tables in the cells of `t`, or in those of the table in a cell that `path` leads to.
    pub(crate) fn inner_of(&self, mut t: &d::Table, path: &[u32]) -> Vec<DocInnerTable> {
        for k in path.chunks_exact(3) {
            let inner = t.rich.iter().find(|(key, _)| *key == (k[0], k[1])).and_then(|(_, ps)| ps.get(k[2] as usize)?.table.as_ref());
            let Some(inner) = inner else { return Vec::new() };
            t = inner;
        }
        let mut out = Vec::new();
        for ((row, col), ps) in &t.rich {
            let mut at = 0;
            for (i, p) in ps.iter().enumerate() {
                let count = d::Table::without_tables(vec![p.clone()]).len() as u32;
                if let Some(inner) = &p.table {
                    let path = path.iter().copied().chain([*row, *col, i as u32]).collect();
                    out.push(DocInnerTable { row: *row, col: *col, at, count, table: table_out(inner.clone()), place: self.place_of(inner.clone()), path });
                }
                at += count;
            }
        }
        out
    }

    fn place_of(&self, mut t: d::Table) -> Option<DocTablePlace> {
        // The app has no tables in cells: it shows their text.
        t.flatten_cells();
        let g = t.place.clone()?;
        let looks = &self.doc.looks;
        let (shares, cols) = (t.fractions(), t.col_count());
        // The objects of a cell stand in it as those of the text do on the page.
        let art = |row: u32, col: u32, ps: &[d::Para]| {
            let over = t.spans.iter().find(|(k, _)| *k == (row, col)).map_or(1, |(_, s)| s.1.max(1) as usize);
            let (from, pads) = (col as usize, g.pads_at(row as usize, col as usize));
            let share: f32 = shares.get(from..(from + over).min(cols)).map_or(1.0, |s| s.iter().sum());
            let wide = if g.width > 0.0 { g.width } else { looks.page.text_width() };
            let w = (wide * share - pads[1] - pads[3]).max(1.0);
            self.art_of(ps, d::PageSetup { w, left: 0.0, right: 0.0, top: 0.0, cols: 1, ..looks.page.clone() })
        };
        let mut cells: Vec<DocCellPlace> = t
            .rich
            .iter()
            .map(|((row, col), ps)| DocCellPlace { art: art(*row, *col, ps), ..self.cell_of(*row, *col, ps) })
            .collect();
        let mut at = |row: u32, col: u32, set: &dyn Fn(&mut DocCellPlace)| match cells.iter_mut().find(|c| (c.row, c.col) == (row, col)) {
            Some(c) => set(c),
            None => {
                let mut c = DocCellPlace { row, col, pads: Vec::new(), edges: Vec::new(), paras: Vec::new(), labels: Vec::new(), art: Vec::new() };
                set(&mut c);
                cells.push(c);
            }
        };
        for ((r, c), p) in &g.cell_pads {
            at(*r, *c, &|x| x.pads = p.to_vec());
        }
        for ((r, c), e) in &g.edges {
            at(*r, *c, &|x| x.edges = e.iter().map(|e| e.map_or(DocEdge { width: -1.0, color: 0 }, |e| DocEdge { width: e.width, color: e.color })).collect());
        }
        Some(DocTablePlace {
            rows: t.rows.len() as u32,
            cols: t.col_count() as u32,
            x: g.x,
            align: g.align,
            width: g.width,
            pads: g.pads.to_vec(),
            cell_pad: t.cell_pad,
            over: g.over,
            under: g.under,
            rtl: g.rtl,
            heights: g.heights.iter().map(|h| DocRowHeight { row: h.0, height: h.1, exact: h.2 }).collect(),
            whole: g.whole.clone(),
            cells,
            around: g.float.map(|f| DocAround { x: f.x.into(), y: f.y.into(), room: f.room.to_vec(), side: 0 }),
        })
    }
}

/// The end of a tab at `x` in a paragraph with `place`; see `documents_core::doc::geo::tab_end`.
#[uniffi::export]
pub fn doc_tab_end(place: DocParaPlace, x: f32, every: f32, width: f32, rest: f32, whole: f32) -> DocTabEnd {
    let p = geo::Place { left: place.left, right: place.right, first: place.first, stops: place.stops.iter().map(stop_in).collect(), ..Default::default() };
    let e = geo::tab_end(&p, x, every, width, rest, whole);
    DocTabEnd { to: e.to, lead: e.lead.map(String::from).unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{doc_whole, read_docx, DocData};
    use documents_core::slides::model::write_entries;

    fn docx(styles: &str, numbering: &str, body: &str) -> DocData {
        const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"";
        let rel = |id: &str, ty: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}\" Target=\"{to}\"/>");
        let rels = |r: String| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{r}</Relationships>");
        let parts = [
            ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_string()),
            ("_rels/.rels", rels(rel("rId1", "officeDocument", "word/document.xml"))),
            ("word/_rels/document.xml.rels", rels(rel("rId1", "styles", "styles.xml") + &rel("rId2", "numbering", "numbering.xml"))),
            ("word/styles.xml", format!("<w:styles {W}>{styles}</w:styles>")),
            ("word/numbering.xml", format!("<w:numbering {W}>{numbering}</w:numbering>")),
            ("word/document.xml", format!("<w:document {W}><w:body>{body}<w:sectPr/></w:body></w:document>")),
        ];
        let e: Vec<(String, Vec<u8>)> = parts.into_iter().map(|(n, x)| (n.to_string(), x.into_bytes())).collect();
        read_docx(write_entries(&e, false), false, false).unwrap()
    }

    fn p(pr: &str, text: &str) -> String {
        format!("<w:p><w:pPr>{pr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    }

    fn ask(d: &DocData, i: usize) -> DocAsk {
        let p = &d.paras[i];
        DocAsk { kept: p.kept, style: p.style, style_id: p.style_id.clone(), level: p.level, indent: p.indent, first_line: p.first_line, line: p.line }
    }

    fn place(d: &DocData, i: usize) -> DocParaPlace {
        d.kept.as_ref().unwrap().place(ask(d, i)).unwrap()
    }

    fn labels(d: &DocData) -> Vec<String> {
        let of = |f: fn(&crate::doc::DocPara) -> i32| d.paras.iter().map(f).collect::<Vec<_>>();
        d.kept.as_ref().unwrap().labels(of(|p| p.style.into()), of(|p| p.level), d.paras.iter().map(|p| p.table.is_some()).collect(), of(|p| p.start), of(|p| p.kept as i32))
    }

    const LIST: &str = "<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"3\"/><w:numFmt w:val=\"upperRoman\"/><w:lvlText w:val=\"(%1)\"/><w:pPr><w:ind w:left=\"1440\" w:hanging=\"720\"/></w:pPr><w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr></w:lvl><w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:suff w:val=\"space\"/><w:lvlText w:val=\"%1.%2\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>";
    const ITEM: &str = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>";

    #[test]
    fn lines_stand_on_the_grid_of_their_page() {
        let sect = |grid: &str| format!("<w:sectPr>{grid}</w:sectPr>");
        let on = "<w:docGrid w:type=\"lines\" w:linePitch=\"312\"/>";
        let style = "<w:style w:type=\"paragraph\" w:styleId=\"N\"><w:name w:val=\"N\"/><w:pPr><w:snapToGrid w:val=\"0\"/></w:pPr></w:style>";
        let body = p("", "a") + &p("<w:snapToGrid w:val=\"0\"/>", "b") + &p("<w:pStyle w:val=\"N\"/>", "c") + &p("<w:pStyle w:val=\"N\"/><w:snapToGrid/>", "d") + &p(&sect(on), "e") + &p(&sect("<w:docGrid w:linePitch=\"360\"/>"), "f") + &p("", "g");
        let d = docx(style, "", &body);
        assert_eq!((0..7).map(|i| place(&d, i).grid).collect::<Vec<_>>(), [15.6, 0.0, 0.0, 15.6, 15.6, 0.0, 0.0]);
        // Lines in a table do not, where the file does not ask for it.
        let table = "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>".to_string() + &p(&sect(on), "") + &p("", "g");
        let d = docx("", "", &table);
        let grid = |k: &DocKept| k.cell_of(0, 0, d.paras[0].table.as_ref().map(|_| k.doc.paras[0].table.as_ref().unwrap().rich_at(0, 0).unwrap()).unwrap()).paras[0].grid;
        let k = d.kept.as_ref().unwrap();
        assert_eq!(grid(k), 0.0);
        let mut doc = k.doc.clone();
        doc.looks.grid_cells = true;
        assert_eq!(grid(&DocKept { doc, grids: Default::default() }), 15.6);
    }

    #[test]
    fn a_paragraph_has_its_large_first_letters() {
        let d = docx("", "", &(p("<w:framePr w:dropCap=\"margin\" w:lines=\"4\" w:hSpace=\"60\" w:wrap=\"around\"/>", "Sm") + &p("", "all") + &p("", "b")));
        let a = place(&d, 0).drop;
        assert_eq!((d.paras.len(), d.paras[0].drop_cap, a.clone()), (2, true, DocDrop { lines: 4, letters: 2, gap: 3.0, margin: true }));
        assert_eq!((place(&d, 1).drop, d.paras[1].drop_cap), (doc_drop(), false));
        assert_eq!(doc_drop_len(a, "\u{1F600}x y".into()), 3);
        assert_eq!(doc_drop_len(DocDrop { letters: 0, ..doc_drop() }, "\u{1F600}x y".into()), 3);
        assert_eq!(doc_drop_len(doc_drop(), String::new()), 0);
    }

    #[test]
    fn a_paragraph_has_its_indents_stops_lines_and_colour() {
        let d = docx(
            "<w:style w:type=\"paragraph\" w:styleId=\"S\"><w:name w:val=\"S\"/><w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"720\"/><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9000\"/></w:tabs><w:ind w:right=\"400\"/><w:shd w:val=\"clear\" w:fill=\"FFFF00\"/></w:pPr></w:style>",
            "",
            &(p("<w:pStyle w:val=\"S\"/><w:pBdr><w:bottom w:val=\"double\" w:sz=\"8\" w:space=\"4\" w:color=\"00FF00\"/></w:pBdr><w:tabs><w:tab w:val=\"clear\" w:pos=\"720\"/></w:tabs><w:spacing w:line=\"300\" w:lineRule=\"exact\"/><w:ind w:left=\"200\" w:firstLine=\"100\"/>", "a") + &p("<w:bidi/><w:spacing w:line=\"500\" w:lineRule=\"atLeast\"/>", "b")),
        );
        let a = place(&d, 0);
        assert_eq!((a.left, a.right, a.first, a.line_kind, a.line, a.shade, a.rtl), (10.0, 20.0, 5.0, 1, 15.0, 0xFFFF_FF00u32 as i32, None));
        assert_eq!(a.stops, [DocStop { at: 450.0, kind: 2, lead: ".".into() }]);
        assert_eq!(a.rules[2], DocRule { width: 3.0, color: 0xFF00_FF00u32 as i32, space: 4.0, kind: 1 });
        assert!(a.rules[0].width == 0.0 && a.mark.is_none());
        let b = place(&d, 1);
        assert_eq!((b.line_kind, b.line, b.rtl), (2, 25.0, Some(true)));
        // What the app changed since counts.
        let k = d.kept.as_ref().unwrap();
        let c = k.place(DocAsk { indent: 36.0, line: Some(1.5), ..ask(&d, 0) }).unwrap();
        assert_eq!((c.left, c.first, c.right, c.line_kind), (36.0, 5.0, 20.0, 0));
        // Another style: what only the style said is gone.
        let c = k.place(DocAsk { style_id: None, ..ask(&d, 0) }).unwrap();
        assert_eq!((c.right, c.shade, c.rules[2].width), (0.0, 0, 3.0));
        assert!(k.place(DocAsk { kept: 0, ..ask(&d, 0) }).is_none() && k.place(DocAsk { kept: 9, ..ask(&d, 0) }).is_none());
    }

    #[test]
    fn lists_have_the_numbers_and_the_places_of_the_file() {
        let d = docx(
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr></w:style>",
            LIST,
            &(p(ITEM, "a") + &p(&ITEM.replacen("val=\"0\"", "val=\"1\"", 1), "b") + &p("", "between") + &p(ITEM, "c") + &p(&format!("<w:pStyle w:val=\"Heading1\"/>{ITEM}"), "d")),
        );
        assert_eq!(labels(&d), ["(III)", "III.1", "", "(IV)", "(V)"]);
        let a = place(&d, 0);
        assert_eq!((a.left, a.first), (72.0, -36.0));
        let m = a.mark.unwrap();
        assert_eq!((m.after, m.color, m.bold), (0, 0xFFFF_0000u32 as i32, Some(true)));
        assert_eq!(place(&d, 1).mark.unwrap().after, 1);
        assert!(place(&d, 4).mark.is_some() && place(&d, 2).mark.is_none());
    }

    #[test]
    fn a_table_has_its_place_and_its_cells_theirs() {
        let side = |n: &str, w: u32| format!("<w:{n} w:w=\"{w}\" w:type=\"dxa\"/>");
        let t = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblInd w:w=\"600\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/><w:tblCellMar>{}{}</w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>\
             <w:tr><w:trPr><w:cantSplit/><w:trHeight w:val=\"800\" w:hRule=\"exact\"/></w:trPr><w:tc><w:tcPr><w:tcW w:w=\"1000\" w:type=\"dxa\"/><w:tcBorders><w:top w:val=\"single\" w:sz=\"16\" w:color=\"FF0000\"/></w:tcBorders><w:tcMar>{}</w:tcMar></w:tcPr>{}</w:tc><w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{}{}</w:tc></w:tr></w:tbl>",
            side("left", 200), side("right", 100), side("top", 240), p(ITEM, "a"), p("<w:ind w:left=\"300\"/>", "b"), p("", "c")
        );
        let d = docx("", LIST, &(p("", "x") + &t + &p("", "y")));
        let k = d.kept.as_ref().unwrap();
        let g = k.table_place(d.paras[1].kept).unwrap();
        assert_eq!((g.rows, g.cols, g.width, g.align), (1, 2, 200.0, 0));
        assert_eq!(g.cell_pad, d.paras[1].table.as_ref().unwrap().cell_pad);
        assert_eq!(g.heights, [DocRowHeight { row: 0, height: 40.0, exact: true }]);
        assert_eq!((g.pads[1], g.pads[3], g.whole.clone()), (10.0, 5.0, vec![0]));
        let a = g.cells.iter().find(|c| c.col == 0).unwrap();
        assert_eq!((a.pads[0], a.pads[1]), (12.0, 10.0));
        assert_eq!(a.edges[0], DocEdge { width: 2.0, color: 0xFFFF_0000u32 as i32 });
        assert_eq!((a.labels.clone(), a.paras[0].left), (vec!["(III)".to_string()], 72.0));
        let b = g.cells.iter().find(|c| c.col == 1).unwrap();
        assert_eq!(b.paras.iter().map(|p| p.left).collect::<Vec<_>>(), [15.0, 0.0]);
        assert!(b.pads.is_empty() && b.edges.is_empty());
        assert!(k.table_place(d.paras[0].kept).is_none() && k.table_place(0).is_none());
    }

    #[test]
    fn a_table_in_a_cell_shows_as_a_table() {
        let tbl = |cells: &[&str]| format!("<w:tbl><w:tblPr><w:tblW w:w=\"2000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>{}</w:tblGrid><w:tr>{}</w:tr></w:tbl>",
            "<w:gridCol w:w=\"1000\"/>".repeat(cells.len()), cells.iter().map(|c| format!("<w:tc><w:tcPr/>{c}</w:tc>")).collect::<String>());
        let deep = tbl(&[&p("", "d")]);
        let inner = tbl(&[&p(ITEM, "b"), &(deep + &p("", "e"))]);
        let d = docx("", LIST, &(tbl(&[&p("", "x"), &(p("", "a") + &inner + &p("", "c"))]) + &p("", "y")));
        let k = d.kept.as_ref().unwrap();
        let cell = &d.paras[0].table.as_ref().unwrap().rich.iter().find(|c| c.col == 1).unwrap().paras;
        assert_eq!(cell.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>(), ["a", "b", "d", "e", "c"]);
        let one = k.inner_tables(d.paras[0].kept, Vec::new());
        assert_eq!(one.iter().map(|t| (t.row, t.col, t.at, t.count)).collect::<Vec<_>>(), [(0, 1, 1, 3)]);
        assert_eq!(one[0].table.rows, [["b", "d\ne"]]);
        assert_eq!(one[0].place.as_ref().unwrap().cells[0].labels, ["(III)"]);
        let two = k.inner_tables(d.paras[0].kept, one[0].path.clone());
        assert_eq!(two.iter().map(|t| (t.col, t.at, t.count, t.table.rows.clone())).collect::<Vec<_>>(), [(1, 0, 1, vec![vec!["d".to_string()]])]);
        assert!(k.inner_tables(d.paras[0].kept, two[0].path.clone()).is_empty() && k.inner_tables(d.paras[1].kept, Vec::new()).is_empty() && k.inner_tables(9, vec![1]).is_empty());
    }

    #[test]
    fn a_shape_in_a_cell_stands_in_the_cell() {
        let shape = |at: &str| format!("<w:r><w:drawing>{at}<wp:docPr id=\"1\" name=\"s\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"508000\" cy=\"254000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>");
        let inline = shape("<wp:inline><wp:extent cx=\"508000\" cy=\"254000\"/>") + "</wp:inline></w:drawing></w:r>";
        let right = shape("<wp:anchor behindDoc=\"1\" layoutInCell=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:align>right</wp:align></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>127000</wp:posOffset></wp:positionV><wp:extent cx=\"508000\" cy=\"254000\"/><wp:wrapNone/>") + "</wp:anchor></w:drawing></w:r>";
        let cell = |w: u32, s: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>{s}</w:tc>");
        let t = format!("<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"100\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w=\"1600\"/><w:gridCol w:w=\"2400\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>",
            cell(1600, &(p("", "a") + &format!("<w:p>{inline}</w:p>"))), cell(2400, &format!("<w:p>{right}</w:p>")));
        let d = docx("", "", &(t + &p("", "y")));
        let g = d.kept.as_ref().unwrap().table_place(d.paras[0].kept).unwrap();
        let of = |col: u32| &g.cells.iter().find(|c| c.col == col).unwrap().art;
        assert_eq!((of(0).len(), of(0)[0].para, of(0)[0].drawings[0].w, of(0)[0].drawings[0].in_text), (1, 1, 40.0, true));
        // 120 points, 5 of room at each side: the text is 110 wide, and the shape 40.
        let at = of(1)[0].drawings[0].place.as_ref().unwrap();
        assert_eq!((at.x.round(), at.y, at.of_sheet, at.behind), (70.0, 10.0, false, true));
    }

    #[test]
    fn an_edit_of_an_item_keeps_its_place_and_a_new_item_goes_on() {
        let mut d = docx("", LIST, &(p(&format!("{ITEM}<w:ind w:left=\"2000\" w:hanging=\"300\"/>"), "a") + &p(ITEM, "b")));
        assert_eq!((d.paras[0].indent, place(&d, 0).left), (100.0, 100.0));
        d.paras[0].runs[0].text = "changed".into();
        // Enter at the end of the second item: the new one has the same paragraph of the file.
        let mut new = d.paras[1].clone();
        new.runs[0].text = "c".into();
        d.paras.push(new);
        let back = d::docx::read(&d::docx::write(&doc_whole(d)), false, false).unwrap();
        let at = |i: usize| geo::place(&back.paras[i], &back.looks.of(&back.paras[i]));
        assert_eq!(back.paras.iter().map(|p| p.text()).collect::<Vec<_>>(), ["changed", "b", "c"]);
        assert_eq!([0, 1, 2].map(|i| (at(i).left, at(i).first)), [(100.0, -15.0), (72.0, -36.0), (72.0, -36.0)]);
        assert_eq!(geo::labels(&back.paras, &|_| "*".into()), ["(III)", "(IV)", "(V)"]);
    }

    #[test]
    fn an_item_that_goes_a_level_down_stays_in_its_list() {
        let two = LIST.replace("<w:suff w:val=\"space\"/>", "<w:pPr><w:ind w:left=\"2160\" w:hanging=\"360\"/></w:pPr>");
        let mut d = docx("", &two, &(p(ITEM, "a") + &p(&format!("{ITEM}<w:ind w:left=\"2000\" w:hanging=\"300\"/>"), "b") + &p(ITEM, "c")));
        d.paras[1].level = 1;
        // The place is that of the new level, on the screen and in the file.
        let now = place(&d, 1);
        assert_eq!((now.left, now.first), (108.0, -18.0));
        assert_eq!(labels(&d), ["(III)", "III.1", "(IV)"]);
        let back = d::docx::read(&d::docx::write(&doc_whole(d)), false, false).unwrap();
        let g = geo::place(&back.paras[1], &back.looks.of(&back.paras[1]));
        assert_eq!((back.paras[1].level, g.left, g.first), (1, 108.0, -18.0));
        assert_eq!(geo::labels(&back.paras, &|_| "*".into()), ["(III)", "III.1", "(IV)"]);
    }
}
