//! The replay's stream and writer (`ScreenReplay.swift`). Every call but
//! [`take`] and [`ended`] blocks and must run on a worker thread.

use serde::Serialize;

use crate::reply::{self, AnnotateError};

/// A picture the host kept, for [`write`].
#[derive(Clone, Debug, Serialize)]
pub struct Picture {
    pub path: String,
    pub at_ms: u64,
}

/// Streams the display under the pointer, `fps` pictures a second at most,
/// none longer than `longest` pixels.
pub fn start(fps: u32, longest: u32) -> Result<(), AnnotateError> {
    let request = serde_json::json!({ "fps": fps, "longest": longest }).to_string();
    reply::parse(&sys::start(&request)).map(drop)
}

/// Leaves the running apps with these bundle ids or names out of the
/// pictures.
pub fn exclude(apps: &[String]) -> Result<(), AnnotateError> {
    reply::parse(&sys::exclude(
        &serde_json::json!({ "apps": apps }).to_string(),
    ))
    .map(drop)
}

/// The newest picture as a JPEG, once; empty when nothing changed.
pub fn take() -> Vec<u8> {
    sys::take()
}

/// Why the stream stopped by itself.
pub fn ended() -> Option<String> {
    reply::parse(&sys::ended())
        .ok()?
        .as_str()
        .map(str::to_owned)
}

/// Writes an MP4 of `pictures`, `length_ms` long.
pub fn write(pictures: &[Picture], length_ms: u64, out: &str) -> Result<(), AnnotateError> {
    let request = serde_json::json!({ "pictures": pictures, "length_ms": length_ms, "out": out });
    reply::parse(&sys::write(&request.to_string())).map(drop)
}

pub fn stop() {
    sys::stop();
}

#[cfg(target_os = "macos")]
mod sys {
    use swift_rs::{SRData, SRString, swift};

    swift!(fn _replay_start(request: &SRString) -> SRString);
    swift!(fn _replay_exclude(request: &SRString) -> SRString);
    swift!(fn _replay_take() -> SRData);
    swift!(fn _replay_ended() -> SRString);
    swift!(fn _replay_write(request: &SRString) -> SRString);
    swift!(fn _replay_stop() -> SRString);

    pub fn start(request: &str) -> String {
        unsafe { _replay_start(&SRString::from(request)) }.to_string()
    }

    pub fn exclude(request: &str) -> String {
        unsafe { _replay_exclude(&SRString::from(request)) }.to_string()
    }

    pub fn take() -> Vec<u8> {
        unsafe { _replay_take() }.to_vec()
    }

    pub fn ended() -> String {
        unsafe { _replay_ended() }.to_string()
    }

    pub fn write(request: &str) -> String {
        unsafe { _replay_write(&SRString::from(request)) }.to_string()
    }

    pub fn stop() {
        let _ = unsafe { _replay_stop() };
    }
}

#[cfg(not(target_os = "macos"))]
mod sys {
    fn unsupported() -> String {
        r#"{"ok":false,"error":{"code":"unsupported","message":"This replay works only on macOS"}}"#
            .to_owned()
    }

    pub fn start(_request: &str) -> String {
        unsupported()
    }

    pub fn exclude(_request: &str) -> String {
        unsupported()
    }

    pub fn take() -> Vec<u8> {
        Vec::new()
    }

    pub fn ended() -> String {
        unsupported()
    }

    pub fn write(_request: &str) -> String {
        unsupported()
    }

    pub fn stop() {}
}
