//! Which header and footer a page shows: the first page's, the even pages' or the default (odd pages') one.

use super::geo::{self, HfBody};
use super::Doc;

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

/// The kind of header and footer on page `page` (1-based), which is in section `section` (0-based). `opens`: the section begins
/// on this page.
pub fn kind_at(doc: &Doc, page: u32, section: usize, opens: bool) -> i32 {
    match section.checked_sub(1).and_then(|k| doc.sections.get(k)).and_then(|s| s.heads.as_deref()) {
        Some(h) if h.first_page && opens => FIRST,
        Some(_) => kind_on_page(page, false, doc.even_odd),
        None => kind_on_page(page, doc.first_page, doc.even_odd),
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
    saved_of(doc, footer, kind, section).filter(|b| !b.boxes)
}

/// The same for a save, also with text boxes that the app does not show there.
pub fn saved_of(doc: &Doc, footer: bool, kind: i32, section: usize) -> Option<&HfBody> {
    let text = text_of(doc, footer, kind, section);
    let known = section.checked_sub(1).and_then(|k| doc.sections.get(k)).is_some_and(|s| s.heads.is_some());
    if known && text.trim().is_empty() {
        // Nothing to compare: only the header of this section itself.
        return doc.hf_bodies.iter().find(|b| b.footer == footer && i32::from(b.kind) == kind && b.section == section && b.text == text);
    }
    geo::hf_saved(&doc.hf_bodies, footer, kind as u8, section, text)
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
