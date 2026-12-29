//! Follows the keyboard layout to the preset that it is linked to. Which change
//! switches, and when, comes from Hex's
//! `src/transcription/keyboard_model_switching.rs` (MIT, Copyright (c) 2026
//! Christopher Langton).

use std::{collections::BTreeMap, time::Duration};

use anlg_dictation_engine::keyboard_layout::Watch;
use gpui::{Context, Task};

use super::{Dictation, Message, To};

/// Going through the layouts with the keys of the system passes the ones
/// between: only the one it stops on switches.
const SETTLES: Duration = Duration::from_millis(300);

type Links = BTreeMap<String, String>;

#[derive(Default)]
pub struct Layouts {
    /// `None` while no layout switches anything.
    links: Option<Links>,
    current: Option<String>,
    /// The first layout to be told switches too: it was just turned on.
    first_switches: bool,
    /// The settings were read once.
    began: bool,
    watch: Option<Watch>,
    waiting: Option<Task<()>>,
}

impl Layouts {
    fn linked(&self) -> Option<&String> {
        self.links.as_ref()?.get(self.current.as_ref()?)
    }

    /// A preset chosen by hand wins over a switch that still waits.
    pub fn forget(&mut self) {
        self.waiting = None;
    }

    /// Takes the links of the settings, and gives the preset to switch to at
    /// once.
    fn link(&mut self, links: Option<Links>) -> Option<String> {
        let before = self.linked().cloned();
        let was_on = self.links.is_some();
        let began = std::mem::replace(&mut self.began, true);
        self.links = links;
        if self.links.is_none() {
            self.waiting = None;
            self.current = None;
            self.first_switches = false;
            return None;
        }
        if !was_on {
            self.first_switches = began;
            return None;
        }
        let after = self.linked().cloned();
        if after == before {
            return None;
        }
        self.waiting = None;
        after
    }

    /// Whether the layout that is in use now may switch, once it settles.
    fn changed(&mut self, id: String) -> bool {
        if self.links.is_none() || self.current.as_ref() == Some(&id) {
            return false;
        }
        let is_first = self.current.replace(id).is_none();
        self.waiting = None;
        if is_first && !std::mem::take(&mut self.first_switches) {
            return false;
        }
        self.linked().is_some()
    }
}

impl Dictation {
    pub(super) fn follow_layouts(&mut self, links: Option<Links>, cx: &mut Context<Self>) {
        if let Some(preset) = self.layouts.link(links) {
            self.switch_preset(To::Named(preset), cx);
        }
        if self.layouts.links.is_none() {
            self.layouts.watch = None;
        } else if self.layouts.watch.is_none() {
            let desk = self.desk.clone();
            let _runtime = self.runtime.enter();
            let report = Box::new(move |id| desk.tell(Message::Layout(id)));
            match self.desk.desktop.watch_layout(report) {
                Ok(watch) => self.layouts.watch = Some(watch),
                Err(error) => tracing::warn!(error, "the keyboard layout can't be followed"),
            }
        }
    }

    pub(super) fn layout_changed(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.layouts.changed(id) {
            return;
        }
        self.layouts.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLES).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(preset) = this.layouts.linked().cloned() {
                    this.switch_preset(To::Named(preset), cx);
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(of: &[(&str, &str)]) -> Option<Links> {
        let own = |(layout, preset): &(&str, &str)| ((*layout).into(), (*preset).into());
        Some(of.iter().map(own).collect())
    }

    #[test]
    fn only_a_change_of_layout_switches() {
        let mut layouts = Layouts::default();
        assert_eq!(layouts.link(links(&[("us", "en"), ("br", "pt")])), None);
        assert!(!layouts.changed("us".into()), "the one it started with");
        assert!(layouts.changed("br".into()));
        assert!(!layouts.changed("br".into()));
        assert!(!layouts.changed("de".into()), "it has no preset");
    }

    #[test]
    fn turning_it_on_or_changing_the_link_in_use_switches() {
        let mut layouts = Layouts::default();
        layouts.link(None);
        layouts.link(links(&[("us", "en")]));
        assert!(layouts.changed("us".into()));
        assert_eq!(layouts.link(links(&[("us", "en"), ("br", "pt")])), None);
        assert_eq!(layouts.link(links(&[("us", "es")])), Some("es".into()));
        assert_eq!(layouts.link(links(&[])), None);
    }
}
