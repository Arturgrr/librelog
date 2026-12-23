use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFSinkWriter, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
};
use windows::core::HSTRING;

use super::pair;
use crate::Error;

/// 100 ns units in a millisecond, Media Foundation's clock.
pub(super) const TICKS: i64 = 10_000;

/// Writes an H.264 MP4 of BGRA pictures.
pub struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    size: (u32, u32),
    /// The picture waiting for the next one, which says how long it stays.
    held: Option<(Vec<u8>, i64)>,
}

impl Encoder {
    /// `size` must be even both ways.
    pub fn create(path: &Path, size: (u32, u32), fps: u32) -> Result<Self, Error> {
        let (width, height) = size;
        let pixels = u64::from(width) * u64::from(height);
        // About 0.1 bit a pixel at the full rate: sharp text, small when nothing moves.
        let bitrate = (pixels * u64::from(fps) / 10).clamp(2_000_000, 40_000_000) as u32;
        unsafe {
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None)?;
            let output = MFCreateMediaType()?;
            let input = MFCreateMediaType()?;
            for (kind, subtype) in [(&output, MFVideoFormat_H264), (&input, MFVideoFormat_RGB32)] {
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            }
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            // Rows from the top; RGB is taken bottom up without it.
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            let stream = writer.AddStream(&output)?;
            writer.SetInputMediaType(stream, &input, None)?;
            writer.BeginWriting()?;
            Ok(Self {
                writer,
                stream,
                size,
                held: None,
            })
        }
    }

    /// `picture` is on screen from `at_ms`, which only grows, until the next one.
    pub fn show(&mut self, picture: Vec<u8>, at_ms: i64) -> Result<(), Error> {
        if picture.len() != self.size.0 as usize * self.size.1 as usize * 4 {
            return Err(Error("a picture of the wrong size".into()));
        }
        self.flush(at_ms)?;
        self.held = Some((picture, at_ms));
        Ok(())
    }

    fn flush(&mut self, until_ms: i64) -> Result<(), Error> {
        let Some((picture, at)) = self.held.take() else {
            return Ok(());
        };
        let length = picture.len() as u32;
        unsafe {
            let buffer = MFCreateMemoryBuffer(length)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::copy_nonoverlapping(picture.as_ptr(), data, picture.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(length)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at * TICKS)?;
            sample.SetSampleDuration((until_ms - at).max(1) * TICKS)?;
            self.writer.WriteSample(self.stream, &sample)?;
        }
        Ok(())
    }

    /// Ends the movie at `at_ms` and closes the file.
    pub fn finish(mut self, at_ms: i64) -> Result<(), Error> {
        self.flush(at_ms)?;
        unsafe { self.writer.Finalize()? };
        Ok(())
    }
}
