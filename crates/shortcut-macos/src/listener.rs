use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use crate::{
    processor::Output,
    tap::{EventTap, TapError},
    trigger::{Trigger, TriggerSet},
};

pub struct Listener {
    _tap: EventTap,
}

impl Listener {
    /// Watches every trigger with one event tap and reports outputs by the
    /// trigger's index. While `active` is set, one press of a double-tap key
    /// is enough. Only modifier-only hotkeys that fire are kept from the
    /// focused app. Escape pressed while a hotkey records cancels only when
    /// `cancels` says so ([`TriggerSet::set_cancel_gate`]).
    pub fn start<C, F>(
        triggers: &[Trigger],
        active: Arc<AtomicBool>,
        cancels: C,
        callback: F,
    ) -> Result<Self, TapError>
    where
        C: Fn() -> bool + Send + 'static,
        F: Fn(usize, Output) + Send + Sync + 'static,
    {
        let mut set = TriggerSet::new(triggers);
        set.set_cancel_gate(cancels);
        let set = Mutex::new(set);
        let tap = EventTap::start_filtered(move |event| {
            let (outputs, consume) = set
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .process(event, active.load(Ordering::SeqCst));
            for (index, output) in outputs {
                callback(index, output);
            }
            consume
        })?;

        Ok(Self { _tap: tap })
    }
}
