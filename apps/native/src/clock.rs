//! The time zone the person chose for the list of notes and the insights.

use std::sync::{PoisonError, RwLock};

use chrono::{
    DateTime, FixedOffset, Local, MappedLocalTime, NaiveDate, NaiveDateTime, Offset as _, TimeZone,
    Utc,
};
use chrono_tz::Tz;

/// Until one is chosen, it is the one of the computer.
static CHOSEN: RwLock<Option<Tz>> = RwLock::new(None);

fn chosen() -> Option<Tz> {
    *CHOSEN.read().unwrap_or_else(PoisonError::into_inner)
}

pub fn set_zone(name: &str) {
    *CHOSEN.write().unwrap_or_else(PoisonError::into_inner) = name.parse().ok();
}

/// The name of the zone of the computer.
pub fn own_zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone;

impl Zone {
    pub fn now() -> DateTime<Self> {
        Utc::now().with_timezone(&Self)
    }
}

impl TimeZone for Zone {
    type Offset = FixedOffset;

    fn from_offset(_: &FixedOffset) -> Self {
        Self
    }

    fn offset_from_local_date(&self, day: &NaiveDate) -> MappedLocalTime<FixedOffset> {
        self.offset_from_local_datetime(&day.and_time(chrono::NaiveTime::MIN))
    }

    fn offset_from_local_datetime(&self, at: &NaiveDateTime) -> MappedLocalTime<FixedOffset> {
        match chosen() {
            Some(zone) => zone.offset_from_local_datetime(at).map(|it| it.fix()),
            None => Local.offset_from_local_datetime(at),
        }
    }

    fn offset_from_utc_date(&self, day: &NaiveDate) -> FixedOffset {
        self.offset_from_utc_datetime(&day.and_time(chrono::NaiveTime::MIN))
    }

    fn offset_from_utc_datetime(&self, at: &NaiveDateTime) -> FixedOffset {
        match chosen() {
            Some(zone) => zone.offset_from_utc_datetime(at).fix(),
            None => Local.offset_from_utc_datetime(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_zone_gives_its_own_time_with_its_summer() {
        let at = |text: &str| {
            let zone: Tz = "America/New_York".parse().unwrap();
            let at: DateTime<Utc> = text.parse().unwrap();
            zone.offset_from_utc_datetime(&at.naive_utc()).fix()
        };
        assert_eq!(at("2026-01-10T12:00:00Z").local_minus_utc(), -5 * 3600);
        assert_eq!(at("2026-07-10T12:00:00Z").local_minus_utc(), -4 * 3600);
        assert!("Mars/Olympus".parse::<Tz>().is_err());
    }

    #[test]
    fn without_a_choice_it_is_the_time_of_the_computer() {
        let now = Utc::now();
        assert_eq!(
            now.with_timezone(&Zone).naive_local(),
            now.with_timezone(&Local).naive_local()
        );
    }
}
