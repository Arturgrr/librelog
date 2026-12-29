pub mod annotate;
pub mod appearance;
pub mod assistant;
pub mod captures;
pub mod diagnostics;
pub mod dictation;
pub mod dictionary;
pub mod general;
pub mod imports;
pub mod integrations;
pub mod known_voices;
pub mod notes;
pub mod notifications;
pub mod outside;
mod permissions;
pub mod privacy;
mod screen_history;
pub mod servers;
pub mod setup;
pub mod shortcuts;
pub mod storage;
mod system_keys;

use std::{collections::HashMap, rc::Rc};

use gpui::{AnyView, Entity, Subscription};

use super::{ai::ModelChoice, computer::Looking};
use crate::{
    library::Live,
    store::{FolderDefaults, Templates},
    views::screen_memory::Watched,
};

/// What a page keeps while it is open.
#[derive(Default)]
pub struct Kept {
    pub shortcuts: shortcuts::Filter,
    pub computer: Looking,
    /// The version whose notes are open.
    pub release: Option<String>,
    pub templates: Option<Entity<Live<Templates>>>,
    /// The word of the Dictionary, or the replacement, that is being changed.
    pub word: Option<String>,
    /// The saved prompt that is being written, or "new".
    pub prompt: Option<String>,
    /// Why the last file could not be a skill.
    pub skill_problem: Option<gpui::SharedString>,
    pub servers: servers::Kept,
    pub integrations: integrations::Kept,
    pub draft: Option<Draft>,
    pub storage: storage::Kept,
    pub diagnostics: diagnostics::Checked,
    pub updates_watched: bool,
    pub asking_to_go_back: bool,
    pub memory: Option<Entity<Watched>>,
    pub system_keys: Option<[Subscription; 2]>,
    /// The permissions are read while this is kept.
    pub permissions: Option<Rc<()>>,
    /// The page of the models, which is one of its own.
    pub models: Option<AnyView>,
    pub imports: imports::Imports,
    pub outside: outside::Outside,
    pub layouts: dictation::presets::Layouts,
    pub scripts: dictation::scripts::Checked,
    pub voices: known_voices::Listed,
    pub dictionary: dictionary::Kept,
    pub attempt: dictionary::Attempt,
    pub level: Option<Entity<super::level::Level>>,
    pub folders_given: Option<Entity<Live<Vec<FolderDefaults>>>>,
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
