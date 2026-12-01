//! The measurements behind the sound check before a call: whether the
//! microphone hears you, whether a test tone played through the speakers
//! reaches the computer's audio capture, and whether the microphone hears it
//! too, an echo that headphones avoid.

/// The test tone's pitch: well above a voice's fundamental, so a voice
/// barely registers at it.
pub const TONE_HZ: f32 = 1_000.0;
pub const TONE_MS: u32 = 1_200;
const TONE_AMPLITUDE: f32 = 0.25;
const FADE_MS: u32 = 20;

/// A microphone whose loudest moment stays below this hears nobody.
pub const MIC_HEARD_DBFS: f32 = -45.0;
/// A tone must reach this level, and rise this far above what was there
/// before it played, to count as heard.
const TONE_HEARD_DBFS: f32 = -55.0;
const TONE_RISE_DB: f32 = 12.0;
const SILENCE_DBFS: f32 = -120.0;
const WINDOW_MS: u32 = 50;

/// The test tone as a 16-bit mono WAV, faded in and out so it doesn't click.
pub fn tone_wav(sample_rate: u32) -> Vec<u8> {
    let count = (sample_rate * TONE_MS / 1000) as usize;
    let fade = (sample_rate * FADE_MS / 1000) as usize;
    let data_len = (count * 2) as u32;
    let mut wav = Vec::with_capacity(44 + count * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for index in 0..count {
        let envelope = (index.min(count - 1 - index) as f32 / fade as f32).min(1.0);
        let phase = std::f32::consts::TAU * TONE_HZ * index as f32 / sample_rate as f32;
        let sample = (phase.sin() * TONE_AMPLITUDE * envelope * f32::from(i16::MAX)) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

fn dbfs(amplitude: f64) -> f32 {
    if amplitude <= 0.0 || !amplitude.is_finite() {
        return SILENCE_DBFS;
    }
    (20.0 * amplitude.log10()).max(f64::from(SILENCE_DBFS)) as f32
}

/// The amplitude of the test tone's pitch in `samples`, in dBFS (Goertzel).
pub fn tone_dbfs(samples: &[f32], sample_rate: u32) -> f32 {
    let samples: Vec<f64> = samples
        .iter()
        .filter(|sample| sample.is_finite())
        .map(|sample| f64::from(*sample))
        .collect();
    if samples.is_empty() || sample_rate == 0 {
        return SILENCE_DBFS;
    }
    let omega = std::f64::consts::TAU * f64::from(TONE_HZ) / f64::from(sample_rate);
    let coefficient = 2.0 * omega.cos();
    let (mut previous, mut before) = (0.0_f64, 0.0_f64);
    for sample in &samples {
        let current = sample + coefficient * previous - before;
        before = previous;
        previous = current;
    }
    let power = previous * previous + before * before - coefficient * previous * before;
    dbfs(2.0 * power.max(0.0).sqrt() / samples.len() as f64)
}

/// The loudest 50 ms of `samples`, as RMS in dBFS.
pub fn loudest_dbfs(samples: &[f32], sample_rate: u32) -> f32 {
    let window = ((sample_rate * WINDOW_MS / 1000) as usize).max(1);
    samples
        .chunks(window)
        .map(|chunk| f64::from(crate::level::measure(chunk).0))
        .map(dbfs)
        .fold(SILENCE_DBFS, f32::max)
}

/// Whether the tone was heard: loud enough while it played, and well above
/// the same pitch before it did.
pub fn heard_tone(before_dbfs: f32, during_dbfs: f32) -> bool {
    during_dbfs >= TONE_HEARD_DBFS && during_dbfs - before_dbfs >= TONE_RISE_DB
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn decoded_tone() -> Vec<f32> {
        tone_wav(RATE)[44..]
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0)
            .collect()
    }

    fn noise(count: usize, amplitude: f32) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    /// The check must tell a tone the capture heard, even quietly over room
    /// noise, from noise or a voice-like low pitch alone, so headphones never
    /// read as an echo and a working system capture never reads as silent.
    #[test]
    fn the_test_tone_is_heard_only_when_it_reached_the_capture() {
        let quiet_room = noise(RATE as usize, 0.003);
        let before = tone_dbfs(&quiet_room, RATE);

        let tone = decoded_tone();
        assert!(heard_tone(before, tone_dbfs(&tone, RATE)));

        let echo: Vec<f32> = tone
            .iter()
            .zip(noise(tone.len(), 0.003))
            .map(|(tone, noise)| tone * 0.02 + noise)
            .collect();
        assert!(heard_tone(before, tone_dbfs(&echo, RATE)));

        let voice: Vec<f32> = (0..RATE as usize)
            .map(|index| (std::f32::consts::TAU * 180.0 * index as f32 / RATE as f32).sin() * 0.3)
            .collect();
        assert!(!heard_tone(before, tone_dbfs(&voice, RATE)));
        assert!(!heard_tone(before, tone_dbfs(&quiet_room, RATE)));
        assert!(!heard_tone(before, tone_dbfs(&[0.0; 16_000], RATE)));
    }

    #[test]
    fn a_muted_microphone_reads_below_the_heard_level() {
        assert!(loudest_dbfs(&[0.0; 16_000], RATE) < MIC_HEARD_DBFS);
        assert!(loudest_dbfs(&noise(16_000, 0.002), RATE) < MIC_HEARD_DBFS);
        assert!(loudest_dbfs(&noise(16_000, 0.1), RATE) > MIC_HEARD_DBFS);
    }
}
