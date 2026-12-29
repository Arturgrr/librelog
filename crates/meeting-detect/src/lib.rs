//! When another app starts or ends a call: which apps count, for how long they
//! must hold the microphone, and one worker for the slow accessibility calls.

use std::sync::{Arc, Mutex};

pub use anlg_detect as detect;

mod ax_worker;
mod dnd;
pub mod env;
mod events;
pub mod handler;
mod mic_usage_tracker;
pub mod policy;
mod timer_registry;

pub use ax_worker::AxWorker;
pub use dnd::is_do_not_disturb;
pub use events::DetectEvent;
pub use mic_usage_tracker::MicUsageTracker;
pub use policy::*;

pub type ProcessorState = Arc<Mutex<Processor>>;

pub struct Processor {
    pub policy: MicNotificationPolicy,
    pub mic_usage_tracker: MicUsageTracker,
    pub mic_active_threshold_secs: u64,
}

impl Default for Processor {
    fn default() -> Self {
        Self {
            policy: Default::default(),
            mic_usage_tracker: Default::default(),
            mic_active_threshold_secs: mic_usage_tracker::DEFAULT_MIC_ACTIVE_THRESHOLD_SECS,
        }
    }
}

impl Processor {
    pub fn ignore(&mut self, ids: Vec<String>) {
        for id in &ids {
            self.mic_usage_tracker.cancel_app(id);
        }
        self.policy.user_ignored_bundle_ids = ids.into_iter().collect();
    }

    pub fn include(&mut self, ids: Vec<String>) {
        let next: std::collections::HashSet<_> = ids.into_iter().collect();
        for id in &self.policy.user_included_bundle_ids {
            if !next.contains(id) {
                self.mic_usage_tracker.cancel_app(id);
            }
        }
        self.policy.user_included_bundle_ids = next;
    }
}
