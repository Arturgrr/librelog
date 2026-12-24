//! Holds on a local model: a recording that will be transcribed when it
//! stops keeps the model loaded from its start, so the transcription doesn't
//! wait for a load the idle unload made necessary. Each hold ends when it is
//! released, or by itself after its time, so a lost release never pins the
//! model.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{SoniqoModel, server::ServerType};

/// The longest a hold lasts: an annotation's 20-minute cap, and preparing it.
pub const MAX_HOLD: Duration = Duration::from_secs(30 * 60);

/// How long an idle model stays loaded, from the `local_model_unload`
/// setting: `"immediately"`, `"<minutes>m"`, or `"never"` (`None`). Anything
/// else is the default minute.
pub(crate) fn parse_idle_unload(value: &str) -> Option<Duration> {
    const DEFAULT: Duration = Duration::from_secs(60);
    match value.trim() {
        "never" => None,
        "immediately" => Some(Duration::ZERO),
        other => Some(
            other
                .strip_suffix('m')
                .and_then(|minutes| minutes.parse::<u64>().ok())
                .filter(|minutes| *minutes > 0)
                .and_then(|minutes| minutes.checked_mul(60))
                .map_or(DEFAULT, Duration::from_secs),
        ),
    }
}

/// Tells every engine how long an idle model stays loaded.
pub(crate) fn set_idle_unload(after: Option<Duration>) {
    #[cfg(feature = "gguf")]
    anlg_transcribe_gguf_local::set_idle_unload(after);
    if let Err(error) = anlg_transcribe_soniqo::set_idle_unload(after) {
        tracing::warn!(%error, "could not set when the Soniqo model unloads");
    }
}

/// What a hold keeps loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Held {
    /// The transcribe.cpp model of one of the internal servers.
    #[cfg_attr(not(feature = "gguf"), allow(dead_code))]
    Internal(ServerType),
    Soniqo(SoniqoModel),
}

/// What the engine of `held` is told when its holds change: keep it loaded
/// until `until`, or let it go idle (`None`). Updates are delivered to the
/// engines separately and may arrive out of order, so they are numbered in
/// the order the holds changed, and an engine ignores one older than the last
/// it applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoldUpdate {
    pub held: Held,
    pub generation: u64,
    pub until: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Holds {
    next: u64,
    generation: u64,
    leases: HashMap<String, (Held, Instant)>,
    deleting: HashSet<Held>,
}

impl Holds {
    /// A new hold on `held` for `hold`, at most [`MAX_HOLD`]: its id, and the
    /// update for `held`'s engine; `None` while it is being deleted.
    pub fn add(
        &mut self,
        held: Held,
        hold: Duration,
        now: Instant,
    ) -> Option<(String, HoldUpdate)> {
        if self.deleting.contains(&held) {
            return None;
        }
        self.prune(now);
        self.next += 1;
        let id = format!("hold-{}", self.next);
        self.leases
            .insert(id.clone(), (held, now + hold.min(MAX_HOLD)));
        Some((id, self.update(held)))
    }

    /// Ends hold `id`: the update for the engine of what it held, kept loaded
    /// until the other holds on it end.
    pub fn remove(&mut self, id: &str, now: Instant) -> Option<HoldUpdate> {
        let (held, _) = self.leases.remove(id)?;
        self.prune(now);
        Some(self.update(held))
    }

    /// Whether a recording holds `held` now, so it must not be deleted.
    fn is_held(&mut self, held: Held, now: Instant) -> bool {
        self.prune(now);
        self.leases.values().any(|(other, _)| *other == held)
    }

    /// Starts deleting `held` unless a recording holds it; until
    /// [`Self::end_delete`], nothing can hold it.
    pub fn start_delete(&mut self, held: Held, now: Instant) -> bool {
        if self.is_held(held, now) {
            return false;
        }
        self.deleting.insert(held);
        true
    }

    pub fn end_delete(&mut self, held: Held) {
        self.deleting.remove(&held);
    }

    fn update(&mut self, held: Held) -> HoldUpdate {
        self.generation += 1;
        HoldUpdate {
            held,
            generation: self.generation,
            until: self
                .leases
                .values()
                .filter(|(other, _)| *other == held)
                .map(|(_, until)| *until)
                .max(),
        }
    }

    fn prune(&mut self, now: Instant) {
        self.leases.retain(|_, (_, until)| *until > now);
    }
}

/// Applies each engine's hold updates one at a time, newest only: one that
/// arrives after a newer one was applied is dropped.
#[derive(Default)]
pub(crate) struct Applied(Mutex<HashMap<Held, u64>>);

impl Applied {
    /// Runs `apply` with how long `update.held` is to stay loaded from now,
    /// unless a newer update for it was applied; whether it ran.
    pub fn apply(&self, update: HoldUpdate, apply: impl FnOnce(Option<Duration>)) -> bool {
        let mut applied = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let last = applied.entry(update.held).or_default();
        if *last >= update.generation {
            return false;
        }
        *last = update.generation;
        let now = Instant::now();
        apply(
            update
                .until
                .filter(|until| *until > now)
                .map(|until| until - now),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERNAL: Held = Held::Internal(ServerType::Internal);

    #[test]
    fn the_unload_setting_reads_minutes_never_and_immediately() {
        assert_eq!(parse_idle_unload("never"), None);
        assert_eq!(parse_idle_unload("immediately"), Some(Duration::ZERO));
        assert_eq!(parse_idle_unload("15m"), Some(Duration::from_secs(15 * 60)));
        assert_eq!(parse_idle_unload(""), Some(Duration::from_secs(60)));
        assert_eq!(parse_idle_unload("0m"), Some(Duration::from_secs(60)));
        assert_eq!(
            parse_idle_unload(&format!("{}m", u64::MAX)),
            Some(Duration::from_secs(60))
        );
    }

    #[test]
    fn releasing_one_hold_keeps_the_model_for_another_until_it_ends() {
        let now = Instant::now();
        let mut holds = Holds::default();
        let minute = Duration::from_secs(60);
        let (dictation, kept) = holds.add(INTERNAL, minute, now).unwrap();
        assert_eq!(kept.until, Some(now + minute));
        let (annotation, kept) = holds.add(INTERNAL, Duration::from_secs(3600), now).unwrap();
        assert_eq!(kept.until, Some(now + MAX_HOLD));

        let released = holds.remove(&dictation, now).unwrap();
        assert_eq!(
            (released.held, released.until),
            (INTERNAL, Some(now + MAX_HOLD))
        );
        assert_eq!(holds.remove(&dictation, now), None);
        assert!(holds.is_held(INTERNAL, now));
        assert_eq!(holds.remove(&annotation, now).unwrap().until, None);
        assert!(!holds.is_held(INTERNAL, now));

        holds.add(INTERNAL, minute, now);
        assert!(!holds.is_held(INTERNAL, now + minute));
    }

    #[test]
    fn a_hold_delivered_after_its_release_does_not_pin_the_model() {
        let now = Instant::now();
        let mut holds = Holds::default();
        let (id, hold) = holds.add(INTERNAL, MAX_HOLD, now).unwrap();
        let release = holds.remove(&id, now).unwrap();

        let applied = Applied::default();
        let mut kept = Vec::new();
        assert!(applied.apply(release, |hold| kept.push(hold)));
        assert!(!applied.apply(hold, |hold| kept.push(hold)));
        assert_eq!(kept, [None]);
    }

    #[test]
    fn a_model_being_deleted_cannot_be_held_and_a_held_one_cannot_be_deleted() {
        let now = Instant::now();
        let mut holds = Holds::default();
        let minute = Duration::from_secs(60);
        let (id, _) = holds.add(INTERNAL, minute, now).unwrap();
        assert!(!holds.start_delete(INTERNAL, now));
        holds.remove(&id, now);

        assert!(holds.start_delete(INTERNAL, now));
        assert_eq!(holds.add(INTERNAL, minute, now), None);
        holds.end_delete(INTERNAL);
        assert!(holds.add(INTERNAL, minute, now).is_some());
    }
}
