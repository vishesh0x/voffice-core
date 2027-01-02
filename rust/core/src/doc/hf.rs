//! Which header and footer a page shows: the first page's, the even pages' or the default (odd pages') one.

use super::geo::{self, HfBody};
use super::{Doc, Run};

/// The default header and footer.
pub const DEFAULT: i32 = 0;
/// The first page's ("Different first page").
pub const FIRST: i32 = 1;
/// The even pages' ("Different odd and even pages").
pub const EVEN: i32 = 2;

/// The kind of header and footer on page `page` (1-based). The first page's wins over the even pages' (as in Word, where page 1 is
/// odd anyway, and in Writer).
pub fn kind_on_page(page: u32, first_page: bool, even_odd: bool) -> i32 {
    if first_page && page == 1 {
        FIRST
    } else if even_odd && page % 2 == 0 {
        EVEN
    } else {
        DEFAULT
    }
}

/// The kind of header and footer on the page with the number `page`, which is in section `section` (0-based). `opens`: the section begins
/// on this page.
pub fn kind_at(doc: &Doc, page: u32, section: usize, opens: bool) -> i32 {
    match section.checked_sub(1).and_then(|k| doc.sections.get(k)).and_then(|s| s.heads.as_deref()) {
        Some(h) if h.first_page && opens => FIRST,
        Some(_) => kind_on_page(page, false, doc.even_odd),
        None if doc.first_page && opens && section == 0 => FIRST,
        None => kind_on_page(page, false, doc.even_odd),
    }
}

/// The text of a header or footer of a section.
pub fn text_of(doc: &Doc, footer: bool, kind: i32, section: usize) -> &str {
    let f = usize::from(footer);
    let whole = match kind {
        FIRST => [&doc.first_header, &doc.first_footer],
        EVEN => [&doc.even_header, &doc.even_footer],
        _ => [&doc.header, &doc.footer],
    }[f];
    let Some(own) = section.checked_sub(1).and_then(|k| doc.sections.get(k)) else { return whole };
    let text = [&own.header, &own.footer][f];
    match own.heads.as_deref() {
        Some(h) => match kind {
            FIRST => &h.first[f],
            EVEN => &h.even[f],
            _ => text,
        },
        // Without more of the file: an own text shows on all pages, and an empty one goes on with that of the document.
        None if text.is_empty() => whole,
        None => text,
    }
}

/// A header or footer of a section as its file has it, while its text is the same.
pub fn body_of(doc: &Doc, footer: bool, kind: i32, section: usize) -> Option<&HfBody> {
    let text = text_of(doc, footer, kind, section);
    let known = section.checked_sub(1).and_then(|k| doc.sections.get(k)).is_some_and(|s| s.heads.is_some());
    if known && text.trim().is_empty() {
        // Nothing to compare: only the header of this section itself.
        return doc.hf_bodies.iter().find(|b| b.footer == footer && i32::from(b.kind) == kind && b.section == section && b.text == text);
    }
    geo::hf_body(&doc.hf_bodies, footer, kind as u8, section, text)
}

/// The header text on page `page` of the document.
pub fn header_on(doc: &Doc, page: u32) -> &str {
    match kind_on_page(page, doc.first_page, doc.even_odd) {
        FIRST => &doc.first_header,
        EVEN => &doc.even_header,
        _ => &doc.header,
    }
}

/// The footer text on page `page` of the document.
pub fn footer_on(doc: &Doc, page: u32) -> &str {
    match kind_on_page(page, doc.first_page, doc.even_odd) {
        FIRST => &doc.first_footer,
        EVEN => &doc.even_footer,
        _ => &doc.footer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_of_a_file_has_its_own_headers() {
        let mut d = Doc::new(Vec::new(), crate::doc::Looks::default_looks());
        (d.header, d.first_header, d.first_page, d.even_odd, d.even_header) = ("one".into(), "title".into(), true, true, "even".into());
        let heads = crate::doc::SectionHeads { first_page: true, first: ["start".into(), String::new()], even: ["left".into(), String::new()] };
        d.sections = vec![crate::doc::SectionProps { heads: Some(std::sync::Arc::new(heads)), ..Default::default() }, Default::default()];
        let at = |page, section, opens| text_of(&d, false, kind_at(&d, page, section, opens), section);
        assert_eq!([at(1, 0, true), at(2, 0, false), at(3, 0, false)], ["title", "even", "one"]);
        assert_eq!([at(3, 1, true), at(4, 1, false), at(5, 1, false)], ["start", "left", ""]);
        assert_eq!([at(6, 2, true), at(7, 2, false)], ["even", "one"]);
    }

    /// The side of a page follows its number, also where the file starts to count at another number than 1.
    #[test]
    fn the_first_page_is_the_one_that_opens() {
        let mut d = Doc::new(Vec::new(), crate::doc::Looks::default_looks());
        (d.first_page, d.even_odd) = (true, true);
        assert_eq!([(5, true), (6, false), (7, false), (1, false), (0, true)].map(|(n, opens)| kind_at(&d, n, 0, opens)), [FIRST, EVEN, DEFAULT, DEFAULT, FIRST]);
    }

    #[test]
    fn pages_take_their_header() {
        assert_eq!((1..=4).map(|p| kind_on_page(p, false, false)).collect::<Vec<_>>(), [0, 0, 0, 0]);
        assert_eq!((1..=4).map(|p| kind_on_page(p, false, true)).collect::<Vec<_>>(), [0, 2, 0, 2]);
        assert_eq!((1..=4).map(|p| kind_on_page(p, true, true)).collect::<Vec<_>>(), [1, 2, 0, 2]);
        assert_eq!((1..=4).map(|p| kind_on_page(p, true, false)).collect::<Vec<_>>(), [1, 0, 0, 0]);
        let mut d = Doc::new(Vec::new(), crate::doc::Looks::default_looks());
        d.header = "odd".into();
        d.even_odd = true;
        d.even_header = "even".into();
        assert_eq!((header_on(&d, 1), header_on(&d, 2), footer_on(&d, 2)), ("odd", "even", ""));
    }
}

/// What the page fields of one page show: PAGE as text, the count of pages, and the paragraphs of the body on it.
#[derive(Clone, Debug, Default)]
pub struct PageFacts {
    pub number: String,
    pub pages: String,
    /// The first paragraph that has a line on the page, and the one after the last.
    pub paras: (usize, usize),
}

/// The number and the number format that a section gives its pages: `<w:pgNumType w:fmt="lowerRoman" w:start="1"/>`.
pub(super) fn numbering(p: &super::PageSetup) -> (Option<i32>, String) {
    let Some(x) = p.more.as_deref().and_then(|m| m.split("<w:pgNumType").nth(1)).and_then(|x| x.split('>').next()) else { return (None, String::new()) };
    let attr = |k: &str| x.split(&format!("{k}=\"")).nth(1).and_then(|v| v.split('"').next());
    (attr("w:start").and_then(|v| v.parse().ok()), attr("w:fmt").unwrap_or("").to_string())
}

/// The page numbers as they show, for pages of these sections (from 0).
pub fn page_numbers(doc: &Doc, sections: impl Iterator<Item = usize>) -> Vec<String> {
    let setups: Vec<(Option<i32>, String)> = doc.section_pages().iter().map(numbering).collect();
    let (mut n, mut before) = (0i32, None);
    sections
        .map(|s| {
            let set = setups.get(s).or(setups.last());
            n = match set.and_then(|s| s.0).filter(|_| before != Some(s)) {
                Some(first) => first.clamp(0, 1_000_000),
                None => n + 1,
            };
            before = Some(s);
            match set.map(|s| s.1.as_str()) {
                None | Some("" | "decimal") => n.to_string(),
                Some(f) => super::numerals::text(f, n),
            }
        })
        .collect()
}

/// A field that shows a heading of its page: the name of the chapter, or its number.
struct Heading<'a> {
    /// The outline level (from 1), or the style by its id or name.
    level: i32,
    style: &'a str,
    number: bool,
    name: bool,
    /// The last one on the page, and not the first.
    last: bool,
}

fn heading_field(r: &Run) -> Option<Heading<'_>> {
    if let Some(x) = r.field.as_ref().map(|f| f.xml.as_str()).filter(|x| x.starts_with("<text:chapter")) {
        let attr = |k: &str| x.split(&format!("{k}=\"")).nth(1).and_then(|v| v.split('"').next());
        let show = attr("text:display").unwrap_or("number-and-name");
        return Some(Heading { level: attr("text:outline-level").and_then(|v| v.parse().ok()).unwrap_or(1), style: "", number: show != "name", name: show.contains("name"), last: false });
    }
    let c = r.code.as_deref().filter(|c| c.name() == "STYLEREF")?;
    let rest = c.instr.trim_start().split_once(char::is_whitespace)?.1.trim();
    let (style, flags) = match rest.strip_prefix('"') {
        Some(q) => q.split_once('"')?,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let has = |f: &str| flags.split_whitespace().any(|w| w == f);
    let number = has("\\n") || has("\\r") || has("\\w") || has("\\s");
    Some(Heading { level: style.parse().unwrap_or(0), style, number, name: !number, last: has("\\l") })
}

/// The text that a field in a header or footer shows on this page. None: it is no field that depends on the page. `label`
/// gives the number of a paragraph.
pub fn on_page(doc: &Doc, r: &Run, page: &PageFacts, label: &dyn Fn(usize) -> String) -> Option<String> {
    let h = heading_field(r)?;
    let named = |p: &super::Para| {
        let id = p.style_id.as_deref().unwrap_or("");
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        plain(id) == plain(h.style) || p.style.outline() > 0 && plain(h.style) == format!("heading{}", p.style.outline())
    };
    let fits = |i: &usize| {
        doc.paras.get(*i).is_some_and(|p| {
            let level = p.style.outline();
            !p.is_block() && !p.text().trim().is_empty() && if h.level > 0 { (1..=h.level).contains(&level) && (h.style.is_empty() || level == h.level) } else { named(p) }
        })
    };
    let (from, to) = page.paras;
    // The chapter of LibreOffice is the one at the top of the page; Word takes the first heading on the page, or the last.
    let found = if h.style.is_empty() {
        (0..(from + 1).min(to)).rev().find(fits).or_else(|| (from..to).find(fits))
    } else if h.last {
        (0..to).rev().find(fits)
    } else {
        (from..to).find(fits).or_else(|| (0..from).rev().find(fits))
    }?;
    let number = if h.number { label(found).trim_end_matches('.').to_string() } else { String::new() };
    let name = if h.name { doc.paras[found].shown_text() } else { String::new() };
    Some([number, name].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "))
}
