//! Recording on Windows: Windows.Graphics.Capture and Media Foundation
//! (`anlg_screen_movie`), which leave Librelog's own windows out of the
//! movie, and Win32 for the pointer and the overlay's hit testing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anlg_annotate_macos::{AnnotateError, codes};
use anlg_screen_movie::{
    Choice, Choices, Ended, Monitor, Movie, Recording, Rect, Request, TopWindow,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowDisplayAffinity, GetWindowLongPtrW, SW_HIDE, SetWindowLongPtrW,
    ShowWindowAsync, WDA_EXCLUDEFROMCAPTURE, WHEEL_DELTA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use super::frames::{Decoder, PERIOD_MS, SOUND_HZ};
use super::pointer::{Mouse, Reading};
use super::shape::Shape;
use super::windows::Checked;
use super::{Overlay, Screen, Stream, fail, parse};
use crate::Host;
use crate::audio::HostClock;
use crate::native::Selected;

pub fn desktop(host: &dyn Host, root: &Path) -> std::io::Result<Overlay> {
    if !anlg_screen_movie::supported() {
        return Err(std::io::Error::other(
            "this Windows can't capture the screen",
        ));
    }
    let overlay = Overlay::new(
        Arc::new(Recorder::default()),
        Arc::new(MediaFoundation),
        Arc::new(Checked::new(host.windows(), Arc::new(Win32))),
        Arc::new(HostClock),
        true,
        // Nothing is remembered: every recording knows its monitor.
        root.join("screencast-token"),
    );
    *overlay.mouse() = Some(Arc::new(Win32));
    Ok(overlay)
}

/// What the selector chose, as `start` takes it: a part of the desktop, and
/// the window it is when one was picked.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Region {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
struct SelectRequest {
    target: String,
    #[serde(default)]
    labels: Option<SelectLabels>,
}

#[derive(Default, Deserialize)]
struct SelectLabels {
    #[serde(default)]
    area_hint: Option<String>,
    #[serde(default)]
    window_hint: Option<String>,
}

#[derive(Deserialize)]
struct StartRequest {
    #[serde(default)]
    region: Option<Region>,
    out_path: PathBuf,
    fps: u32,
    max_duration_s: u64,
}

struct Current {
    recording: Recording,
    out: PathBuf,
    monitor: Monitor,
    told_ended: bool,
}

#[derive(Default)]
struct Recorder {
    current: Mutex<Option<Current>>,
    front: Mutex<Value>,
    /// Takes a selector that is up down.
    cancel: Arc<AtomicBool>,
}

fn app_name(window: &TopWindow) -> Option<String> {
    let name = window.executable.as_deref()?;
    Some(
        name.strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".EXE"))
            .unwrap_or(name)
            .to_owned(),
    )
}

fn monitor_under_pointer() -> Option<Monitor> {
    let at = anlg_screen_movie::pointer().unwrap_or_default();
    anlg_screen_movie::monitor_at(at.x, at.y)
}

fn no_monitor() -> AnnotateError {
    fail(codes::INTERNAL, "no screen was found")
}

impl Recorder {
    fn current(&self) -> MutexGuard<'_, Option<Current>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn front(&self) -> MutexGuard<'_, Value> {
        self.front.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Screen for Recorder {
    fn select(&self, request: &str) -> Result<Selected, AnnotateError> {
        let request: SelectRequest = parse(request)?;
        let labels = request.labels.unwrap_or_default();
        self.cancel.store(false, Ordering::SeqCst);
        let monitor = monitor_under_pointer().ok_or_else(no_monitor)?;
        let chosen = anlg_screen_movie::select(
            Choices {
                monitor,
                windows: anlg_screen_movie::windows_in_front(),
                window_first: request.target == "window",
                area_hint: labels.area_hint.unwrap_or_default(),
                window_hint: labels.window_hint.unwrap_or_default(),
            },
            &self.cancel,
        )
        .map_err(|error| fail(codes::INTERNAL, error))?;
        let part = |rect: Rect, window: Option<&TopWindow>| {
            json!(Region {
                x: rect.x + monitor.bounds.x,
                y: rect.y + monitor.bounds.y,
                width: rect.width,
                height: rect.height,
                app: window.and_then(app_name),
                title: window.map(|window| window.title.clone()),
            })
        };
        Ok(match chosen {
            Choice::Cancelled => Selected::Cancelled,
            Choice::Whole => Selected::Region(part(
                Rect {
                    x: 0,
                    y: 0,
                    ..monitor.bounds
                },
                None,
            )),
            Choice::Area(area) => Selected::Region(part(area, None)),
            Choice::Window(window, shown) => Selected::Region(part(shown, Some(&window))),
        })
    }

    fn start(&self, request: &str) -> Result<String, AnnotateError> {
        let request: StartRequest = parse(request)?;
        let mut current = self.current();
        if current.is_some() {
            return Err(fail(codes::BUSY, "a recording is under way"));
        }
        let region = request.region;
        let monitor = match &region {
            Some(region) => anlg_screen_movie::monitor_of(Rect {
                x: region.x,
                y: region.y,
                width: region.width,
                height: region.height,
            }),
            None => monitor_under_pointer(),
        }
        .ok_or_else(no_monitor)?;
        let bounds = monitor.bounds;
        let part = region.as_ref().and_then(|region| {
            let part = Rect {
                x: region.x - bounds.x,
                y: region.y - bounds.y,
                width: region.width,
                height: region.height,
            };
            (part
                != Rect {
                    x: 0,
                    y: 0,
                    ..bounds
                })
            .then_some(part)
        });
        *self.front() = match region.filter(|region| region.app.is_some()) {
            Some(region) => json!({ "name": region.app, "window_title": region.title }),
            None => anlg_screen_movie::windows_in_front()
                .first()
                .map(|window| json!({ "name": app_name(window), "window_title": window.title }))
                .unwrap_or_else(|| json!({})),
        };
        let recording = Recording::start(Request {
            monitor,
            part,
            out: request.out_path.clone(),
            fps: request.fps,
            longest: Duration::from_secs(request.max_duration_s),
        })
        .map_err(|error| fail(codes::INTERNAL, error))?;
        let (width, height) = recording.size;
        let crop = part.map(|part| {
            json!({
                "frame": [bounds.width, bounds.height],
                "x": part.x, "y": part.y, "width": width, "height": height,
            })
        });
        *current = Some(Current {
            recording,
            out: request.out_path,
            monitor,
            told_ended: false,
        });
        Ok(json!({
            "status": "recording", "kind": "monitor",
            "width_px": width, "height_px": height, "crop": crop,
        })
        .to_string())
    }

    fn stop(&self) -> Result<String, AnnotateError> {
        let current = self
            .current()
            .take()
            .ok_or_else(|| fail(codes::NOT_RECORDING, "nothing is recording"))?;
        let recorded = current
            .recording
            .stop()
            .map_err(|error| fail(codes::INTERNAL, error))?;
        let (ended_by, warnings) = match recorded.ended {
            None => ("stop", Vec::new()),
            Some(Ended::Longest) => ("cap", Vec::new()),
            Some(Ended::Failed(reason)) => (
                "stream_error",
                vec![format!("The screen recording ended early: {reason}")],
            ),
        };
        Ok(json!({
            "video_path": current.out, "duration_ms": recorded.duration_ms,
            "ended_by": ended_by, "warnings": warnings,
        })
        .to_string())
    }

    fn cancel(&self) -> Result<(), AnnotateError> {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(current) = self.current().take() {
            current.recording.discard();
        }
        Ok(())
    }

    fn elapsed_ms(&self) -> u64 {
        self.current().as_ref().map_or(0, |current| {
            current.recording.started.elapsed().as_millis() as u64
        })
    }

    fn stream(&self) -> Option<Stream> {
        self.current().as_ref().map(|current| {
            let bounds = current.monitor.bounds;
            Stream {
                size: Some((bounds.width as i32, bounds.height as i32)),
                position: Some((bounds.x, bounds.y)),
            }
        })
    }

    fn events(&self) -> Vec<Value> {
        let mut current = self.current();
        let Some(current) = current.as_mut().filter(|current| !current.told_ended) else {
            return Vec::new();
        };
        let Some(ended) = current.recording.ended() else {
            return Vec::new();
        };
        current.told_ended = true;
        let reason = match ended {
            Ended::Longest => "cap",
            Ended::Failed(_) => "stream_error",
        };
        vec![json!({ "type": "record_stopped", "reason": reason })]
    }

    fn front_app(&self) -> Value {
        self.front().clone()
    }
}

struct MediaFoundation;

impl Decoder for MediaFoundation {
    fn size(&self, video: &Path) -> Result<(u32, u32), String> {
        Movie::open(video)
            .map(|movie| movie.size())
            .map_err(|error| error.to_string())
    }

    fn frames(
        &self,
        video: &Path,
        size: (u32, u32),
        within: Duration,
        frame: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<usize, String> {
        let movie = Movie::open(video).map_err(|error| error.to_string())?;
        let (width, height) = movie.size();
        movie
            .pictures(PERIOD_MS, within, |rgba| {
                if size == (width, height) {
                    return frame(rgba);
                }
                let Some(picture) =
                    image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, rgba)
                else {
                    return false;
                };
                frame(
                    image::imageops::resize(
                        &picture,
                        size.0,
                        size.1,
                        image::imageops::FilterType::Triangle,
                    )
                    .as_raw(),
                )
            })
            .map_err(|error| error.to_string())
    }

    fn sound(&self, video: &Path, wav: &Path, within: Duration) -> Result<bool, String> {
        let movie = Movie::open(video).map_err(|error| error.to_string())?;
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SOUND_HZ,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(wav, spec).map_err(|error| error.to_string())?;
        let heard = movie
            .sound(SOUND_HZ, within, |samples| {
                for sample in samples {
                    writer
                        .write_sample(*sample)
                        .map_err(|error| anlg_screen_movie::Error(error.to_string()))?;
                }
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        writer.finalize().map_err(|error| error.to_string())?;
        Ok(heard)
    }
}

struct Win32;

fn handle(id: u32) -> HWND {
    // Handles are sign-extended from their 32 bits.
    HWND(id as i32 as isize as *mut core::ffi::c_void)
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Shape for Win32 {
    fn passes_pointer(&self, id: u32) -> Result<bool, String> {
        let style = unsafe { GetWindowLongPtrW(handle(id), GWL_EXSTYLE) } as u32;
        if style == 0 {
            return Err("the overlay's window is gone".into());
        }
        Ok(style & WS_EX_TRANSPARENT.0 != 0)
    }

    fn release(&self, id: u32) -> Result<(), String> {
        unsafe {
            let style = GetWindowLongPtrW(handle(id), GWL_EXSTYLE);
            let through = (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
            SetWindowLongPtrW(handle(id), GWL_EXSTYLE, style | through);
        }
        match self.passes_pointer(id)? {
            true => Ok(()),
            false => Err("the overlay kept the pointer".into()),
        }
    }

    fn unmap(&self, id: u32) -> Result<(), String> {
        let _ = unsafe { ShowWindowAsync(handle(id), SW_HIDE) };
        Ok(())
    }

    fn scroll(&self, button: u8) -> Result<(), String> {
        let click = WHEEL_DELTA as i32;
        let (flags, turned) = match button {
            4 => (MOUSEEVENTF_WHEEL, click),
            5 => (MOUSEEVENTF_WHEEL, -click),
            6 => (MOUSEEVENTF_HWHEEL, -click),
            _ => (MOUSEEVENTF_HWHEEL, click),
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: turned as u32,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        if unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } == 1 {
            Ok(())
        } else {
            Err(text(windows::core::Error::from_thread()))
        }
    }

    fn left_out_of_movies(&self, id: u32) -> bool {
        let mut affinity = 0;
        unsafe { GetWindowDisplayAffinity(handle(id), &mut affinity) }.is_ok()
            && affinity == WDA_EXCLUDEFROMCAPTURE.0
    }
}

impl Mouse for Win32 {
    fn read(&self) -> Option<Reading> {
        // Not told for a moment while Windows shows its secure desktop.
        let at = anlg_screen_movie::pointer().unwrap_or_default();
        Some(Reading {
            x: at.x,
            y: at.y,
            primary: at.primary,
            secondary: at.secondary,
            control: at.control,
            others: at.others,
        })
    }
}
