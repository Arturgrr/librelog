use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Interface};

use super::super::platform::running_apps_for_bundle;
use super::super::windows::{ComGuard, visible_windows};
use super::{CallApp, CallNode, meet, slack};

const MAX_DEPTH: usize = 40;
const MAX_TILE_NODES: usize = 400;
const PROVIDER_TIMEOUT_MS: u32 = 1_000;
const PROCESSES_LAST: Duration = Duration::from_secs(5);

thread_local! {
    static PROCESSES: RefCell<Option<(String, Vec<u32>, Instant)>> = const { RefCell::new(None) };
}

fn processes(app_id: &str) -> Vec<u32> {
    PROCESSES.with_borrow_mut(|known| {
        if let Some((id, pids, at)) = known
            && id == app_id
            && at.elapsed() < PROCESSES_LAST
        {
            return pids.clone();
        }
        let pids = running_apps_for_bundle(app_id)
            .into_iter()
            .filter_map(|(_, pid)| u32::try_from(pid).ok())
            .collect::<Vec<_>>();
        *known = Some((app_id.to_owned(), pids.clone(), Instant::now()));
        pids
    })
}

/// The app's own process searches its tree, so the tiles are found each time.
pub(super) fn tiles(app_id: &str, call: CallApp) -> Vec<CallNode> {
    read(app_id, call).unwrap_or_default()
}

fn read(app_id: &str, call: CallApp) -> Option<Vec<CallNode>> {
    let _com = ComGuard::initialize().ok()?;
    let windows = visible_windows(processes(app_id)).ok()?;
    let deadline = Instant::now() + super::LOOK_BUDGET;
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
            let _ = timeouts.SetConnectionTimeout(PROVIDER_TIMEOUT_MS);
            let _ = timeouts.SetTransactionTimeout(PROVIDER_TIMEOUT_MS);
        }
        let holds = |property, part: &str| {
            automation
                .CreatePropertyConditionEx(
                    property,
                    &VARIANT::from(part),
                    PropertyConditionFlags_MatchSubstring,
                )
                .ok()
        };
        let anchor = match call {
            CallApp::Slack => holds(UIA_AutomationIdPropertyId, slack::TILE_ID)?,
            CallApp::Meet => automation
                .CreateOrCondition(
                    &holds(UIA_ClassNamePropertyId, meet::TILE)?,
                    &holds(UIA_ClassNamePropertyId, meet::OWN_TILE)?,
                )
                .ok()?,
            CallApp::Zoom => holds(UIA_NamePropertyId, "Video render ")?,
        };
        let cache = automation.CreateCacheRequest().ok()?;
        cache.SetTreeScope(TreeScope_Subtree).ok()?;
        cache
            .SetTreeFilter(&automation.RawViewCondition().ok()?)
            .ok()?;
        cache
            .SetAutomationElementMode(AutomationElementMode_None)
            .ok()?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_NamePropertyId,
            UIA_ClassNamePropertyId,
            UIA_AutomationIdPropertyId,
        ] {
            cache.AddProperty(property).ok()?;
        }
        for (window, _) in windows {
            if Instant::now() >= deadline {
                break;
            }
            let Ok(found) = automation
                .ElementFromHandle(window)
                .and_then(|root| root.FindAllBuildCache(TreeScope_Descendants, &anchor, &cache))
            else {
                continue;
            };
            let tiles = (0..found.Length().unwrap_or(0))
                .filter_map(|index| found.GetElement(index).ok())
                .filter_map(|element| cached(&element, 0, &mut 0))
                .filter(|node| call.is_tile(node))
                .collect::<Vec<_>>();
            if !tiles.is_empty() {
                return Some(tiles);
            }
        }
    }
    Some(Vec::new())
}

fn cached(element: &IUIAutomationElement, depth: usize, visited: &mut usize) -> Option<CallNode> {
    if depth > MAX_DEPTH || *visited >= MAX_TILE_NODES {
        return None;
    }
    *visited += 1;
    let shown = |value: windows::core::Result<BSTR>| {
        value
            .ok()
            .map(|value| value.to_string())
            .filter(|value| !value.trim().is_empty())
    };
    let name = shown(unsafe { element.CachedName() });
    let is_text = unsafe { element.CachedControlType() }
        .is_ok_and(|control| control == UIA_TextControlTypeId);
    let mut node = CallNode {
        dom_id: shown(unsafe { element.CachedAutomationId() }),
        classes: shown(unsafe { element.CachedClassName() })
            .map(|classes| classes.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
        text: is_text.then(|| name.clone()).flatten(),
        label: name,
        children: Vec::new(),
    };
    if let Ok(children) = unsafe { element.GetCachedChildren() } {
        for index in 0..unsafe { children.Length() }.unwrap_or(0) {
            if let Ok(child) = unsafe { children.GetElement(index) } {
                node.children.extend(cached(&child, depth + 1, visited));
            }
        }
    }
    Some(node)
}
