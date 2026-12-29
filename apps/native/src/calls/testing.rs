use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anlg_meeting_detect::{
    DetectEvent, ProcessorState,
    detect::{InstalledApp, MeetingAccessibilityInspection},
};
use futures::future::BoxFuture;
use tokio::runtime::Handle;

use super::{Outside, Tell};

/// What a made up computer has open.
#[derive(Default)]
pub struct Desk {
    pub microphone: Vec<InstalledApp>,
    pub camera: Option<Vec<InstalledApp>>,
    pub windows: Vec<MeetingAccessibilityInspection>,
    pub offline: bool,
    apps: Option<ProcessorState>,
    tell: Option<Tell>,
}

#[derive(Clone, Default)]
pub struct FakeOutside(Arc<Mutex<Desk>>);

pub fn app(id: &str, name: &str) -> InstalledApp {
    InstalledApp {
        id: id.into(),
        name: name.into(),
    }
}

impl FakeOutside {
    pub fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The app was on the microphone for long enough.
    pub fn joins(&self, app: InstalledApp) {
        self.desk().microphone.push(app.clone());
        self.tell(DetectEvent::MicDetected {
            key: format!("call:{}", app.id),
            apps: vec![app],
            duration_secs: 15,
        });
    }

    pub fn leaves(&self, app: InstalledApp) {
        self.desk().microphone.retain(|other| other.id != app.id);
        self.tell(DetectEvent::MicStopped { apps: vec![app] });
    }

    pub fn tell(&self, event: DetectEvent) {
        let tell = self.desk().tell.clone().expect("nothing listens");
        tell(event);
    }

    /// Whether an app counts, as the settings say.
    pub fn counts(&self, id: &str) -> bool {
        let apps = self.desk().apps.clone().expect("nothing listens");
        let apps = apps.lock().unwrap_or_else(PoisonError::into_inner);
        apps.policy.should_track_app(id)
    }
}

impl Outside for FakeOutside {
    fn follow(&self, apps: ProcessorState, _: &Handle, tell: Tell) {
        let mut desk = self.desk();
        desk.apps = Some(apps);
        desk.tell = Some(tell);
    }

    fn on_the_microphone(&self) -> anyhow::Result<Vec<InstalledApp>> {
        Ok(self.desk().microphone.clone())
    }

    fn on_the_camera(&self) -> Option<Vec<InstalledApp>> {
        self.desk().camera.clone()
    }

    fn windows(&self) -> BoxFuture<'static, Result<Vec<MeetingAccessibilityInspection>, String>> {
        let windows = self.desk().windows.clone();
        Box::pin(async move { Ok(windows) })
    }

    fn is_online(&self) -> bool {
        !self.desk().offline
    }
}
