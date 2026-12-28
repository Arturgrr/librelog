use crate::types::{Effect, Notice, Step, Steps};

/// The microphone is said to be back only once it stayed back this long.
pub const NARRATION_SETTLES_MS: u64 = 2_000;

/// The microphone a narration records: the one a meeting records, so both hear the same voice
/// even when the meeting fell back to another one, else the chosen one.
pub fn narration_microphone(meeting: Option<String>, chosen: Option<String>) -> Option<String> {
    meeting.or(chosen)
}

/// Tells a flapping microphone once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Narration {
    lost: bool,
    settles: Option<Step>,
}

impl Narration {
    pub(crate) fn heard(&mut self, heard: bool, steps: &mut Steps, effects: &mut Vec<Effect>) {
        self.settles = None;
        if !heard {
            if !self.lost {
                effects.push(Effect::Notify(Notice::NarrationLost));
            }
            self.lost = true;
        } else if self.lost {
            let step = steps.next();
            self.settles = Some(step);
            effects.push(Effect::Wait {
                step,
                ms: NARRATION_SETTLES_MS,
            });
        }
    }

    pub(crate) fn waited(&mut self, step: Step, effects: &mut Vec<Effect>) {
        if self.settles == Some(step) {
            *self = Self::default();
            effects.push(Effect::Notify(Notice::NarrationBack));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_flapping_microphone_once_and_that_it_is_back_once_it_stays_back() {
        let (mut narration, mut steps) = (Narration::default(), Steps::default());
        let mut effects = Vec::new();
        let mut waits = Vec::new();
        let mut shown = Vec::new();
        let mut take = |effects: &mut Vec<Effect>, waits: &mut Vec<Step>| {
            for effect in effects.drain(..) {
                match effect {
                    Effect::Wait { step, ms } => {
                        assert_eq!(ms, NARRATION_SETTLES_MS);
                        waits.push(step);
                    }
                    Effect::Notify(notice) => shown.push(notice),
                    other => panic!("{other:?}"),
                }
            }
            shown.clone()
        };
        for _ in 0..5 {
            narration.heard(false, &mut steps, &mut effects);
            narration.heard(true, &mut steps, &mut effects);
        }
        take(&mut effects, &mut waits);
        let last = waits.pop().unwrap();
        for step in std::mem::take(&mut waits) {
            narration.waited(step, &mut effects);
        }
        assert_eq!(take(&mut effects, &mut waits), [Notice::NarrationLost]);
        narration.waited(last, &mut effects);
        assert_eq!(
            take(&mut effects, &mut waits),
            [Notice::NarrationLost, Notice::NarrationBack]
        );
        narration.heard(false, &mut steps, &mut effects);
        narration = Narration::default();
        narration.heard(false, &mut steps, &mut effects);
        assert_eq!(take(&mut effects, &mut waits).len(), 4);
    }

    #[test]
    fn narrates_into_the_microphone_a_meeting_records_else_the_chosen_one() {
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(
            narration_microphone(named("MacBook Pro Microphone"), named("AirPods")),
            named("MacBook Pro Microphone")
        );
        assert_eq!(
            narration_microphone(None, named("AirPods")),
            named("AirPods")
        );
        assert_eq!(narration_microphone(None, None), None);
    }
}
