use anlg_annotate_engine::{Retention, StartOptions, Target};
use anlg_annotate_runtime::{self as core, ink_color};
use anlg_db_core::Db;
use anlg_dictation_core::context::ContextExclusions;

use super::{
    dictation::{excluded_of, shortcuts_of, some, strings},
    settings::Settings,
};

/// What the settings say about "Annotate in the code".
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotateChoices {
    pub on: bool,
    pub private: bool,
    pub keys: AnnotateKeys,
    pub options: StartOptions,
    pub retention: Kept,
    pub microphone: AnnotateMicrophone,
    pub exclusions: Option<ContextExclusions>,
}

/// The shortcuts of each thing, of which the first is the main one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnnotateKeys {
    pub start: Vec<String>,
    pub paste: Vec<String>,
    pub pen: Vec<String>,
}

/// The first connected one of the order, or else the chosen one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnnotateMicrophone {
    pub order: Vec<String>,
    pub chosen: Option<String>,
    pub avoid_bluetooth: bool,
}

/// How long annotations are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kept {
    #[default]
    Week,
    Month,
    Forever,
}

impl From<Kept> for Retention {
    fn from(kept: Kept) -> Self {
        match kept {
            Kept::Week => Self::Week,
            Kept::Month => Self::Month,
            Kept::Forever => Self::Forever,
        }
    }
}

impl AnnotateChoices {
    pub async fn load(db: &Db) -> anyhow::Result<Self> {
        let settings = Settings::load(db).await?;
        let keys = |key| shortcuts_of(&settings, key, false);
        Ok(Self {
            on: settings.is_on("annotate_enabled"),
            private: settings.is_on("privacy_mode"),
            keys: AnnotateKeys {
                start: keys("annotate_shortcut"),
                paste: keys("annotate_paste_shortcut"),
                pen: keys("annotate_pen_shortcut"),
            },
            options: StartOptions {
                target: match core::Target::of(&settings.text("annotate_target")) {
                    core::Target::Screen => Target::Screen,
                    core::Target::Area => Target::Area,
                    core::Target::Window => Target::Window,
                },
                clicks: settings.is_on("annotate_clicks"),
                pointing: settings.is_on("annotate_pointing"),
                ink_color: Some(ink_color(&settings.text("annotate_ink_color")).into()),
            },
            retention: match &*settings.text("annotate_retention") {
                "month" => Kept::Month,
                "forever" => Kept::Forever,
                _ => Kept::Week,
            },
            microphone: AnnotateMicrophone {
                order: strings(&settings, "microphone_priority"),
                chosen: some(settings.text("microphone_device")),
                avoid_bluetooth: settings.is_on("dictation_avoid_bluetooth_microphone"),
            },
            exclusions: excluded_of(&settings, "dictation_context_exclusions"),
        })
    }

    pub fn picks_first(&self) -> bool {
        self.options.target != Target::Screen
    }
}
