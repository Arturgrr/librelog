use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, danger_button, field, floating, primary_button, text_button},
        input::{InputEvent, TextInput},
        theme::theme,
    },
};

/// What a dialog does with what was typed in it. An error stays on the dialog.
pub type Confirm = Rc<dyn Fn(String, &mut Window, &mut App) -> Task<Result<(), SharedString>>>;

/// A question over the window, with a name to type when it asks for one.
pub struct Dialog {
    title: SharedString,
    description: Option<SharedString>,
    input: Option<Entity<TextInput>>,
    confirm: SharedString,
    danger: bool,
    /// Which of the two buttons Enter presses.
    on_confirm: bool,
    run: Confirm,
    work: Option<Task<()>>,
    error: Option<SharedString>,
    focus: FocusHandle,
    _typed: Option<Subscription>,
}

impl EventEmitter<DismissEvent> for Dialog {}

impl Focusable for Dialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.input {
            Some(input) => input.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl Dialog {
    pub fn new(
        title: SharedString,
        description: SharedString,
        confirm: SharedString,
        run: Confirm,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            title,
            description: Some(description),
            input: None,
            confirm,
            danger: false,
            on_confirm: true,
            run,
            work: None,
            error: None,
            focus: cx.focus_handle(),
            _typed: None,
        }
    }

    /// For what can't be undone: Enter alone doesn't do it.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self.on_confirm = false;
        self
    }

    pub fn name(
        title: SharedString,
        label: SharedString,
        value: &str,
        confirm: SharedString,
        run: Confirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = value.to_owned();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx).inline().text_size(TEXT).label(label);
            input.set_text(value, cx);
            input.select_all(cx);
            input
        });
        let typed = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submitted => this.confirm(window, cx),
            InputEvent::Changed => {
                this.error = None;
                cx.notify();
            }
            InputEvent::Rejected => {}
        });
        Self {
            description: None,
            input: Some(input),
            _typed: Some(typed),
            ..Self::new(title, SharedString::default(), confirm, run, cx)
        }
    }

    /// Says something above what is typed.
    pub fn describe(mut self, description: SharedString) -> Self {
        self.description = Some(description);
        self
    }

    pub fn placeholder(self, text: SharedString, cx: &mut Context<Self>) -> Self {
        if let Some(input) = &self.input {
            input.update(cx, |input, _| input.set_placeholder(text));
        }
        self
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        self.error = None;
        let text = self
            .input
            .as_ref()
            .map(|input| input.read(cx).buffer.text.trim().to_owned())
            .unwrap_or_default();
        let work = (self.run.clone())(text, window, cx);
        self.work = Some(cx.spawn(async move |this, cx| {
            let outcome = work.await;
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                match outcome {
                    Ok(()) => cx.emit(DismissEvent),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.is_some() {
            return;
        }
        match event.keystroke.key.as_str() {
            "tab" | "left" | "right" => {
                self.on_confirm = !self.on_confirm;
                cx.notify();
            }
            "enter" | "space" if self.on_confirm => self.confirm(window, cx),
            "enter" | "space" => cx.emit(DismissEvent),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let busy = self.work.is_some();
        let ring = self.input.is_none();
        let confirm = if self.danger {
            danger_button("dialog-confirm", self.confirm.clone(), window)
        } else {
            primary_button("dialog-confirm", self.confirm.clone(), window)
        };
        floating(window)
            .debug_selector(|| "dialog".into())
            .id("dialog")
            .a11y_dialog(self.title.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w(px(if self.input.is_some() && self.description.is_some() {
                400.
            } else {
                320.
            }))
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .line_height(px(18.))
            .text_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .children(self.description.clone()),
            )
            .children(
                self.input
                    .clone()
                    .map(|input| div().text_left().child(field(input, None, window))),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .id("dialog-error")
                    .a11y_status(error.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(error)
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(busy, |view| view.opacity(0.5))
                    .child(
                        text_button("dialog-cancel", tr("Cancel"), window)
                            .flex_1()
                            .when(ring && !self.on_confirm, |view| {
                                view.border_1().border_color(colors.ring)
                            })
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        confirm
                            .flex_1()
                            .when(ring && self.on_confirm, |view| {
                                view.border_1().border_color(colors.ring)
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    ),
            )
    }
}
