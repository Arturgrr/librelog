//! Pictures of files, read off the main thread and made as small as they are
//! shown, since GPUI skips pixels when it draws one much smaller than it is.

use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Context as _;
use gpui::{AppContext as _, Context, RenderImage, Task};
use image::{
    AnimationDecoder as _, DynamicImage, Frame, ImageReader, RgbaImage, codecs::gif::GifDecoder,
    imageops::FilterType,
};

/// The frames of a longer GIF are not kept: it shows still.
const MOST_MOVING: usize = 256 * 1024 * 1024;

#[derive(Clone)]
pub enum Shown {
    Reading,
    Picture(Arc<RenderImage>),
    /// The file is gone, or is no picture.
    Missing,
}

impl Shown {
    pub fn picture(self) -> Option<Arc<RenderImage>> {
        match self {
            Self::Picture(picture) => Some(picture),
            Self::Reading | Self::Missing => None,
        }
    }
}

struct Entry {
    shown: Shown,
    /// Being read, for the first time or once more.
    reading: Option<Task<()>>,
    /// What it shows may have changed since.
    old: bool,
}

/// What a view shows. It notifies when one is ready.
pub struct Pictures {
    /// Of the longer side, in pixels.
    largest: u32,
    of: HashMap<PathBuf, Entry>,
}

impl Pictures {
    pub fn new(largest: u32) -> Self {
        Self {
            largest,
            of: HashMap::new(),
        }
    }

    pub fn get(&mut self, path: &Path, cx: &mut Context<Self>) -> Shown {
        let entry = self.of.entry(path.to_owned()).or_insert(Entry {
            shown: Shown::Reading,
            reading: None,
            old: true,
        });
        if entry.old && entry.reading.is_none() {
            entry.old = false;
            let (file, largest) = (path.to_owned(), self.largest);
            let read = cx.background_spawn(async move { read(&file, largest) });
            let path = path.to_owned();
            entry.reading = Some(cx.spawn(async move |this, cx| {
                let shown = match read.await {
                    Ok(picture) => Shown::Picture(picture),
                    Err(error) => {
                        tracing::debug!(%error, "a picture can't be shown");
                        Shown::Missing
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(entry) = this.of.get_mut(&path) {
                        let before = std::mem::replace(&mut entry.shown, shown);
                        entry.reading = None;
                        free(before, cx);
                        cx.notify();
                    }
                });
            }));
        }
        entry.shown.clone()
    }

    /// Reads them again when they are shown next, and shows what they were until
    /// then.
    pub fn renew(&mut self, cx: &mut Context<Self>) {
        for entry in self.of.values_mut() {
            entry.old = true;
        }
        cx.notify();
    }

    /// Lets go of the ones that are not among these.
    pub fn keep(&mut self, paths: impl Fn(&Path) -> bool, cx: &mut Context<Self>) {
        let gone = self.of.extract_if(|path, _| !paths(path));
        for (_, entry) in gone.collect::<Vec<_>>() {
            free(entry.shown, cx);
        }
    }
}

/// Its texture stays in every window that drew it otherwise.
fn free(shown: Shown, cx: &mut Context<Pictures>) {
    if let Shown::Picture(picture) = shown {
        cx.defer(move |cx| cx.drop_image(picture, None));
    }
}

/// Takes a while: not for the main thread.
pub fn read(path: &Path, largest: u32) -> anyhow::Result<Arc<RenderImage>> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    if reader.format() == Some(image::ImageFormat::Gif)
        && let Some(moving) = moving(path, largest)?
    {
        return Ok(moving);
    }
    let picture = fit(reader.decode()?, largest);
    Ok(Arc::new(RenderImage::new(vec![Frame::new(bgra(picture))])))
}

/// The first picture of a file that is in memory. Takes a while too.
pub fn read_bytes(bytes: &[u8], largest: u32) -> anyhow::Result<Arc<RenderImage>> {
    let reader = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let picture = fit(reader.decode()?, largest);
    Ok(Arc::new(RenderImage::new(vec![Frame::new(bgra(picture))])))
}

/// None when it is too long, or doesn't move.
fn moving(path: &Path, largest: u32) -> anyhow::Result<Option<Arc<RenderImage>>> {
    let gif = GifDecoder::new(BufReader::new(File::open(path)?))?;
    let (mut frames, mut size) = (Vec::new(), 0);
    for frame in gif.into_frames() {
        let frame = frame.context("a frame of a GIF")?;
        let delay = frame.delay();
        let picture = bgra(fit(frame.into_buffer().into(), largest));
        size += picture.as_raw().len();
        if size > MOST_MOVING {
            return Ok(None);
        }
        frames.push(Frame::from_parts(picture, 0, 0, delay));
    }
    Ok((frames.len() > 1).then(|| Arc::new(RenderImage::new(frames))))
}

fn fit(picture: DynamicImage, largest: u32) -> RgbaImage {
    if picture.width().max(picture.height()) <= largest {
        return picture.into_rgba8();
    }
    picture
        .resize(largest, largest, FilterType::Triangle)
        .into_rgba8()
}

fn bgra(mut picture: RgbaImage) -> RgbaImage {
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, codecs::gif::GifEncoder};

    #[test]
    fn a_gif_keeps_its_frames_and_a_large_picture_gets_smaller() {
        let folder = tempfile::tempdir().unwrap();
        let gif = folder.path().join("moves.gif");
        let frame = |shade| Frame::new(RgbaImage::from_pixel(40, 20, Rgba([shade, 0, 0, 255])));
        GifEncoder::new(File::create(&gif).unwrap())
            .encode_frames([frame(0), frame(200)])
            .unwrap();
        let moves = read(&gif, 100).unwrap();
        assert_eq!(moves.frame_count(), 2);

        let large = folder.path().join("large.png");
        RgbaImage::new(400, 200).save(&large).unwrap();
        let large = read(&large, 100).unwrap();
        assert_eq!((large.size(0).width.0, large.size(0).height.0), (100, 50));
        assert!(read(&folder.path().join("none.png"), 100).is_err());
    }
}
