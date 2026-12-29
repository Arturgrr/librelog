//! What the person chose in the settings, kept as the database is, and what the
//! whole app does with it.

use std::rc::Rc;

use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use serde_json::Value;

use crate::{
    clock, i18n,
    library::Live,
    store::{self, SETTINGS_TABLES, Settings, Store},
    ui::theme::{Appearance, set_accent, set_appearance},
    views::{overlays::succeeded, saver::Saver},
};

/// A setting could not be stored.
pub struct NotStored;

/// The settings, with what was just chosen already in them.
pub struct Preferences {
    settings: Rc<Settings>,
    live: Entity<Live<Settings>>,
    saver: Saver,
    /// Something was read while a choice was being stored.
    behind: bool,
}

struct Installed(Entity<Preferences>);

impl Global for Installed {}

impl EventEmitter<NotStored> for Preferences {}

pub fn preferences(cx: &App) -> Entity<Preferences> {
    cx.global::<Installed>().0.clone()
}

/// Has to come after the store.
pub fn install(cx: &mut App) -> anyhow::Result<()> {
    let settings = cx
        .global::<Store>()
        .block_on(|db| async move { Settings::load(&db).await })?;
    let live = Live::new(
        SETTINGS_TABLES,
        |db| Box::pin(async move { Settings::load(&db).await }),
        cx,
    );
    let preferences = cx.new(|cx| {
        cx.observe(&live, |this: &mut Preferences, _, cx| this.follow(cx))
            .detach();
        Preferences {
            settings: Rc::new(settings),
            live,
            saver: Saver::default(),
            behind: false,
        }
    });
    cx.set_global(Installed(preferences));
    Ok(())
}

impl Preferences {
    pub fn settings(&self) -> Rc<Settings> {
        self.settings.clone()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        // What was read before the last choice was stored misses it.
        let read_at = self.live.read(cx).read_at();
        if self.saver.is_ahead_of(read_at) {
            self.behind = true;
            return;
        }
        let settings = self.live.read(cx).value();
        if self.settings != settings {
            self.settings = settings;
            cx.notify();
        }
    }

    /// Waits for what was chosen to be stored.
    pub fn stored(&mut self, cx: &App) -> impl Future<Output = ()> + use<> {
        let last = self.saver.write(|_| async { Ok(()) }, cx);
        async move { drop(last.await) }
    }

    pub fn set(
        &mut self,
        values: impl IntoIterator<Item = (impl Into<String>, Value)>,
        cx: &mut Context<Self>,
    ) {
        let values: Vec<(String, Value)> = values
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect();
        let settings = Rc::make_mut(&mut self.settings);
        for (key, value) in &values {
            settings.set(key, value.clone());
        }
        cx.notify();
        let work = self.saver.write(
            |db| async move { store::set_settings(&db, values).await },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let stored = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                if std::mem::take(&mut this.behind) || !stored {
                    this.live.update(cx, Live::reload);
                }
                if !stored {
                    cx.emit(NotStored);
                }
            });
        })
        .detach();
    }
}

/// What the settings change in the whole app.
#[derive(Clone, PartialEq)]
struct Look {
    language: String,
    clock: Option<Value>,
    week: Option<Value>,
    zone: String,
    appearance: Option<Appearance>,
    accent: String,
}

impl Look {
    fn of(settings: &Settings) -> Self {
        Self {
            language: language(settings, &sys_locale::get_locale().unwrap_or_default()),
            clock: settings.chosen("use_24_hour_time"),
            week: settings.chosen("week_start"),
            zone: settings.text("timezone"),
            appearance: settings
                .chosen("theme")
                .and_then(|name| Appearance::parse(name.as_str()?)),
            accent: settings.text("accent_color"),
        }
    }

    fn apply(&self, before: Option<&Self>, cx: &mut App) {
        if before.is_none_or(|before| before.language != self.language) {
            i18n::set_language(&self.language);
        }
        clock::set_zone(&self.zone);
        i18n::set_24_hour_clock(self.clock.as_ref().and_then(Value::as_bool));
        i18n::set_sunday_first(match self.week.as_ref().and_then(Value::as_str) {
            Some("sunday") => Some(true),
            Some("monday") => Some(false),
            _ => None,
        });
        if let Some(appearance) = self.appearance
            && before.is_none_or(|before| before.appearance != self.appearance)
        {
            set_appearance(appearance, cx);
        }
        set_accent(&self.accent, cx);
    }
}

/// The main language, with the region of the computer when it is of that
/// language, for the dates.
fn language(settings: &Settings, computer: &str) -> String {
    let chosen = settings.chosen("ai_language");
    let chosen = chosen
        .and_then(|tag| Some(tag.as_str()?.trim().to_owned()))
        .unwrap_or_default();
    if chosen.is_empty() || i18n::language_code(&chosen) == i18n::language_code(computer) {
        computer.to_owned()
    } else {
        chosen
    }
}

/// The first time, the languages are the ones of the computer.
pub fn take_the_languages(cx: &mut App) {
    let settings = preferences(cx).read(cx).settings();
    let mut spoken = sys_locale::get_locales();
    let Some(main) = spoken.next().filter(|main| main != "C") else {
        return;
    };
    let mut first = Vec::new();
    if settings.chosen("ai_language").is_none() {
        first.push(("ai_language", main.into()));
    }
    if settings.chosen("spoken_languages").is_none() {
        let others = serde_json::json!(spoken.collect::<Vec<_>>());
        first.push(("spoken_languages", others.to_string().into()));
    }
    if !first.is_empty() {
        preferences(cx).update(cx, |it, cx| it.set(first, cx));
    }
}

/// Shows the app as the settings say, now and when they change.
pub fn follow_the_look(cx: &mut App) {
    let preferences = preferences(cx);
    let mut look = Look::of(&preferences.read(cx).settings);
    look.apply(None, cx);
    cx.observe(&preferences, move |preferences, cx| {
        let next = Look::of(&preferences.read(cx).settings);
        if next != look {
            next.apply(Some(&look), cx);
            look = next;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_region_of_the_computer_stays_in_its_language() {
        let mut settings = Settings::default();
        assert_eq!(language(&settings, "pt-BR"), "pt-BR");
        settings.set("ai_language", "pt".into());
        assert_eq!(language(&settings, "pt-BR"), "pt-BR");
        assert_eq!(language(&settings, "en-US"), "pt");
    }
}
