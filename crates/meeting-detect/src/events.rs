#[derive(Clone, Debug)]
pub enum DetectEvent {
    MicDetected {
        key: String,
        apps: Vec<anlg_detect::InstalledApp>,
        duration_secs: u64,
    },
    MicStopped {
        apps: Vec<anlg_detect::InstalledApp>,
    },
    MicMuteStateChanged {
        value: bool,
    },
    SleepStateChanged {
        value: bool,
    },
}
