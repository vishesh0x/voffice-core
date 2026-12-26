//! What single cells of a file have besides their value and their format: a link, text with formats of its own in it, and
//! the author and the format of a note.

use crate::cell_look::Palette;
use crate::refs::{parse_ref, ref_name};
use crate::sheet::Sheet;
use crate::value::Value;
use crate::xml::{esc, Node};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    pub link: Option<Arc<Link>>,
    pub rich: Option<Arc<Rich>>,
    pub note: Option<Arc<NoteText>>,
    /// The number of the richer value (a picture in the cell, a kind of data) in the lists of the file, and the plain value that it had.
    pub(crate) mark: Option<(u32, String)>,
}

impl Extra {
    pub fn is_empty(&self) -> bool {
        self.link.is_none() && self.rich.is_none() && self.note.is_none() && self.mark.is_none()
    }
}

/// Where a cell leads to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// An address or a file; empty for a place in this workbook.
    pub address: String,
    /// A place in the workbook ("Sheet2!A1" or a name), or in the file of the address.
    pub place: String,
    /// The hint that shows at the cell.
    pub tip: String,
}

/// The look of a piece of text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLook {
    pub font: Option<String>,
    /// In half points; 0 for that of the cell.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 1 raised, -1 lowered.
    pub raised: i8,
    /// ARGB; 0 for that of the cell.
    pub color: u32,
}

/// Text with formats in it. It counts while the cell has the same text.
#[derive(Clone, Debug, Default)]
pub struct Rich {
    text: String,
    /// Each piece of the text; None: it looks as the cell.
    pub runs: Vec<(String, Option<TextLook>)>,
    /// The content of the element of the file.
    xml: String,
}

impl PartialEq for Rich {
    fn eq(&self, o: &Rich) -> bool {
        self.text == o.text && self.runs == o.runs
    }
}

/// The author of a note and its text as the file has them. The text counts while the note has the same one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteText {
    pub author: String,
    text: String,
    xml: String,
    /// Its box, when the file came with one.
    pub(crate) shape: Option<crate::sheet_objects::NoteBox>,
}

fn plain(n: &Node) -> Node {
    let mut n = n.clone();
    n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
    n.children.retain(|c| !c.name.contains(':'));
    n.children = n.children.iter().map(plain).collect();
    n
}

/// The content of a text element. Spaces at the ends of its pieces are marked, or other programs drop them.
fn content(n: &Node) -> String {
    let mut s = String::new();
    for c in &n.children {
        match c.name.as_str() {
            "t" => s += &format!("<t xml:space=\"preserve\">{}</t>", esc(&c.text)),
            "r" | "rPh" => {
                let attrs: String = c.attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
                s += &format!("<{}{attrs}>{}</{}>", c.name, content(c), c.name);
            }
            _ => c.to_xml(&mut s),
        }
    }
    s
}

fn text_of(n: &Node) -> String {
    n.children
        .iter()
        .map(|k| match k.name.as_str() {
            "t" => k.text.clone(),
            "r" => k.kids("t").map(|t| t.text.as_str()).collect(),
            _ => String::new(),
        })
        .collect()
}

pub(crate) fn text_look(p: &Node, colors: &Palette) -> TextLook {
    let on = |k: &str| p.child(k).is_some_and(|b| !matches!(b.attr("val"), Some("0" | "false" | "none")));
    TextLook {
        font: p.child("rFont").or(p.child("name")).and_then(|n| n.attr("val")).map(str::to_string),
        size: p.child("sz").and_then(|s| s.attr("val")).and_then(|v| v.parse::<f32>().ok()).map_or(0, |v| (v * 2.0).round().clamp(2.0, 818.0) as u16),
        bold: on("b"),
        italic: on("i"),
        underline: on("u"),
        strike: on("strike"),
        raised: match p.child("vertAlign").and_then(|n| n.attr("val")) {
            Some("superscript") => 1,
            Some("subscript") => -1,
            _ => 0,
        },
        color: p.child("color").map_or(0, |c| colors.color(c)),
    }
}

impl TextLook {
    fn xml(&self) -> String {
        let mut s = String::from("<rPr>");
        for (on, e) in [(self.bold, "<b/>"), (self.italic, "<i/>"), (self.strike, "<strike/>"), (self.underline, "<u/>")] {
            if on {
                s += e;
            }
        }
        if self.raised != 0 {
            s += if self.raised > 0 { "<vertAlign val=\"superscript\"/>" } else { "<vertAlign val=\"subscript\"/>" };
        }
        if self.size > 0 {
            s += &format!("<sz val=\"{}\"/>", f32::from(self.size) / 2.0);
        }
        if self.color != 0 {
            s += &format!("<color rgb=\"{:08X}\"/>", self.color);
        }
        if let Some(f) = &self.font {
            s += &format!("<rFont val=\"{}\"/>", crate::xml::esc(f));
        }
        s + "</rPr>"
    }
}

impl Rich {
    /// A text with a look from each of these letters on (counted in UTF-16 units).
    pub(crate) fn of(text: &str, looks: impl Iterator<Item = (usize, TextLook)>) -> Rich {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut cuts: Vec<(usize, Option<TextLook>)> = vec![(0, None)];
        for (at, l) in looks.filter(|l| l.0 < units.len()) {
            if cuts.last().is_some_and(|c| c.0 >= at) {
                cuts.pop();
            }
            cuts.push((at, Some(l)));
        }
        let mut runs = Vec::new();
        let mut xml = String::new();
        for (k, (from, look)) in cuts.iter().enumerate() {
            let to = cuts.get(k + 1).map_or(units.len(), |c| c.0);
            let t = String::from_utf16_lossy(&units[*from..to.max(*from)]);
            xml += &format!("<r>{}<t xml:space=\"preserve\">{}</t></r>", look.as_ref().map(TextLook::xml).unwrap_or_default(), crate::xml::esc(&t));
            runs.push((t, look.clone()));
        }
        Rich { text: text.to_string(), runs, xml }
    }

    /// The text of a shared or an inline string, when it has more than its letters.
    pub(crate) fn read(n: &Node, colors: &Palette) -> Option<Rich> {
        if !n.children.iter().any(|c| matches!(c.name.as_str(), "r" | "rPh")) {
            return None;
        }
        let mut n = plain(n);
        // The number of the font of small letters over the text means nothing in the new file.
        n.children.retain(|c| c.name != "phoneticPr");
        let runs = n
            .children
            .iter()
            .filter_map(|k| match k.name.as_str() {
                "t" => Some((k.text.clone(), None)),
                "r" => Some((k.kids("t").map(|t| t.text.as_str()).collect(), k.child("rPr").map(|p| text_look(p, colors)))),
                _ => None,
            })
            .collect();
        Some(Rich { text: text_of(&n), runs, xml: content(&n) })
    }
}

/// Reads the links of a worksheet. `target` finds the address of a relation.
pub(crate) fn read_links(doc: &Node, target: &dyn Fn(&str) -> Option<String>, sh: &mut Sheet) {
    for h in doc.all("hyperlink") {
        let Some(area) = h.attr("ref") else { continue };
        let (a, b) = area.split_once(':').unwrap_or((area, area));
        let (Some(a), Some(b)) = (parse_ref(a), parse_ref(b)) else { continue };
        let id = h.attrs.iter().find(|(k, _)| k.ends_with(":id")).map(|(_, v)| v.as_str());
        let link = Link { address: id.and_then(target).unwrap_or_default(), place: h.attr("location").unwrap_or("").into(), tip: h.attr("tooltip").unwrap_or("").into() };
        if link.address.is_empty() && link.place.is_empty() {
            continue;
        }
        let link = Arc::new(link);
        // A link over a very large range stays at its first cells.
        for r in a.0..=b.0.min(a.0.saturating_add(4_999)) {
            for c in a.1..=b.1.min(a.1.saturating_add(99)) {
                sh.extras.entry((r, c)).or_default().link = Some(link.clone());
            }
        }
    }
}

/// The links of a sheet: the element, and the relations with their numbers.
pub(crate) fn links_xml(s: &Sheet) -> (String, String) {
    let (mut list, mut rels, mut ids) = (String::new(), String::new(), Vec::<&str>::new());
    for ((r, c), l) in s.extras.iter().filter_map(|(k, e)| Some((k, e.link.as_ref()?))) {
        list += &format!("<hyperlink ref=\"{}\"", ref_name(*r, *c));
        if !l.address.is_empty() {
            let n = ids.iter().position(|a| *a == l.address).unwrap_or_else(|| {
                ids.push(&l.address);
                let id = ids.len() - 1;
                rels += &format!("<Relationship Id=\"rIdL{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc(&l.address));
                id
            });
            list += &format!(" r:id=\"rIdL{n}\"");
        }
        for (k, v) in [("location", &l.place), ("tooltip", &l.tip)] {
            if !v.is_empty() {
                list += &format!(" {k}=\"{}\"", esc(v));
            }
        }
        list += "/>";
    }
    (if list.is_empty() { list } else { format!("<hyperlinks>{list}</hyperlinks>") }, rels)
}

impl NoteText {
    pub(crate) fn read(comment: &Node, author: &str, text: &str) -> NoteText {
        let xml = comment.child("text").map(|t| content(&plain(t))).unwrap_or_default();
        NoteText { author: author.to_string(), text: text.to_string(), xml, shape: None }
    }

    /// The content of the text element, when the note still says `text`.
    pub(crate) fn xml(&self, text: &str) -> Option<&str> {
        (self.text == text && !self.xml.is_empty()).then_some(self.xml.as_str())
    }
}

impl Sheet {
    /// The formatted text of a cell, while the cell still has this text.
    pub fn rich_at(&self, r: u32, c: u32) -> Option<&Rich> {
        let rich = self.extras.get(&(r, c))?.rich.as_deref()?;
        let raw = self.raw(r, c);
        (raw.strip_prefix('\'').unwrap_or(&raw) == rich.text).then_some(rich)
    }

    /// The element for the text of a cell with formats in it.
    pub(crate) fn rich_xml(&self, r: u32, c: u32) -> Option<&str> {
        self.rich_at(r, c).map(|r| r.xml.as_str())
    }

    /// Changes the places in the workbook that links lead to, as `fix` does it with a formula ("=Sheet2!A1").
    pub(crate) fn rename_links(&mut self, fix: &dyn Fn(&str) -> String) {
        for l in self.extras.values_mut().filter_map(|e| e.link.as_mut()).filter(|l| l.address.is_empty() && l.place.contains('!')) {
            let new = fix(&format!("={}", l.place)).trim_start_matches('=').to_string();
            if new != l.place {
                Arc::make_mut(l).place = new;
            }
        }
    }

    /// Where a cell leads to: its link, or that of a HYPERLINK formula in it.
    pub fn link_at(&self, r: u32, c: u32, book: &[Sheet]) -> Option<Link> {
        if let Some(l) = self.extras.get(&(r, c)).and_then(|e| e.link.as_deref()) {
            return Some(l.clone());
        }
        let raw = self.raw(r, c);
        let args = raw.strip_prefix('=')?.trim_start();
        let args = args.get(..10).filter(|n| n.eq_ignore_ascii_case("HYPERLINK(")).and_then(|_| args.get(10..))?;
        let (mut depth, mut quoted, mut end) = (0, false, args.len());
        for (i, ch) in args.char_indices() {
            match ch {
                '"' => quoted = !quoted,
                '(' | '{' if !quoted => depth += 1,
                ')' if !quoted && depth == 0 => {
                    end = i;
                    break;
                }
                ')' | '}' if !quoted => depth -= 1,
                ',' | ';' if !quoted && depth == 0 => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let Value::Text(to) = self.calc(args.get(..end)?, r, c, Some(book)) else { return None };
        Some(match to.strip_prefix('#') {
            Some(place) => Link { place: place.to_string(), ..Default::default() },
            None => Link { address: to, ..Default::default() },
        })
    }
}
