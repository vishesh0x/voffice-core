//! Slide logic that does not depend on a screen toolkit, shared by the Android app and the planned macOS and Linux apps.
//!
//! Positions and sizes are fractions of the slide (0..1) unless a function says otherwise. Colours are ARGB `u32`.
//! The `.pptx` and `.odp` codecs (`pptx`, `odp`, over the `model` contract) read and write whole packages in place.

pub mod click;
pub mod arrange;
pub mod comments;
mod cells;
mod date;
pub mod export;
pub mod fx;
pub mod geom;
pub mod layout;
pub mod metafile;
pub mod model;
pub mod odp;
pub mod pptx;
pub mod motion;
pub mod package;
pub mod places;
pub mod retext;
pub mod shapes;
pub mod paint;
pub mod size;
pub mod style;
pub mod textbox;
pub mod theme;
