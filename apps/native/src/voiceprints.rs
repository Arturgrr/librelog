use std::{path::Path, sync::Arc};

use anlg_db_core::Db;
use anlg_known_voices::{self as known_voices, Vault, Voices};
use anlg_transcript::SegmentKey;
use gpui::{App, Global};

use crate::{
    identity::{APP_ID, CURRENT_APPS},
    recorder::{RecorderEvent, recorder},
    store::{self, Settings, Store},
};

/// The voices that the person said whose they are.
struct Remembered(Voices);

impl Global for Remembered {}

/// The keychain of the system. The samples of the current app are read too.
pub struct Keychain;

fn secret(app: &str, scope: &str, key: &str) -> Result<anlg_secure_store::Secret, String> {
    anlg_secure_store::Secret::new(app, scope, key).map_err(|error| error.to_string())
}

impl Vault for Keychain {
    fn read(&self, scope: &str, key: &str) -> Result<Option<String>, String> {
        for app in std::iter::once(&APP_ID).chain(CURRENT_APPS) {
            let sample = secret(app, scope, key)?.read();
            if let Some(sample) = sample.map_err(|error| error.to_string())? {
                return Ok(Some(sample));
            }
        }
        Ok(None)
    }

    fn write(&self, scope: &str, key: &str, value: &str) -> Result<(), String> {
        let written = secret(APP_ID, scope, key)?.write(value);
        written.map_err(|error| error.to_string())
    }

    fn delete(&self, scope: &str, key: &str) -> Result<(), String> {
        let deleted = secret(APP_ID, scope, key)?.delete();
        deleted.map_err(|error| error.to_string())
    }
}

/// Learns the voices of each meeting that was transcribed while it was
/// recorded, and forgets the samples nobody named in time.
pub fn install(vault: Arc<dyn Vault>, cx: &mut App) {
    let store = cx.global::<Store>();
    let known = Voices::new(store.db().pool().clone(), vault);
    let old = known.clone();
    store.spawn(move |_| async move {
        if let Err(error) = known_voices::cleanup_expired_voiceprint_candidates(&old).await {
            tracing::warn!(%error, "could not forget the old samples of voices");
        }
    });
    cx.set_global(Remembered(known));
    cx.subscribe(&recorder(cx), |_, event, cx| {
        let RecorderEvent::Transcribed { note, capture } = event else {
            return;
        };
        let Some(transcript) = capture.live.clone() else {
            return;
        };
        let Some(voices) = voices(cx) else {
            return;
        };
        let store = cx.global::<Store>();
        let (note, files, isolated) = (note.clone(), store.files(), capture.isolated);
        store.spawn(move |db| async move {
            let id = note.clone();
            let recording = tokio::task::spawn_blocking(move || store::recording(&files, &id));
            if let Ok(Ok(Some(path))) = recording.await {
                learn(&voices, &db, &note, transcript, &path, isolated).await;
            }
        });
    })
    .detach();
}

pub fn voices(cx: &App) -> Option<Voices> {
    cx.try_global::<Remembered>()
        .map(|remembered| remembered.0.clone())
}

/// Keeps samples of the voices of a transcript, and names the ones it knows. A
/// microphone that is `isolated` only hears the person.
pub async fn learn(
    voices: &Voices,
    db: &Db,
    note: &str,
    transcript: String,
    recording: &Path,
    isolated: bool,
) {
    let remembers = Settings::load(db).await;
    if !remembers.is_ok_and(|settings| settings.is_on("remember_speakers")) {
        return;
    }
    let recording = recording.to_string_lossy().into_owned();
    let learned = known_voices::extract_voiceprint_candidates(
        voices,
        note.to_owned(),
        transcript,
        recording,
        isolated,
    );
    if let Err(error) = learned.await {
        tracing::error!(error, "could not learn the voices of a meeting");
    }
}

/// Keeps the samples of a voice of a transcript as those of a contact.
pub async fn remember(voices: &Voices, transcript: &str, voice: &SegmentKey, human: &str) {
    if voice.speaker_index.is_none() {
        return;
    }
    let kept = known_voices::promote_voiceprint_candidates(
        voices,
        transcript.to_owned(),
        voice.channel as i32,
        voice.speaker_index,
        human.to_owned(),
    );
    if let Err(error) = kept.await {
        tracing::error!(error, "could not remember a voice");
    }
}

/// Whether to keep only the voice of the person, which has to be known.
pub async fn only_mine(voices: &Voices, db: &Db, setting: &str) -> bool {
    match Settings::load(db).await {
        Ok(settings) if settings.is_on(setting) => {}
        _ => return false,
    }
    know_mine(voices, db).await
}

/// Gets ready to tell the voice of the person from others, when it is known.
pub async fn know_mine(voices: &Voices, db: &Db) -> bool {
    match store::owner(db).await {
        Ok(owner) => known_voices::load_owner(voices, &owner).await,
        Err(_) => false,
    }
}
