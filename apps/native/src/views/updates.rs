//! What the window says of a new version: the card of the sidebar and the rows
//! of the settings.

use gpui::{AnyElement, App, Entity, SharedString, Window, div, prelude::*, px, relative};

use super::settings::Form;
use crate::{
    i18n::{fill, tr},
    preferences::preferences,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, danger_button, icon_button, raise, text_button},
        theme::{radius, theme},
    },
    updates::{Previous, Status, Updates, updates},
};

fn title(updates: &Updates) -> Option<SharedString> {
    let version = updates.version()?;
    if let Some(seconds) = updates.countdown() {
        let text = tr("Restarting to update in {seconds} s");
        return Some(fill(text, "seconds", &seconds.to_string()));
    }
    let text = match updates.status() {
        Status::None => return None,
        Status::Available => tr("Librelog {0} is available"),
        Status::Downloading(_) => return Some(fill(tr("Downloading {0}"), "0", version)),
        Status::Ready => tr("Librelog {0} is ready to install"),
        Status::Failed(why) => return Some(why.clone()),
    };
    Some(fill(text, "0", version))
}

fn bar(done: Option<f32>, window: &Window) -> AnyElement {
    let colors = theme(window);
    div()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(colors.layer_2)
        .child(
            div()
                .h_full()
                .w(relative(done.unwrap_or_default().clamp(0., 1.)))
                .bg(colors.text_base),
        )
        .into_any_element()
}

/// What can be done about the version that is out.
fn button(entity: &Entity<Updates>, window: &Window, cx: &App) -> Option<AnyElement> {
    let updates = entity.read(cx);
    let entity = entity.clone();
    let act = |label, act: fn(&mut Updates, &mut gpui::Context<Updates>)| {
        text_button("update-act", label, window)
            .debug_selector(|| "update-act".into())
            .on_click(move |_, _, cx| entity.update(cx, act))
            .into_any_element()
    };
    if updates.countdown().is_some() {
        return Some(act(tr("Not now"), Updates::not_now));
    }
    match updates.status() {
        Status::None | Status::Downloading(_) => None,
        Status::Available if !updates.replaces_itself() => {
            Some(act(tr("Open the release page"), Updates::download))
        }
        Status::Available => Some(act(tr("Download"), Updates::download)),
        Status::Ready => Some(act(tr("Restart now"), Updates::restart)),
        Status::Failed(_) => Some(act(tr("Try again"), Updates::download)),
    }
}

/// Nothing while there is no news.
pub fn card(window: &Window, cx: &App) -> Option<AnyElement> {
    let entity = updates(cx)?;
    let updates = entity.read(cx);
    if !updates.is_shown() {
        return None;
    }
    let colors = theme(window);
    let title = title(updates)?;
    let failed = matches!(updates.status(), Status::Failed(_));
    let progress = match updates.status() {
        Status::Downloading(done) => Some(bar(*done, window)),
        _ => None,
    };
    let button = button(&entity, window, cx);
    let hide = entity.clone();
    Some(
        raise(div(), window)
            .debug_selector(|| "update-card".into())
            .mt_1()
            .p_2()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .items_start()
            .gap_2()
            .rounded(radius::MD)
            .bg(colors.surface_raised_base)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_1()
                    .child(
                        div()
                            .id("update-title")
                            .a11y_status(title.clone(), failed)
                            .min_w_0()
                            .flex_1()
                            .when(failed, |view| view.text_color(colors.danger))
                            .child(title),
                    )
                    .child(
                        icon_button("update-hide", tr("Close"), "XIcon", window)
                            .on_click(move |_, _, cx| hide.update(cx, |it, cx| it.hide(cx))),
                    ),
            )
            .children(progress)
            .children(button)
            .into_any_element(),
    )
}

/// The rows of the settings that are there now.
pub fn rows_shown(cx: &App) -> &'static [&'static str] {
    let Some(updates) = updates(cx) else {
        return &[];
    };
    let automatic = preferences(cx)
        .read(cx)
        .settings()
        .is_on("automatic_updates");
    if updates.read(cx).replaces_itself() && automatic {
        &["updates", "auto-update", "restart-to-update"]
    } else {
        &["updates", "auto-update"]
    }
}

/// The rows of the settings, unless an administrator turned updates off.
pub fn rows(form: &mut Form) -> Vec<AnyElement> {
    let Some(entity) = updates(form.cx) else {
        return Vec::new();
    };
    if !form.view.kept.updates_watched {
        form.view.kept.updates_watched = true;
        form.cx.observe(&entity, |_, _, cx| cx.notify()).detach();
    }
    let replaces_itself = entity.read(form.cx).replaces_itself();
    let mut rows = vec![look(&entity, form)];
    rows.push(form.toggle(
        "auto-update",
        "automatic_updates",
        Some(if replaces_itself {
            tr("Stay current with updates installed the next time Librelog opens.")
        } else {
            tr("Librelog looks for new versions and tells you. This copy came from a package, so you install each one yourself.")
        }),
    ));
    if replaces_itself && form.settings.is_on("automatic_updates") {
        rows.push(form.toggle(
            "restart-to-update",
            "restart_to_update",
            Some(tr("When an update is ready, Librelog restarts to install it after a 30-second countdown you can stop. It waits for recordings and dictations to finish.")),
        ));
    }
    rows
}

fn look(entity: &Entity<Updates>, form: &mut Form) -> AnyElement {
    let updates = entity.read(form.cx);
    let checking = updates.is_checking();
    let said = title(updates).unwrap_or_else(|| {
        fill(
            tr("Librelog {version}"),
            "version",
            crate::identity::VERSION,
        )
    });
    let act = button(entity, form.window, form.cx);
    let label = if checking {
        tr("Checking…")
    } else {
        tr("Check for Updates")
    };
    let entity = entity.clone();
    let check = text_button("check-for-updates", label, form.window)
        .debug_selector(|| "check-for-updates".into())
        .when(checking, |view| view.opacity(0.5))
        .when(!checking, |view| {
            view.on_click(move |_, _, cx| entity.update(cx, |it, cx| it.check_and_say(cx)))
        });
    let buttons = div().flex().gap_2().children(act).child(check);
    form.named_row("updates", tr("Updates"), Some(said), buttons)
}

/// Going back to the version that this one took the place of.
pub fn go_back(form: &mut Form) -> Option<AnyElement> {
    let entity = updates(form.cx)?;
    let updates = entity.read(form.cx);
    let Previous {
        version,
        opens_the_notes,
    } = updates.previous()?.clone();
    let (going, failed) = (updates.is_going_back(), updates.back_failed().cloned());
    let asking = form.view.kept.asking_to_go_back;
    let named = |text| fill(text, "version", &version);
    let about = if !opens_the_notes {
        named(tr(
            "Librelog {version} can't open your notes since this version changed how they're stored, so it can't go back.",
        ))
    } else if asking {
        named(tr(
            "Librelog downloads {version} from its release, checks its signature, replaces this version and restarts. Your notes stay as they are. Turn off automatic updates in General if you don't want this version installed again.",
        ))
    } else {
        named(tr(
            "If this version gives you trouble, reinstall {version}, the one it replaced.",
        ))
    };
    let ask = form.cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
        this.kept.asking_to_go_back = !asking;
        cx.notify();
    });
    let buttons = if asking {
        let label = if going {
            named(tr("Downloading {version}…"))
        } else {
            tr("Go back and restart")
        };
        div()
            .child(
                danger_button("go-back-now", label, form.window)
                    .when(going, |view| view.opacity(0.5))
                    .when(!going, |view| {
                        view.on_click(move |_, _, cx| entity.update(cx, |it, cx| it.go_back(cx)))
                    }),
            )
            .children(
                (!going).then(|| {
                    text_button("go-back-cancel", tr("Cancel"), form.window).on_click(ask)
                }),
            )
    } else {
        div().child(
            text_button("go-back", named(tr("Go back to {version}")), form.window)
                .debug_selector(|| "go-back".into())
                .when(!opens_the_notes, |view| view.opacity(0.5))
                .when(opens_the_notes, |view| view.on_click(ask)),
        )
    };
    let colors = theme(form.window);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(buttons.flex().flex_wrap().gap_2())
            .child(form.note(about))
            .children(failed.map(|why| {
                div()
                    .id("go-back-failed")
                    .a11y_status(why.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(why)
            }))
            .into_any_element(),
    )
}
