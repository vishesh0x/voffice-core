//! Painting a shape's look (dash patterns, gradient geometry, outline widths, the default shadow) and reading a
//! `p:spPr` with the deck's own theme colours. Wrappers of `documents_core::slides::{paint, style}`.

use crate::slides::{SlideFill, SlideLine, SlideShadow, SlideShapeStyle, SlideStop};
use documents_core::slides::{paint as pa, style as st, theme as th};

fn fill_of(f: st::Fill) -> SlideFill {
    let stops = |s: Vec<(f32, u32)>| s.into_iter().map(|(pos, c)| SlideStop { pos, color: c as i32 }).collect();
    let mut o = SlideFill { kind: 0, color: 0, angle_deg: 0.0, stops: vec![], rel_id: String::new(), tile: false };
    match f {
        st::Fill::None => {}
        st::Fill::Solid(c) => {
            o.kind = 1;
            o.color = c as i32
        }
        st::Fill::Linear { angle_deg, stops: s } => {
            o.kind = 2;
            o.angle_deg = angle_deg;
            o.stops = stops(s)
        }
        st::Fill::Radial { stops: s, .. } => {
            o.kind = 3;
            o.stops = stops(s)
        }
        st::Fill::Picture { rel_id, tile } => {
            o.kind = 4;
            o.rel_id = rel_id;
            o.tile = tile
        }
    }
    o
}

fn shadow_of(s: st::Shadow) -> SlideShadow {
    SlideShadow { color: s.color as i32, blur_pt: s.blur_pt, dist_pt: s.dist_pt, dir_deg: s.dir_deg }
}

fn style_of(s: st::ShapeStyle) -> SlideShapeStyle {
    SlideShapeStyle {
        fill: s.fill.map(fill_of),
        line: s.line.map(|l| SlideLine {
            color: l.color.map(|c| c as i32),
            width_pt: l.width_pt,
            dash: st::DASHES.iter().position(|x| *x == l.dash).unwrap_or(0) as u8,
            head: l.head,
            tail: l.tail,
        }),
        shadow: s.shadow.map(shadow_of),
        flip_h: s.flip_h,
        flip_v: s.flip_v,
    }
}

/// Reads the fill, line, shadow and flip of a `p:spPr` element, with scheme colours taken from `colors` (the deck
/// theme's 12 slots: dk1, lt1, dk2, lt2, accent1..6, hlink, folHlink). Fewer than 12 colours: the Office theme.
#[uniffi::export]
pub fn slide_style_from_sppr_themed(sp_pr_xml: String, colors: Vec<i32>) -> SlideShapeStyle {
    if colors.len() < 12 {
        return style_of(st::style_from_sppr(sp_pr_xml.as_bytes()));
    }
    let mut c = [0u32; 12];
    for (i, v) in colors.iter().take(12).enumerate() {
        c[i] = *v as u32;
    }
    style_of(st::style_from_sppr_with(sp_pr_xml.as_bytes(), &th::ColorScheme::from_slots("deck", c)))
}

/// On and off lengths of dash pattern `dash` (0 solid .. 6 long dash dot dot), in multiples of the line width.
#[uniffi::export]
pub fn slide_dash_pattern(dash: u8) -> Vec<f32> {
    pa::dash_pattern_of(dash)
}

/// Start and end `[x0, y0, x1, y1]` of a linear gradient at `angle_deg` over a `w` x `h` box.
#[uniffi::export]
pub fn slide_gradient_line(angle_deg: f32, w: f32, h: f32) -> Vec<f32> {
    pa::gradient_line(angle_deg, w, h).to_vec()
}

/// Radius of a radial gradient from the middle of a `w` x `h` box.
#[uniffi::export]
pub fn slide_radial_radius(w: f32, h: f32) -> f32 {
    pa::radial_radius(w, h)
}

/// The outline widths in points the shape editor offers.
#[uniffi::export]
pub fn slide_line_widths() -> Vec<f32> {
    pa::LINE_WIDTHS.to_vec()
}

/// The drop shadow a shape gets when shadows are switched on.
#[uniffi::export]
pub fn slide_default_shadow() -> SlideShadow {
    shadow_of(pa::default_shadow())
}

/// Offset `[dx, dy]` in points of a shadow.
#[uniffi::export]
pub fn slide_shadow_offset(shadow: SlideShadow) -> Vec<f32> {
    let s = st::Shadow { color: shadow.color as u32, blur_pt: shadow.blur_pt, dist_pt: shadow.dist_pt, dir_deg: shadow.dir_deg };
    let (dx, dy) = pa::shadow_offset(&s);
    vec![dx, dy]
}

/// `color` with its alpha set to `alpha` (0..1).
#[uniffi::export]
pub fn slide_with_alpha(color: i32, alpha: f32) -> i32 {
    pa::with_alpha(color as u32, alpha) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themed_read_uses_the_deck_colours() {
        let xml = r#"<p:spPr><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:ln w="25400"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:prstDash val="dash"/><a:tailEnd type="triangle"/></a:ln></p:spPr>"#;
        let mut colors = vec![0xFF000000u32 as i32; 12];
        colors[0] = 0xFF101010u32 as i32;
        colors[4] = 0xFF123456u32 as i32;
        let s = slide_style_from_sppr_themed(xml.into(), colors);
        assert_eq!(s.fill.unwrap().color, 0xFF123456u32 as i32);
        let l = s.line.unwrap();
        assert_eq!((l.color, l.dash, l.tail, l.width_pt), (Some(0xFF101010u32 as i32), 2, 1, 2.0));
        let office = slide_style_from_sppr_themed(xml.into(), vec![]);
        assert_eq!(office.fill.unwrap().color, 0xFF4472C4u32 as i32);
    }

    #[test]
    fn painting_helpers() {
        assert_eq!(slide_dash_pattern(2), vec![4.0, 3.0]);
        assert_eq!(slide_gradient_line(0.0, 10.0, 4.0), vec![0.0, 2.0, 10.0, 2.0]);
        assert_eq!(slide_line_widths().len(), 9);
        assert_eq!(slide_with_alpha(0xFF00FF00u32 as i32, 0.0), 0x0000FF00);
        assert_eq!(slide_shadow_offset(slide_default_shadow()).len(), 2);
    }
}
