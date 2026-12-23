//! "Librelog Microphone": a microphone call apps can choose, which passes
//! your real one through and filters it while you dictate.
//!
//! On macOS it needs a Core Audio driver (`driver/`), installed only when the
//! user asks and confirms as an administrator. On Linux it is a PipeWire
//! source that exists while the feature is on. Windows only takes virtual
//! microphones from signed kernel drivers, so it isn't available there.
//!
//! The real microphone is opened only while an app reads the virtual one:
//! see [`VirtualMic::wants_audio`].
//!
//! Ported from Hex's `src/audio/hex_microphone` (MIT, Copyright (c) 2026
//! Christopher Langton, revision f813fc6ae4ea7b87bb15c63630559a686f65324e).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anlg_audio::voice_filter::{VoiceFilter, VoiceFilterMode};

mod driver;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod ring;

pub use driver::{DriverState, driver_state, install_driver, uninstall_driver};

pub const SAMPLE_RATE: u32 = 48_000;
/// Whether this system can have the virtual microphone at all.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "linux"));

pub(crate) struct Shared {
    ring: ring::Ring,
    enabled: AtomicBool,
    dictating: AtomicBool,
    mode: AtomicU8,
    /// An app is reading the virtual microphone.
    wanted: AtomicBool,
    problem: Mutex<Option<String>>,
}

const MODES: [VoiceFilterMode; 4] = [
    VoiceFilterMode::Muffled,
    VoiceFilterMode::Quiet,
    VoiceFilterMode::Muted,
    VoiceFilterMode::Robot,
];

impl Shared {
    #[cfg_attr(windows, allow(dead_code))]
    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    #[cfg_attr(windows, allow(dead_code))]
    fn set_problem(&self, problem: Option<String>) {
        *lock(&self.problem) = problem;
    }

    /// The next audio for the call app. Runs on the system's audio thread:
    /// no lock, no allocation.
    #[cfg_attr(windows, allow(dead_code))]
    fn render(&self, filter: &mut Filter, out: &mut [f32]) {
        self.ring.pop(out);
        let mode = self.mode.load(Ordering::Acquire);
        if filter.mode != mode {
            *filter = Filter::new(mode);
        }
        filter
            .voice
            .process(out, self.dictating.load(Ordering::Acquire));
    }
}

#[cfg_attr(windows, allow(dead_code))]
struct Filter {
    mode: u8,
    voice: VoiceFilter,
}

#[cfg_attr(windows, allow(dead_code))]
impl Filter {
    fn new(mode: u8) -> Self {
        let chosen = MODES[usize::from(mode).min(MODES.len() - 1)];
        Self {
            mode,
            voice: VoiceFilter::new(chosen, SAMPLE_RATE),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The virtual microphone's service. One per process.
pub struct VirtualMic {
    shared: Arc<Shared>,
    supervisor: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Default for VirtualMic {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared {
                ring: ring::Ring::new(),
                enabled: AtomicBool::new(false),
                dictating: AtomicBool::new(false),
                mode: AtomicU8::new(0),
                wanted: AtomicBool::new(false),
                problem: Mutex::new(None),
            }),
            supervisor: Mutex::new(None),
        }
    }
}

impl VirtualMic {
    pub fn set_mode(&self, mode: VoiceFilterMode) {
        let index = MODES.iter().position(|known| *known == mode).unwrap_or(0);
        self.shared.mode.store(index as u8, Ordering::Release);
    }

    /// Whether a dictation is recording, so the call hears the filter.
    pub fn set_dictating(&self, dictating: bool) {
        self.shared.dictating.store(dictating, Ordering::Release);
    }

    /// Serves the virtual microphone, or stops. Stopping waits for the
    /// system's side to be let go, up to about a second.
    pub fn set_enabled(&self, enabled: bool) {
        let mut supervisor = lock(&self.supervisor);
        if enabled == supervisor.is_some() {
            return;
        }
        self.shared.enabled.store(enabled, Ordering::Release);
        if !enabled {
            if let Some(thread) = supervisor.take() {
                let _ = thread.join();
            }
            self.shared.wanted.store(false, Ordering::Release);
            self.shared.set_problem(None);
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let shared = self.shared.clone();
            let run = move || {
                #[cfg(target_os = "macos")]
                macos::supervise(&shared);
                #[cfg(target_os = "linux")]
                linux::supervise(&shared);
            };
            match std::thread::Builder::new()
                .name("virtual-mic".into())
                .spawn(run)
            {
                Ok(thread) => *supervisor = Some(thread),
                Err(error) => self.shared.set_problem(Some(error.to_string())),
            }
        }
    }

    /// Whether an app is reading the virtual microphone now, so the real one
    /// has to be open.
    pub fn wants_audio(&self) -> bool {
        self.shared.wanted.load(Ordering::Acquire)
    }

    /// Gives it the real microphone's audio, mono at [`SAMPLE_RATE`]. One
    /// caller at a time.
    pub fn push(&self, samples: &[f32]) {
        self.shared.ring.push(samples);
    }

    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.problem).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_hears_the_filter_only_while_dictating_and_a_new_mode_at_once() {
        let mic = VirtualMic::default();
        mic.set_mode(VoiceFilterMode::Muted);
        let mut filter = Filter::new(0);
        let mut next = |mic: &VirtualMic| {
            let mut out = [0.0; 480];
            for _ in 0..10 {
                mic.push(&[0.5; 480]);
                mic.shared.render(&mut filter, &mut out);
            }
            out[479]
        };
        assert_eq!(next(&mic), 0.5);
        mic.set_dictating(true);
        assert_eq!(next(&mic), 0.0);
        mic.set_mode(VoiceFilterMode::Quiet);
        let quiet = next(&mic);
        assert!(quiet > 0.0 && quiet < 0.1, "{quiet}");
        mic.set_dictating(false);
        assert_eq!(next(&mic), 0.5);
    }
}
