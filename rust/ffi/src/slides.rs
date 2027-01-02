//! Slides across the boundary: shape outlines, fills and lines, themes, transitions, animations, arrange helpers, layouts and
//! slide sizes. Thin wrappers over `documents_core::slides`; colours are ARGB in an `i32`, positions are fractions of the slide.

use documents_core::slides::{arrange as ar, export as ex, fx, geom, layout as lay, motion, package as pkg, size as sz, style as st, theme as th};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------------------------- geometry

/// One drawing step. `op`: 0 move (x y), 1 line (x y), 2 cubic (x1 y1 x2 y2 x y), 3 quadratic (x1 y1 x y), 4 close.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlidePathCmd {
    pub op: u8,
    pub p: Vec<f32>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideSubPath {
    pub cmds: Vec<SlidePathCmd>,
    pub fill: bool,
    pub stroke: bool,
    /// 0 normal, -1 darker, +1 lighter.
    pub shade: i8,
}

/// The outline of a preset shape in a `w` x `h` box; `text_*` is the text rectangle inside it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideOutline {
    pub paths: Vec<SlideSubPath>,
    pub text_l: f32,
    pub text_t: f32,
    pub text_r: f32,
    pub text_b: f32,
    /// True for lines and connectors (no inside).
    pub open: bool,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideShapeGroup {
    pub name: String,
    pub shapes: Vec<String>,
}

fn sub_path(s: geom::SubPath) -> SlideSubPath {
    let cmds = s
        .cmds
        .into_iter()
        .map(|c| match c {
            geom::PathCmd::Move(x, y) => SlidePathCmd { op: 0, p: vec![x, y] },
            geom::PathCmd::Line(x, y) => SlidePathCmd { op: 1, p: vec![x, y] },
            geom::PathCmd::Cubic(a, b, c, d, e, f) => SlidePathCmd { op: 2, p: vec![a, b, c, d, e, f] },
            geom::PathCmd::Quad(a, b, c, d) => SlidePathCmd { op: 3, p: vec![a, b, c, d] },
            geom::PathCmd::Close => SlidePathCmd { op: 4, p: vec![] },
        })
        .collect();
    SlideSubPath { cmds, fill: s.fill, stroke: s.stroke, shade: s.shade }
}

/// Outline of preset `name` (DrawingML name, for example "rightArrow") in a `w` x `h` box. Unknown names give a rectangle.
#[uniffi::export]
pub fn slide_shape_outline(name: String, w: f32, h: f32, adj: Vec<f32>) -> SlideOutline {
    let o = geom::outline(&name, w, h, &adj);
    SlideOutline {
        paths: o.paths.into_iter().map(sub_path).collect(),
        text_l: o.text.0,
        text_t: o.text.1,
        text_r: o.text.2,
        text_b: o.text.3,
        open: o.open,
    }
}

/// The shape menu: groups ("lines", "basic", "arrows", "flowchart", "stars", "callouts") and their preset names.
#[uniffi::export]
pub fn slide_shape_menu() -> Vec<SlideShapeGroup> {
    geom::menu()
        .into_iter()
        .map(|(n, v)| SlideShapeGroup { name: n.to_string(), shapes: v.into_iter().map(String::from).collect() })
        .collect()
}

#[uniffi::export]
pub fn slide_shape_known(name: String) -> bool {
    geom::is_known(&name)
}

/// The `draw:enhanced-geometry draw:type` LibreOffice uses for a preset.
#[uniffi::export]
pub fn slide_shape_odf_type(name: String) -> String {
    geom::odf_type(&name).to_string()
}

/// The preset for an ODF `draw:type`.
#[uniffi::export]
pub fn slide_shape_from_odf(odf_type: String) -> String {
    geom::from_odf(&odf_type)
}

/// An arrow head for a line end. `kind`: 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 arrow.
#[uniffi::export]
pub fn slide_arrow_head(kind: u8, from_x: f32, from_y: f32, tip_x: f32, tip_y: f32, line_width: f32) -> SlideSubPath {
    sub_path(geom::arrow_head(kind, (from_x, from_y), (tip_x, tip_y), line_width))
}

// ------------------------------------------------------------------------------------------------------------------- style

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideStop {
    pub pos: f32,
    pub color: i32,
}

/// A fill. `kind`: 0 none, 1 solid (`color`), 2 linear gradient (`angle_deg`, `stops`), 3 radial (`stops`), 4 picture (`rel_id`, `tile`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideFill {
    pub kind: u8,
    pub color: i32,
    pub angle_deg: f32,
    pub stops: Vec<SlideStop>,
    pub rel_id: String,
    pub tile: bool,
}

/// An outline. `color` null = no line. `dash`: 0 solid, 1 dot, 2 dash, 3 long dash, 4 dash dot, 5 long dash dot, 6 long dash dot dot.
/// `head` / `tail`: 0 none, 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 arrow.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideLine {
    pub color: Option<i32>,
    pub width_pt: f32,
    pub dash: u8,
    pub head: u8,
    pub tail: u8,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideShadow {
    pub color: i32,
    pub blur_pt: f32,
    pub dist_pt: f32,
    pub dir_deg: f32,
    /// The size as a share of the shape, across and down.
    #[uniffi(default = 1.0)]
    pub scale_x: f32,
    #[uniffi(default = 1.0)]
    pub scale_y: f32,
    /// The point that it grows from, as shares of the box of the shape.
    #[uniffi(default = 0.5)]
    pub from_x: f32,
    #[uniffi(default = 0.5)]
    pub from_y: f32,
}

/// Looks of a shape beside its shadow. They only come from a file: a change of the look leaves them as they are.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideEffects {
    /// Light around it (ARGB), and how far it goes in points (0: none).
    pub glow: i32,
    pub glow_pt: f32,
    /// How far from its edge it starts to go clear, in points (0: it does not).
    pub soft_pt: f32,
    /// A shadow that lies in the shape, along its edge.
    pub inner: Option<SlideShadow>,
    pub mirror: Option<SlideMirror>,
}

/// The picture of a shape on a shining floor under it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideMirror {
    /// From the lower edge of the shape to it, in points.
    pub dist_pt: f32,
    pub blur_pt: f32,
    /// How strong it is (0 to 1) from the share `from` of the height of the shape, and at the share `to`. After that nothing shows.
    pub strong: f32,
    pub weak: f32,
    pub from: f32,
    pub to: f32,
}

pub(crate) fn effects_out(e: Option<Box<st::Effects>>) -> Option<SlideEffects> {
    e.map(|e| {
        let (glow, glow_pt) = e.glow.unwrap_or_default();
        let mirror = e.mirror.map(|m| SlideMirror { dist_pt: m.dist_pt, blur_pt: m.blur_pt, strong: m.strong[0], weak: m.strong[1], from: m.at[0], to: m.at[1] });
        SlideEffects { glow: glow as i32, glow_pt, soft_pt: e.soft, inner: e.inner.map(shadow_out), mirror }
    })
}

/// A shape's look; null fields are left as they are.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideShapeStyle {
    pub fill: Option<SlideFill>,
    pub line: Option<SlideLine>,
    pub shadow: Option<SlideShadow>,
    pub flip_h: bool,
    pub flip_v: bool,
    #[uniffi(default = None)]
    pub effects: Option<SlideEffects>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideKv {
    pub key: String,
    pub value: String,
}

/// ODF graphic properties for a style, and the `draw:gradient` element it needs (if any).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideOdfGraphic {
    pub props: Vec<SlideKv>,
    pub gradient_xml: Option<String>,
}

fn stops_in(s: &[SlideStop]) -> Vec<(f32, u32)> {
    s.iter().map(|s| (s.pos, s.color as u32)).collect()
}
fn stops_out(s: Vec<(f32, u32)>) -> Vec<SlideStop> {
    s.into_iter().map(|(pos, c)| SlideStop { pos, color: c as i32 }).collect()
}

pub(crate) fn fill_in(f: &SlideFill) -> st::Fill {
    match f.kind {
        1 => st::Fill::Solid(f.color as u32),
        2 => st::Fill::Linear { angle_deg: f.angle_deg, stops: stops_in(&f.stops) },
        3 => st::Fill::Radial { stops: stops_in(&f.stops), center: (0.5, 0.5) },
        4 => st::Fill::Picture { rel_id: f.rel_id.clone(), tile: f.tile },
        _ => st::Fill::None,
    }
}

pub(crate) fn fill_out(f: st::Fill) -> SlideFill {
    let mut o = SlideFill { kind: 0, color: 0, angle_deg: 0.0, stops: vec![], rel_id: String::new(), tile: false };
    match f {
        st::Fill::None => {}
        st::Fill::Solid(c) => {
            o.kind = 1;
            o.color = c as i32
        }
        st::Fill::Linear { angle_deg, stops } => {
            o.kind = 2;
            o.angle_deg = angle_deg;
            o.stops = stops_out(stops)
        }
        st::Fill::Radial { stops, .. } => {
            o.kind = 3;
            o.stops = stops_out(stops)
        }
        st::Fill::Picture { rel_id, tile } => {
            o.kind = 4;
            o.rel_id = rel_id;
            o.tile = tile
        }
    }
    o
}

fn dash_in(d: u8) -> st::Dash {
    *st::DASHES.get(d as usize).unwrap_or(&st::Dash::Solid)
}
fn dash_out(d: st::Dash) -> u8 {
    st::DASHES.iter().position(|x| *x == d).unwrap_or(0) as u8
}

fn line_in(l: &SlideLine) -> st::Line {
    st::Line { color: l.color.map(|c| c as u32), width_pt: l.width_pt, dash: dash_in(l.dash), head: l.head, tail: l.tail }
}
pub(crate) fn line_out(l: st::Line) -> SlideLine {
    SlideLine { color: l.color.map(|c| c as i32), width_pt: l.width_pt, dash: dash_out(l.dash), head: l.head, tail: l.tail }
}

pub(crate) fn shadow_in(s: &SlideShadow) -> st::Shadow {
    st::Shadow { color: s.color as u32, blur_pt: s.blur_pt, dist_pt: s.dist_pt, dir_deg: s.dir_deg, scale: [s.scale_x, s.scale_y], from: [s.from_x, s.from_y] }
}
pub(crate) fn shadow_out(s: st::Shadow) -> SlideShadow {
    SlideShadow { color: s.color as i32, blur_pt: s.blur_pt, dist_pt: s.dist_pt, dir_deg: s.dir_deg, scale_x: s.scale[0], scale_y: s.scale[1], from_x: s.from[0], from_y: s.from[1] }
}

pub(crate) fn style_in(s: &SlideShapeStyle) -> st::ShapeStyle {
    st::ShapeStyle {
        fill: s.fill.as_ref().map(fill_in),
        line: s.line.as_ref().map(line_in),
        shadow: s.shadow.as_ref().map(shadow_in),
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        effects: None,
    }
}
pub(crate) fn style_out(s: st::ShapeStyle) -> SlideShapeStyle {
    SlideShapeStyle {
        fill: s.fill.map(fill_out),
        line: s.line.map(line_out),
        shadow: s.shadow.map(shadow_out),
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        effects: effects_out(s.effects),
    }
}

/// The DrawingML fill element (`a:noFill`, `a:solidFill`, `a:gradFill` or `a:blipFill`).
#[uniffi::export]
pub fn slide_fill_xml(fill: SlideFill) -> String {
    st::fill_xml(&fill_in(&fill))
}

/// The DrawingML `a:ln` element.
#[uniffi::export]
pub fn slide_line_xml(line: SlideLine) -> String {
    st::line_xml(&line_in(&line))
}

/// A `p:bg` element for a slide background.
#[uniffi::export]
pub fn slide_bg_xml(fill: SlideFill) -> String {
    st::bg_xml(&fill_in(&fill))
}

/// Returns `sp_pr_xml` (a whole `p:spPr` element) with the style's fill, line, shadow and flip applied in schema order.
#[uniffi::export]
pub fn slide_apply_sppr(sp_pr_xml: String, style: SlideShapeStyle) -> String {
    st::apply_sppr(&sp_pr_xml, &style_in(&style))
}

/// Reads the fill, line, shadow and flip of a `p:spPr` element.
#[uniffi::export]
pub fn slide_style_from_sppr(sp_pr_xml: String) -> SlideShapeStyle {
    style_out(st::style_from_sppr(sp_pr_xml.as_bytes()))
}

/// ODF graphic properties (`draw:*`, `svg:*`) for a style; `gradient_name` names the gradient element when one is needed.
#[uniffi::export]
pub fn slide_odf_graphic(style: SlideShapeStyle, gradient_name: String) -> SlideOdfGraphic {
    let (props, gradient_xml) = st::odf_graphic_props(&style_in(&style), &gradient_name);
    SlideOdfGraphic { props: props.into_iter().map(|(key, value)| SlideKv { key, value }).collect(), gradient_xml }
}

/// The `draw:stroke-dash` element for a dash pattern: (name, xml), or null for a solid line.
#[uniffi::export]
pub fn slide_odf_dash(dash: u8) -> Option<SlideKv> {
    st::odf_dash_xml(dash_in(dash)).map(|(key, value)| SlideKv { key, value })
}

/// The `draw:marker` element for a line end: (name, xml), or null for none.
#[uniffi::export]
pub fn slide_odf_marker(kind: u8) -> Option<SlideKv> {
    st::odf_marker_xml(kind).map(|(key, value)| SlideKv { key, value })
}

/// The style held by ODF graphic properties.
#[uniffi::export]
pub fn slide_style_from_odf(props: Vec<SlideKv>) -> SlideShapeStyle {
    let p: Vec<(String, String)> = props.into_iter().map(|kv| (kv.key, kv.value)).collect();
    style_out(st::style_from_odf(&p))
}

/// A fill from an ODF `draw:gradient` element.
#[uniffi::export]
pub fn slide_gradient_from_odf(xml: String) -> Option<SlideFill> {
    st::gradient_from_odf(xml.as_bytes()).map(fill_out)
}

// ------------------------------------------------------------------------------------------------------------------- theme

/// A theme. `colors` has 12 slots: dk1, lt1, dk2, lt2, accent1..6, hlink, folHlink.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideTheme {
    pub name: String,
    pub colors: Vec<i32>,
    pub major_font: String,
    pub minor_font: String,
}

pub(crate) fn theme_out(t: th::Theme) -> SlideTheme {
    SlideTheme {
        name: t.name,
        colors: t.colors.slots().iter().map(|c| *c as i32).collect(),
        major_font: t.major_font,
        minor_font: t.minor_font,
    }
}
pub(crate) fn theme_in(t: &SlideTheme) -> th::Theme {
    let mut c = [0xFF00_0000u32; 12];
    for (i, v) in t.colors.iter().take(12).enumerate() {
        c[i] = *v as u32;
    }
    th::Theme {
        name: t.name.clone(),
        colors: th::ColorScheme::from_slots(&t.name, c),
        major_font: t.major_font.clone(),
        minor_font: t.minor_font.clone(),
    }
}

/// The built-in themes.
#[uniffi::export]
pub fn slide_builtin_themes() -> Vec<SlideTheme> {
    th::builtin().into_iter().map(theme_out).collect()
}

/// Returns a `ppt/theme/themeN.xml` part with the theme's colours and fonts in place of its own.
#[uniffi::export]
pub fn slide_apply_theme_xml(theme_xml: String, theme: SlideTheme) -> String {
    th::apply_to_theme_xml(&theme_xml, &theme_in(&theme))
}

/// The theme held by a `ppt/theme/themeN.xml` part.
#[uniffi::export]
pub fn slide_theme_from_xml(theme_xml: String) -> Option<SlideTheme> {
    th::scheme_from_theme_xml(theme_xml.as_bytes()).map(theme_out)
}

/// Colour picker swatches for a theme: each theme colour and its lighter and darker shades.
#[uniffi::export]
pub fn slide_theme_swatches(theme: SlideTheme) -> Vec<i32> {
    th::swatches(&theme_in(&theme).colors).into_iter().map(|c| c as i32).collect()
}

/// The `styles.xml` fragment an .odp writes for a theme.
#[uniffi::export]
pub fn slide_odf_theme_xml(theme: SlideTheme) -> String {
    th::odf_theme_xml(&theme_in(&theme))
}

#[uniffi::export]
pub fn slide_theme_from_odf_xml(xml: String) -> Option<SlideTheme> {
    th::theme_from_odf_xml(xml.as_bytes()).map(theme_out)
}

// ----------------------------------------------------------------------------------------------------------------- package

/// The content types of a package saved as another variant (`ext`: pptx, pptm, potx, potm, ppsx, ppsm). Unknown `ext`: unchanged.
#[uniffi::export]
pub fn slide_retarget_content_types(ct_xml: String, ext: String) -> String {
    match pkg::Variant::from_ext(&ext) {
        Some(v) => pkg::retarget_content_types(&ct_xml, v),
        None => ct_xml,
    }
}

/// The variant a package is, by its content types: "pptx", "pptm", "potx", "potm", "ppsx" or "ppsm".
#[uniffi::export]
pub fn slide_variant_of(ct_xml: String) -> String {
    pkg::variant_of(ct_xml.as_bytes()).ext().to_string()
}

/// True when the variant keeps macros.
#[uniffi::export]
pub fn slide_variant_has_macros(ext: String) -> bool {
    pkg::Variant::from_ext(&ext).is_some_and(|v| v.has_macros())
}

/// The macro parts named in the content types (to drop when saving without macros).
#[uniffi::export]
pub fn slide_macro_parts(ct_xml: String) -> Vec<String> {
    pkg::macro_parts(&ct_xml)
}

/// `ppt/_rels/presentation.xml.rels` without the macro relationship.
#[uniffi::export]
pub fn slide_drop_vba_rel(pres_rels_xml: String) -> String {
    pkg::drop_vba_rel(&pres_rels_xml)
}

// ----------------------------------------------------------------------------------------------------------------- arrange

#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl From<SlideRect> for ar::Rect {
    fn from(r: SlideRect) -> Self {
        ar::Rect::new(r.x, r.y, r.w, r.h)
    }
}
impl From<ar::Rect> for SlideRect {
    fn from(r: ar::Rect) -> Self {
        SlideRect { x: r.x, y: r.y, w: r.w, h: r.h }
    }
}

fn rects(v: &[SlideRect]) -> Vec<ar::Rect> {
    v.iter().map(|r| (*r).into()).collect()
}
fn rects_out(v: Vec<ar::Rect>) -> Vec<SlideRect> {
    v.into_iter().map(Into::into).collect()
}

#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideGuide {
    pub vertical: bool,
    pub pos: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideSnap {
    pub rect: SlideRect,
    pub guides: Vec<SlideGuide>,
}

fn snap_out(s: ar::Snap) -> SlideSnap {
    SlideSnap { rect: s.rect.into(), guides: s.guides.into_iter().map(|g| SlideGuide { vertical: g.vertical, pos: g.pos }).collect() }
}

#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideFlip {
    pub rotation_deg: f32,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// The rectangle around all of `rects`.
#[uniffi::export]
pub fn slide_bounds(rects_in: Vec<SlideRect>) -> SlideRect {
    ar::bounds(&rects(&rects_in)).into()
}

/// Aligns `rects`. `how`: 0 left, 1 centre, 2 right, 3 top, 4 middle, 5 bottom. One rectangle, or `to_slide`, aligns to the slide.
#[uniffi::export]
pub fn slide_align(rects_in: Vec<SlideRect>, how: u8, to_slide: bool) -> Vec<SlideRect> {
    let a = match how {
        1 => ar::Align::Center,
        2 => ar::Align::Right,
        3 => ar::Align::Top,
        4 => ar::Align::Middle,
        5 => ar::Align::Bottom,
        _ => ar::Align::Left,
    };
    rects_out(ar::align(&rects(&rects_in), a, to_slide))
}

/// Spaces `rects` evenly, across or down, between the outer two (or the slide edges when `to_slide`).
#[uniffi::export]
pub fn slide_distribute(rects_in: Vec<SlideRect>, horizontal: bool, to_slide: bool) -> Vec<SlideRect> {
    rects_out(ar::distribute(&rects(&rects_in), horizontal, to_slide))
}

/// Moves `moving` onto the nearest edge or centre of `others`, the slide, or the grid (`grid` step, fraction of the slide),
/// within `tol`; also gives the guide lines to draw.
#[uniffi::export]
pub fn slide_snap(moving: SlideRect, others: Vec<SlideRect>, grid: Option<f32>, tol: f32) -> SlideSnap {
    snap_out(ar::snap(moving.into(), &rects(&others), grid, tol))
}

/// Snaps the moving edges of a rectangle being resized (`from_end_x`: the right edge moves; `from_end_y`: the bottom edge moves).
#[uniffi::export]
pub fn slide_snap_resize(r: SlideRect, others: Vec<SlideRect>, grid: Option<f32>, tol: f32, from_end_x: bool, from_end_y: bool) -> SlideSnap {
    snap_out(ar::snap_resize(r.into(), &rects(&others), grid, tol, (from_end_x, from_end_y)))
}

/// The new drawing order (back to front) after moving `sel`. `how`: 0 forward, 1 backward, 2 to front, 3 to back.
#[uniffi::export]
pub fn slide_reorder(order: Vec<u32>, sel: Vec<u32>, how: u8) -> Vec<u32> {
    let z = match how {
        1 => ar::ZMove::Backward,
        2 => ar::ZMove::ToFront,
        3 => ar::ZMove::ToBack,
        _ => ar::ZMove::Forward,
    };
    ar::reorder(&order, &sel, z)
}

/// Where a group child is on the slide, given the group's child frame `ch` and its frame `frame` on the slide.
#[uniffi::export]
pub fn slide_child_on_slide(child: SlideRect, ch: SlideRect, frame: SlideRect) -> SlideRect {
    ar::child_on_slide(child.into(), ch.into(), frame.into()).into()
}

/// The children of a group after the group frame changes from `old` to `new`.
#[uniffi::export]
pub fn slide_resize_group(children: Vec<SlideRect>, old: SlideRect, new: SlideRect) -> Vec<SlideRect> {
    rects_out(ar::resize_group(&rects(&children), old.into(), new.into()))
}

/// Flips a shape left to right (`horizontal`) or top to bottom: the new rotation and flip flags.
#[uniffi::export]
pub fn slide_flip(rotation_deg: f32, flip_h: bool, flip_v: bool, horizontal: bool) -> SlideFlip {
    let (r, h, v) = ar::flip(rotation_deg, flip_h, flip_v, horizontal);
    SlideFlip { rotation_deg: r, flip_h: h, flip_v: v }
}

/// The box around a rectangle turned by `deg` on a slide of width / height `aspect`.
#[uniffi::export]
pub fn slide_rotated_bounds(r: SlideRect, deg: f32, aspect: f32) -> SlideRect {
    ar::rotated_bounds(r.into(), deg, aspect).into()
}

/// Moves a rectangle back onto the slide when it is off it.
#[uniffi::export]
pub fn slide_keep_on_slide(r: SlideRect) -> SlideRect {
    ar::keep_on_slide(r.into()).into()
}

/// Moves a rectangle by arrow-key steps (`big`: ten steps).
#[uniffi::export]
pub fn slide_nudge(r: SlideRect, dx: i32, dy: i32, step: f32, big: bool) -> SlideRect {
    ar::nudge(r.into(), dx, dy, step, big).into()
}

// ------------------------------------------------------------------------------------------------------------------ layout

/// A text or picture box of a layout. `role`: 0 title, 1 subtitle, 2 body, 3 second body, 4 first heading, 5 second heading, 6 picture.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideLayoutBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub size_pt: f32,
    pub bold: bool,
    pub center: bool,
    pub bullet: bool,
    pub role: u8,
}

fn role_in(r: u8) -> lay::Role {
    match r {
        1 => lay::Role::Subtitle,
        2 => lay::Role::Body,
        3 => lay::Role::Body2,
        4 => lay::Role::Heading1,
        5 => lay::Role::Heading2,
        6 => lay::Role::Picture,
        _ => lay::Role::Title,
    }
}

/// Layout ids in menu order (0 Title, 1 Title & Content, 5 Two Content, 6 Comparison, 2 Section, 3 Title Only, 7 Content with
/// Caption, 8 Picture with Caption, 4 Blank).
#[uniffi::export]
pub fn slide_layout_ids() -> Vec<u32> {
    lay::ALL.to_vec()
}

#[uniffi::export]
pub fn slide_layout_boxes(layout: u32) -> Vec<SlideLayoutBox> {
    lay::boxes(layout)
        .into_iter()
        .map(|b| SlideLayoutBox {
            x: b.x,
            y: b.y,
            w: b.w,
            h: b.h,
            size_pt: b.size_pt,
            bold: b.bold,
            center: b.center,
            bullet: b.bullet,
            role: b.role as u8,
        })
        .collect()
}

/// The `p:sldLayout type` of a layout.
#[uniffi::export]
pub fn slide_layout_ooxml_type(layout: u32) -> String {
    lay::ooxml_type(layout).to_string()
}

#[uniffi::export]
pub fn slide_layout_from_ooxml_type(t: String) -> Option<u32> {
    lay::from_ooxml_type(&t)
}

/// The `p:ph type` for a box role in a layout (null: a body placeholder with no type).
#[uniffi::export]
pub fn slide_layout_ph_type(role: u8, layout: u32) -> Option<String> {
    lay::ph_type(role_in(role), layout).map(String::from)
}

/// The `presentation:presentation-page-layout` auto layout name for .odp.
#[uniffi::export]
pub fn slide_layout_odf_autolayout(layout: u32) -> String {
    lay::odf_autolayout(layout).to_string()
}

// -------------------------------------------------------------------------------------------------------------------- size

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideSizePreset {
    pub id: String,
    pub w_pt: f32,
    pub h_pt: f32,
    pub ooxml: String,
}

fn preset_out(p: sz::SizePreset) -> SlideSizePreset {
    SlideSizePreset { id: p.id.into(), w_pt: p.w_pt, h_pt: p.h_pt, ooxml: p.ooxml.into() }
}

/// The slide size presets: "16:9", "4:3", "16:10", "16:9-screen", "A4", "letter".
#[uniffi::export]
pub fn slide_size_presets() -> Vec<SlideSizePreset> {
    sz::PRESETS.iter().copied().map(preset_out).collect()
}

#[uniffi::export]
pub fn slide_size_match(w_pt: f32, h_pt: f32) -> Option<SlideSizePreset> {
    sz::match_size(w_pt, h_pt).map(preset_out)
}

/// "16:9", "4:3", ..., or "1.85:1".
#[uniffi::export]
pub fn slide_ratio_label(w_pt: f32, h_pt: f32) -> String {
    sz::ratio_label(w_pt, h_pt)
}

fn fit_in(f: u8) -> sz::Fit {
    match f {
        1 => sz::Fit::Ensure,
        2 => sz::Fit::Maximize,
        _ => sz::Fit::Stretch,
    }
}

/// Where a box (fractions of the old slide) goes on a slide of another size. `fit`: 0 stretch, 1 ensure fit, 2 maximize.
#[uniffi::export]
pub fn slide_rescale(r: SlideRect, old_w: f32, old_h: f32, new_w: f32, new_h: f32, fit: u8) -> SlideRect {
    sz::rescale(r.into(), (old_w, old_h), (new_w, new_h), fit_in(fit)).into()
}

/// How much text grows or shrinks for the same change.
#[uniffi::export]
pub fn slide_font_scale(old_w: f32, old_h: f32, new_w: f32, new_h: f32, fit: u8) -> f32 {
    sz::font_scale((old_w, old_h), (new_w, new_h), fit_in(fit))
}

/// The `p:sldSz` element.
#[uniffi::export]
pub fn slide_sld_sz_xml(w_pt: f32, h_pt: f32) -> String {
    sz::sld_sz_xml(w_pt, h_pt)
}

/// The page layout properties (`fo:page-width`, `fo:page-height`, `style:print-orientation`) of an .odp page.
#[uniffi::export]
pub fn slide_odf_page_props(w_pt: f32, h_pt: f32) -> Vec<SlideKv> {
    sz::odf_page_props(w_pt, h_pt).into_iter().map(|(key, value)| SlideKv { key, value }).collect()
}

// ------------------------------------------------------------------------------------------------------------- transitions

/// The transition into a slide. `kind`: 0 none, 1 fade, 2 push, 3 wipe, 4 cover, 5 zoom, 6 morph, 7 split, 8 reveal, 9 cut,
/// 10 dissolve, 11 random. `duration_ms` 0 = the kind's default. `direction`: 0 left, 1 right, 2 up, 3 down.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideTransition {
    pub kind: u32,
    pub duration_ms: u32,
    pub direction: u8,
    pub advance_after_ms: Option<u32>,
}

fn dir_in(d: u8) -> fx::Dir {
    match d {
        1 => fx::Dir::Right,
        2 => fx::Dir::Up,
        3 => fx::Dir::Down,
        _ => fx::Dir::Left,
    }
}
fn dir_out(d: fx::Dir) -> u8 {
    match d {
        fx::Dir::Left => 0,
        fx::Dir::Right => 1,
        fx::Dir::Up => 2,
        fx::Dir::Down => 3,
    }
}

fn kind_in(k: u32) -> fx::TransitionKind {
    fx::TransitionKind::from_id(k).unwrap_or_default()
}

pub(crate) fn transition_in(t: &SlideTransition) -> fx::Transition {
    fx::Transition {
        kind: kind_in(t.kind),
        duration_ms: t.duration_ms,
        direction: dir_in(t.direction),
        advance_after_ms: t.advance_after_ms,
    }
}
pub(crate) fn transition_out(t: fx::Transition) -> SlideTransition {
    SlideTransition {
        kind: t.kind.id(),
        duration_ms: t.duration_ms,
        direction: dir_out(t.direction),
        advance_after_ms: t.advance_after_ms,
    }
}

/// The transition element(s) for a `.pptx` slide (empty for none).
#[uniffi::export]
pub fn slide_transition_pptx_xml(t: SlideTransition) -> String {
    fx::transition_pptx_xml(&transition_in(&t))
}

/// The transition of a `.pptx` slide part.
#[uniffi::export]
pub fn slide_transition_from_pptx(slide_xml: String) -> Option<SlideTransition> {
    fx::transition_from_pptx(slide_xml.as_bytes()).map(transition_out)
}

/// The ODF attributes (`presentation:*`, `smil:*`) of the slide's drawing-page style for a transition.
#[uniffi::export]
pub fn slide_transition_odf_attrs(t: SlideTransition) -> Vec<SlideKv> {
    fx::transition_odf_attrs(&transition_in(&t)).into_iter().map(|(key, value)| SlideKv { key, value }).collect()
}

/// Every attribute name [slide_transition_odf_attrs] may write, so a writer can clear the old ones first.
#[uniffi::export]
pub fn slide_transition_odf_attr_names() -> Vec<String> {
    fx::ODF_TRANSITION_ATTRS.iter().map(|s| s.to_string()).collect()
}

#[uniffi::export]
pub fn slide_transition_from_odf(attrs: Vec<SlideKv>) -> Option<SlideTransition> {
    let a: Vec<(String, String)> = attrs.into_iter().map(|kv| (kv.key, kv.value)).collect();
    fx::transition_from_odf(&a).map(transition_out)
}

#[uniffi::export]
pub fn slide_transition_default_ms(kind: u32) -> u32 {
    kind_in(kind).default_ms()
}

#[uniffi::export]
pub fn slide_transition_has_direction(kind: u32) -> bool {
    kind_in(kind).has_direction()
}

/// How one slide is drawn during a transition: opacity, offset and scale (fractions of the slide) and the visible part.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideLayer {
    pub opacity: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub clip_l: f32,
    pub clip_t: f32,
    pub clip_r: f32,
    pub clip_b: f32,
}

#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideTransitionFrame {
    pub outgoing: SlideLayer,
    pub incoming: SlideLayer,
    /// Draw the incoming slide over the outgoing one.
    pub incoming_on_top: bool,
}

fn layer_out(l: fx::Layer) -> SlideLayer {
    SlideLayer { opacity: l.opacity, dx: l.dx, dy: l.dy, scale: l.scale, clip_l: l.clip.0, clip_t: l.clip.1, clip_r: l.clip.2, clip_b: l.clip.3 }
}

/// The two slides at `progress` (0..1, linear; the easing is applied here).
#[uniffi::export]
pub fn slide_transition_frame(kind: u32, direction: u8, progress: f32) -> SlideTransitionFrame {
    let k = kind_in(kind);
    let d = dir_in(direction);
    let (outgoing, incoming) = fx::transition_frame(k, d, progress);
    SlideTransitionFrame { outgoing: layer_out(outgoing), incoming: layer_out(incoming), incoming_on_top: fx::incoming_on_top(k, d) }
}

/// A shape for morph matching: its name (or text) and where it is.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideNamedRect {
    pub name: String,
    pub rect: SlideRect,
}

#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlidePair {
    pub from: u32,
    pub to: u32,
}

/// Which shape of the old slide becomes which shape of the new slide in a morph (by index).
#[uniffi::export]
pub fn slide_morph_pairs(from: Vec<SlideNamedRect>, to: Vec<SlideNamedRect>) -> Vec<SlidePair> {
    let tup = |r: SlideRect| (r.x, r.y, r.w, r.h);
    let f: Vec<(String, (f32, f32, f32, f32))> = from.into_iter().map(|n| (n.name, tup(n.rect))).collect();
    let t: Vec<(String, (f32, f32, f32, f32))> = to.into_iter().map(|n| (n.name, tup(n.rect))).collect();
    fx::morph_pairs(&f, &t).into_iter().map(|(a, b)| SlidePair { from: a as u32, to: b as u32 }).collect()
}

#[uniffi::export]
pub fn slide_lerp_rect(a: SlideRect, b: SlideRect, t: f32) -> SlideRect {
    let (x, y, w, h) = fx::lerp_rect((a.x, a.y, a.w, a.h), (b.x, b.y, b.w, b.h), t);
    SlideRect { x, y, w, h }
}

#[uniffi::export]
pub fn slide_ease(t: f32) -> f32 {
    fx::ease(t)
}

// -------------------------------------------------------------------------------------------------------------- animations

/// One animation. `class`: 0 entrance, 1 emphasis, 2 exit, 3 motion path. `effect`: an id of that class (entrance 0 fade ..
/// 9 bounce, emphasis 0 pulse .. 6 bold flash, exit 0 fade .. 7 shrink and turn, motion 0 right, 1 down, 2 arc, 3 loop,
/// 4 diagonal; the motion presets carry their own geometry, see `slide_motion_path_points`). `trigger`: 0 on click,
/// 1 with previous, 2 after previous.
/// `duration_ms` 0 = the effect's default.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideAnim {
    pub key: u32,
    pub class: u8,
    pub effect: u16,
    pub trigger: u8,
    pub delay_ms: u32,
    pub duration_ms: u32,
    /// A motion path of its own, as a PowerPoint path string ("M 0 0 L .. E"); null travels the preset's path.
    pub path: Option<String>,
    /// The first and the last paragraph that it is for (`DeckLine.at`); -1: the whole shape. 65535: a part of the shape that is not
    /// drawn on its own (a series of a chart).
    #[uniffi(default = -1)]
    pub para_from: i32,
    #[uniffi(default = -1)]
    pub para_to: i32,
    /// PowerPoint's presetSubtype: the side it comes from (1 top, 2 right, 4 bottom, 8 left), or how a split opens. 0: its own.
    #[uniffi(default = 0)]
    pub sub: u16,
    /// Size, turn in degrees or opacity at the end of an emphasis effect. 0: its own.
    #[uniffi(default = 0.0)]
    pub amount: f32,
    /// How often it plays, in thousandths. 0: once, 4294967295: until the slide goes.
    #[uniffi(default = 0)]
    pub repeat: u32,
    /// It plays backwards too, each time.
    #[uniffi(default = false)]
    pub reverse: bool,
    /// Its text goes piece by piece: 0 no, 1 word by word, 2 letter by letter, each one `gap_ms` after the one before it.
    #[uniffi(default = 0)]
    pub by: u8,
    #[uniffi(default = 0)]
    pub gap_ms: u32,
    /// The shape that starts it with a tap; null: it belongs to the clicks of the slide.
    #[uniffi(default = None)]
    pub on: Option<u32>,
}

/// A paragraph of a shape, for the effects that go by word or by letter.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideText {
    pub key: u32,
    /// `DeckLine.at`
    pub para: i32,
    /// As it is drawn, with its list number `prefix` first.
    pub text: String,
    #[uniffi(default = "")]
    pub prefix: String,
}

/// A tap on a shape that starts effects. The caller keeps the time: it fills in `t_ms`, found again by `id`.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideTap {
    pub on: u32,
    /// Which group of the shape's effects it started, from 1.
    pub click: u32,
    /// The clicks of the slide before it.
    pub after: u32,
    /// The time since the tap; 4294967295: its effects are over.
    pub t_ms: u32,
    pub id: u32,
}

/// A part of a paragraph that looks the same, from `from` to `to` (UTF-16). `state` comes on top of the look of the paragraph.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideRun {
    pub from: u32,
    pub to: u32,
    pub state: SlideShapeState,
}

/// The look of a paragraph whose text goes by word or by letter.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideTextState {
    pub key: u32,
    pub para: i32,
    pub runs: Vec<SlideRun>,
}

/// The box of a shape, in fractions of the slide, and its turn in degrees.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideBox {
    pub key: u32,
    pub rect: SlideRect,
    pub rotation_deg: f32,
}

/// The fields that most animations do not use, for a caller that names only what it sets.
#[cfg(test)]
fn plain_anim(key: u32, class: u8, effect: u16, trigger: u8, delay_ms: u32, duration_ms: u32) -> SlideAnim {
    SlideAnim { key, class, effect, trigger, delay_ms, duration_ms, path: None, para_from: -1, para_to: -1, sub: 0, amount: 0.0, repeat: 0, reverse: false, by: 0, gap_ms: 0, on: None }
}

fn class_in(c: u8) -> fx::EffectClass {
    match c {
        1 => fx::EffectClass::Emphasis,
        2 => fx::EffectClass::Exit,
        3 => fx::EffectClass::Motion,
        _ => fx::EffectClass::Entrance,
    }
}
fn class_out(c: fx::EffectClass) -> u8 {
    match c {
        fx::EffectClass::Entrance => 0,
        fx::EffectClass::Emphasis => 1,
        fx::EffectClass::Exit => 2,
        fx::EffectClass::Motion => 3,
    }
}

pub(crate) fn anim_in(a: &SlideAnim) -> fx::Anim {
    fx::Anim {
        key: a.key,
        class: class_in(a.class),
        effect: a.effect,
        trigger: match a.trigger {
            1 => fx::Trigger::WithPrevious,
            2 => fx::Trigger::AfterPrevious,
            _ => fx::Trigger::OnClick,
        },
        delay_ms: a.delay_ms,
        duration_ms: a.duration_ms,
        path: a.path.as_deref().and_then(motion::MotionPath::from_path),
        paras: u16::try_from(a.para_from).ok().map(|st| (st, u16::try_from(a.para_to).unwrap_or(st).max(st))),
        sub: a.sub,
        amount: a.amount,
        repeat: a.repeat,
        reverse: a.reverse,
        by: match a.by {
            1 => Some(fx::By::Word),
            2 => Some(fx::By::Letter),
            _ => None,
        },
        gap_ms: a.gap_ms,
        on: a.on,
    }
}
pub(crate) fn anim_out(a: fx::Anim) -> SlideAnim {
    SlideAnim {
        key: a.key,
        class: class_out(a.class),
        effect: a.effect,
        trigger: match a.trigger {
            fx::Trigger::OnClick => 0,
            fx::Trigger::WithPrevious => 1,
            fx::Trigger::AfterPrevious => 2,
        },
        delay_ms: a.delay_ms,
        duration_ms: a.duration_ms,
        path: a.path.as_ref().map(|p| p.to_pptx_path()),
        para_from: a.paras.map_or(-1, |p| i32::from(p.0)),
        para_to: a.paras.map_or(-1, |p| i32::from(p.1)),
        sub: a.sub,
        amount: a.amount,
        repeat: a.repeat,
        reverse: a.reverse,
        by: match a.by {
            None => 0,
            Some(fx::By::Word) => 1,
            Some(fx::By::Letter) => 2,
        },
        gap_ms: a.gap_ms,
        on: a.on,
    }
}

/// How many effects a class has.
#[uniffi::export]
pub fn slide_effect_count(class: u8) -> u16 {
    fx::effect_count(class_in(class))
}

#[uniffi::export]
pub fn slide_effect_default_ms(class: u8, effect: u16) -> u32 {
    fx::default_duration_ms(class_in(class), effect)
}

/// A motion path built from its parts: `kind` 0 line to (dx, dy), 1 arc to (dx, dy) bowing `bow`, 2 freeform through
/// `points` (x, y pairs), 3 loop of radius dx. Slide fractions, relative to the shape's start.
fn motion_path(kind: u8, dx: f32, dy: f32, bow: f32, points: &[f32]) -> motion::MotionPath {
    match kind {
        1 => motion::MotionPath::arc(dx, dy, bow),
        2 => motion::MotionPath::freeform(&points.chunks_exact(2).map(|c| (c[0], c[1])).collect::<Vec<_>>()),
        3 => motion::MotionPath::loop_path(dx),
        _ => motion::MotionPath::line(dx, dy),
    }
}

/// `n + 1` points (x, y pairs) evenly spaced by arc length along motion preset `effect` (0 right .. 4 diagonal),
/// for drawing the path in the editor. Relative to the shape's start, in slide fractions.
#[uniffi::export]
pub fn slide_motion_preset_points(effect: u16, n: u32) -> Vec<f32> {
    motion::MotionPath::preset(effect).samples(n as usize).into_iter().flat_map(|(x, y)| [x, y]).collect()
}

/// `n + 1` points along a path of the caller's own (see the kinds above), evenly spaced by arc length.
#[uniffi::export]
pub fn slide_motion_path_points(kind: u8, dx: f32, dy: f32, bow: f32, points: Vec<f32>, n: u32) -> Vec<f32> {
    motion_path(kind, dx, dy, bow, &points).samples(n as usize).into_iter().flat_map(|(x, y)| [x, y]).collect()
}

/// The offset `[dx, dy]` at progress `t` (0..1) along a path of the caller's own, by arc length.
#[uniffi::export]
pub fn slide_motion_path_sample(kind: u8, dx: f32, dy: f32, bow: f32, points: Vec<f32>, t: f32) -> Vec<f32> {
    let (x, y) = motion_path(kind, dx, dy, bow, &points).sample(t);
    vec![x, y]
}

/// The length of a path of the caller's own, in slide fractions.
#[uniffi::export]
pub fn slide_motion_path_length(kind: u8, dx: f32, dy: f32, bow: f32, points: Vec<f32>) -> f32 {
    motion_path(kind, dx, dy, bow, &points).length()
}

/// PowerPoint's `p:animMotion/@path` string for a path of the caller's own.
#[uniffi::export]
pub fn slide_motion_path_pptx(kind: u8, dx: f32, dy: f32, bow: f32, points: Vec<f32>) -> String {
    motion_path(kind, dx, dy, bow, &points).to_pptx_path()
}

/// The `p:timing` element for a slide's animations (empty when there are none). `key` is the shape's `p:cNvPr id`.
#[uniffi::export]
pub fn slide_timing_pptx_xml(anims: Vec<SlideAnim>) -> String {
    let a: Vec<fx::Anim> = anims.iter().map(anim_in).collect();
    fx::timing_pptx_xml(&a)
}

/// The animations of a `.pptx` slide part, in sequence order.
#[uniffi::export]
pub fn slide_timing_from_pptx(slide_xml: String) -> Vec<SlideAnim> {
    fx::timing_from_pptx(slide_xml.as_bytes()).into_iter().map(anim_out).collect()
}

/// A shape key and the `xml:id` / `draw:id` an .odp writes for it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideKeyId {
    pub key: u32,
    pub id: String,
}

/// The `anim:par` element of an .odp page for its animations.
#[uniffi::export]
pub fn slide_timing_odf_xml(anims: Vec<SlideAnim>, ids: Vec<SlideKeyId>) -> String {
    let a: Vec<fx::Anim> = anims.iter().map(anim_in).collect();
    fx::timing_odf_xml(&a, |k| ids.iter().find(|i| i.key == k).map(|i| i.id.clone()).unwrap_or_else(|| format!("id{k}")))
}

/// The animations of an .odp `draw:page` element.
#[uniffi::export]
pub fn slide_timing_from_odf(page_xml: String, ids: Vec<SlideKeyId>) -> Vec<SlideAnim> {
    fx::timing_from_odf(page_xml.as_bytes(), |s| ids.iter().find(|i| i.id == s).map(|i| i.key))
        .into_iter()
        .map(anim_out)
        .collect()
}

/// The look of a shape, or of one paragraph of its text, at one moment of the show; offsets are fractions of the slide, scale and
/// rotation are about the middle of the shape (of the paragraph).
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideShapeState {
    pub key: u32,
    /// The paragraph (`DeckLine.at`), with all that the shape does already in it; -1: the shape and its other paragraphs.
    pub para: i32,
    pub visible: bool,
    pub opacity: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    /// The part of the box that is seen, as fractions of it.
    pub clip_l: f32,
    pub clip_t: f32,
    pub clip_r: f32,
    pub clip_b: f32,
    /// The share of a full turn that is seen, clockwise from the top; 1: all.
    pub wedge: f32,
}

/// The animations of one slide laid out in time, for the slide show.
#[derive(uniffi::Object)]
pub struct SlideTimeline {
    inner: fx::Timeline,
}

#[uniffi::export]
impl SlideTimeline {
    /// `all_keys`: every shape on the slide, back to front.
    #[uniffi::constructor]
    pub fn new(anims: Vec<SlideAnim>, all_keys: Vec<u32>) -> Arc<Self> {
        let a: Vec<fx::Anim> = anims.iter().map(anim_in).collect();
        Arc::new(SlideTimeline { inner: fx::Timeline::new(&a, &all_keys) })
    }

    /// With the text of the shapes, for the effects that go by word or by letter; without it, these play as a whole.
    #[uniffi::constructor]
    pub fn with_text(anims: Vec<SlideAnim>, all_keys: Vec<u32>, texts: Vec<SlideText>) -> Arc<Self> {
        let a: Vec<fx::Anim> = anims.iter().map(anim_in).collect();
        let texts: Vec<fx::Text> = texts
            .into_iter()
            .filter_map(|t| {
                let prefix = if t.text.starts_with(&t.prefix) { t.prefix.len() } else { 0 };
                Some(fx::Text { key: t.key, para: u16::try_from(t.para).ok()?, text: t.text, prefix })
            })
            .collect();
        Arc::new(SlideTimeline { inner: fx::Timeline::with_text(&a, &all_keys, &texts) })
    }

    /// The same with fades in place of movement, for a person who has turned animations off.
    #[uniffi::constructor]
    pub fn calm(anims: Vec<SlideAnim>, all_keys: Vec<u32>) -> Arc<Self> {
        let a: Vec<fx::Anim> = anims.iter().map(anim_in).collect();
        Arc::new(SlideTimeline { inner: fx::Timeline::new(&fx::calm(&a), &all_keys) })
    }

    /// How many clicks the slide's animations take.
    pub fn clicks(&self) -> u32 {
        self.inner.clicks()
    }

    /// True when some animations play as soon as the slide opens (before the first click).
    pub fn plays_on_open(&self) -> bool {
        self.inner.plays_on_open()
    }

    /// True when an effect of this click or of one before it has no end: the slide is drawn for as long as it is shown.
    pub fn runs_on(&self, click: u32) -> bool {
        self.inner.runs_on(click)
    }

    /// How long the animations of a click run (click 0 = on open). One with no end counts as one time.
    pub fn click_duration_ms(&self, click: u32) -> u32 {
        self.inner.click_duration_ms(click)
    }

    /// Every shape's look `t_ms` after click `click` started (click 0 = the slide opened), and after them the look of each paragraph
    /// that has an effect of its own. 4294967295 ms: all of the click is done.
    pub fn state_at(&self, click: u32, t_ms: u32) -> Vec<SlideShapeState> {
        self.inner.state_at(click, t_ms).into_iter().map(state_out).collect()
    }

    /// The look before any effect has started, while the slide itself still comes in.
    pub fn state_before(&self) -> Vec<SlideShapeState> {
        self.inner.state_before().into_iter().map(state_out).collect()
    }

    /// Like `state_at`, with the taps on shapes so far.
    pub fn look(&self, click: u32, t_ms: u32, taps: Vec<SlideTap>) -> Vec<SlideShapeState> {
        self.inner.look(click, t_ms, &taps_in(&taps)).into_iter().map(state_out).collect()
    }

    /// The paragraphs whose text goes by word or by letter, at the moment of `look`.
    pub fn text_at(&self, click: u32, t_ms: u32, taps: Vec<SlideTap>) -> Vec<SlideTextState> {
        self.inner.text_at(click, t_ms, &taps_in(&taps)).into_iter().map(text_out).collect()
    }

    /// Like `text_at`, before any effect has started.
    pub fn text_before(&self) -> Vec<SlideTextState> {
        self.inner.text_before().into_iter().map(text_out).collect()
    }

    /// `taps` with one more, on the shape `on` after `click` clicks; null when a tap on this shape starts nothing.
    pub fn tap(&self, taps: Vec<SlideTap>, on: u32, click: u32) -> Option<Vec<SlideTap>> {
        let all = self.inner.tap(&taps_in(&taps), on, click)?;
        Some(all.into_iter().map(|t| SlideTap { on: t.on, click: t.click, after: t.after, t_ms: t.t_ms, id: t.id }).collect())
    }

    /// How long the effects of a tap run (`SlideTap.click`); one with no end counts as one time.
    pub fn tap_ms(&self, on: u32, click: u32) -> u32 {
        self.inner.tap_ms(on, click)
    }

    /// True when an effect of a tap has no end.
    pub fn tap_runs_on(&self, on: u32, click: u32) -> bool {
        self.inner.tap_runs_on(on, click)
    }

    /// The shape that a tap at a point of the slide starts effects with, null when there is none. `boxes`: the shapes in drawing order;
    /// `aspect`: the width of the slide / its height.
    #[allow(clippy::too_many_arguments)]
    pub fn tapped(&self, x: f32, y: f32, aspect: f32, boxes: Vec<SlideBox>, click: u32, t_ms: u32, taps: Vec<SlideTap>) -> Option<u32> {
        let boxes: Vec<(u32, (f32, f32, f32, f32), f32)> = boxes.iter().map(|b| (b.key, (b.rect.x, b.rect.y, b.rect.w, b.rect.h), b.rotation_deg)).collect();
        self.inner.tapped(x, y, aspect, &boxes, click, t_ms, &taps_in(&taps))
    }
}

fn taps_in(taps: &[SlideTap]) -> Vec<fx::Tap> {
    taps.iter().map(|t| fx::Tap { on: t.on, click: t.click, after: t.after, t_ms: t.t_ms, id: t.id }).collect()
}

fn text_out(t: fx::TextState) -> SlideTextState {
    let runs = t.runs.into_iter().map(|r| SlideRun { from: r.from, to: r.to, state: state_out(r.state) }).collect();
    SlideTextState { key: t.key, para: i32::from(t.para), runs }
}

fn state_out(s: fx::ShapeState) -> SlideShapeState {
    SlideShapeState {
        key: s.key,
        para: s.para.map_or(-1, i32::from),
        visible: s.visible,
        opacity: s.opacity,
        dx: s.dx,
        dy: s.dy,
        scale: s.scale,
        rotation_deg: s.rotation_deg,
        clip_l: s.clip.0,
        clip_t: s.clip.1,
        clip_r: s.clip.2,
        clip_b: s.clip.3,
        wedge: s.wedge,
    }
}

// ---------------------------------------------------------------------------------------------------- export & connectors

/// Pixel size of an exported slide image.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideImageSize {
    pub width_px: u32,
    pub height_px: u32,
}

/// The pixel size for a slide of `w_pt` x `h_pt` points exported (as an image) with its long edge
/// `long_edge_px` pixels, keeping the aspect ratio; each edge is at least 1.
#[uniffi::export]
pub fn slide_image_size(w_pt: f32, h_pt: f32, long_edge_px: u32) -> SlideImageSize {
    let s = ex::image_size(w_pt, h_pt, long_edge_px);
    SlideImageSize { width_px: s.width_px, height_px: s.height_px }
}

/// One stretch of an exported video: one slide at one build step. Render `slide_index` at
/// `step`, repeat it for `frame_count` frames from `start_frame`; the first `transition_in_ms`
/// of the segment is the transition into the slide (step 0 only).
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlideVideoSegment {
    pub slide_index: u32,
    pub step: u32,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub transition_in_ms: u32,
    pub start_frame: u64,
    pub frame_count: u64,
}

/// The video (MP4) schedule for a deck, as segments in playing order. The total duration is the
/// last segment's `start_ms + duration_ms` (0 when there are no segments); the total frame count
/// is its `start_frame + frame_count`.
///
/// The four lists are per slide, in deck order (the slide count is the longest list; missing
/// entries default to not hidden, no clicks, no transition, no auto-advance): `hidden` slides
/// are skipped unless all are hidden, `build_clicks` gives each slide that many extra step
/// segments, `transition_ms` is carved from the start of the slide's first segment (never
/// added), and `auto_ms` is the slide's total dwell split across its steps (-1, or any negative
/// value, for none: then each step lasts `secs_per_step` seconds). `fps` is clamped to 1..=240
/// and every segment lasts at least one frame.
#[uniffi::export]
pub fn slide_video_plan(hidden: Vec<bool>, build_clicks: Vec<u32>, transition_ms: Vec<u32>, auto_ms: Vec<i64>, fps: u32, secs_per_step: f32) -> Vec<SlideVideoSegment> {
    let n = hidden.len().max(build_clicks.len()).max(transition_ms.len()).max(auto_ms.len());
    let slides: Vec<ex::VideoSlide> = (0..n)
        .map(|i| ex::VideoSlide {
            hidden: hidden.get(i).copied().unwrap_or(false),
            build_clicks: build_clicks.get(i).copied().unwrap_or(0),
            transition_ms: transition_ms.get(i).copied().unwrap_or(0),
            auto_advance_ms: auto_ms.get(i).copied().filter(|v| *v >= 0).map(|v| v.min(u32::MAX as i64) as u32),
        })
        .collect();
    ex::video_plan(&slides, fps, secs_per_step)
        .segments
        .into_iter()
        .map(|s| SlideVideoSegment {
            slide_index: s.slide_index,
            step: s.step,
            start_ms: s.start_ms,
            duration_ms: s.duration_ms,
            transition_in_ms: s.transition_in_ms,
            start_frame: s.start_frame,
            frame_count: s.frame_count,
        })
        .collect()
}

/// A point on the slide (fractions of the slide).
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct SlidePoint {
    pub x: f32,
    pub y: f32,
}

/// Where a connector attaches to `r`: on `side` (0 top, 1 right, 2 bottom, 3 left), `fraction`
/// of the way along that side.
#[uniffi::export]
pub fn slide_anchor_point(r: SlideRect, side: u8, fraction: f32) -> SlidePoint {
    let p = ar::anchor_point(r.into(), ar::Side::from_id(side), fraction);
    SlidePoint { x: p.x, y: p.y }
}

/// The elbow (orthogonal) route of a connector between two anchors, as polyline points from the
/// `from` anchor to the `to` anchor. The line leaves each box straight out of its side
/// (0 top, 1 right, 2 bottom, 3 left) for `stub` (a fraction of the slide), then turns at right
/// angles, detouring around the boxes when it would otherwise double back.
#[uniffi::export]
pub fn slide_connector_route(from: SlideRect, from_side: u8, from_fraction: f32, to: SlideRect, to_side: u8, to_fraction: f32, stub: f32) -> Vec<SlidePoint> {
    ar::connector_route(from.into(), ar::Side::from_id(from_side), from_fraction, to.into(), ar::Side::from_id(to_side), to_fraction, stub)
        .into_iter()
        .map(|p| SlidePoint { x: p.x, y: p.y })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_and_menu_cross_the_boundary() {
        let o = slide_shape_outline("rightArrow".into(), 100.0, 50.0, vec![]);
        assert!(!o.paths.is_empty() && !o.open);
        assert!(slide_shape_menu().iter().any(|g| g.name == "flowchart" && !g.shapes.is_empty()));
    }

    #[test]
    fn style_round_trips_through_sppr() {
        let style = SlideShapeStyle {
            fill: Some(SlideFill {
                kind: 2,
                color: 0,
                angle_deg: 90.0,
                stops: vec![SlideStop { pos: 0.0, color: 0xFFFF0000u32 as i32 }, SlideStop { pos: 1.0, color: 0x800000FFu32 as i32 }],
                rel_id: String::new(),
                tile: false,
            }),
            line: Some(SlideLine { color: Some(0xFF00FF00u32 as i32), width_pt: 2.0, dash: 2, head: 0, tail: 1 }),
            shadow: Some(SlideShadow { color: 0x80000000u32 as i32, blur_pt: 4.0, dist_pt: 3.0, dir_deg: 45.0, scale_x: 1.1, scale_y: 1.0, from_x: 0.0, from_y: 0.5 }),
            flip_h: true,
            flip_v: false,
            effects: None,
        };
        let xml = slide_apply_sppr("<p:spPr><a:prstGeom prst=\"rect\"/></p:spPr>".into(), style.clone());
        let back = slide_style_from_sppr(xml);
        assert_eq!(back.fill.as_ref().map(|f| f.kind), Some(2));
        assert_eq!(back.line.as_ref().map(|l| (l.dash, l.tail)), Some((2, 1)));
        assert!(back.shadow.is_some() && back.flip_h && !back.flip_v);
    }

    #[test]
    fn transition_and_timing_round_trip() {
        let t = SlideTransition { kind: 6, duration_ms: 1500, direction: 0, advance_after_ms: None };
        let xml = format!("<p:sld xmlns:p=\"p\" xmlns:mc=\"mc\" xmlns:p14=\"p14\" xmlns:p159=\"p159\">{}</p:sld>", slide_transition_pptx_xml(t.clone()));
        let back = slide_transition_from_pptx(xml).expect("transition");
        assert_eq!((back.kind, back.duration_ms), (6, 1500));

        let anims = vec![
            plain_anim(2, 0, 2, 0, 0, 0),
            plain_anim(3, 1, 2, 2, 0, 0),
            plain_anim(2, 2, 0, 0, 0, 0),
            plain_anim(3, 3, 2, 0, 0, 0),
        ];
        let timing = slide_timing_pptx_xml(anims.clone());
        let back = slide_timing_from_pptx(format!("<p:sld xmlns:p=\"p\">{timing}</p:sld>"));
        assert_eq!(back.iter().map(|a| (a.key, a.class, a.effect)).collect::<Vec<_>>(), vec![(2, 0, 2), (3, 1, 2), (2, 2, 0), (3, 3, 2)]);
        let tl = SlideTimeline::new(anims, vec![1, 2, 3]);
        assert_eq!(tl.clicks(), 3);
        assert!(!tl.state_at(0, 0).iter().find(|s| s.key == 2).unwrap().visible);
    }

    #[test]
    fn motion_paths_cross_the_boundary() {
        assert_eq!(slide_effect_count(3), 5);
        assert_eq!(slide_effect_default_ms(3, 0), 2000);
        let pts = slide_motion_preset_points(0, 4);
        assert_eq!(pts.len(), 10);
        assert_eq!((pts[0], pts[1], pts[8], pts[9]), (0.0, 0.0, 0.25, 0.0));
        assert_eq!(slide_motion_path_sample(0, 0.4, 0.0, 0.0, vec![], 0.5), vec![0.2, 0.0]);
        let arc = slide_motion_path_sample(1, 0.3, 0.0, 0.12, vec![], 0.5);
        assert!((arc[0] - 0.15).abs() < 0.002 && (arc[1] + 0.12).abs() < 0.002, "{arc:?}");
        assert!((slide_motion_path_length(2, 0.0, 0.0, 0.0, vec![0.0, 0.0, 0.3, 0.0, 0.3, 0.1]) - 0.4).abs() < 1e-6);
        assert_eq!(slide_motion_path_pptx(0, 0.25, 0.0, 0.0, vec![]), "M 0 0 L 0.25 0 E");
        // A motion animation plays along its preset in the timeline.
        let tl = SlideTimeline::new(vec![plain_anim(1, 3, 1, 0, 0, 1000)], vec![1]);
        let end = tl.state_at(1, u32::MAX)[0].clone();
        assert!(end.visible && end.dx.abs() < 1e-6 && (end.dy - 0.25).abs() < 1e-6, "{end:?}");
    }

    #[test]
    fn arrange_layout_and_size() {
        let r = slide_align(vec![SlideRect { x: 0.1, y: 0.1, w: 0.2, h: 0.2 }, SlideRect { x: 0.5, y: 0.3, w: 0.1, h: 0.1 }], 0, false);
        assert!((r[1].x - 0.1).abs() < 1e-6);
        assert_eq!(slide_reorder(vec![1, 2, 3], vec![1], 2), vec![2, 3, 1]);
        assert!(slide_layout_ids().contains(&6));
        assert_eq!(slide_layout_boxes(6).len(), 5);
        assert_eq!(slide_ratio_label(720.0, 540.0), "4:3");
        let themes = slide_builtin_themes();
        assert!(themes.len() >= 10 && themes[0].colors.len() == 12);
        assert_eq!(slide_variant_of(slide_retarget_content_types(
            "<Types><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/></Types>".into(),
            "ppsx".into())), "ppsx");
    }

    #[test]
    fn export_and_connector_cross_the_boundary() {
        assert_eq!(slide_image_size(960.0, 540.0, 1920), SlideImageSize { width_px: 1920, height_px: 1080 });

        // Slide 1 is hidden; slide 2 has two build clicks and a transition carved from its
        // first step; its 9 s auto-advance is split over the three steps.
        let plan = slide_video_plan(
            vec![false, true, false],
            vec![0, 0, 2],
            vec![0, 0, 1000],
            vec![-1, -1, 9000],
            30,
            2.0,
        );
        assert_eq!(plan.iter().map(|s| (s.slide_index, s.step)).collect::<Vec<_>>(), vec![(0, 0), (2, 0), (2, 1), (2, 2)]);
        assert_eq!(plan[0].duration_ms, 2000);
        assert_eq!((plan[1].start_ms, plan[1].duration_ms, plan[1].transition_in_ms), (2000, 3000, 1000));
        let last = plan[plan.len() - 1];
        assert_eq!(last.start_ms + last.duration_ms, 11_000);
        assert_eq!(last.start_frame + last.frame_count, 330);
        // Short lists are padded with defaults; no slides, no segments.
        assert_eq!(slide_video_plan(vec![false], vec![], vec![], vec![], 30, 1.0).len(), 1);
        assert!(slide_video_plan(vec![], vec![], vec![], vec![], 0, 0.0).is_empty());

        let a = SlideRect { x: 0.1, y: 0.1, w: 0.2, h: 0.2 };
        let b = SlideRect { x: 0.7, y: 0.6, w: 0.2, h: 0.2 };
        let anchor = slide_anchor_point(a, 1, 0.5);
        assert!((anchor.x - 0.3).abs() < 1e-6 && (anchor.y - 0.2).abs() < 1e-6);
        let route = slide_connector_route(a, 1, 0.5, b, 3, 0.5, 0.05);
        assert_eq!(route.len(), 4);
        assert!(route.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6));
        assert!((route[3].x - 0.7).abs() < 1e-6 && (route[3].y - 0.7).abs() < 1e-6);
    }
}
