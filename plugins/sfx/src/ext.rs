use std::sync::{LazyLock, Mutex};

use anlg_dictation_sounds::speaker::{SoundControl, to_speaker};

struct SoundHandle {
    control_tx: std::sync::mpsc::Sender<SoundControl>,
}

static PLAYING_SOUNDS: LazyLock<Mutex<std::collections::HashMap<AppSounds, SoundHandle>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

#[derive(Debug, serde::Serialize, serde::Deserialize, specta::Type, Clone, PartialEq, Eq, Hash)]
pub enum AppSounds {
    BGM,
}

const BGM_VOLUME: f32 = 0.2;

impl AppSounds {
    /// Starts the sound; the receiver hears once it is playing, which opening
    /// the output delays, and closes if it never will.
    pub fn play(&self) -> std::sync::mpsc::Receiver<()> {
        self.stop();

        let bytes = self.get_sound_bytes();
        let (control_tx, started) =
            to_speaker(bytes, true, BGM_VOLUME, std::time::Duration::ZERO, None);

        {
            let mut sounds = PLAYING_SOUNDS.lock().unwrap();
            sounds.insert(self.clone(), SoundHandle { control_tx });
        }
        started
    }

    pub fn stop(&self) {
        let mut sounds = PLAYING_SOUNDS.lock().unwrap();
        if let Some(handle) = sounds.remove(self) {
            let _ = handle.control_tx.send(SoundControl::Stop);
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let sounds = PLAYING_SOUNDS.lock().unwrap();
        if let Some(handle) = sounds.get(self) {
            let _ = handle.control_tx.send(SoundControl::SetVolume(volume));
        }
    }

    fn get_sound_bytes(&self) -> &'static [u8] {
        match self {
            AppSounds::BGM => include_bytes!("../sounds/bgm.mp3"),
        }
    }
}

pub struct Sfx<'a, R: tauri::Runtime, M: tauri::Manager<R>> {
    manager: &'a M,
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<'a, R: tauri::Runtime, M: tauri::Manager<R>> Sfx<'a, R, M> {
    pub fn play(&self, sfx: AppSounds) -> std::sync::mpsc::Receiver<()> {
        let _ = self.manager;
        sfx.play()
    }

    pub fn stop(&self, sfx: AppSounds) {
        let _ = self.manager;
        sfx.stop();
    }

    pub fn set_volume(&self, sfx: AppSounds, volume: f32) {
        let _ = self.manager;
        sfx.set_volume(volume);
    }
}

pub trait SfxPluginExt<R: tauri::Runtime> {
    fn sfx(&self) -> Sfx<'_, R, Self>
    where
        Self: tauri::Manager<R> + Sized;
}

impl<R: tauri::Runtime, T: tauri::Manager<R>> SfxPluginExt<R> for T {
    fn sfx(&self) -> Sfx<'_, R, Self>
    where
        Self: Sized,
    {
        Sfx {
            manager: self,
            _runtime: std::marker::PhantomData,
        }
    }
}
