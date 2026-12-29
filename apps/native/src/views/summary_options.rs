use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    Subscription, Window, div, prelude::*, px,
};

use super::{
    overlays::{Anchor, Overlays},
    picker::{Choice, Mark, Picker},
    settings::ai::{matches, select_button, text_offers},
    transcribe_options::{labelled, language_choices},
};
use crate::{
    i18n::{language_name, tr},
    models::models,
    providers::providers,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, danger_button, field, floating, primary_button, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
};

const LONGEST_INSTRUCTION: usize = 500;

/// How a summary is written again.
#[derive(Clone, Default)]
pub struct Again {
    pub instruction: String,
    /// Another provider and model than the chosen one.
    pub model: Option<(String, String)>,
    /// The one of the meeting's summaries, or an empty one for the settings'.
    pub language: String,
}

type Run = Rc<dyn Fn(Again, &mut App)>;

/// Asks what should be different this time, and says what would be lost.
pub struct SummaryOptions {
    edited: bool,
    again: Again,
    model_name: Option<SharedString>,
    input: Entity<TextInput>,
    run: Run,
    overlays: Entity<Overlays>,
    models: Anchor,
    languages: Anchor,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for SummaryOptions {}

impl Focusable for SummaryOptions {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl SummaryOptions {
    pub fn new(edited: bool, language: String, run: Run, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(tr("Optional. For example: shorter, or in Spanish"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Instructions for this time"))
        });
        let typed = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                this.go(cx);
            }
        });
        Self {
            edited,
            again: Again {
                language,
                ..Again::default()
            },
            model_name: None,
            input,
            run,
            overlays: cx.new(|_| Overlays::default()),
            models: Anchor::default(),
            languages: Anchor::default(),
            _typed: typed,
        }
    }

    fn pick_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.again.model.clone();
        let known = providers(cx);
        let offers = text_offers(known.read(cx), models(cx).read(cx), cx);
        let listed = offers.clone();
        let choices = move |query: &str, _: &App| {
            let mark = |on: bool| if on { Mark::Chosen } else { Mark::None };
            let own = Choice {
                label: tr("Your AI model"),
                mark: mark(chosen.is_none()),
                ..Default::default()
            };
            let offers = listed.iter().map(|(provider, model, label)| Choice {
                key: format!("{provider}\n{model}"),
                label: label.clone(),
                mark: mark(
                    chosen
                        .as_ref()
                        .is_some_and(|chosen| (&chosen.0, &chosen.1) == (provider, model)),
                ),
                ..Default::default()
            });
            std::iter::once(own)
                .chain(offers)
                .filter(|choice| matches(query, &[&choice.label]))
                .collect()
        };
        let view = cx.weak_entity();
        let pick = move |key: &str, _: &mut Window, cx: &mut App| {
            let offer = offers
                .iter()
                .find(|(provider, model, _)| key == format!("{provider}\n{model}"));
            let _ = view.update(cx, |this, cx| {
                this.again.model =
                    offer.map(|(provider, model, _)| (provider.clone(), model.clone()));
                this.model_name = offer.map(|offer| offer.2.clone());
                cx.notify();
            });
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search providers or models"),
                tr("No results found."),
                choices,
                pick,
                cx,
            )
        });
        let place = self.models.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }

    fn pick_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.again.language.clone();
        let first = Some(chosen.clone()).filter(|code| !code.is_empty());
        let choices = language_choices(first.into_iter().collect(), chosen, tr("As in Settings"));
        let view = cx.weak_entity();
        let pick = move |key: &str, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.again.language = key.to_owned();
                cx.notify();
            });
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search languages"),
                tr("No results found."),
                choices,
                pick,
                cx,
            )
        });
        let place = self.languages.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(place, picker, window, cx);
        });
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).buffer.text.trim();
        self.again.instruction = typed.chars().take(LONGEST_INSTRUCTION).collect();
        cx.emit(DismissEvent);
        let (run, again) = (self.run.clone(), self.again.clone());
        cx.defer(move |cx| run(again, cx));
    }
}

impl Render for SummaryOptions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let about = if self.edited {
            tr("You edited this summary. Regenerating replaces it, and your edits will be lost.")
        } else {
            tr("The new summary replaces this one.")
        };
        let model = self
            .model_name
            .clone()
            .unwrap_or_else(|| tr("Your AI model"));
        let language = match &*self.again.language {
            "" => tr("As in Settings"),
            code => language_name(code),
        };
        let go = if self.edited {
            danger_button("summary-go", tr("Regenerate"), window)
        } else {
            primary_button("summary-go", tr("Regenerate"), window)
        };
        let small = |text: SharedString| {
            div()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .text_color(colors.text_muted)
                .child(text)
        };
        floating(window)
            .id("summary-options")
            .debug_selector(|| "summary-options".into())
            .a11y_dialog(tr("Regenerate summary"))
            .w(px(420.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(MEDIUM).child(tr("Regenerate summary")))
                    .child(small(about).when(self.edited, |view| view.text_color(colors.danger))),
            )
            .child(labelled(
                tr("Instructions for this time"),
                field(self.input.clone(), None, window),
                window,
            ))
            .child(labelled(
                tr("Model"),
                select_button("summary-model", tr("Model"), model, window)
                    .child(self.models.track())
                    .on_click(cx.listener(|this, _, window, cx| this.pick_model(window, cx))),
                window,
            ))
            .child(
                labelled(
                    tr("Language"),
                    select_button("summary-language", tr("Language"), language, window)
                        .child(self.languages.track())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.pick_language(window, cx)),
                        ),
                    window,
                )
                .child(small(tr("Kept for this meeting's summaries."))),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        text_button("summary-cancel", tr("Cancel"), window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        go.debug_selector(|| "summary-go".into())
                            .on_click(cx.listener(|this, _, _, cx| this.go(cx))),
                    ),
            )
            .child(self.overlays.clone())
    }
}
