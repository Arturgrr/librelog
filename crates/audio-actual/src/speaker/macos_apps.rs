//! The apps and output devices a meeting can record from on macOS. A process
//! that plays sound is named after the app it belongs to, because browsers
//! and Electron apps play from helper processes.

use std::path::Path;

use cidre::{core_audio as ca, ns};

use super::{SpeakerSource, SpeakerSourceKind, SpeakerSourceOption};

struct App {
    id: String,
    name: String,
}

pub(super) fn list_sources() -> Vec<SpeakerSourceOption> {
    let devices = ca::System::devices().unwrap_or_default();
    let mut options: Vec<SpeakerSourceOption> = devices
        .iter()
        .filter(|device| has_output(device))
        .filter_map(|device| {
            Some(SpeakerSourceOption {
                kind: SpeakerSourceKind::Device,
                id: device.uid().ok()?.to_string(),
                name: device.name().ok()?.to_string(),
            })
        })
        .collect();
    let own = std::process::id() as i32;
    for process in ca::System::processes().unwrap_or_default() {
        if !process.is_running_output().unwrap_or(false) {
            continue;
        }
        let Some(pid) = process.pid().ok().filter(|pid| *pid != own) else {
            continue;
        };
        let Some(app) = app_for_pid(pid) else {
            continue;
        };
        let known = |option: &SpeakerSourceOption| {
            option.kind == SpeakerSourceKind::App && option.id == app.id
        };
        if !options.iter().any(known) {
            options.push(SpeakerSourceOption {
                kind: SpeakerSourceKind::App,
                id: app.id,
                name: app.name,
            });
        }
    }
    options
}

fn has_output(device: &ca::Device) -> bool {
    let streams =
        ca::PropSelector::DEVICE_STREAMS.addr(ca::PropScope::OUTPUT, ca::PropElement::MAIN);
    device.prop_size(&streams).is_ok_and(|size| size > 0)
}

pub(super) fn device_connected(uid: &str) -> bool {
    ca::System::devices()
        .unwrap_or_default()
        .iter()
        .any(|device| device.uid().is_ok_and(|known| known.to_string() == uid))
}

/// Core Audio's objects for the processes of the app `id`, playing or not: a
/// tap on them hears the app from its first sound.
pub(super) fn app_processes(id: &str) -> Vec<ca::Process> {
    ca::System::processes()
        .unwrap_or_default()
        .into_iter()
        .filter(|process| {
            process
                .pid()
                .ok()
                .and_then(app_for_pid)
                .is_some_and(|app| app.id == id)
        })
        .collect()
}

pub(super) fn source_identity(source: &SpeakerSource) -> Option<String> {
    match source {
        SpeakerSource::System => None,
        SpeakerSource::Device(uid) => device_connected(uid).then(|| uid.clone()),
        SpeakerSource::App(id) => {
            let mut objects: Vec<u32> = app_processes(id)
                .iter()
                .map(|process| process.0.0)
                .collect();
            objects.sort_unstable();
            (!objects.is_empty()).then(|| {
                objects
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
        }
    }
}

fn app_for_pid(pid: i32) -> Option<App> {
    if let Some(path) = executable_path(pid)
        && let Some(app) = outermost_app(Path::new(&path))
    {
        return Some(app);
    }
    let app = ns::RunningApp::with_pid(pid)?;
    let id = app.bundle_id()?.to_string();
    let name = app
        .localized_name()
        .map_or_else(|| id.clone(), |name| name.to_string());
    // Every app with a WebKit view plays through a process of WebKit's own,
    // which only its name ("Safari Graphics and Media") tells apart.
    if id.starts_with("com.apple.WebKit.") {
        let name = name
            .strip_suffix(" Graphics and Media")
            .unwrap_or(&name)
            .to_string();
        return Some(App {
            id: format!("{id}/{name}"),
            name,
        });
    }
    Some(App { id, name })
}

fn outermost_app(path: &Path) -> Option<App> {
    let bundle = path
        .ancestors()
        .filter(|path| anlg_bundle::is_app_bundle(path))
        .last()?;
    let info = anlg_bundle::read_bundle_info(bundle)?;
    Some(App {
        id: info.id,
        name: info.name,
    })
}

fn executable_path(pid: i32) -> Option<String> {
    // PROC_PIDPATHINFO_MAXSIZE
    let mut buffer = vec![0u8; 4096];
    // SAFETY: the buffer is writable for the length passed with it.
    let length = unsafe { proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    buffer.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    String::from_utf8(buffer).ok()
}

unsafe extern "C" {
    fn proc_pidpath(pid: i32, buffer: *mut std::ffi::c_void, buffer_size: u32) -> i32;
}
