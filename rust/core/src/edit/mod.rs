//! What a user can do to an open document, as plain steps that can be undone. There is no user interface here, so every
//! step can be tested, and all apps edit in the same way.

pub mod deck;
pub mod pdf;
pub mod place;
pub mod sheet;
pub mod text;
pub mod word;

pub use place::{Addr, Pos};
