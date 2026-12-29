#[macro_export]
macro_rules! common_event_derives {
    ($item:item) => {
        #[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
        $item
    };
}

common_event_derives! {
    #[serde(tag = "type")]
    pub enum DetectEvent {
        #[serde(rename = "micDetected")]
        MicDetected {
            key: String,
            apps: Vec<anlg_detect::InstalledApp>,
            duration_secs: u64,
        },
        #[serde(rename = "micStopped")]
        MicStopped {
            apps: Vec<anlg_detect::InstalledApp>,
        },
        #[serde(rename = "micMuted")]
        MicMuteStateChanged { value: bool },
        #[serde(rename = "sleepStateChanged")]
        SleepStateChanged { value: bool },
    }
}

impl From<anlg_meeting_detect::DetectEvent> for DetectEvent {
    fn from(event: anlg_meeting_detect::DetectEvent) -> Self {
        use anlg_meeting_detect::DetectEvent as Event;
        match event {
            Event::MicDetected {
                key,
                apps,
                duration_secs,
            } => Self::MicDetected {
                key,
                apps,
                duration_secs,
            },
            Event::MicStopped { apps } => Self::MicStopped { apps },
            Event::MicMuteStateChanged { value } => Self::MicMuteStateChanged { value },
            Event::SleepStateChanged { value } => Self::SleepStateChanged { value },
        }
    }
}
