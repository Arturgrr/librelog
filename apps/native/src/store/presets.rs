use anlg_db_core::Db;
use gpui::SharedString;
use serde_json::{Value, json};

use super::{
    dictation::some,
    settings::{Settings, set_settings},
    speech::dictation_model,
};
use crate::i18n::own_language_name;

/// A language and the model that dictation hears it with.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub language: String,
    pub provider: String,
    pub model: String,
    /// The name of the model as it was chosen.
    pub model_label: String,
}

impl Preset {
    /// The language in its own words, for it to read the same in any interface.
    pub fn label(&self) -> SharedString {
        let model = if self.model_label.is_empty() {
            &self.model
        } else {
            &self.model_label
        };
        format!("{} · {model}", own_language_name(&self.language)).into()
    }

    pub fn stored(&self) -> Value {
        json!({
            "id": self.id,
            "language": self.language,
            "provider": self.provider,
            "model": self.model,
            "modelLabel": self.model_label,
        })
    }
}

pub fn presets(settings: &Settings) -> Vec<Preset> {
    settings
        .list("dictation_presets")
        .iter()
        .filter_map(|preset| {
            let field = |name: &str| some(preset[name].as_str()?.to_owned());
            Some(Preset {
                id: field("id")?,
                language: field("language")?,
                provider: field("provider")?,
                model: field("model")?,
                model_label: field("modelLabel").unwrap_or_default(),
            })
        })
        .collect()
}

/// The one that was switched to, while its model is still the one in use.
pub fn preset_in_use(settings: &Settings, presets: &[Preset]) -> Option<usize> {
    let active = settings.text("dictation_preset_active");
    let (provider, model) = dictation_model(settings);
    presets.iter().position(|preset| {
        preset.id == active && preset.provider == provider && preset.model == model
    })
}

pub async fn use_preset(db: &Db, preset: &Preset) -> anyhow::Result<()> {
    set_settings(
        db,
        [
            (
                "dictation_stt_provider".to_owned(),
                preset.provider.clone().into(),
            ),
            (
                "dictation_stt_model".to_owned(),
                preset.model.clone().into(),
            ),
            (
                "dictation_preset_active".to_owned(),
                preset.id.clone().into(),
            ),
        ],
    )
    .await
}

/// The preset that each keyboard layout switches to, by the layout's id.
pub fn presets_of_layouts(settings: &Settings) -> serde_json::Map<String, Value> {
    serde_json::from_str(&settings.text("dictation_preset_keyboard_layouts")).unwrap_or_default()
}
