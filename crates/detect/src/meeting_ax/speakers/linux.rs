use std::sync::Mutex;
use std::time::Instant;

use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::text::TextProxy;
use atspi::{AccessibilityConnection, Role};

use super::super::linux::{
    application_windows, block_on_atspi, find_application_for_pid, proxy_from_ref,
};
use super::super::platform::running_apps_for_bundle;
use super::{CallApp, CallNode, TileCache};

const MAX_NODES: usize = 8_000;
const MAX_DEPTH: usize = 60;
const MAX_TILE_NODES: usize = 200;

/// Where a tile lives: the application's bus name and the object's path.
type Address = (String, String);

static TILES: Mutex<TileCache<Address>> = Mutex::new(TileCache(None));

pub(super) fn tiles(app_id: &str, call: CallApp) -> Vec<CallNode> {
    let mut cache = TILES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let app = app_id.to_owned();
    cache.look(
        app_id,
        call,
        move |deadline| {
            block_on_atspi(async move {
                let connection = AccessibilityConnection::new().await.ok()?;
                Some(find(&connection, &app, call, deadline).await)
            })
            .unwrap_or_default()
        },
        move |tile, deadline| {
            let (bus_name, path) = tile.clone();
            block_on_atspi(async move {
                let connection = AccessibilityConnection::new().await.ok()?;
                let proxy = AccessibleProxy::builder(connection.connection())
                    .destination(bus_name)
                    .ok()?
                    .path(path)
                    .ok()?
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build()
                    .await
                    .ok()?;
                read(&connection, &proxy, 0, &mut 0, deadline).await
            })
        },
    )
}

async fn find(
    connection: &AccessibilityConnection,
    app_id: &str,
    call: CallApp,
    deadline: Instant,
) -> Vec<Address> {
    let mut found = Vec::new();
    let mut visited = 0;
    for (app, pid) in running_apps_for_bundle(app_id) {
        let Some(root) = find_application_for_pid(connection, pid, &app.name).await else {
            continue;
        };
        for window in application_windows(connection, &root).await {
            walk(
                connection,
                &window,
                call,
                0,
                &mut visited,
                deadline,
                &mut found,
            )
            .await;
            if !found.is_empty() {
                return found;
            }
        }
    }
    found
}

async fn walk(
    connection: &AccessibilityConnection,
    accessible: &AccessibleProxy<'_>,
    call: CallApp,
    depth: usize,
    visited: &mut usize,
    deadline: Instant,
    found: &mut Vec<Address>,
) {
    if depth > MAX_DEPTH || *visited >= MAX_NODES || Instant::now() >= deadline {
        return;
    }
    *visited += 1;
    let mut node = identity(accessible).await;
    if call == CallApp::Zoom {
        node.label = accessible.name().await.ok();
    }
    if call.is_tile(&node) {
        found.push((
            accessible.inner().destination().as_str().to_owned(),
            accessible.inner().path().as_str().to_owned(),
        ));
        return;
    }
    let Ok(children) = accessible.get_children().await else {
        return;
    };
    for child in children {
        if let Some(child) = proxy_from_ref(connection, child).await {
            Box::pin(walk(
                connection,
                &child,
                call,
                depth + 1,
                visited,
                deadline,
                found,
            ))
            .await;
        }
    }
}

async fn read(
    connection: &AccessibilityConnection,
    accessible: &AccessibleProxy<'_>,
    depth: usize,
    visited: &mut usize,
    deadline: Instant,
) -> Option<CallNode> {
    if Instant::now() >= deadline {
        return None;
    }
    let role = accessible.get_role().await.ok()?;
    *visited += 1;
    let mut node = identity(accessible).await;
    node.label = accessible
        .name()
        .await
        .ok()
        .filter(|name| !name.trim().is_empty());
    if matches!(role, Role::Static | Role::Label | Role::Text) {
        node.text = node.label.clone();
    }
    // Firefox puts a tile's text on its container instead of a text child.
    if node.text.is_none() {
        node.text = own_text(accessible).await;
    }
    if depth < MAX_DEPTH
        && let Ok(children) = accessible.get_children().await
    {
        for child in children {
            if *visited >= MAX_TILE_NODES {
                break;
            }
            if let Some(child) = proxy_from_ref(connection, child).await {
                node.children
                    .extend(Box::pin(read(connection, &child, depth + 1, visited, deadline)).await);
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
    Some(node)
}

async fn identity(accessible: &AccessibleProxy<'_>) -> CallNode {
    let attributes = accessible.get_attributes().await.unwrap_or_default();
    CallNode {
        dom_id: attributes.get("id").cloned().filter(|id| !id.is_empty()),
        classes: attributes
            .get("class")
            .map(|classes| classes.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
        ..Default::default()
    }
}

async fn own_text(accessible: &AccessibleProxy<'_>) -> Option<String> {
    let text = TextProxy::builder(accessible.inner().connection())
        .destination(accessible.inner().destination().to_owned())
        .ok()?
        .path(accessible.inner().path().to_owned())
        .ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?
        .get_text(0, -1)
        .await
        .ok()?;
    // Embedded children show as this character; they are read on their own.
    let text = text.replace('\u{fffc}', " ");
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}
