//! Which header and footer a page shows: the first page's, the even pages' or the default (odd pages') one.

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
