//! The best model of this computer for the languages that are spoken, as the
//! current app picks it: the reasons are in `on-device-recommendation.ts`.

use anlg_local_stt_engine::{SttDevice, SttDeviceKind, SttModelInfo};

const WHISPER_TURBO: &str = "gguf-whisper-large-v3-turbo";
const PARAKEET_V3: &str = "gguf-parakeet-tdt-0.6b-v3";
const QWEN3_ASR: &str = "gguf-qwen3-asr-0.6b";
const COHERE: &str = "gguf-cohere-transcribe";
const COHERE_2: &str = "gguf-cohere-transcribe-2";
const COHERE_2_NANO: &str = "gguf-cohere-transcribe-2-nano";
const GIGAAM: &str = "gguf-gigaam-v3";
const GIGAAM_MULTILINGUAL: &str = "gguf-gigaam-multilingual-v2";
const NB_WHISPER: &str = "gguf-nb-whisper-medium";
const IVRIT_WHISPER: &str = "gguf-ivrit-whisper-large-v3-turbo";
const NEMOTRON: &str = "gguf-nemotron-3.5-asr";
const KB_WHISPER: &str = "gguf-kb-whisper-medium";
const WHISPER_SMALL: &str = "gguf-whisper-small";
const VOXTRAL: &str = "gguf-voxtral-mini-3b";
const CANARY_1B: &str = "gguf-canary-1b-v2";

/// A model with the codes of the languages it knows, `*` for all.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub id: String,
    pub languages: Vec<String>,
}

impl Known {
    pub fn of(info: &SttModelInfo) -> Self {
        Self {
            id: info.key.cli_name().to_owned(),
            languages: info.languages.clone(),
        }
    }

    pub fn covers(&self, languages: &[String]) -> bool {
        let known: Vec<_> = self
            .languages
            .iter()
            .map(|code| catalog_code(code))
            .collect();
        known.iter().any(|code| code == "*")
            || languages
                .iter()
                .all(|language| known.contains(&catalog_code(language)))
    }
}

/// The code of a language as the catalog spells it.
pub fn catalog_code(language: &str) -> String {
    let code = language.split(['-', '_']).next().unwrap_or_default();
    match code.to_lowercase().as_str() {
        "nb" => "no".into(),
        "fil" => "tl".into(),
        code => code.into(),
    }
}

fn listed(code: &str) -> Option<&'static [&'static str]> {
    Some(match code {
        "en" => &[PARAKEET_V3, WHISPER_TURBO],
        "zh" => &[COHERE_2, QWEN3_ASR, WHISPER_TURBO],
        "yue" => &[QWEN3_ASR, WHISPER_TURBO],
        "ko" => &[COHERE_2, QWEN3_ASR, WHISPER_TURBO],
        "ja" => &[COHERE_2, WHISPER_TURBO],
        "el" | "ar" => &[COHERE_2, COHERE, WHISPER_TURBO],
        "fi" | "da" => &[WHISPER_TURBO, PARAKEET_V3],
        "sv" => &[KB_WHISPER, WHISPER_TURBO, PARAKEET_V3],
        "mt" => &[PARAKEET_V3],
        "tr" | "ms" | "tl" | "fa" | "mk" => &[WHISPER_TURBO],
        "he" => &[IVRIT_WHISPER, WHISPER_TURBO],
        "ru" => &[GIGAAM_MULTILINGUAL, GIGAAM, WHISPER_TURBO],
        "no" => &[NB_WHISPER, WHISPER_TURBO],
        "vi" => &[COHERE_2, QWEN3_ASR, COHERE, WHISPER_TURBO],
        "hi" => &[NEMOTRON, QWEN3_ASR, WHISPER_TURBO],
        "ro" => &[GIGAAM_MULTILINGUAL, WHISPER_TURBO, PARAKEET_V3],
        "az" | "ba" | "be" | "hy" | "ka" | "kk" | "ky" | "tg" | "tk" | "tt" | "uz" => {
            &[GIGAAM_MULTILINGUAL, WHISPER_TURBO]
        }
        _ => return None,
    })
}

fn choices(language: Option<&String>, models: &[Known]) -> Vec<&'static str> {
    let Some(language) = language else {
        return vec![WHISPER_TURBO, QWEN3_ASR];
    };
    let code = catalog_code(language);
    if let Some(listed) = listed(&code) {
        return listed.to_vec();
    }
    let speaks = |id: &str| {
        let mut named = models.iter().filter(|model| model.id == id);
        named.any(|model| model.covers(std::slice::from_ref(&code)))
    };
    [PARAKEET_V3, QWEN3_ASR]
        .into_iter()
        .find(|id| speaks(id))
        .into_iter()
        .chain([WHISPER_TURBO])
        .collect()
}

/// Without a GPU some are too slow to keep up with speech: a smaller one stands
/// in for them, or the next one for the language.
fn for_cpu(choices: Vec<&'static str>) -> Vec<&'static str> {
    let mut light = Vec::new();
    for id in choices {
        let id = match id {
            WHISPER_TURBO => WHISPER_SMALL,
            COHERE_2 => COHERE_2_NANO,
            COHERE | VOXTRAL | CANARY_1B => continue,
            id => id,
        };
        if !light.contains(&id) {
            light.push(id);
        }
    }
    light
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranking {
    pub recommended: Option<String>,
    /// All of them, the ones for the languages first.
    pub order: Vec<String>,
}

pub fn rank(models: &[Known], languages: &[String], cpu: bool) -> Ranking {
    let mut choices = choices(languages.first(), models);
    if cpu {
        choices = for_cpu(choices);
    }
    let mut order: Vec<&Known> = choices
        .into_iter()
        .filter_map(|id| models.iter().find(|model| model.id == id))
        .filter(|model| model.covers(languages))
        .collect();
    let recommended = order.first().map(|model| model.id.clone());
    for covers in [true, false] {
        for model in models {
            if model.covers(languages) == covers && !order.contains(&model) {
                order.push(model);
            }
        }
    }
    Ranking {
        recommended,
        order: order.into_iter().map(|model| model.id.clone()).collect(),
    }
}

/// The one to use of the ones that are here: the best for the languages, or else
/// the current one while it knows them, or else any that does.
pub fn pick(here: &[Known], languages: &[String], cpu: bool, current: &str) -> Option<String> {
    let ranking = rank(here, languages, cpu);
    if ranking.recommended.is_some() {
        return ranking.recommended;
    }
    let covers = |id: &String| {
        here.iter()
            .any(|model| model.id == *id && model.covers(languages))
    };
    let mut covering = ranking.order.into_iter().filter(covers).peekable();
    let first = covering.peek().cloned();
    covering.find(|id| id == current).or(first)
}

/// Whether the models run on the CPU: it was chosen, or there is no GPU, or each
/// one failed before.
pub fn runs_on_cpu(devices: Option<&[SttDevice]>, chosen: &str) -> bool {
    if chosen == "cpu" {
        return true;
    }
    let Some(devices) = devices else { return false };
    let mut gpus = devices
        .iter()
        .filter(|device| device.kind == SttDeviceKind::Gpu)
        .peekable();
    gpus.peek().is_none() || (chosen == "auto" && gpus.all(|gpu| gpu.failed))
}

/// The largest model that the memory is enough for, or else the smallest.
pub fn for_memory(models: &[(&str, u64)], memory: u64) -> Option<String> {
    let fits = models.iter().filter(|(_, needs)| *needs <= memory);
    // The first one of the same size, as the current app does.
    let largest = fits.rev().max_by_key(|(_, needs)| *needs);
    largest
        .or_else(|| models.iter().min_by_key(|(_, needs)| *needs))
        .map(|(id, _)| (*id).to_owned())
}

/// What is spoken and with which models, to pick others for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub notes: (String, String),
    /// Empty while dictation uses the model of the notes.
    pub dictation: (String, String),
    /// Empty while dictation follows the others.
    pub dictation_language: String,
    pub dictation_preset: bool,
    pub languages: Vec<String>,
}

/// The settings that put the best model that is here in place. Other providers
/// stay as they are.
pub fn settings_for(here: &[Known], spoken: &Spoken, cpu: bool) -> Vec<(&'static str, String)> {
    let mut settings = Vec::new();
    let mut notes = spoken.notes.1.clone();
    let notes_run_here = spoken.notes.0 == "gguf";
    if notes_run_here
        && let Some(best) = pick(here, &spoken.languages, cpu, &notes)
        && best != notes
    {
        settings.push(("current_stt_model", best.clone()));
        notes = best;
    }
    let own = !spoken.dictation.0.is_empty() && !spoken.dictation.1.is_empty();
    let (provider, model) = if own {
        &spoken.dictation
    } else {
        &spoken.notes
    };
    if provider != "gguf" || spoken.dictation_preset {
        return settings;
    }
    let one = [spoken.dictation_language.clone()];
    let languages = if spoken.dictation_language.is_empty() {
        spoken.languages.as_slice()
    } else {
        &one
    };
    let Some(best) = pick(here, languages, cpu, model) else {
        return settings;
    };
    let follows = notes_run_here && best == notes;
    if follows && own {
        settings.push(("dictation_stt_provider", String::new()));
        settings.push(("dictation_stt_model", String::new()));
    } else if !follows && (!own || best != *model) {
        settings.push(("dictation_stt_provider", "gguf".into()));
        settings.push(("dictation_stt_model", best));
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(models: &[(&str, &[&str])]) -> Vec<Known> {
        models
            .iter()
            .map(|(id, languages)| Known {
                id: (*id).into(),
                languages: languages.iter().map(|code| (*code).into()).collect(),
            })
            .collect()
    }

    fn spoken(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|code| (*code).into()).collect()
    }

    fn all() -> Vec<Known> {
        anlg_local_stt_engine::SUPPORTED_MODELS
            .iter()
            .map(|model| Known::of(&anlg_local_stt_engine::stt_model_info(model)))
            .filter(|model| model.id.starts_with("gguf-"))
            .collect()
    }

    #[test]
    fn every_model_that_is_picked_is_in_the_catalog() {
        let source =
            include_str!("../../../desktop/src/settings/ai/stt/on-device-recommendation.ts");
        let all = all();
        for line in source.lines() {
            if let Some((_, id)) = line.split_once(" = \"gguf-") {
                let id = format!("gguf-{}", id.trim_end_matches("\";"));
                assert!(all.iter().any(|model| model.id == id), "{id}");
            }
        }
        for language in ["en", "pt", "ja", "ru", "he", "sv", "nb"] {
            let ranking = rank(&all, &spoken(&[language]), false);
            assert_eq!(ranking.order.len(), all.len());
            assert!(ranking.recommended.is_some(), "{language}");
        }
        assert_eq!(
            rank(&all, &spoken(&["pt-BR"]), false)
                .recommended
                .as_deref(),
            Some(PARAKEET_V3)
        );
        assert_eq!(
            rank(&all, &spoken(&["tr"]), true).recommended.as_deref(),
            Some(WHISPER_SMALL)
        );
    }

    #[test]
    fn the_model_changes_with_the_languages_and_dictation_follows() {
        let here = known(&[(PARAKEET_V3, &["en", "pt"]), (WHISPER_TURBO, &["*"])]);
        let mut now = Spoken {
            notes: ("gguf".into(), PARAKEET_V3.into()),
            languages: spoken(&["en"]),
            ..Spoken::default()
        };
        assert!(settings_for(&here, &now, false).is_empty());

        now.languages = spoken(&["en", "ja"]);
        assert_eq!(
            settings_for(&here, &now, false),
            [("current_stt_model", WHISPER_TURBO.to_owned())]
        );

        now.languages = spoken(&["en"]);
        now.dictation_language = "ja".into();
        assert_eq!(
            settings_for(&here, &now, false),
            [
                ("dictation_stt_provider", "gguf".to_owned()),
                ("dictation_stt_model", WHISPER_TURBO.to_owned())
            ]
        );
        now.dictation = ("gguf".into(), WHISPER_TURBO.into());
        now.dictation_language = String::new();
        assert_eq!(
            settings_for(&here, &now, false)[0],
            ("dictation_stt_provider", String::new())
        );

        now.notes.0 = "deepgram".into();
        now.dictation = Default::default();
        assert!(settings_for(&here, &now, false).is_empty());
    }

    #[test]
    fn the_memory_says_which_one_is_recommended() {
        let models = [("small", 8), ("other", 8), ("large", 16)];
        assert_eq!(for_memory(&models, 16).as_deref(), Some("large"));
        assert_eq!(for_memory(&models, 8).as_deref(), Some("small"));
        assert_eq!(for_memory(&models, 4).as_deref(), Some("small"));
    }
}
