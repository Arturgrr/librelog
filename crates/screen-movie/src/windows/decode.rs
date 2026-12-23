use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSample, IMFSourceReader, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFVideoFormat_RGB32,
};
use windows::core::HSTRING;

use super::{Media, encode::TICKS};
use crate::{Cadence, Downsampler, Error};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// A movie's pictures and sound, read from its start.
pub struct Movie {
    reader: IMFSourceReader,
    size: (u32, u32),
    /// Bytes from a row to the one below it; negative for rows stored bottom up.
    stride: i32,
    // Dropped after everything that uses it.
    _media: Media,
}

/// The next sample of `stream` with its time in milliseconds; `None` at the end.
fn read(reader: &IMFSourceReader, stream: u32) -> Result<Option<(Option<IMFSample>, i64)>, Error> {
    let (mut flags, mut at, mut sample) = (0, 0, None);
    unsafe {
        reader.ReadSample(
            stream,
            0,
            None,
            Some(&mut flags),
            Some(&mut at),
            Some(&mut sample),
        )?;
    }
    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
        return Ok(None);
    }
    Ok(Some((sample, at / TICKS)))
}

fn bytes(sample: &IMFSample, take: impl FnOnce(&[u8])) -> Result<(), Error> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length))?;
        take(std::slice::from_raw_parts(data, length as usize));
        buffer.Unlock()?;
    }
    Ok(())
}

impl Movie {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let media = Media::enter()?;
        unsafe {
            let mut attributes: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attributes, 1)?;
            if let Some(attributes) = &attributes {
                // Lets the reader turn the decoder's YUV into RGB.
                attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            }
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attributes.as_ref())?;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
            let given = reader.GetCurrentMediaType(VIDEO)?;
            let packed = given.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let size = ((packed >> 32) as u32, packed as u32);
            let stride = given
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map_or(size.0 as i32 * 4, |stride| stride as i32);
            Ok(Self {
                reader,
                size,
                stride,
                _media: media,
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The pictures on screen every `period_ms` from the start, as RGBA rows from the top, until
    /// `take` returns false, the movie ends or `within` passes; returns how many.
    pub fn pictures(
        self,
        period_ms: i64,
        within: Duration,
        mut take: impl FnMut(&[u8]) -> bool,
    ) -> Result<usize, Error> {
        unsafe { self.reader.SetStreamSelection(VIDEO, true)? };
        let begun = Instant::now();
        let mut cadence = Cadence::new(period_ms);
        let mut held: Option<Vec<u8>> = None;
        let mut raw = Vec::new();
        let (mut count, mut end) = (0, 0);
        loop {
            if begun.elapsed() > within {
                return Err(Error("reading the video took too long".into()));
            }
            let Some((sample, at)) = read(&self.reader, VIDEO)? else {
                break;
            };
            let Some(sample) = sample else { continue };
            for _ in 0..cadence.until(at) {
                let Some(picture) = &held else { break };
                count += 1;
                if !take(picture) {
                    return Ok(count);
                }
            }
            let length = unsafe { sample.GetSampleDuration() }.unwrap_or(0) / TICKS;
            end = at + length.max(1);
            bytes(&sample, |data| {
                raw.clear();
                raw.extend_from_slice(data);
            })?;
            held = self.upright(&raw, held.take().unwrap_or_default());
        }
        let last = cadence.until(end);
        if let Some(picture) = &held {
            for _ in 0..last {
                count += 1;
                if !take(picture) {
                    break;
                }
            }
        }
        if count == 0 {
            return Err(Error("the video has no picture that can be read".into()));
        }
        Ok(count)
    }

    /// RGBA from the top out of the reader's BGRX rows; `None` for a short buffer.
    fn upright(&self, raw: &[u8], mut out: Vec<u8>) -> Option<Vec<u8>> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let step = self.stride.unsigned_abs() as usize;
        if width == 0 || height == 0 || raw.len() < step * (height - 1) + width * 4 {
            return None;
        }
        out.clear();
        out.reserve(width * height * 4);
        for y in 0..height {
            let row = if self.stride < 0 { height - 1 - y } else { y };
            for pixel in raw[row * step..][..width * 4].chunks_exact(4) {
                out.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
            }
        }
        Some(out)
    }

    /// The movie's sound as mono samples at `rate`, piece by piece; false when it has none.
    pub fn sound(
        self,
        rate: u32,
        within: Duration,
        mut take: impl FnMut(&[i16]) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let begun = Instant::now();
        let mut down = unsafe {
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            if self.reader.GetNativeMediaType(AUDIO, 0).is_err() {
                return Ok(false);
            }
            self.reader.SetCurrentMediaType(AUDIO, None, &wanted)?;
            self.reader.SetStreamSelection(AUDIO, true)?;
            let given = self.reader.GetCurrentMediaType(AUDIO)?;
            Downsampler::new(
                given.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
                given.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as u16,
                rate,
            )
        };
        let mut heard = false;
        while let Some((sample, _)) = read(&self.reader, AUDIO)? {
            if begun.elapsed() > within {
                return Err(Error("reading the video's sound took too long".into()));
            }
            let Some(sample) = sample else { continue };
            let mut samples = Vec::new();
            bytes(&sample, |data| {
                samples.extend(
                    data.chunks_exact(2)
                        .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
                );
            })?;
            let piece = down.feed(&samples);
            heard |= !piece.is_empty();
            take(&piece)?;
        }
        Ok(heard)
    }
}
