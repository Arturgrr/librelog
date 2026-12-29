pub mod annotate;
pub mod appearance;
pub mod captures;
pub mod dictation;
pub mod dictionary;
pub mod general;
pub mod imports;
pub mod known_voices;
pub mod notes;
pub mod outside;
pub mod privacy;
pub mod shortcuts;

use std::collections::HashMap;

use gpui::{AnyView, Entity};

use super::{ai::ModelChoice, computer::Looking};
use crate::{library::Live, store::Templates};

/// What a page keeps while it is open.
#[derive(Default)]
pub struct Kept {
    pub shortcuts: shortcuts::Filter,
    pub computer: Looking,
    pub templates: Option<Entity<Live<Templates>>>,
    /// The word of the Dictionary, or the replacement, that is being changed.
    pub word: Option<String>,
    pub draft: Option<Draft>,
    /// The page of the models, which is one of its own.
    pub models: Option<AnyView>,
    pub imports: imports::Imports,
    pub outside: outside::Outside,
    pub scripts: dictation::scripts::Checked,
    pub voices: known_voices::Listed,
    pub choices: HashMap<&'static str, Entity<ModelChoice>>,
}

/// A mode or a prompt of dictation while its dialog is open.
pub struct Draft {
    pub of: dictation::Listed,
    pub id: String,
    /// What it had when the dialog opened, with what was chosen since. What is
    /// typed stays in the fields.
    pub values: HashMap<&'static str, serde_json::Value>,
    pub focus: gpui::FocusHandle,
    /// It takes the focus when it is first drawn.
    pub is_new: bool,
}
