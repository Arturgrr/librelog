//! The big buttons that ask for a permission, in the setup.

use anlg_annotate_runtime::ScreenAccess;
use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};

use crate::{
    i18n::{fill, tr},
    permissions::{Known, Permission, PermissionStatus, is_added_by_hand, permissions},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, raise},
        theme::{MEDIUM, radius, theme},
    },
};

struct Block {
    id: &'static str,
    /// What it says once it is given, and before.
    given: SharedString,
    asks: SharedString,
    name: SharedString,
    icon: &'static str,
    known: Known,
    /// Clicking shows the settings of the system.
    opens_settings: bool,
}

fn block(block: Block, window: &Window, act: impl Fn(&mut App) + 'static) -> AnyElement {
    let colors = theme(window);
    let is_given = block.known.is_given();
    let lower = block.name.to_lowercase();
    let label = if is_given {
        block.given.clone()
    } else if block.opens_settings {
        fill(tr("Open {0} settings"), "0", &lower)
    } else {
        fill(tr("Enable {0}"), "0", &lower)
    };
    let ink = if is_given {
        colors.text_base
    } else {
        colors.text_contrast
    };
    let button = div()
        .id(block.id)
        .debug_selector(|| block.id.into())
        .a11y_button(label)
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py(px(10.))
        .rounded(radius::LG)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .text_color(ink)
        .map(|view| {
            if is_given {
                raise(view, window).bg(colors.card)
            } else {
                view.bg(colors.bg_contrast)
            }
        })
        .child(
            div()
                .size_6()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::MD)
                .when(!is_given, |view| view.bg(ink.opacity(0.1)))
                .child(icon(
                    if is_given { "CheckIcon" } else { block.icon },
                    px(14.),
                    ink,
                )),
        )
        .child(div().flex_1().min_w_0().truncate().child(if is_given {
            block.given
        } else {
            block.asks
        }))
        .when(!is_given, |view| {
            view.child(icon("ArrowRight01Icon", px(16.), ink.opacity(0.7)))
        })
        .when(block.known.asking, |view| view.opacity(0.5))
        .when(!is_given && !block.known.asking, |view| {
            view.cursor_pointer()
                .hover(|view| view.opacity(0.9))
                .on_click(move |_, _, cx| act(cx))
        });
    let problem = block.known.problem.filter(|_| !is_given).map(|text| {
        div()
            .id(SharedString::from(format!("{}-problem", block.id)))
            .a11y_status(text.clone(), true)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(colors.danger)
            .child(text)
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(button)
        .children(problem)
        .into_any_element()
}

fn of(permission: Permission, words: Block, window: &Window, cx: &mut App) -> AnyElement {
    let known = permissions(cx).read(cx).get(permission);
    let denied = known.status == Some(PermissionStatus::Denied);
    let opens_settings = is_added_by_hand(permission) || (cfg!(target_os = "macos") && denied);
    let words = Block {
        known,
        opens_settings,
        ..words
    };
    block(words, window, move |cx| {
        permissions(cx).update(cx, |it, cx| it.act(permission, cx));
    })
}

fn words(
    id: &'static str,
    given: SharedString,
    asks: SharedString,
    name: SharedString,
    icon: &'static str,
) -> Block {
    Block {
        id,
        given,
        asks,
        name,
        icon,
        known: Known::default(),
        opens_settings: false,
    }
}

pub fn microphone(asks: SharedString, window: &Window, cx: &mut App) -> AnyElement {
    let given = tr("Librelog can hear your voice");
    let words = words(
        "allow-microphone",
        given,
        asks,
        tr("Microphone"),
        "Mic01Icon",
    );
    of(Permission::Microphone, words, window, cx)
}

pub fn system_audio(window: &Window, cx: &mut App) -> AnyElement {
    let words = words(
        "allow-system-audio",
        tr("Librelog can hear others"),
        tr("Help Librelog listen to others"),
        tr("System audio"),
        "VolumeHighIcon",
    );
    of(Permission::SystemAudio, words, window, cx)
}

pub fn accessibility(
    given: SharedString,
    asks: SharedString,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let words = words(
        "allow-accessibility",
        given,
        asks,
        tr("Accessibility"),
        "Cursor01Icon",
    );
    of(Permission::Accessibility, words, window, cx)
}

/// What captures and Show need on macOS.
pub fn screen(window: &Window, cx: &mut App) -> AnyElement {
    let access = permissions(cx).read(cx).screen();
    let restart = access == Some(ScreenAccess::NeedsRestart);
    let given = restart || access == Some(ScreenAccess::Granted);
    let words = Block {
        known: Known {
            status: Some(if given {
                PermissionStatus::Authorized
            } else {
                PermissionStatus::Denied
            }),
            asking: access.is_none(),
            problem: None,
        },
        opens_settings: access != Some(ScreenAccess::NotDetermined),
        ..words(
            "allow-screen",
            tr("Librelog can see your screen"),
            tr("Let Librelog see your screen"),
            tr("Screen Recording"),
            "AppWindowIcon",
        )
    };
    let button = block(words, window, |cx| {
        permissions(cx).update(cx, |it, cx| it.act_on_screen(cx));
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(button)
        .when(restart, |view| {
            view.child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(theme(window).text_muted)
                    .child(tr("Allowed. Quit and reopen Librelog to use it.")),
            )
        })
        .into_any_element()
}
