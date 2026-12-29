use std::rc::Rc;

use anlg_db_app::{
    delete_webhook_endpoint, get_webhook_endpoint, list_webhook_endpoints,
    set_webhook_endpoint_active,
};
use anlg_local_api::{WebhookInfo, webhooks};
use gpui::{AnyElement, Context, SharedString, Stateful, div, prelude::*, px};

use super::{boxed, off, store};
use crate::{
    i18n::{fill, tr},
    library::Live,
    ui::{
        components::{TEXT_XS, button, icon_button, mono, text_button},
        theme::{radius, theme},
    },
    views::settings::{
        SettingsView,
        form::{FieldLook, Form},
    },
};

const ADDRESS: &str = "webhook-url";

fn list(form: &mut Form) -> Rc<Vec<WebhookInfo>> {
    let cx = &mut *form.cx;
    let live = form.view.kept.integrations.webhooks.get_or_insert_with(|| {
        let live = Live::new(
            &["webhook_endpoints"],
            |db| {
                Box::pin(async move {
                    let rows = list_webhook_endpoints(db.pool()).await?;
                    Ok(rows.into_iter().map(Into::into).collect())
                })
            },
            cx,
        );
        cx.observe(&live, |_, _, cx| cx.notify()).detach();
        live
    });
    live.read(cx).value()
}

fn add(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let url = view.typed_in(ADDRESS, cx);
    if url.is_empty() {
        return;
    }
    view.empty_field(ADDRESS, cx);
    store(
        cx,
        |db| async move { webhooks::create_endpoint(db.pool(), &url, &[]).await },
        |view, created, cx| match created {
            Ok(created) => view.kept.integrations.created = Some(created),
            Err(error) => view.failed(error, cx),
        },
    );
}

fn failed<T>(view: &mut SettingsView, done: Result<T, String>, cx: &mut Context<SettingsView>) {
    if let Err(error) = done {
        view.failed(error, cx);
    }
}

fn test(id: String, view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    view.kept.integrations.testing = true;
    store(
        cx,
        |db| async move {
            let endpoint = get_webhook_endpoint(db.pool(), &id).await;
            let endpoint = endpoint.map_err(|error| error.to_string())?;
            let endpoint = endpoint.ok_or("webhook not found")?;
            webhooks::send_test(db.pool(), &endpoint).await
        },
        |view, sent, cx| {
            view.kept.integrations.testing = false;
            match sent {
                Ok(sent) if sent.delivered => {
                    view.said(fill(tr("Test delivered ({0})"), "0", &sent.status), cx);
                }
                Ok(sent) => view.failed(fill(tr("Test failed ({0})"), "0", &sent.status), cx),
                Err(error) => view.failed(error, cx),
            }
        },
    );
    cx.notify();
}

pub fn section(form: &mut Form) -> AnyElement {
    let look = FieldLook::new(tr("Webhooks"), "https://example.com/webhooks/librelog");
    let address = form.entry(ADDRESS, "", look, add);
    let new = text_button("add-webhook", tr("Add webhook"), form.window)
        .flex_shrink_0()
        .on_click(form.cx.listener(|view, _, _, cx| add(view, cx)));
    let line = div()
        .flex()
        .gap_2()
        .child(address.max_w(px(448.)))
        .child(new);
    let secret = secret(form);
    let list = list(form);
    let rows: Vec<_> = list.iter().map(|webhook| row(form, webhook)).collect();
    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(line)
        .children(secret)
        .when(!rows.is_empty(), |view| {
            view.child(div().flex().flex_col().gap(px(6.)).children(rows))
        });
    let section = form.section(tr("Webhooks"), None, vec![body.into_any_element()]);
    form.found("webhooks", div().child(section))
}

/// The secret of the one that was just added.
fn secret(form: &mut Form) -> Option<AnyElement> {
    let secret = form.view.kept.integrations.created.as_ref()?.secret.clone();
    let colors = theme(form.window);
    let text = secret.clone();
    let copy = button("copy-webhook-secret", tr("Copy"), "CopyIcon", form.window)
        .debug_selector(|| "copy-webhook-secret".into())
        .on_click(form.cx.listener(move |view, _, _, cx| {
            view.copied(text.clone(), tr("Signing secret copied"), cx);
            view.kept.integrations.created = None;
            cx.notify();
        }));
    let view = boxed(form.window)
        .flex()
        .flex_col()
        .gap_2()
        .child(form.note(tr("Copy this signing secret now — it is only shown once.")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    mono(secret)
                        .min_w_0()
                        .truncate()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(radius::MD)
                        .bg(colors.bg_base)
                        .line_height(px(16.)),
                )
                .child(copy),
        );
    Some(view.into_any_element())
}

fn row(form: &mut Form, webhook: &WebhookInfo) -> AnyElement {
    let colors = theme(form.window);
    let active = webhook.active;
    let mut about = Vec::new();
    if !active {
        about.extend([tr("Paused"), tr("not receiving events")]);
    }
    about.push(if webhook.events.is_empty() {
        tr("All events")
    } else {
        webhook.events.join(", ").into()
    });
    if webhook.last_delivery_at.is_some() {
        let status = &webhook.last_delivery_status;
        about.push(fill(tr("Last delivery {0}"), "0", status));
    }
    let name = |what: &str| SharedString::from(format!("{what}-webhook-{}", webhook.id));
    let act = |view: Stateful<gpui::Div>,
               run: fn(String, &mut SettingsView, &mut Context<SettingsView>),
               cx: &mut Context<SettingsView>| {
        let id = webhook.id.clone();
        view.on_click(cx.listener(move |view, _, _, cx| run(id.clone(), view, cx)))
    };
    let label = if active { tr("Pause") } else { tr("Enable") };
    let turn = text_button(name("turn"), label, form.window);
    let turn = turn.on_click(form.cx.listener({
        let id = webhook.id.clone();
        move |_, _, _, cx| {
            let id = id.clone();
            store(
                cx,
                move |db| async move {
                    let turned = set_webhook_endpoint_active(db.pool(), &id, !active).await;
                    turned.map_err(|error| error.to_string())
                },
                failed,
            );
        }
    }));
    let testing = form.view.kept.integrations.testing;
    let try_it = off(text_button(name("test"), tr("Test"), form.window), testing);
    let try_it = if testing {
        try_it
    } else {
        act(try_it, test, form.cx)
    };
    let remove = icon_button(name("remove"), tr("Delete"), "TrashIcon", form.window);
    let remove = act(
        remove,
        |id, _, cx| {
            store(
                cx,
                |db| async move {
                    let gone = delete_webhook_endpoint(db.pool(), &id).await;
                    gone.map_err(|error| error.to_string())
                },
                failed,
            );
        },
        form.cx,
    );
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .when(!active, |view| {
                            view.text_color(colors.text_muted).line_through()
                        })
                        .child(SharedString::from(webhook.url.clone())),
                )
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .line_height(px(16.))
                        .text_color(colors.text_muted)
                        .child(about.join(" · ")),
                ),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(turn)
                .child(try_it)
                .child(remove),
        )
        .into_any_element()
}
