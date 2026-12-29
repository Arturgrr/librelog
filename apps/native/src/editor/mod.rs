//! The note editor. The document model, its transactions and the text surface
//! come from Anarlog 2.0 (MIT); see `THIRD_PARTY_NOTICES.md`.

mod changes;
mod clipboard;
mod document;
mod files;
mod find;
mod html;
mod input;
mod mention;
mod menu;
mod model;
mod pane;
mod sequence;
mod surface;
#[cfg(test)]
mod tests;
mod transform;

pub use mention::{Mention, Suggest};
pub use pane::{EditorEvent, EditorPane};
