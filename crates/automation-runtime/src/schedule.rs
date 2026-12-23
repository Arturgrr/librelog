use chrono::{DateTime, Datelike, Days, Duration, LocalResult, NaiveDateTime, NaiveTime, TimeZone};

use crate::types::{ScheduleFrequency, WorkflowSchedule};

/// How late a run may still start: a computer that was asleep or off at the scheduled time
/// catches up when it wakes the same day, but a digest days old would only be noise.
const CATCH_UP: Duration = Duration::hours(12);

/// The latest time `schedule` named at or before `now`, in `now`'s time zone; none for a time
/// that isn't "HH:MM".
pub fn latest_scheduled_time<Z: TimeZone>(
    schedule: &WorkflowSchedule,
    now: &DateTime<Z>,
) -> Option<DateTime<Z>> {
    let time = NaiveTime::parse_from_str(&schedule.time, "%H:%M").ok()?;
    let zone = now.timezone();
    let mut date = now.date_naive();
    if local(&zone, date.and_time(time))? > *now {
        date = date.checked_sub_days(Days::new(1))?;
    }
    if schedule.frequency == ScheduleFrequency::Weekly {
        let back = (date.weekday().num_days_from_sunday() + 7 - schedule.weekday % 7) % 7;
        date = date.checked_sub_days(Days::new(back.into()))?;
    }
    local(&zone, date.and_time(time))
}

/// `time` where the clock shows it: the first of two when it is turned back, and as much later
/// as the clock skips when it never shows it.
fn local<Z: TimeZone>(zone: &Z, time: NaiveDateTime) -> Option<DateTime<Z>> {
    match zone.from_local_datetime(&time) {
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => Some(at),
        LocalResult::None => {
            let before = Duration::hours(4);
            Some(zone.from_local_datetime(&(time - before)).earliest()? + before)
        }
    }
}

/// Whether a scheduled workflow should run now: its latest scheduled time has passed since it
/// last ran, and not so long ago that it is stale.
pub fn is_schedule_due<Z: TimeZone>(
    schedule: &WorkflowSchedule,
    last_run_at: Option<&str>,
    now: &DateTime<Z>,
) -> bool {
    let Some(due) = latest_scheduled_time(schedule, now) else {
        return false;
    };
    if now.clone() - due.clone() > CATCH_UP {
        return false;
    }
    last_run_at
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .is_none_or(|last| last < due)
}

/// Whether something updated at `updated_at`, empty for never, is `every` old.
pub(crate) fn is_stale<Z: TimeZone>(updated_at: &str, every: Duration, now: &DateTime<Z>) -> bool {
    DateTime::parse_from_rfc3339(updated_at).map_or(true, |last| {
        now.clone().signed_duration_since(last) >= every
    })
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use chrono_tz::{America::New_York, Tz};

    use super::*;

    fn at(local: &str) -> DateTime<Tz> {
        New_York
            .from_local_datetime(&local.parse().unwrap())
            .unwrap()
    }

    fn schedule(frequency: ScheduleFrequency, weekday: u32, time: &str) -> WorkflowSchedule {
        WorkflowSchedule {
            frequency,
            weekday,
            time: time.into(),
        }
    }

    #[test]
    fn the_latest_time_is_today_once_passed_and_on_the_weekday_when_weekly() {
        let daily = schedule(ScheduleFrequency::Daily, 0, "09:30");
        // 2026-12-18 is a Friday (5), 2026-12-21 a Monday.
        let friday = schedule(ScheduleFrequency::Weekly, 5, "17:00");
        let sunday = schedule(ScheduleFrequency::Weekly, 0, "09:00");
        for (schedule, now, latest) in [
            (&daily, "2026-12-21T10:00:00", "2026-12-21T09:30:00"),
            (&daily, "2026-12-21T09:00:00", "2026-12-20T09:30:00"),
            (&daily, "2027-01-01T09:00:00", "2026-12-31T09:30:00"),
            (&friday, "2026-12-21T08:00:00", "2026-12-18T17:00:00"),
            (&friday, "2026-12-25T17:00:00", "2026-12-25T17:00:00"),
            (&friday, "2026-12-25T16:59:59", "2026-12-18T17:00:00"),
            (&sunday, "2026-12-21T08:00:00", "2026-12-20T09:00:00"),
        ] {
            assert_eq!(
                latest_scheduled_time(schedule, &at(now)),
                Some(at(latest)),
                "{now}"
            );
        }
    }

    /// The clock skips 02:00 to 03:00 on 2026-03-08 and shows 01:00 to 02:00 twice on 11-01.
    #[test]
    fn a_time_the_clock_skips_runs_after_the_skip_and_one_shown_twice_runs_at_the_first() {
        let skipped = schedule(ScheduleFrequency::Daily, 0, "02:30");
        assert_eq!(
            latest_scheduled_time(&skipped, &at("2026-03-08T12:00:00")),
            Some(at("2026-03-08T03:30:00"))
        );
        let twice = schedule(ScheduleFrequency::Daily, 0, "01:30");
        assert_eq!(
            latest_scheduled_time(&twice, &at("2026-11-01T12:00:00"))
                .unwrap()
                .with_timezone(&Utc)
                .to_rfc3339(),
            "2026-11-01T05:30:00+00:00"
        );
    }

    #[test]
    fn runs_once_per_scheduled_time_catching_up_only_the_same_day() {
        let daily = schedule(ScheduleFrequency::Daily, 0, "08:00");
        for (last, now, due) in [
            (None, "2026-12-21T08:01:00", true),
            (
                Some("2026-12-20T13:00:30.000Z"),
                "2026-12-21T08:01:00",
                true,
            ),
            (
                Some("2026-12-21T13:00:30.000Z"),
                "2026-12-21T08:01:00",
                false,
            ),
            (Some("garbage"), "2026-12-21T08:01:00", true),
            (None, "2026-12-21T20:00:00", true),
            (None, "2026-12-21T20:00:01", false),
        ] {
            assert_eq!(
                is_schedule_due(&daily, last, &at(now)),
                due,
                "{last:?} {now}"
            );
        }
        let broken = schedule(ScheduleFrequency::Daily, 0, "soon");
        assert!(!is_schedule_due(&broken, None, &at("2026-12-21T08:01:00")));
    }
}
