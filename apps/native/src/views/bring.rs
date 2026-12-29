//! Copying the library of the current app into the preview, for the settings
//! and the first setup.

use gpui::{AnyElement, App, Window, div, prelude::*, px};

use super::settings::{counts, deleted_here, failures, left_out, progress};
use crate::{
    backup::{Work, backups},
    bridge::{Brought, CurrentLibrary},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::theme,
    },
};

pub fn is_offered(cx: &App) -> bool {
    cx.try_global::<CurrentLibrary>()
        .is_some_and(|library| library.0.is_some())
}

/// The button, how far the copy is and how it ended. Nothing where there is no
/// library to copy.
pub fn offer(window: &Window, cx: &mut App) -> Option<AnyElement> {
    let current = cx.try_global::<CurrentLibrary>()?.0.clone()?;
    let backups = backups(cx);
    let state = backups.read(cx);
    if let Some(running) = &state.running
        && running.work == Work::Bringing
    {
        let label = if running.finishing {
            tr("Finishing…")
        } else {
            tr("Copying your library…")
        };
        return Some(progress(label, running, &backups, window));
    }
    let busy = state.running.is_some();
    let colors = theme(window);
    let ended = state.brought.clone().map(|brought| match brought {
        Ok(brought) => done(&brought, window),
        Err(why) => div()
            .id("bring-failed")
            .a11y_status(why.clone(), true)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(colors.danger)
            .child(why)
            .into_any_element(),
    });
    let button = text_button("bring-now", tr("Copy my library"), window)
        .debug_selector(|| "bring-now".into())
        .when(busy, |view| view.opacity(0.5))
        .when(!busy, |view| {
            view.on_click(move |_, _, cx| {
                backups.update(cx, |it, cx| it.bring(current.clone(), cx));
            })
        });
    Some(
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(button)
            .children(ended)
            .into_any_element(),
    )
}

fn done(brought: &Brought, window: &Window) -> AnyElement {
    let restored = &brought.restored;
    let title = if restored.added.is_empty() {
        tr("Everything from your library is already here.")
    } else {
        tr("This was added:")
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).text_muted)
        .child(
            div()
                .id("bring-done")
                .debug_selector(|| "bring-done".into())
                .a11y_status(title.clone(), false)
                .child(title),
        )
        .child(counts(&restored.added, window))
        .children(deleted_here(restored.deleted_here, window))
        .children(left_out(&tr("Not copied:"), &brought.left_out))
        .children(failures(restored, window))
        .into_any_element()
}
