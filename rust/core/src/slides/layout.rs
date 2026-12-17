//! Slide layouts for a new slide: where the title and text boxes go.
//!
//! Ids 0..4 are the ones the app has always used (title, title and content, section header, title only, blank);
//! 5..8 add the other common PowerPoint layouts.

/// Title slide.
pub const TITLE: u32 = 0;
/// Title and content.
pub const CONTENT: u32 = 1;
/// Section header.
pub const SECTION: u32 = 2;
/// Title only.
pub const TITLE_ONLY: u32 = 3;
/// Blank.
pub const BLANK: u32 = 4;
/// Title and two content boxes side by side.
pub const TWO_CONTENT: u32 = 5;
/// Title, then two headings, each over a content box.
pub const COMPARISON: u32 = 6;
/// Title and caption on the left, content on the right.
pub const CONTENT_CAPTION: u32 = 7;
/// A large picture box with a title and caption under it.
pub const PICTURE_CAPTION: u32 = 8;
/// Every layout, in menu order.
pub const ALL: [u32; 9] = [TITLE, CONTENT, TWO_CONTENT, COMPARISON, SECTION, TITLE_ONLY, CONTENT_CAPTION, PICTURE_CAPTION, BLANK];

/// What a box of a layout holds. The number is the index of its text in the list of texts given for a new slide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Title = 0, Subtitle = 1, Body = 2, Body2 = 3, Heading1 = 4, Heading2 = 5, Picture = 6 }

/// One box of a layout, in fractions of the slide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutBox { pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub size_pt: f32, pub bold: bool, pub center: bool, pub bullet: bool, pub role: Role }

const fn b(x: f32, y: f32, w: f32, h: f32, size_pt: f32, bold: bool, center: bool, bullet: bool, role: Role) -> LayoutBox {
    LayoutBox { x, y, w, h, size_pt, bold, center, bullet, role }
}

/// The boxes of a layout (unknown ids: none, like a blank slide).
pub fn boxes(layout: u32) -> Vec<LayoutBox> {
    use Role::*;
    match layout {
        TITLE => vec![b(0.08, 0.30, 0.84, 0.2, 44.0, true, true, false, Title), b(0.15, 0.54, 0.7, 0.12, 24.0, false, true, false, Subtitle)],
        CONTENT => vec![b(0.06, 0.06, 0.88, 0.16, 36.0, true, false, false, Title), b(0.06, 0.26, 0.88, 0.64, 24.0, false, false, true, Body)],
        SECTION => vec![b(0.08, 0.38, 0.84, 0.18, 40.0, true, false, false, Title), b(0.08, 0.57, 0.84, 0.1, 20.0, false, false, false, Subtitle)],
        TITLE_ONLY => vec![b(0.06, 0.06, 0.88, 0.16, 36.0, true, false, false, Title)],
        TWO_CONTENT => vec![b(0.06, 0.06, 0.88, 0.16, 36.0, true, false, false, Title),
            b(0.06, 0.26, 0.43, 0.64, 22.0, false, false, true, Body), b(0.51, 0.26, 0.43, 0.64, 22.0, false, false, true, Body2)],
        COMPARISON => vec![b(0.06, 0.06, 0.88, 0.14, 36.0, true, false, false, Title),
            b(0.06, 0.22, 0.43, 0.09, 24.0, true, false, false, Heading1), b(0.51, 0.22, 0.43, 0.09, 24.0, true, false, false, Heading2),
            b(0.06, 0.32, 0.43, 0.58, 20.0, false, false, true, Body), b(0.51, 0.32, 0.43, 0.58, 20.0, false, false, true, Body2)],
        CONTENT_CAPTION => vec![b(0.06, 0.08, 0.32, 0.2, 28.0, true, false, false, Title),
            b(0.42, 0.08, 0.52, 0.82, 22.0, false, false, true, Body), b(0.06, 0.3, 0.32, 0.6, 16.0, false, false, false, Subtitle)],
        PICTURE_CAPTION => vec![b(0.2, 0.06, 0.6, 0.6, 18.0, false, true, false, Picture),
            b(0.2, 0.69, 0.6, 0.1, 28.0, true, false, false, Title), b(0.2, 0.8, 0.6, 0.12, 16.0, false, false, false, Subtitle)],
        _ => vec![],
    }
}

/// The PresentationML layout type (p:sldLayout type) of a layout.
pub fn ooxml_type(layout: u32) -> &'static str {
    match layout {
        TITLE => "title", CONTENT => "obj", SECTION => "secHead", TITLE_ONLY => "titleOnly", TWO_CONTENT => "twoObj",
        COMPARISON => "twoTxTwoObj", CONTENT_CAPTION => "objTx", PICTURE_CAPTION => "picTx", _ => "blank",
    }
}

/// The layout for a PresentationML layout type (also the older "tx", "twoColTx" and "cust" names), if any.
pub fn from_ooxml_type(t: &str) -> Option<u32> {
    Some(match t {
        "title" => TITLE, "obj" | "tx" => CONTENT, "secHead" => SECTION, "titleOnly" => TITLE_ONLY, "blank" => BLANK,
        "twoObj" | "twoColTx" | "twoTxTwoObj_" => TWO_CONTENT, "twoTxTwoObj" => COMPARISON, "objTx" => CONTENT_CAPTION, "picTx" => PICTURE_CAPTION,
        _ => return None,
    })
}

/// The placeholder type (p:ph type) for a box role; None for a plain body placeholder.
pub fn ph_type(role: Role, layout: u32) -> Option<&'static str> {
    match role {
        Role::Title => Some(if layout == TITLE { "ctrTitle" } else { "title" }),
        Role::Subtitle => Some(if layout == TITLE { "subTitle" } else { "body" }),
        Role::Picture => Some("pic"),
        _ => None,
    }
}

/// LibreOffice's automatic layout name (presentation:presentation-page-layout "AL…") closest to a layout.
pub fn odf_autolayout(layout: u32) -> &'static str {
    match layout {
        TITLE => "AL1T0", CONTENT => "AL2T1", SECTION => "AL1T19", TITLE_ONLY => "AL1T19", TWO_CONTENT => "AL3T3",
        COMPARISON => "AL5T16", CONTENT_CAPTION => "AL3T3", PICTURE_CAPTION => "AL2T1", _ => "AL4T20",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_fit_and_have_titles() {
        for l in ALL {
            for bx in boxes(l) {
                assert!(bx.x >= 0.0 && bx.y >= 0.0 && bx.x + bx.w <= 1.0 + 1e-6 && bx.y + bx.h <= 1.0 + 1e-6, "layout {l}");
            }
            assert_eq!(boxes(l).iter().any(|b| b.role == Role::Title), l != BLANK);
        }
        assert!(boxes(99).is_empty());
    }

    #[test]
    fn old_ids_keep_their_boxes() {
        // The values the Kotlin SlideLayouts.boxes had, so slides added before and after look the same.
        assert_eq!(boxes(TITLE)[0], b(0.08, 0.30, 0.84, 0.2, 44.0, true, true, false, Role::Title));
        assert_eq!(boxes(CONTENT)[1].size_pt, 24.0);
        assert_eq!(boxes(TITLE_ONLY).len(), 1);
    }

    #[test]
    fn two_columns_do_not_overlap() {
        for l in [TWO_CONTENT, COMPARISON] {
            let bs = boxes(l);
            let a = bs.iter().find(|b| b.role == Role::Body).unwrap();
            let c = bs.iter().find(|b| b.role == Role::Body2).unwrap();
            assert!(a.x + a.w <= c.x);
        }
    }

    #[test]
    fn type_names_round_trip() {
        for l in ALL { assert_eq!(from_ooxml_type(ooxml_type(l)), Some(l)) }
        assert_eq!(from_ooxml_type("tx"), Some(CONTENT));
        assert_eq!(from_ooxml_type("vertTx"), None);
        assert_eq!(ph_type(Role::Title, TITLE), Some("ctrTitle"));
        assert_eq!(ph_type(Role::Body, CONTENT), None);
        assert!(odf_autolayout(TWO_CONTENT).starts_with("AL"));
    }
}
