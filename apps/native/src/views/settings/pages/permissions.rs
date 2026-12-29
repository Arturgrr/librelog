//! What the system lets the app do, and the way to allow the rest.

use anlg_annotate_runtime::ScreenAccess;
use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use super::super::form::Form;
use crate::{
    i18n::{fill, tr},
    permissions::{
        Known, Permission, PermissionStatus, asks_for_screen, is_added_by_hand, permissions,
    },
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, small_label},
        theme::{MEDIUM, radius, theme},
    },
};

const MAC: bool = cfg!(target_os = "macos");

struct Row {
    id: &'static str,
    title: SharedString,
    text: SharedString,
    known: Known,
    /// The arrow shows the settings of the system instead of asking.
    opens: bool,
    act: fn(&mut App),
}

pub fn rows(form: &mut Form) -> Vec<AnyElement> {
    let permissions = permissions(form.cx);
    if form.view.kept.permissions.is_none() {
        let mut needed = vec![Permission::Microphone, Permission::SystemAudio];
        if MAC {
            needed.push(Permission::Accessibility);
        }
        let shown = permissions.update(form.cx, |it, cx| it.show(&needed, asks_for_screen(), cx));
        form.view.kept.permissions = Some(shown);
        form.cx
            .observe(&permissions, |_, _, cx| cx.notify())
            .detach();
    }
    let known = |permission| permissions.read(form.cx).get(permission);
    let microphone = Row {
        id: "microphone",
        title: tr("Microphone"),
        text: tr("Record your voice in meetings and calls."),
        opens: opens(Permission::Microphone, &known(Permission::Microphone)),
        known: known(Permission::Microphone),
        act: |cx| act(Permission::Microphone, cx),
    };
    let system_audio = Row {
        id: "system-audio",
        title: tr("System audio"),
        text: tr("Record other participants in meetings."),
        opens: opens(Permission::SystemAudio, &known(Permission::SystemAudio)),
        known: known(Permission::SystemAudio),
        act: |cx| act(Permission::SystemAudio, cx),
    };
    let accessibility = MAC.then(|| Row {
        id: "accessibility",
        title: tr("Accessibility"),
        text: tr("Read meeting controls and visible chat."),
        opens: true,
        known: known(Permission::Accessibility),
        act: |cx| act(Permission::Accessibility, cx),
    });
    let screen = asks_for_screen().then(|| screen(permissions.read(form.cx).screen()));
    let audio = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(small_label(tr("Audio"), form.window))
        .child(row(microphone, form))
        .child(row(system_audio, form))
        .into_any_element();
    let mut rows = vec![audio];
    rows.extend(accessibility.map(|it| row(it, form)));
    rows.extend(screen.map(|it| row(it, form)));
    rows
}

fn opens(permission: Permission, known: &Known) -> bool {
    let answered = known.is_given() || known.status == Some(PermissionStatus::Denied);
    is_added_by_hand(permission) || (MAC && answered)
}

fn act(permission: Permission, cx: &mut App) {
    permissions(cx).update(cx, |it, cx| {
        if MAC && it.get(permission).is_given() {
            it.open(permission, cx);
        } else {
            it.act(permission, cx);
        }
    });
}

fn screen(access: Option<ScreenAccess>) -> Row {
    let status = match access {
        Some(ScreenAccess::Granted) => PermissionStatus::Authorized,
        Some(ScreenAccess::NotDetermined) => PermissionStatus::NeverRequested,
        _ => PermissionStatus::Denied,
    };
    Row {
        id: "screen",
        title: tr("Screen Recording"),
        text: if access == Some(ScreenAccess::NeedsRestart) {
            tr("Allowed. Quit and reopen Librelog to use it.")
        } else {
            tr("Capture your screen, draw on it and keep screen memory.")
        },
        opens: access != Some(ScreenAccess::NotDetermined),
        known: Known {
            status: Some(status),
            asking: access.is_none(),
            problem: None,
        },
        act: |cx| permissions(cx).update(cx, |it, cx| it.act_on_screen(cx)),
    }
}

fn row(row: Row, form: &Form) -> AnyElement {
    let colors = theme(form.window);
    let is_given = row.known.is_given();
    let lower = row.title.to_lowercase();
    let label = if row.opens {
        fill(tr("Open {0} settings"), "0", &lower)
    } else if !MAC && row.known.status == Some(PermissionStatus::Denied) {
        fill(tr("Try again: {title}"), "title", &row.title)
    } else {
        fill(tr("Request {0} permission"), "0", &lower)
    };
    // Outside macOS there is nothing more to do once it works.
    let enabled = !row.known.asking && (MAC || !is_given);
    let act = row.act;
    let button = div()
        .id(SharedString::from(format!("permission-{}", row.id)))
        .debug_selector(|| format!("permission-{}", row.id))
        .a11y_button(label)
        .size_8()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::MD)
        .when(!is_given, |view| view.bg(colors.bg_contrast))
        .child(if is_given {
            icon("CheckIcon", px(16.), colors.text_base)
        } else {
            icon("ArrowRight01Icon", px(16.), colors.text_contrast)
        })
        .when(!enabled && !is_given, |view| view.opacity(0.5))
        .when(enabled, |view| {
            view.cursor_pointer().on_click(move |_, _, cx| act(cx))
        });
    let problem = row.known.problem.filter(|_| !is_given).map(|text| {
        div()
            .id(SharedString::from(format!("{}-problem", row.id)))
            .a11y_status(text.clone(), true)
            .mt_1()
            .text_color(colors.danger)
            .child(text)
    });
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .child(
                    div()
                        .mb_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .when(!is_given, |view| {
                            view.child(icon("AlertCircleIcon", px(16.), colors.text_base))
                        })
                        .child(row.title),
                )
                .child(div().text_color(colors.text_muted).child(row.text))
                .children(problem),
        )
        .child(button)
        .into_any_element()
}
