use serde_json::Value;
use sqlx::SqlitePool;

use crate::DAY_MS;

const AUDIO_RETENTION_SETTING_ID: &str = "audio_retention";
const SAVE_RECORDINGS_SETTING_ID: &str = "save_recordings";
const LEGACY_SETTINGS_ID: &str = "legacy_settings_document";
const LEGACY_MAIN_VALUES_ID: &str = "legacy_main_values_document";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioRetentionPolicy {
    None,
    OneDay,
    ThreeDays,
    OneWeek,
    OneMonth,
    Forever,
}

impl AudioRetentionPolicy {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Bool(false) => Some(Self::None),
            Value::Bool(true) => Some(Self::Forever),
            Value::String(value) => match value.as_str() {
                "none" => Some(Self::None),
                "oneDay" => Some(Self::OneDay),
                "threeDays" => Some(Self::ThreeDays),
                "oneWeek" => Some(Self::OneWeek),
                "oneMonth" => Some(Self::OneMonth),
                "forever" => Some(Self::Forever),
                _ => None,
            },
            _ => None,
        }
    }

    fn duration_ms(self) -> Option<i64> {
        match self {
            Self::None => Some(0),
            Self::OneDay => Some(DAY_MS),
            Self::ThreeDays => Some(3 * DAY_MS),
            Self::OneWeek => Some(7 * DAY_MS),
            Self::OneMonth => Some(30 * DAY_MS),
            Self::Forever => None,
        }
    }
}

#[derive(Debug, Default)]
struct StoredRetentionSettings {
    audio_retention: Option<String>,
    save_recordings: Option<String>,
    legacy_settings: Option<String>,
    legacy_main_values: Option<String>,
}

/// Mirrors the desktop settings resolution: direct row, then legacy documents,
/// then `save_recordings = false`, then the `forever` default.
fn resolve_policy(stored: &StoredRetentionSettings) -> AudioRetentionPolicy {
    let parse = |json: &Option<String>| {
        json.as_deref()
            .and_then(|json| serde_json::from_str::<Value>(json).ok())
    };

    if let Some(policy) = parse(&stored.audio_retention)
        .as_ref()
        .and_then(AudioRetentionPolicy::from_value)
    {
        return policy;
    }

    let legacy_settings = parse(&stored.legacy_settings).unwrap_or(Value::Null);
    let legacy_main_values = parse(&stored.legacy_main_values).unwrap_or(Value::Null);
    let legacy = [
        legacy_settings.pointer("/general/audio_retention"),
        legacy_settings.pointer("/general/saveAudioAfterMeeting"),
        legacy_settings.pointer("/general/save_recordings"),
        legacy_main_values.get("audio_retention"),
        legacy_main_values.get("save_recordings"),
    ];
    if let Some(policy) = legacy
        .into_iter()
        .flatten()
        .find_map(AudioRetentionPolicy::from_value)
    {
        return policy;
    }

    if parse(&stored.save_recordings) == Some(Value::Bool(false)) {
        return AudioRetentionPolicy::None;
    }
    AudioRetentionPolicy::Forever
}

pub async fn load_policy(pool: &SqlitePool) -> Result<AudioRetentionPolicy, sqlx::Error> {
    let get = |id| anlg_db_app::get_app_setting_json(pool, id);
    Ok(resolve_policy(&StoredRetentionSettings {
        audio_retention: get(AUDIO_RETENTION_SETTING_ID).await?,
        save_recordings: get(SAVE_RECORDINGS_SETTING_ID).await?,
        legacy_settings: get(LEGACY_SETTINGS_ID).await?,
        legacy_main_values: get(LEGACY_MAIN_VALUES_ID).await?,
    }))
}

fn is_expired(created_at_ms: Option<i64>, policy: AudioRetentionPolicy, now_ms: i64) -> bool {
    match (policy, policy.duration_ms(), created_at_ms) {
        (AudioRetentionPolicy::None, _, _) => true,
        (_, Some(duration), Some(created_at)) => now_ms >= created_at.saturating_add(duration),
        _ => false,
    }
}

pub(crate) fn retention_expired(
    candidate: &anlg_db_app::SessionAudioRetentionCandidate,
    policy: AudioRetentionPolicy,
    now_ms: i64,
) -> bool {
    if policy == AudioRetentionPolicy::None && !candidate.has_words {
        return false;
    }
    is_expired(candidate.created_at_ms, policy, now_ms)
}

pub(crate) async fn session_audio_is_expired(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<bool, sqlx::Error> {
    let policy = load_policy(pool).await?;
    let candidate = anlg_db_app::get_session_audio_retention_candidate(pool, session_id).await?;
    Ok(candidate.is_some_and(|candidate| {
        retention_expired(&candidate, policy, chrono::Utc::now().timestamp_millis())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(
        audio_retention: Option<&str>,
        save_recordings: Option<&str>,
        legacy_settings: Option<&str>,
        legacy_main_values: Option<&str>,
    ) -> StoredRetentionSettings {
        StoredRetentionSettings {
            audio_retention: audio_retention.map(str::to_string),
            save_recordings: save_recordings.map(str::to_string),
            legacy_settings: legacy_settings.map(str::to_string),
            legacy_main_values: legacy_main_values.map(str::to_string),
        }
    }

    #[test]
    fn retention_policy_never_deletes_audio_the_user_chose_to_keep() {
        use AudioRetentionPolicy as P;
        let cases = [
            (stored(None, None, None, None), P::Forever),
            (stored(Some(r#""unknown""#), None, None, None), P::Forever),
            (stored(Some("not json"), Some("false"), None, None), P::None),
            (
                stored(Some(r#""oneWeek""#), Some("false"), None, None),
                P::OneWeek,
            ),
            (stored(Some("true"), Some("false"), None, None), P::Forever),
            (stored(Some("false"), None, None, None), P::None),
            (
                stored(
                    None,
                    Some("false"),
                    Some(r#"{"general":{"saveAudioAfterMeeting":"threeDays"}}"#),
                    None,
                ),
                P::ThreeDays,
            ),
            (
                stored(None, None, None, Some(r#"{"save_recordings":false}"#)),
                P::None,
            ),
        ];
        for (settings, expected) in cases {
            assert_eq!(resolve_policy(&settings), expected, "{settings:?}");
        }
    }

    #[test]
    fn retention_window_starts_at_session_creation() {
        let created = Some(1_000);
        assert!(!is_expired(
            created,
            AudioRetentionPolicy::OneDay,
            1_000 + DAY_MS - 1
        ));
        assert!(is_expired(
            created,
            AudioRetentionPolicy::OneDay,
            1_000 + DAY_MS
        ));
        assert!(!is_expired(None, AudioRetentionPolicy::OneMonth, i64::MAX));
        assert!(!is_expired(
            created,
            AudioRetentionPolicy::Forever,
            i64::MAX
        ));
        assert!(is_expired(None, AudioRetentionPolicy::None, 0));
    }
}
