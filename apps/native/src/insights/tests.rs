use chrono::FixedOffset;
use chrono_tz::Tz;

use super::*;

const HOUR: f64 = 60. * MINUTE;

fn now() -> DateTime<Utc> {
    read("2026-09-05T12:00:00Z").unwrap()
}

fn seoul() -> DateTime<FixedOffset> {
    now().with_timezone(&FixedOffset::east_opt(9 * 3600).unwrap())
}

fn lasting(meeting: &str, date: &str, duration_ms: f64) -> Conversation {
    Conversation {
        meeting: meeting.into(),
        started_at_ms: read(date).map_or(0, |date| date.timestamp_millis()),
        created_at: date.into(),
        duration_ms,
    }
}

fn record(meeting: &str, date: &str) -> Conversation {
    lasting(meeting, date, HOUR)
}

fn counts(stats: &Activity) -> [usize; 7] {
    stats.weekdays.map(|(_, count)| count)
}

fn on(days: &[Day], date: &str) -> usize {
    let date: NaiveDate = date.parse().unwrap();
    days.iter().find(|day| day.date == date).unwrap().count
}

#[test]
fn a_conversation_counts_on_the_day_it_was_first_recorded() {
    let stats = activity(
        &[
            lasting("resumed", "2026-09-03T09:00:00Z", 30. * MINUTE),
            lasting("resumed", "2026-09-02T09:00:00Z", 30. * MINUTE),
            lasting("resumed", "2026-09-02T09:15:00Z", 30. * MINUTE),
            lasting("second", "2026-09-02T14:00:00Z", 15. * MINUTE),
            lasting("untimed", "2026-09-04T14:00:00Z", 0.),
        ],
        &now(),
        false,
        Range::All,
    );
    assert_eq!(stats.weekdays.map(|(day, _)| day), [1, 2, 3, 4, 5, 6, 0]);
    assert_eq!(counts(&stats), [0, 0, 2, 0, 1, 0, 0]);
    assert_eq!((stats.conversations, stats.conversation_days), (3, 2));
    assert_eq!((stats.timed, stats.median_minutes), (2, Some(45.)));
}

#[test]
fn the_period_and_the_time_zone_choose_what_counts() {
    let stats = activity(
        &[
            record("resumed", "2026-08-01T09:00:00Z"),
            lasting("resumed", "2026-08-29T15:00:00Z", 10. * MINUTE),
            record("old", "2026-08-29T14:59:00Z"),
            lasting("wednesday", "2026-09-01T16:00:00Z", 20. * MINUTE),
            lasting("third", "2026-09-04T16:00:00Z", 30. * MINUTE),
        ],
        &seoul(),
        true,
        Range::Week,
    );
    assert_eq!(counts(&stats), [1, 0, 0, 1, 0, 0, 1]);
    assert_eq!(stats.median_minutes, Some(20.));
    assert_eq!(stats.conversations, 3);

    let stats = activity(
        &[
            record("old", "2026-08-29T14:59:00Z"),
            record("edge", "2026-08-29T15:00:00Z"),
            record("today", "2026-09-04T23:00:00Z"),
        ],
        &seoul(),
        false,
        Range::Week,
    );
    assert_eq!((stats.conversations, stats.active_days), (2, 2));
    assert_eq!(on(&stats.days, "2026-09-05"), 1);
}

#[test]
fn a_missing_duration_is_not_a_short_one() {
    let stats = activity(
        &[
            lasting("missing", "2026-09-02T09:00:00Z", f64::NAN),
            lasting("negative", "2026-09-03T09:00:00Z", -1.),
            record("just-started", "2026-09-05T12:00:00Z"),
            record("future", "2026-10-01T09:00:00Z"),
        ],
        &now(),
        true,
        Range::All,
    );
    assert_eq!((stats.median_minutes, stats.timed), (None, 0));
    assert_eq!(counts(&stats).iter().sum::<usize>(), 3);
}

#[test]
fn nothing_has_a_whole_calendar() {
    let stats = activity(&[], &now(), true, Range::All);
    assert_eq!((stats.conversations, stats.active_days), (0, 0));
    assert_eq!((stats.hours, stats.streak), (0., 0));
    assert_eq!(stats.days[0].date.weekday(), chrono::Weekday::Sun);
    assert_eq!(stats.days.last().unwrap().date, now().date_naive());
    assert!(stats.days.len() >= 365);
}

#[test]
fn time_recorded_twice_counts_once() {
    let stats = activity(
        &[
            record("a", "2026-09-04T09:00:00Z"),
            record("a", "2026-09-04T09:30:00Z"),
            record("a", "2026-09-04T12:00:00Z"),
            record("b", "2026-09-04T14:00:00Z"),
        ],
        &now(),
        true,
        Range::All,
    );
    assert_eq!((stats.conversations, stats.active_days), (2, 1));
    assert_eq!(stats.hours, 3.5);
    assert_eq!(on(&stats.days, "2026-09-04"), 2);
}

#[test]
fn a_week_that_is_not_over_keeps_the_streak() {
    let records = [
        record("a", "2026-08-19T12:00:00Z"),
        record("b", "2026-08-26T12:00:00Z"),
    ];
    let streak = |now| activity(&records, &now, false, Range::All).streak;
    assert_eq!(streak(now()), 2);
    assert_eq!(streak(read("2026-09-07T12:00:00Z").unwrap()), 0);
}

#[test]
fn no_day_is_lost_when_the_clocks_change() {
    let stats = activity(
        &[
            record("a", "2026-03-08T06:30:00Z"),
            record("b", "2026-03-08T07:30:00Z"),
        ],
        &now().with_timezone(&Tz::America__New_York),
        true,
        Range::All,
    );
    assert_eq!(stats.active_days, 1);
    assert_eq!(on(&stats.days, "2026-03-08"), 2);
}

#[test]
fn dates_that_make_no_sense_are_left_out() {
    let stats = activity(
        &[
            record("future", "2027-01-01T00:00:00Z"),
            record("invalid", "invalid"),
            Conversation {
                started_at_ms: 0,
                ..record("legacy", "2026-09-04T00:00:00Z")
            },
            record("current", "2026-09-05T11:30:00Z"),
        ],
        &now(),
        true,
        Range::All,
    );
    assert_eq!((stats.conversations, stats.hours), (2, 1.5));
}

fn spoken(created_at: &str) -> Spoken {
    Spoken {
        created_at: created_at.into(),
        ..Default::default()
    }
}

fn timed(words: usize, duration_ms: f64) -> Spoken {
    Spoken {
        words,
        duration_ms,
        ..spoken("2026-09-05T09:00:00Z")
    }
}

#[test]
fn words_are_counted_without_spaces_too() {
    assert_eq!(count_words("Hello there, world."), 3);
    assert_eq!(count_words("falls back to raw"), 4);
    assert_eq!(count_words("今日はいい天気です"), 5);
    assert_eq!(count_words(" … "), 0);
}

#[test]
fn only_dictations_with_a_duration_have_a_speed() {
    let rows = [timed(30, MINUTE), timed(10, 0.), timed(30, 2. * MINUTE)];
    assert_eq!(dictated(&rows, &now(), true, 40).words_per_minute, Some(20));
    let rows = [timed(5, 0.)];
    assert_eq!(dictated(&rows, &now(), true, 40).words_per_minute, None);
}

#[test]
fn time_saved_is_never_below_zero() {
    let rows = [timed(60, 30_000.), timed(20, 0.)];
    assert_eq!(dictated(&rows, &now(), true, 40).saved_ms, 60_000.);
    let rows = [timed(10, 120_000.)];
    assert_eq!(dictated(&rows, &now(), true, 40).saved_ms, 0.);
}

#[test]
fn a_streak_of_days_can_end_yesterday() {
    let rows = [
        "2026-09-04T16:00:00Z",
        "2026-09-03T16:00:00Z",
        "2026-09-03T14:00:00Z",
    ]
    .map(spoken);
    let there = dictated(&rows, &seoul(), true, 40);
    assert_eq!((there.streak, there.active_days), (3, 3));
    let here = dictated(&rows, &now(), true, 40);
    assert_eq!((here.streak, here.active_days), (2, 2));
    let rows = [spoken("2026-09-03T08:00:00Z")];
    assert_eq!(dictated(&rows, &now(), true, 40).streak, 0);
}

#[test]
fn apps_go_by_their_id_and_newest_name() {
    let app = |app: &str, app_id: &str, created_at: &str| Spoken {
        app: app.into(),
        app_id: app_id.into(),
        ..spoken(created_at)
    };
    let today = "2026-09-05T09:00:00Z";
    let rows = [
        app("Apple Notes", "com.apple.Notes", "2026-09-04T09:00:00Z"),
        app("Notes", "com.apple.Notes", "2026-09-01T09:00:00Z"),
        app("", "com.apple.Notes", today),
        app("Slack", "", today),
        app("Slack", "", today),
        app("Zed", "", today),
        app("Xcode", "", today),
        app("Mail", "", today),
        app("Arc", "", today),
        app("  ", " ", today),
        app("", "", today),
    ];
    let stats = dictated(&rows, &now(), true, 40);
    assert_eq!(stats.dictations, 11);
    let apps: Vec<_> = stats
        .top_apps
        .iter()
        .map(|(name, count)| (name.as_str(), *count))
        .collect();
    assert_eq!(
        apps,
        [
            ("Apple Notes", 3),
            ("Slack", 2),
            ("Arc", 1),
            ("Mail", 1),
            ("Xcode", 1)
        ]
    );
}

#[test]
fn dictations_are_counted_by_hour_and_day() {
    let rows = [
        "2026-09-05T00:30:00Z",
        "2026-09-05T00:45:00Z",
        "2026-09-04T15:10:00Z",
        "2026-09-04T15:20:00Z",
        "2026-08-01T05:00:00Z",
    ]
    .map(spoken);
    let stats = dictated(&rows, &seoul(), false, 40);
    assert_eq!((stats.hours[9], stats.hours[0]), (2, 2));
    assert_eq!(stats.busiest_hour, Some(0));
    assert_eq!(on(&stats.days, "2026-09-05"), 4);
    assert_eq!(on(&stats.days, "2026-08-01"), 1);
    assert_eq!(stats.days[0].date.weekday(), chrono::Weekday::Mon);
    assert!((365..=371).contains(&stats.days.len()));
    assert_eq!([0, 1, 3, 4].map(|count| level(count, 4)), [0, 1, 3, 4]);
    assert_eq!(level(1, 100), 1);
}

#[test]
fn an_empty_history_has_no_figures() {
    let stats = dictated(&[], &now(), true, 40);
    assert_eq!((stats.dictations, stats.words, stats.streak), (0, 0, 0));
    assert_eq!((stats.words_per_minute, stats.busiest_hour), (None, None));
    assert!(stats.top_apps.is_empty() && stats.saved_ms == 0.);
    assert_eq!((typing_speed(100.), typing_speed(41.)), (100, 40));
}

#[test]
fn the_card_is_drawn_with_what_it_says() {
    let card = |value: &str| Card {
        title: "Mine <&> \"yours\"".into(),
        subtitle: "All time".into(),
        sections: vec![CardSection {
            heading: "Meetings".into(),
            metrics: vec![("Conversations".into(), value.into())],
        }],
        footer: "Here".into(),
    };
    let svg = card("12").svg();
    assert!(svg.contains("Mine &lt;&amp;&gt; &quot;yours&quot;"));
    assert!(svg.contains(">MEETINGS<"));
    let picture = card("12").picture().unwrap();
    assert_eq!(picture.dimensions(), (1200, 630));
    // The corners are round, and the letters are there.
    assert_eq!(picture.get_pixel(0, 0).0[3], 0);
    assert_ne!(picture, card("345").picture().unwrap());
}
