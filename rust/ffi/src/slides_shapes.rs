//! Slide shapes in OpenDocument across the boundary (see `documents_core::slides::shapes`).

use documents_core::slides::shapes;

/// The `draw:enhanced-geometry` element an .odp writes for preset `name` in a `w` x `h` box (only the ratio matters), mirrored
/// left to right (`flip_h`) or top to bottom (`flip_v`). Presets LibreOffice has no type of its own for carry their outline.
#[uniffi::export]
pub fn slide_shape_odf_geometry(name: String, w: f32, h: f32, flip_h: bool, flip_v: bool) -> String {
    shapes::geometry_xml(&name, w, h, flip_h, flip_v)
}
