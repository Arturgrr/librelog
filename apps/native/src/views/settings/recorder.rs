//! Reads the next shortcut that is pressed, with every key of the computer let
//! go meanwhile, or pressing one that is taken would start a dictation.

use gpui::{
    App, Context, FocusHandle, KeystrokeEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent,
    SharedString, Stateful, Subscription, Window, div, prelude::*, px,
};

use super::{
    SettingsView,
    form::{chosen, set_all},
    keys::{
        Binding, DICTATION, Shortcut, held, identity, labels, pressed, read, refused_inside, write,
    },
    pages::dictation::set_prompt_shortcut,
};
use crate::{
    dictation::words::in_language,
    hotkeys::{Kind, RecordableKeys},
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, raise},
        theme::{MEDIUM, radius, theme},
    },
    views::menu::MenuItem,
};

/// What the keys being read are for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    /// One of the ways to press a shortcut.
    Of(&'static str, usize),
    /// The shortcut of a prompt of the cleanup, by its place in the list.
    Prompt(usize),
    /// To look for the shortcuts that have them.
    Search,
}

pub struct Recording {
    pub slot: Slot,
    /// The keys of the computer were let go.
    ready: bool,
    held: Vec<&'static str>,
    /// The most modifiers held together since none was, and whether nothing
    /// else was pressed with them.
    most: Vec<&'static str>,
    alone: bool,
    focus: FocusHandle,
    _keys: Subscription,
    _focus: Subscription,
}

impl SettingsView {
    pub fn record_keys(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        self.refused = None;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let view = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let _ = view.update(cx, |view, cx| view.key_pressed(event, window, cx));
        });
        let left = cx.on_blur(&focus, window, |view, _, cx| view.stop_recording(cx));
        self.recording = Some(Recording {
            slot,
            ready: false,
            held: Vec::new(),
            most: Vec::new(),
            alone: false,
            focus,
            _keys: keys,
            _focus: left,
        });
        let let_go = cx
            .try_global::<RecordableKeys>()
            .map(|keys| keys.0.let_go(true));
        match let_go {
            None => self.keys_are_free(slot, cx),
            Some(let_go) => cx
                .spawn(async move |this, cx| {
                    let_go.await;
                    let _ = this.update(cx, |this, cx| this.keys_are_free(slot, cx));
                })
                .detach(),
        }
        cx.notify();
    }

    fn keys_are_free(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if let Some(recording) = &mut self.recording
            && recording.slot == slot
        {
            recording.ready = true;
            cx.notify();
        }
    }

    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            take_the_keys_back(cx);
            cx.notify();
        }
    }

    fn key_pressed(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let key = &event.keystroke;
        let bare = !key.modifiers.modified();
        if bare && key.key == "tab" {
            self.stop_recording(cx);
            return;
        }
        cx.stop_propagation();
        if key.key == "escape" {
            self.stop_recording(cx);
            return;
        }
        if !recording.ready {
            return;
        }
        recording.alone = false;
        if let Some(shortcut) = pressed(key, window.modifiers()) {
            self.recorded(shortcut, cx);
        }
    }

    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let down = held(event.modifiers);
        if recording.held.is_empty() && !down.is_empty() {
            recording.alone = true;
            recording.most.clear();
        }
        if down.len() > recording.most.len() {
            recording.most.clone_from(&down);
        }
        let let_go = down.is_empty() && !recording.held.is_empty();
        recording.held = down;
        cx.notify();
        let takes = match recording.slot {
            Slot::Of(key, _) => Shortcut::of(key).kind == Kind::Dictation,
            Slot::Prompt(_) => false,
            Slot::Search => true,
        };
        if let_go && takes && recording.alone && recording.ready {
            let chord = recording.most.join("+");
            self.recorded(chord, cx);
        }
    }

    fn button_pressed(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let button = match event.button {
            MouseButton::Middle => "Mouse3",
            MouseButton::Navigate(gpui::NavigationDirection::Back) => "Mouse4",
            MouseButton::Navigate(gpui::NavigationDirection::Forward) => "Mouse5",
            _ => return,
        };
        if self
            .recording
            .as_ref()
            .is_some_and(|recording| recording.ready)
        {
            let mut parts = held(event.modifiers);
            parts.push(button);
            self.recorded(parts.join("+"), cx);
        }
    }

    /// Stores what was pressed, or says why it can't be.
    fn recorded(&mut self, shortcut: String, cx: &mut Context<Self>) {
        let Some(slot) = self.recording.as_ref().map(|recording| recording.slot) else {
            return;
        };
        match slot {
            Slot::Of(key, index) => {
                if self.keep(key, index, shortcut, cx) {
                    self.stop_recording(cx);
                }
            }
            Slot::Prompt(at) => match refused_by_computer(Kind::Action, &shortcut, cx) {
                Some(problem) => {
                    self.refused = Some((slot, problem));
                    cx.notify();
                }
                None => {
                    set_prompt_shortcut(at, &shortcut, cx);
                    self.stop_recording(cx);
                }
            },
            Slot::Search => {
                self.keys_sought = Some(shortcut);
                self.stop_recording(cx);
            }
        }
    }

    /// Whether `shortcut` is now one of the ways to press it.
    fn keep(
        &mut self,
        key: &'static str,
        index: usize,
        shortcut: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let wanted = Shortcut::of(key);
        let settings = chosen(cx);
        let mut next = read(wanted, &settings);
        let has_it = next
            .list
            .iter()
            .enumerate()
            .any(|(at, other)| at != index && identity(&other.shortcut) == identity(&shortcut));
        let refused = if has_it {
            Some(tr("This shortcut is already in your list."))
        } else if wanted.kind == Kind::App {
            refused_inside(&shortcut)
        } else {
            refused_by_computer(wanted.kind, &shortcut, cx)
        };
        if let Some(problem) = refused {
            self.refused = Some((Slot::Of(key, index), problem));
            cx.notify();
            return false;
        }
        let mode = (key == DICTATION).then(|| {
            let of = |at: usize| next.list.get(at).and_then(|binding| binding.mode);
            of(index).or_else(|| of(0)).unwrap_or_default()
        });
        let binding = Binding { shortcut, mode };
        match next.list.get_mut(index) {
            Some(old) => *old = binding,
            None => next.list.push(binding),
        }
        next.on = true;
        self.refused = None;
        store_shortcut(wanted, &next, cx);
        true
    }

    /// Keys of a Mac that a window can't read, to choose from a list.
    fn other_keys(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let slot = self.recording.as_ref()?.slot;
        let Slot::Of(key, index) = slot else {
            return None;
        };
        if !cfg!(target_os = "macos") || Shortcut::of(key).kind != Kind::Dictation {
            return None;
        }
        let anchor = self.anchors.entry("other-keys".into()).or_default().clone();
        let names = [
            ("Fn", tr("Fn / Globe")),
            ("DoubleTap+AltLeft", tr("Left ⌥ twice")),
            ("RightCommand", tr("Right Command")),
            ("CapsLock", tr("Caps Lock")),
        ];
        let view = cx.weak_entity();
        let items: Vec<_> = names
            .into_iter()
            .map(|(shortcut, name)| {
                let view = view.clone();
                MenuItem::choice(name, false, move |_, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.keep(key, index, shortcut.to_owned(), cx);
                    });
                })
            })
            .collect();
        let overlays = self.overlays.clone();
        Some(
            div()
                .id("other-keys")
                .a11y_button(tr("Other keys"))
                .relative()
                .size_5()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SM)
                .cursor_pointer()
                .hover(|view| view.bg(theme(window).overlay_hover))
                .child(anchor.track())
                .child(icon("ArrowDown01Icon", px(14.), theme(window).icon_muted))
                .on_click(move |_, window, cx| {
                    let (items, at) = (items.clone(), anchor.below());
                    overlays.update(cx, |overlays, cx| {
                        overlays.open_menu(items, at, window, cx);
                    });
                }),
        )
    }

    /// What stands for the shortcut while it is recorded.
    pub fn render_recording(
        &mut self,
        label: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<gpui::Div>> {
        let other_keys = self.other_keys(window, cx);
        let recording = self.recording.as_ref()?;

        let colors = theme(window);
        let content = if !recording.ready {
            div().child(tr("Preparing…")).into_any_element()
        } else if recording.held.is_empty() {
            div().child(tr("Press the shortcut…")).into_any_element()
        } else {
            keycaps(&recording.held.join("+"), window).into_any_element()
        };
        Some(
            raise(div(), window)
                .id("recording")
                .a11y_status(label, false)
                .track_focus(&recording.focus)
                .on_modifiers_changed(cx.listener(|view, event, _, cx| {
                    view.modifiers_changed(event, cx);
                }))
                .on_mouse_down_out(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    if event.button == MouseButton::Left {
                        view.stop_recording(cx);
                    } else {
                        view.button_pressed(event, cx);
                    }
                }))
                .on_any_mouse_down(cx.listener(|view, event, _, cx| {
                    cx.stop_propagation();
                    view.button_pressed(event, cx);
                }))
                .h_7()
                .pl_2()
                .pr_1()
                .flex()
                .items_center()
                .gap_1()
                .rounded(radius::MD)
                .bg(colors.bg_button_neutral)
                .border_color(colors.ring)
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(content)
                .children(other_keys)
                .child(
                    div()
                        .id("stop-recording")
                        .debug_selector(|| "stop-recording".into())
                        .a11y_button(tr("Cancel"))
                        .size_5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::SM)
                        .cursor_pointer()
                        .hover(|view| view.bg(colors.overlay_hover))
                        .on_click(cx.listener(|view, _, _, cx| view.stop_recording(cx)))
                        .child(icon("XIcon", px(13.), colors.icon_muted)),
                ),
        )
    }
}

fn refused_by_computer(kind: Kind, shortcut: &str, cx: &App) -> Option<SharedString> {
    let problem = cx.try_global::<RecordableKeys>()?.0.check(kind, shortcut);
    Some(in_language(&problem.err()?))
}

pub fn store_shortcut(shortcut: &Shortcut, next: &super::keys::Bindings, cx: &mut App) {
    let values = write(shortcut, next, &chosen(cx));
    set_all(values, cx);
}

pub fn take_the_keys_back(cx: &App) {
    if let Some(keys) = cx.try_global::<RecordableKeys>() {
        cx.background_executor()
            .spawn(keys.0.let_go(false))
            .detach();
    }
}

/// The keys of a shortcut, each in its own cap.
pub fn keycaps(shortcut: &str, window: &Window) -> gpui::Div {
    let colors = theme(window);
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .children(labels(shortcut).into_iter().map(|key| {
            div()
                .h_5()
                .min_w(px(20.))
                .px(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SM)
                .bg(colors.surface_raised_base)
                .text_size(TEXT_XS)
                .font_weight(MEDIUM)
                .text_color(colors.text_muted)
                .child(key)
        }))
}

pub fn in_conflict(keys: &str, other: SharedString) -> SharedString {
    let text = fill(tr("{keys} is also used by “{other}”."), "keys", keys);
    fill(text, "other", &other)
}
