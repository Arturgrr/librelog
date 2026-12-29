use gpui::{Context, Div, Entity, Render, SharedString, Window, div, prelude::*, px};
use serde_json::{Map, Value, json};

use super::kit;
use crate::{
    i18n::tr,
    models::save,
    providers::{self, Providers},
    store::Settings,
    ui::{
        components::{TEXT, TEXT_XS, field},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, theme},
    },
};

const SETTING: &str = "llm_model_parameters";

struct Limit {
    key: &'static str,
    label: fn() -> SharedString,
    hint: fn() -> SharedString,
    least: f64,
    most: f64,
    whole: bool,
}

const LIMITS: &[Limit] = &[
    Limit {
        key: "temperature",
        label: || tr("Temperature"),
        hint: || tr("0 to 2. Lower is more focused."),
        least: 0.,
        most: 2.,
        whole: false,
    },
    Limit {
        key: "topP",
        label: || tr("Top-p"),
        hint: || tr("0 to 1."),
        least: 0.,
        most: 1.,
        whole: false,
    },
    Limit {
        key: "maxTokens",
        label: || tr("Max tokens"),
        hint: || tr("Longest summary, in tokens."),
        least: 1.,
        most: 1e6,
        whole: true,
    },
    Limit {
        key: "contextWindow",
        label: || tr("Context window"),
        hint: || tr("Tokens the model reads at once. Longer meetings are summarized in parts."),
        least: 1024.,
        most: 1e7,
        whole: true,
    },
];

impl Limit {
    /// What was typed, or nothing for none. An error when it can't be used.
    fn read(&self, text: &str) -> Result<Option<Value>, ()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let number: f64 = text.parse().map_err(|_| ())?;
        if !(self.least..=self.most).contains(&number) || self.whole && number.fract() != 0. {
            return Err(());
        }
        Ok(Some(if number.fract() == 0. {
            json!(number as u64)
        } else {
            json!(number)
        }))
    }
}

fn all(settings: &Settings) -> Map<String, Value> {
    serde_json::from_str(&settings.text(SETTING)).unwrap_or_default()
}

/// How a model writes: its temperature and the most that it reads and writes.
pub struct LimitsForm {
    model: String,
    providers: Entity<Providers>,
    fields: Vec<Entity<TextInput>>,
    /// As they are saved.
    saved: Vec<String>,
}

impl LimitsForm {
    pub fn new(provider: &str, model: &str, cx: &mut Context<Self>) -> Self {
        let providers = providers::providers(cx);
        let fields: Vec<_> = LIMITS
            .iter()
            .map(|limit| {
                cx.new(|cx| {
                    TextInput::new(tr("Default"), cx)
                        .inline()
                        .text_size(TEXT)
                        .label((limit.label)())
                })
            })
            .collect();
        for input in &fields {
            cx.subscribe(input, |this: &mut Self, _, event, cx| match event {
                InputEvent::Changed => cx.notify(),
                InputEvent::Submitted => this.save(cx),
                _ => {}
            })
            .detach();
        }
        cx.observe(&providers, |this: &mut Self, _, cx| this.fill(cx))
            .detach();
        let mut form = Self {
            model: format!("{provider}:{model}"),
            providers,
            saved: vec![String::new(); fields.len()],
            fields,
        };
        form.fill(cx);
        form
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        let mut all = all(&self.providers.read(cx).settings(cx));
        let saved = all.remove(&self.model).unwrap_or_default();
        let saved: Vec<_> = LIMITS
            .iter()
            .map(|limit| {
                let text = match &saved[limit.key] {
                    Value::Null => String::new(),
                    Value::String(text) => text.clone(),
                    number => number.to_string(),
                };
                match limit.read(&text) {
                    Ok(_) => text,
                    Err(()) => String::new(),
                }
            })
            .collect();
        if saved == self.saved {
            return;
        }
        for (input, text) in self.fields.iter().zip(&saved) {
            input.update(cx, |input, cx| input.set_text(text.clone(), cx));
        }
        self.saved = saved;
        cx.notify();
    }

    fn values(&self, cx: &Context<Self>) -> Vec<Result<Option<Value>, ()>> {
        let typed = LIMITS.iter().zip(&self.fields);
        typed
            .map(|(limit, input)| limit.read(&input.read(cx).buffer.text))
            .collect()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let values: Result<Vec<_>, ()> = self.values(cx).into_iter().collect();
        if let Ok(values) = values {
            self.keep(values, cx);
        }
    }

    fn keep(&mut self, values: Vec<Option<Value>>, cx: &mut Context<Self>) {
        let mut all = all(&self.providers.read(cx).settings(cx));
        let of: Map<_, _> = LIMITS
            .iter()
            .zip(values)
            .filter_map(|(limit, value)| Some((limit.key.to_owned(), value?)))
            .collect();
        if of.is_empty() {
            all.remove(&self.model);
        } else {
            all.insert(self.model.clone(), of.into());
        }
        let text = Value::Object(all).to_string();
        save(vec![(SETTING.into(), text.into())], cx);
    }

    fn field(&self, limit: &Limit, input: &Entity<TextInput>, wrong: bool, window: &Window) -> Div {
        div()
            .min_w(px(200.))
            .flex_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(TEXT_XS)
                    .font_weight(MEDIUM)
                    .child((limit.label)()),
            )
            .child(field(input.clone(), None, window).debug_selector(|| limit.key.into()))
            .child(if wrong {
                kit::small(tr("Not a valid value"), window).text_color(theme(window).danger)
            } else {
                kit::faint((limit.hint)(), window)
            })
    }
}

impl Render for LimitsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let values = self.values(cx);
        let right = values.iter().all(Result::is_ok);
        let typed = self.fields.iter().zip(&self.saved);
        let changed = typed
            .into_iter()
            .any(|(input, saved)| input.read(cx).buffer.text.trim() != saved);
        let rows = LIMITS
            .iter()
            .zip(&self.fields)
            .zip(&values)
            .map(|((limit, input), value)| self.field(limit, input, value.is_err(), window));
        let button = kit::small_button("save-limits", tr("Save"), window);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(kit::faint(
                tr("Used for summaries with this model. Leave a field empty for the provider's default."),
                window,
            ))
            .child(div().flex().flex_wrap().gap_3().children(rows))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(if right && changed {
                        button.on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                    } else {
                        kit::off(button)
                    })
                    .child(
                        kit::quiet_button("reset-limits", tr("Reset to defaults"), None, window)
                            .on_click(cx.listener(|this, _, _, cx| {
                                for input in &this.fields {
                                    input.update(cx, |input, cx| {
                                        input.set_text(String::new(), cx);
                                    });
                                }
                                this.keep(vec![None; LIMITS.len()], cx);
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_takes_only_what_the_model_can_use() {
        let read = |at: usize, text: &str| LIMITS[at].read(text);
        assert_eq!(read(0, " 0.7 "), Ok(Some(json!(0.7))));
        assert_eq!(read(0, ""), Ok(None));
        assert_eq!(read(0, "2.1"), Err(()));
        assert_eq!(read(1, "1"), Ok(Some(json!(1))));
        assert_eq!(read(2, "10.5"), Err(()));
        assert_eq!(read(3, "1024"), Ok(Some(json!(1024))));
        assert_eq!(read(3, "1023"), Err(()));
        assert_eq!(read(3, "many"), Err(()));
    }
}
