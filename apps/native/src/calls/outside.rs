use std::{
    net::UdpSocket,
    sync::{Arc, Mutex},
};

use anlg_meeting_detect::{
    AxWorker, DetectEvent, ProcessorState,
    detect::{
        Detector, InstalledApp, MeetingAccessibilityInspection, list_camera_using_apps,
        list_mic_using_apps, new_callback,
    },
    env::Env,
    handler::handle_detect_event,
    is_do_not_disturb,
};
use futures::future::BoxFuture;
use tokio::runtime::Handle;

pub type Tell = Arc<dyn Fn(DetectEvent) + Send + Sync>;

/// What the calls ask of the computer. Nothing here waits for the main thread.
pub trait Outside: Send + Sync {
    /// Says from now on when an app has used the microphone for long enough,
    /// and when one lets go of it.
    fn follow(&self, apps: ProcessorState, runtime: &Handle, tell: Tell);
    fn on_the_microphone(&self) -> anyhow::Result<Vec<InstalledApp>>;
    /// Nothing where the system doesn't tell.
    fn on_the_camera(&self) -> Option<Vec<InstalledApp>>;
    /// Looks at the windows of the calls, which may take long.
    fn windows(&self) -> BoxFuture<'static, Result<Vec<MeetingAccessibilityInspection>, String>>;
    fn is_online(&self) -> bool;
}

#[derive(Default)]
pub struct ThisComputer {
    detector: Mutex<Option<Detector>>,
    windows: Arc<AxWorker>,
}

#[derive(Clone)]
struct Listener(Tell);

impl Env for Listener {
    fn emit(&self, event: DetectEvent) {
        (self.0)(event);
    }

    fn is_do_not_disturb(&self) -> bool {
        is_do_not_disturb()
    }

    /// The person's choice is looked at when it is time to ask.
    fn is_detect_enabled(&self) -> bool {
        true
    }
}

impl Outside for ThisComputer {
    fn follow(&self, apps: ProcessorState, runtime: &Handle, tell: Tell) {
        let (listener, spawner) = (Listener(tell), runtime.clone());
        let heard = new_callback(move |event| {
            let (listener, apps) = (listener.clone(), apps.clone());
            spawner.spawn(async move { handle_detect_event(&listener, &apps, event) });
        });
        let _inside = runtime.enter();
        let mut detector = Detector::default();
        detector.start(heard);
        let mut place = self.detector.lock().unwrap_or_else(|it| it.into_inner());
        *place = Some(detector);
    }

    fn on_the_microphone(&self) -> anyhow::Result<Vec<InstalledApp>> {
        Ok(list_mic_using_apps()?)
    }

    fn on_the_camera(&self) -> Option<Vec<InstalledApp>> {
        list_camera_using_apps()
    }

    fn windows(&self) -> BoxFuture<'static, Result<Vec<MeetingAccessibilityInspection>, String>> {
        let windows = self.windows.clone();
        Box::pin(async move { windows.inspect().await })
    }

    /// Whether there is a way to the network. Nothing is sent.
    fn is_online(&self) -> bool {
        let reaches = |from: &str, to: &str| {
            UdpSocket::bind(from)
                .and_then(|socket| socket.connect(to))
                .is_ok()
        };
        // Addresses kept for documentation, which belong to nobody.
        reaches("0.0.0.0:0", "192.0.2.1:9") || reaches("[::]:0", "[2001:db8::1]:9")
    }
}
