//! Slide logic that does not depend on a screen toolkit, shared by the Android app and the planned macOS and Linux apps.
//!
//! Positions and sizes are fractions of the slide (0..1) unless a function says otherwise. Colours are ARGB `u32`.
//! Nothing here reads or writes a whole package: the `.pptx` and `.odp` codecs call these helpers for the parts they write.

pub mod arrange;
pub mod export;
pub mod fx;
pub mod geom;
pub mod layout;
pub mod motion;
pub mod package;
pub mod shapes;
pub mod paint;
pub mod size;
pub mod style;
pub mod theme;
