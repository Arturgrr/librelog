use tokio_util::sync::CancellationToken;

use crate::{DetectEvent, ProcessorState, env::Env, mic_usage_tracker};

pub fn handle_detect_event<E: Env>(
    env: &E,
    state: &ProcessorState,
    event: anlg_detect::DetectEvent,
) {
    match event {
        anlg_detect::DetectEvent::MicStarted(apps) => {
            if !env.is_detect_enabled() {
                return;
            }
            handle_mic_started(env, state, apps);
        }
        anlg_detect::DetectEvent::MicStopped(apps) => {
            handle_mic_stopped(env, state, apps);
        }
        #[cfg(all(target_os = "macos", feature = "zoom"))]
        anlg_detect::DetectEvent::ZoomMuteStateChanged { value } => {
            env.emit(DetectEvent::MicMuteStateChanged { value });
        }
        #[cfg(all(target_os = "macos", feature = "sleep"))]
        anlg_detect::DetectEvent::SleepStateChanged { value } => {
            env.emit(DetectEvent::SleepStateChanged { value });
        }
    }
}

fn handle_mic_started<E: Env>(
    env: &E,
    state: &ProcessorState,
    apps: Vec<anlg_detect::InstalledApp>,
) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());

    let to_track: Vec<_> = apps
        .iter()
        .filter(|app| {
            guard.policy.should_track_app(&app.id)
                && !guard.mic_usage_tracker.is_tracking(&app.id)
                && !guard.mic_usage_tracker.is_in_cooldown(&app.id)
        })
        .cloned()
        .collect();

    let threshold_secs = guard.mic_active_threshold_secs;

    for app in &to_track {
        let token = CancellationToken::new();
        let generation = guard
            .mic_usage_tracker
            .start_tracking(app.id.clone(), token.clone());
        mic_usage_tracker::spawn_timer(
            env.clone(),
            state.clone(),
            app.clone(),
            generation,
            token,
            threshold_secs,
        );
    }
}

fn handle_mic_stopped<E: Env>(
    env: &E,
    state: &ProcessorState,
    apps: Vec<anlg_detect::InstalledApp>,
) {
    {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());

        for app in &apps {
            guard.mic_usage_tracker.cancel_app(&app.id);
        }
    }

    env.emit(DetectEvent::MicStopped { apps });
}
