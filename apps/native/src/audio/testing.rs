use std::{io, num::NonZero, path::Path, sync::Arc, time::Duration};

use rodio::mixer::mixer;

use super::{Output, OutputOf};

const RATE: u32 = 16_000;

/// A sound card that nobody hears and that plays faster than the real ones.
pub fn silent() -> OutputOf {
    OutputOf(|| {
        let (input, mut sound) = mixer(NonZero::<u16>::MIN, NonZero::new(RATE).unwrap());
        let open = Arc::new(());
        let still_open = Arc::downgrade(&open);
        std::thread::spawn(move || {
            while still_open.strong_count() > 0 {
                for _ in 0..RATE / 20 {
                    sound.next();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Ok(Output {
            mixer: input,
            stream: Box::new(open),
        })
    })
}

/// Writes a call as a WAV file: a tone that comes and goes on each side.
pub fn write_call(path: &Path, seconds: u32) -> io::Result<()> {
    let samples: Vec<i16> = (0..RATE * seconds)
        .flat_map(|at| {
            let time = at as f32 / RATE as f32;
            let tone = (time * 180. * std::f32::consts::TAU).sin();
            let level = |pace: f32| {
                let phrase = (time * pace).sin().max(0.);
                phrase * (0.35 + 0.65 * (time * pace * 7.3).sin().abs())
            };
            [level(0.9), level(-0.9)].map(|level| (tone * level * 20_000.) as i16)
        })
        .collect();
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(size as usize + 44);
    file.extend(b"RIFF");
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 4).to_le_bytes());
    file.extend(4_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    std::fs::write(path, file)
}
