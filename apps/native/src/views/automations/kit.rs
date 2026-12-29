//! What the pages of the automations share.

use std::rc::Rc;

use anlg_automation_runtime::{AutomationRunRecord, AutomationRunStatus};
use anlg_meeting_files::MarkdownExportOptions;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, PathPromptOptions, SharedString, Stateful,
    Window, div, prelude::*, px,
};

use crate::{
    i18n::{ago, fill, tr},
    store::exports_something,
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_SMALL, TEXT_XS, button, checkbox, field, icon, icon_button, mono, raise,
        },
        input::TextInput,
        theme::{MEDIUM, radius, theme},
        tooltip::tooltip,
    },
};

const WIDEST: f32 = 1024.;

pub fn mark(size: f32, window: &Window) -> Div {
    let color = theme(window).text_base;
    // Wider than high, as the mark is.
    div().flex_shrink_0().child(
        icon("MarkdownMark", px(size), color)
            .w(px(size * 1.625))
            .h(px(size)),
    )
}

/// A page: its header, and what scrolls under it.
pub fn page(
    picture: impl IntoElement,
    title: SharedString,
    actions: impl IntoElement,
    children: Vec<AnyElement>,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .h_12()
                .flex_shrink_0()
                .pl_3()
                .pr_2()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .size_7()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(picture),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(MEDIUM)
                                .child(title),
                        ),
                )
                .child(actions),
        )
        .child(body("automation-page", children))
}

pub fn body(id: &'static str, children: Vec<AnyElement>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_6()
        .pt_3()
        .pb_8()
        .child(
            div()
                .w_full()
                .max_w(px(WIDEST))
                .mx_auto()
                .flex()
                .flex_col()
                .gap_6()
                .children(children),
        )
}

pub fn more_button(window: &Window) -> Stateful<Div> {
    icon_button(
        "automation-menu",
        tr("Automation actions"),
        "MoreHorizontalIcon",
        window,
    )
}

/// A button that says why it can't be used yet.
pub fn ready_button(
    view: Stateful<Div>,
    why_not: Option<SharedString>,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    match why_not {
        Some(why) => view
            .opacity(0.5)
            .cursor_default()
            .tooltip(tooltip(why, None)),
        None => view.on_click(run),
    }
}

pub fn enable_button(window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id("automation-enable")
        .debug_selector(|| "automation-enable".into())
        .a11y_button(tr("Save & enable"))
        .h_7()
        .px(px(11.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .rounded(radius::MD)
        .bg(colors.bg_contrast)
        .text_size(TEXT)
        .font_weight(MEDIUM)
        .text_color(colors.text_contrast)
        .cursor_pointer()
        .child(icon("ZapIcon", px(14.), colors.text_contrast))
        .child(tr("Save & enable"))
}

pub fn badge(label: SharedString, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded(radius::SM)
        .border_1()
        .border_color(colors.border_base)
        .text_size(TEXT_SMALL)
        .font_weight(MEDIUM)
        .text_color(colors.text_muted)
        .child(label)
}

pub fn state_badge(enabled: bool, window: &Window) -> Div {
    badge(if enabled { tr("Enabled") } else { tr("Draft") }, window)
}

pub fn card(window: &Window) -> Div {
    raise(div(), window)
        .w_full()
        .bg(theme(window).card)
        .rounded(radius::LG)
        .overflow_hidden()
}

/// The top of a card, with what can be done to all of it.
pub fn card_header(
    title: Div,
    description: SharedString,
    actions: Vec<AnyElement>,
    window: &Window,
) -> Div {
    let colors = theme(window);
    div()
        .px_5()
        .py_4()
        .flex()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap_3()
        .border_b_1()
        .border_color(colors.border_muted)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    title
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(14.))
                        .font_weight(MEDIUM),
                )
                .child(quiet(description, window)),
        )
        .when(!actions.is_empty(), |view| {
            view.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(actions),
            )
        })
}

/// One of the steps, from top to bottom.
pub fn step_card(
    number: SharedString,
    is_trigger: bool,
    title: Div,
    content: Vec<AnyElement>,
    window: &Window,
) -> Div {
    let colors = theme(window);
    let (surface, text) = if is_trigger {
        (colors.bg_contrast, colors.text_contrast)
    } else {
        (colors.layer_2, colors.text_base)
    };
    div()
        .w_full()
        .p_4()
        .flex()
        .items_start()
        .gap_3()
        .rounded(px(12.))
        .border_1()
        .border_color(colors.border_muted)
        .bg(colors.card)
        .child(
            div()
                .mt(px(2.))
                .size_7()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(surface)
                .text_color(text)
                .text_size(TEXT_XS)
                .font_weight(MEDIUM)
                .child(number),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    title
                        .min_h_6()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .text_size(px(14.))
                        .font_weight(MEDIUM),
                )
                .children(content),
        )
}

pub fn then(window: &Window) -> Div {
    div().h_6().pl_6().flex().items_center().child(icon(
        "ArrowDown02Icon",
        px(13.),
        theme(window).text_muted,
    ))
}

pub fn quiet(text: SharedString, window: &Window) -> Div {
    div()
        .text_size(TEXT_XS)
        .line_height(px(18.))
        .text_color(theme(window).text_muted)
        .child(text)
}

/// Why something does not work as it is.
pub fn trouble(text: SharedString, window: &Window) -> Div {
    quiet(text, window).text_color(theme(window).danger)
}

pub fn heading(text: SharedString) -> Div {
    div().text_size(TEXT_XS).font_weight(MEDIUM).child(text)
}

pub fn last_run(run: &AutomationRunRecord, window: &Window) -> Div {
    let failed = run.status == AutomationRunStatus::Error;
    let text = if failed {
        tr("Last run failed {relative}: {0}")
    } else {
        tr("Last run {relative}: {0}")
    };
    let when = chrono::DateTime::parse_from_rfc3339(&run.at)
        .map(|at| ago(at.to_utc()))
        .unwrap_or_default();
    let text = fill(fill(text, "relative", &when), "0", &run.detail);
    let view = if failed {
        trouble(text, window)
    } else {
        quiet(text, window)
    };
    view.mt_3().debug_selector(|| "last-run".into())
}

/// The folder of the computer that files go to.
pub fn directory_row(
    id: SharedString,
    directory: &str,
    choose: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    window: &Window,
) -> Div {
    let shown = if directory.is_empty() {
        tr("No folder selected yet.")
    } else {
        directory.to_owned().into()
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .max_w_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(tr("Export folder")))
                .child(quiet(shown, window).truncate()),
        )
        .child(
            button(id, tr("Choose folder"), "FolderOpenIcon", window)
                .flex_shrink_0()
                .on_click(choose),
        )
}

/// Asks for a folder of the computer.
pub fn choose_directory<V: 'static>(
    cx: &mut Context<V>,
    chosen: impl FnOnce(&mut V, String, &mut Context<V>) + 'static,
) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("Choose export folder")),
    });
    cx.spawn(async move |this, cx| {
        let folder = match picked.await {
            Ok(Ok(folders)) => folders.and_then(|it| it.into_iter().next()),
            Ok(Err(error)) => {
                tracing::error!(%error, "could not ask for a folder");
                None
            }
            Err(_) => None,
        };
        if let Some(folder) = folder {
            let folder = folder.to_string_lossy().into_owned();
            let _ = this.update(cx, |this, cx| chosen(this, folder, cx));
        }
    })
    .detach();
}

type Change = Rc<dyn Fn(MarkdownExportOptions, &mut App)>;

fn option_row(
    id: SharedString,
    label: SharedString,
    aside: Option<Div>,
    on: bool,
    change: impl Fn(bool, &mut App) + 'static,
    window: &Window,
) -> Stateful<Div> {
    div()
        .debug_selector(|| id.to_string())
        .id(id.clone())
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(TEXT_XS)
        .cursor_pointer()
        .on_click(move |_, _, cx| change(!on, cx))
        .child(checkbox(
            SharedString::from(format!("{id}-box")),
            label.clone(),
            on,
            window,
        ))
        .child(div().min_w_0().child(label))
        .children(aside)
}

/// What goes in the files and how they are called. The name is typed in
/// `filename`, which who draws this reads.
pub fn export_options(
    id: &str,
    options: &MarkdownExportOptions,
    filename: Entity<TextInput>,
    separate_notes: bool,
    change: Change,
    window: &Window,
) -> Div {
    let colors = theme(window);
    let row = |name: &str,
               label: SharedString,
               aside: Option<Div>,
               pick: fn(&mut MarkdownExportOptions) -> &mut bool| {
        let (mut next, change) = (options.clone(), change.clone());
        let on = *pick(&mut next);
        let change = move |on: bool, cx: &mut App| {
            let mut next = next.clone();
            *pick(&mut next) = on;
            change(next, cx);
        };
        let id = format!("{id}-{name}").into();
        option_row(id, label, aside, on, change, window)
    };
    let variable = |name: &'static str, meaning: SharedString| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(mono(name))
            .child(meaning)
    };
    div()
        .mt_4()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading(tr("Include")))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_2()
                        .child(row("memo", tr("Memo"), None, |it| &mut it.include_memo))
                        .child(row("summary", tr("Summary"), None, |it| {
                            &mut it.include_summary
                        }))
                        .child(row("transcript", tr("Transcript"), None, |it| {
                            &mut it.include_transcript
                        }))
                        .child(row("actions", tr("Collect action items"), None, |it| {
                            &mut it.include_action_items
                        })),
                )
                .when(!exports_something(options), |view| {
                    let text = tr("Choose at least one section to export.");
                    view.child(trouble(text, window))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading(tr("Filename")))
                .child(field(filename, None, window))
                .child(quiet(
                    tr("Leave blank to use the meeting date and title."),
                    window,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_1()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(variable("{title}", tr("Session title")))
                        .child(variable("{date}", tr("Date"))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(row(
                    "suffix",
                    tr("Include meeting ID"),
                    Some(mono("[a1b2c3d4]").text_color(colors.text_muted)),
                    |it| &mut it.include_id_suffix,
                ))
                .when(separate_notes, |view| {
                    view.child(row(
                        "separate",
                        tr("Save notes in a separate file"),
                        None,
                        |it| &mut it.separate_notes_file,
                    ))
                    .child(quiet(
                        tr("The memo, summary and action items go to a .notes.md file next to the transcript."),
                        window,
                    ))
                })
                .child(row(
                    "header",
                    tr("Start with a YAML header (title, date, people, tags, tasks and decisions)"),
                    None,
                    |it| &mut it.include_frontmatter,
                )),
        )
}

pub fn filename_input<V: 'static>(text: &str, cx: &mut Context<V>) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new("{date} {title}.md", cx)
            .inline()
            .text_size(TEXT)
            .label(tr("Filename"));
        input.set_text(text.to_owned(), cx);
        input
    })
}
