//! Times the downloaded models on the last dictation that was kept.

use std::{sync::Arc, time::Instant};

use futures::{StreamExt as _, channel::mpsc::unbounded};
use gpui::{Context, Div, SharedString, Task, Window, div, prelude::*};

use super::{Entry, TranscriptionPage};
use crate::{
    i18n::{fill, number, tr},
    models::{self, benchmarks::suggest},
    store::{self, SpeechChoice, Store},
    transcriber::hear_words,
    ui::{
        components::{TEXT_XS, text_button},
        theme::theme,
    },
    views::settings::ai::kit,
};

const GGUF: &str = "gguf";

/// A test that goes on, or how the last one ended.
#[derive(Default)]
pub(super) struct SpeedTest {
    running: Option<String>,
    /// How many seconds of audio each took in a second. Zero when it failed.
    ended: Option<Result<Vec<(String, f64)>, SharedString>>,
    going: Option<Task<()>>,
}

enum Step {
    Testing(String),
    Ended(Result<Vec<(String, f64)>, SharedString>),
}

impl TranscriptionPage {
    fn test_speed(&mut self, models: Vec<String>, cx: &mut Context<Self>) {
        let store = cx.global::<Store>();
        let (db, folder, runtime) = (store.db(), store.profile().to_owned(), store.runtime());
        let here = models::here(cx);
        let (tell, mut steps) = unbounded();
        runtime.spawn(async move {
            let test = async {
                let wrong = |error: anyhow::Error| SharedString::from(error.to_string());
                let last = store::last_kept_dictation(&db).await.map_err(wrong)?;
                let (audio, length) = last.ok_or_else(|| {
                    tr("Dictate something for a few seconds first: the test times the models on your latest dictation.")
                })?;
                let path = store::dictation_audio(&folder, &audio).ok();
                let path = path
                    .filter(|path| path.is_file())
                    .ok_or_else(|| tr("The audio of your latest dictation is gone."))?;
                let path = path.to_string_lossy();
                // The models of this computer take no key.
                let keys: store::Keys = Arc::new(|_| Ok(None));
                let mut speeds = Vec::new();
                for model in models {
                    let _ = tell.unbounded_send(Step::Testing(model.clone()));
                    let choice = SpeechChoice {
                        model: Some((GGUF.into(), model.clone())),
                        language: None,
                    };
                    let run = async {
                        let speech = store::load_dictation_speech(&db, &keys, choice).await;
                        let mut speech = speech.map_err(|error| error.to_string())?;
                        speech.fallback = None;
                        // The first time loads the model, which a meeting waits
                        // for only once.
                        hear_words(&here, "speed-test", &path, &speech).await?;
                        let started = Instant::now();
                        hear_words(&here, "speed-test", &path, &speech).await?;
                        Ok::<_, String>(started.elapsed().as_secs_f64())
                    };
                    let speed = tokio::select! {
                        took = run => match took {
                            Ok(took) if took > 0. => length / took,
                            Ok(_) => 0.,
                            Err(error) => {
                                tracing::warn!(error, model, "a model was not timed");
                                0.
                            }
                        },
                        // The page is gone.
                        () = closed(&tell) => return Ok(speeds),
                    };
                    speeds.push((model, speed));
                }
                Ok(speeds)
            };
            let ended = test.await;
            let _ = tell.unbounded_send(Step::Ended(ended));
        });
        self.speed = SpeedTest {
            running: None,
            ended: None,
            going: Some(cx.spawn(async move |this, cx| {
                while let Some(step) = steps.next().await {
                    let _ = this.update(cx, |this, cx| {
                        match step {
                            Step::Testing(model) => this.speed.running = Some(model),
                            Step::Ended(ended) => {
                                this.speed.running = None;
                                this.speed.ended = Some(ended);
                            }
                        }
                        cx.notify();
                    });
                }
                let _ = this.update(cx, |this, cx| {
                    this.speed.going = None;
                    cx.notify();
                });
            })),
        };
        cx.notify();
    }

    pub(super) fn render_speed(
        &self,
        entry: &Entry,
        chosen: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let here = entry.rows.iter().filter(|row| row.here);
        let here: Vec<_> = here.map(|row| row.id.clone()).collect();
        let name = |id: &str| {
            let row = entry.rows.iter().find(|row| row.id == id);
            row.map_or_else(|| id.to_owned(), |row| row.name.to_string())
        };
        let test = &self.speed;
        let label = match &test.running {
            Some(model) => fill(tr("Testing {0}…"), "0", &name(model)),
            None => tr("Run the speed test"),
        };
        let run = text_button("speed-test", label, window);
        let run = if test.going.is_some() || here.is_empty() {
            kit::off(run)
        } else {
            run.on_click(cx.listener(move |this, _, _, cx| this.test_speed(here.clone(), cx)))
        };
        let (speeds, trouble) = match &test.ended {
            Some(Ok(speeds)) => (&speeds[..], None),
            Some(Err(why)) => (&[][..], Some(why.clone())),
            None => (&[][..], None),
        };
        let results = speeds.iter().map(|(id, speed)| {
            let speed = if *speed > 0. {
                fill(tr("{0}× real time"), "0", &number(*speed, 1))
            } else {
                tr("Failed")
            };
            div()
                .flex()
                .justify_between()
                .gap_4()
                .child(name(id))
                .child(div().text_color(colors.text_muted).child(speed))
        });
        let advice = suggest(speeds).map(|(id, live)| {
            let text = if live {
                tr("{0} keeps up with live transcription here.")
            } else {
                tr("No model keeps up live here. {0} is the fastest: use it to transcribe after the recording.")
            };
            let id = id.to_owned();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(div().min_w_0().child(fill(text, "0", &name(&id))))
                .when(Some(&*id) != chosen, |view| {
                    view.child(
                        kit::small_button("use-suggested", tr("Use it"), window).on_click(
                            cx.listener(move |this, _, _, cx| this.choose(GGUF, &id, cx)),
                        ),
                    )
                })
        });
        kit::section(tr("Speed test"), None, window).child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_size(TEXT_XS)
                .child(kit::small(
                    tr("Transcribes your latest dictation with each downloaded model and measures how fast this computer runs it."),
                    window,
                ))
                .child(div().flex().child(run))
                .children(trouble.map(|why| kit::trouble("speed-trouble", why, window)
                        .debug_selector(|| "speed-trouble".into())))
                .children(results)
                .children(advice),
        )
    }
}

async fn closed(tell: &futures::channel::mpsc::UnboundedSender<Step>) {
    while !tell.is_closed() {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}
