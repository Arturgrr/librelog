mod batch;
pub(crate) mod error;
mod language;
mod live;

use super::LanguageSupport;

#[derive(Clone, Default)]
pub struct AssemblyAIAdapter;

pub(crate) const DEFAULT_BATCH_MODEL: &str = "assemblyai-stt-3-7";
pub(crate) const DEFAULT_LIVE_MODEL: &str = "assemblyai-stt-3-7-realtime";
const UNIVERSAL_3_5_MODEL: &str = "universal-3-5-pro";
// Covers the languages the primary pre-recorded model does not.
const BATCH_FALLBACK_MODEL: &str = "universal-2";

// Universal 3.5 stays available. The retired universal-3-pro, u3-rt-pro and
// whisper-rt selections were migrated to it, so they keep landing there.
fn is_universal_3_5_selection(model: &str) -> bool {
    matches!(
        model,
        "universal-3-5-pro"
            | "universal-3-5-pro-realtime"
            | "universal-3-pro"
            | "u3-rt-pro"
            | "whisper-rt"
    )
}

impl AssemblyAIAdapter {
    pub(crate) fn resolve_batch_speech_models(model: Option<&str>) -> Vec<String> {
        let primary = match model {
            Some(m) if is_universal_3_5_selection(m) => UNIVERSAL_3_5_MODEL,
            Some(m)
                if !m.is_empty()
                    && !crate::providers::is_meta_model(m)
                    && m != DEFAULT_BATCH_MODEL
                    && m != DEFAULT_LIVE_MODEL =>
            {
                return vec![m.to_string()];
            }
            _ => DEFAULT_BATCH_MODEL,
        };
        vec![primary.to_string(), BATCH_FALLBACK_MODEL.to_string()]
    }

    // The streaming API takes one speech_model; batch-only or unknown ids would
    // be rejected, so anything that is not Universal 3.5 streams on the default.
    pub(crate) fn resolve_live_speech_model(model: Option<&str>) -> &'static str {
        match model {
            Some(m) if is_universal_3_5_selection(m) => UNIVERSAL_3_5_MODEL,
            _ => DEFAULT_LIVE_MODEL,
        }
    }

    pub fn language_support_live(languages: &[anlg_language::Language]) -> LanguageSupport {
        LanguageSupport::min(languages.iter().map(language::single_language_support_live))
    }

    pub fn language_support_batch(languages: &[anlg_language::Language]) -> LanguageSupport {
        LanguageSupport::min(
            languages
                .iter()
                .map(language::single_language_support_batch),
        )
    }

    pub fn is_supported_languages_live(languages: &[anlg_language::Language]) -> bool {
        Self::language_support_live(languages).is_supported()
    }

    pub fn is_supported_languages_batch(languages: &[anlg_language::Language]) -> bool {
        Self::language_support_batch(languages).is_supported()
    }
}

pub(super) fn documented_language_codes_live() -> &'static [&'static str] {
    language::STREAMING_LANGUAGES
}

pub(super) fn documented_language_codes_batch() -> &'static [&'static str] {
    language::BATCH_LANGUAGES
}

impl AssemblyAIAdapter {
    pub(crate) fn streaming_ws_url(api_base: &str) -> (url::Url, Vec<(String, String)>) {
        use crate::providers::Provider;

        if api_base.is_empty() {
            return (
                Provider::AssemblyAI
                    .default_ws_url()
                    .parse()
                    .expect("invalid_default_ws_url"),
                Vec::new(),
            );
        }

        if api_base.contains(".eu.") || api_base.ends_with("-eu") {
            return (
                "wss://streaming.eu.assemblyai.com/v3/ws"
                    .parse()
                    .expect("invalid_eu_ws_url"),
                Vec::new(),
            );
        }

        let mut url: url::Url = api_base.parse().expect("invalid_api_base");
        let existing_params = super::extract_query_params(&url);
        url.set_query(None);

        if url.host_str() == Some("api.assemblyai.com") {
            let _ = url.set_host(Some("streaming.assemblyai.com"));
            url.set_path(Provider::AssemblyAI.ws_path());
        } else {
            super::append_path_if_missing(&mut url, Provider::AssemblyAI.ws_path());
        }

        super::set_scheme_from_host(&mut url);

        (url, existing_params)
    }

    pub(crate) fn batch_api_url(api_base: &str) -> url::Url {
        use crate::providers::Provider;

        if api_base.is_empty() {
            return Provider::AssemblyAI
                .default_api_url()
                .unwrap()
                .parse()
                .expect("invalid_default_api_url");
        }

        let mut url: url::Url = api_base.parse().expect("invalid_api_base");
        super::append_path_if_missing(&mut url, "v2");
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Provider;

    #[test]
    fn streaming_ws_url_resolves_per_base() {
        let cases = [
            (
                "https://api.assemblyai.com",
                "wss://streaming.assemblyai.com/v3/ws",
                vec![],
            ),
            (
                Provider::AssemblyAI.default_api_base(),
                "wss://streaming.assemblyai.com/v3/ws",
                vec![],
            ),
            ("", "wss://streaming.assemblyai.com/v3/ws", vec![]),
        ];

        for (input, expected_url, expected_params) in cases {
            let (url, params) = AssemblyAIAdapter::streaming_ws_url(input);
            assert_eq!(url.as_str(), expected_url, "input: {input}");
            assert_eq!(
                params,
                expected_params
                    .into_iter()
                    .map(|(k, v): (&str, &str)| (k.to_string(), v.to_string()))
                    .collect::<Vec<_>>(),
                "input: {input}"
            );
        }
    }

    #[test]
    fn batch_api_url_resolves_per_base() {
        for input in [
            "",
            "https://api.assemblyai.com",
            "https://api.assemblyai.com/v2",
        ] {
            let url = AssemblyAIAdapter::batch_api_url(input);
            assert_eq!(
                url.as_str(),
                "https://api.assemblyai.com/v2",
                "input: {input}"
            );
        }
    }
}
