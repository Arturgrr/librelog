use std::sync::{Arc, Mutex, PoisonError};

use super::*;
use crate::store::Chapter;

const MINUTE: i64 = 60_000;

#[derive(Default)]
struct Made {
    turns: Vec<Line>,
    stored: StoredChapters,
    saves: Vec<StoredChapters>,
    /// The names it still gives. None never answers.
    names: Vec<Option<&'static str>>,
    labels: Vec<i64>,
    asked: usize,
}

#[derive(Clone)]
struct FakeMeeting(Arc<Mutex<Made>>, watch::Sender<Duration>);

impl Default for FakeMeeting {
    fn default() -> Self {
        Self(Arc::default(), watch::Sender::new(Duration::ZERO))
    }
}

impl FakeMeeting {
    fn with<T>(&self, change: impl FnOnce(&mut Made) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn says(&self, minutes: std::ops::Range<i64>, text: &str) {
        let lines = (minutes.start * 2..minutes.end * 2).map(|half| Line {
            start: half * 30_000,
            end: (half + 1) * 30_000,
            speaker: "You".into(),
            text: format!("{text} ").repeat(10),
        });
        self.with(|made| made.turns.extend(lines));
    }

    /// Lets some minutes go by, and a little more.
    async fn minutes(&self, count: u64) {
        for _ in 0..count * 12 + 4 {
            self.1.send_modify(|now| *now += Duration::from_secs(5));
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
        }
    }

    fn titles(&self) -> Vec<String> {
        self.with(|made| {
            let chapters = made.stored.chapters.iter();
            chapters.map(|it| it.title.clone()).collect()
        })
    }
}

impl Meeting for FakeMeeting {
    async fn wait(&self, time: Duration) {
        let until = *self.1.borrow() + time;
        let _ = self.1.subscribe().wait_for(|now| *now >= until).await;
    }

    async fn said(&self) -> anyhow::Result<Said> {
        let turns = self.with(|made| made.turns.clone());
        Ok(Said {
            sentences: turns.clone(),
            turns,
        })
    }

    async fn stored(&self) -> anyhow::Result<StoredChapters> {
        Ok(self.with(|made| made.stored.clone()))
    }

    async fn save(&self, chapters: StoredChapters) -> anyhow::Result<()> {
        self.with(|made| {
            made.stored = chapters.clone();
            made.saves.push(chapters);
        });
        Ok(())
    }

    async fn terms(&self) -> Vec<String> {
        Vec::new()
    }

    async fn name(&self, _: String) -> Result<Named, Failure> {
        let next = self.with(|made| {
            made.asked += 1;
            (!made.names.is_empty()).then(|| made.names.remove(0))
        });
        match next {
            Some(Some(title)) => Ok(Named {
                title: title.into(),
                summary: String::new(),
                same_topic: false,
            }),
            Some(None) => std::future::pending().await,
            None => Err(Failure::Silent),
        }
    }

    async fn label(&self, _: String) -> Result<Vec<i64>, Failure> {
        Ok(self.with(|made| made.labels.clone()))
    }
}

#[tokio::test]
async fn an_answer_after_the_end_is_left_out_and_what_waited_opens() {
    let meeting = FakeMeeting::default();
    meeting.with(|made| made.names = vec![Some("Budget"), Some("Hiring"), None]);
    let (stop, stopped) = watch::channel(false);
    let run = tokio::spawn(follow(meeting.clone(), stopped));
    tokio::task::yield_now().await;

    meeting.says(0..4, "budget numbers");
    meeting.minutes(0).await;
    assert_eq!(meeting.titles(), ["Budget"]);
    meeting.says(4..8, "hiring roles");
    meeting.minutes(4).await;
    meeting.says(8..12, "travel policy");
    meeting.minutes(4).await;
    assert_eq!(meeting.with(|made| made.asked), 3);

    stop.send(true).unwrap();
    run.await.unwrap();
    assert_eq!(meeting.titles(), ["Budget", "Hiring"]);
    assert!(!meeting.with(|made| made.stored.refined));
    refine(meeting.clone()).await.unwrap();
    meeting.with(|made| {
        assert!(made.stored.refined);
        assert_eq!(made.stored.chapters[1].start, 4 * MINUTE);
        assert!(made.saves.iter().all(|save| save.chapters.len() <= 2));
    });
}

#[tokio::test]
async fn a_boundary_goes_where_the_topic_begins() {
    let meeting = FakeMeeting::default();
    meeting.says(0..10, "words");
    let chapter = |title: &str, start| Chapter {
        title: title.into(),
        summary: String::new(),
        start,
    };
    meeting.with(|made| {
        made.stored.chapters = vec![chapter("Budget", 0), chapter("Hiring", 4 * MINUTE)];
        // The line of three minutes and a half and all after it.
        made.labels = (8..=20).collect();
    });
    refine(meeting.clone()).await.unwrap();
    assert_eq!(
        meeting.with(|made| made.stored.chapters[1].start),
        3 * MINUTE + 30_000
    );
    // Only once.
    meeting.with(|made| made.labels = (6..=20).collect());
    refine(meeting.clone()).await.unwrap();
    assert_eq!(meeting.with(|made| made.saves.len()), 1);
}

#[tokio::test]
async fn a_meeting_that_goes_on_keeps_its_chapters() {
    let meeting = FakeMeeting::default();
    meeting.says(0..8, "budget numbers");
    meeting.with(|made| {
        made.names = vec![Some("Travel"), Some("Travel")];
        made.stored.chapters = vec![Chapter {
            title: "Budget".into(),
            summary: String::new(),
            start: 0,
        }];
    });
    let (stop, stopped) = watch::channel(false);
    let run = tokio::spawn(follow(meeting.clone(), stopped));
    meeting.minutes(0).await;
    assert_eq!(meeting.with(|made| made.asked), 0);
    meeting.says(8..12, "travel policy");
    meeting.minutes(4).await;
    meeting.says(12..16, "travel booking");
    meeting.minutes(4).await;
    stop.send(true).unwrap();
    run.await.unwrap();
    assert_eq!(meeting.titles(), ["Budget", "Travel"]);
}

#[tokio::test]
async fn a_model_that_keeps_failing_is_left_alone() {
    let meeting = FakeMeeting::default();
    let (stop, stopped) = watch::channel(false);
    let run = tokio::spawn(follow(meeting.clone(), stopped));
    tokio::task::yield_now().await;
    for minute in 0..120 {
        meeting.says(minute..minute + 1, "budget numbers");
        meeting.minutes(1).await;
    }
    assert_eq!(meeting.with(|made| made.asked), 5);
    stop.send(true).unwrap();
    run.await.unwrap();
}
