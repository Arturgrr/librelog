use std::cell::RefCell;
use std::time::Instant;

use cidre::{arc, ax, cf};

use super::super::platform::running_apps_for_bundle;
use super::super::{ax_attr_value, ax_element_array, string_attr};
use super::{CallApp, CallNode, TileCache};

const MAX_NODES: usize = 12_000;
const MAX_DEPTH: usize = 60;
const MAX_TILE_NODES: usize = 400;

type Element = arc::R<ax::UiElement>;

thread_local! {
    // Accessibility elements stay on the one thread that reads them.
    static TILES: RefCell<TileCache<Element>> = const { RefCell::new(TileCache(None)) };
}

pub(super) fn tiles(app_id: &str, call: CallApp) -> Vec<CallNode> {
    TILES.with_borrow_mut(|cache| {
        cache.look(
            app_id,
            call,
            |deadline| find(app_id, call, deadline),
            |tile, deadline| read(tile, call, 0, &mut 0, deadline),
        )
    })
}

fn find(app_id: &str, call: CallApp, deadline: Instant) -> Vec<Element> {
    let mut found = Vec::new();
    let mut visited = 0;
    for (_, pid) in running_apps_for_bundle(app_id) {
        let mut app = ax::UiElement::with_app_pid(pid);
        let _ = app.set_messaging_timeout_secs(0.4);
        let Some(windows) = ax_element_array(&app, ax::attr::windows()) else {
            continue;
        };
        for window in windows.iter() {
            // A window with tiles is the call; others are left alone.
            walk(window, call, 0, &mut visited, deadline, &mut found);
            if !found.is_empty() {
                return found;
            }
        }
    }
    found
}

fn walk(
    element: &ax::UiElement,
    call: CallApp,
    depth: usize,
    visited: &mut usize,
    deadline: Instant,
    found: &mut Vec<Element>,
) {
    if depth > MAX_DEPTH || *visited >= MAX_NODES || Instant::now() >= deadline {
        return;
    }
    *visited += 1;
    if call.is_tile(&identity(element, call)) {
        found.push(element.retained());
        return;
    }
    let Some(children) = ax_element_array(element, ax::attr::children()) else {
        return;
    };
    for child in children.iter() {
        walk(child, call, depth + 1, visited, deadline, found);
    }
}

fn read(
    element: &ax::UiElement,
    call: CallApp,
    depth: usize,
    visited: &mut usize,
    deadline: Instant,
) -> Option<CallNode> {
    if Instant::now() >= deadline {
        return None;
    }
    // An element that is gone no longer has a role.
    let role = string_attr(element, ax::attr::role())?;
    *visited += 1;
    let mut node = identity(element, call);
    if node.label.is_none() {
        node.label = label(element);
    }
    if role == "AXStaticText" {
        node.text = string_attr(element, ax::attr::value());
    }
    if depth < MAX_DEPTH
        && let Some(children) = ax_element_array(element, ax::attr::children())
    {
        for child in children.iter() {
            if *visited >= MAX_TILE_NODES {
                break;
            }
            node.children
                .extend(read(child, call, depth + 1, visited, deadline));
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
    Some(node)
}

/// What tells a tile from anything else, and no more: each attribute is a
/// round trip to the app.
fn identity(element: &ax::UiElement, call: CallApp) -> CallNode {
    if call == CallApp::Zoom {
        return CallNode {
            label: label(element),
            ..Default::default()
        };
    }
    CallNode {
        dom_id: dom_attr(element, "AXDOMIdentifier")
            .and_then(|value| value.try_as_string().map(|id| id.to_string()))
            .filter(|id| !id.is_empty()),
        classes: classes(element),
        ..Default::default()
    }
}

fn label(element: &ax::UiElement) -> Option<String> {
    string_attr(element, ax::attr::title())
        .filter(|title| !title.trim().is_empty())
        .or_else(|| string_attr(element, ax::attr::desc()))
}

fn dom_attr(element: &ax::UiElement, name: &str) -> Option<arc::R<cf::Type>> {
    let name = cf::String::from_str(name);
    // `ax::Attr` is a CFString by another type.
    let attr = unsafe { &*std::ptr::from_ref::<cf::String>(&name).cast::<ax::Attr>() };
    ax_attr_value(element, attr).ok()
}

fn classes(element: &ax::UiElement) -> Vec<String> {
    let Some(value) = dom_attr(element, "AXDOMClassList") else {
        return Vec::new();
    };
    if value.get_type_id() != cf::Array::type_id() {
        return Vec::new();
    }
    let list =
        unsafe { std::mem::transmute::<arc::R<cf::Type>, arc::R<cf::ArrayOf<cf::Type>>>(value) };
    list.iter()
        .filter_map(|class| class.try_as_string().map(|class| class.to_string()))
        .collect()
}
