//! The pictures of a note, small enough to go with a question.

use std::sync::LazyLock;

use anlg_fs_sync_core::FsSyncCore;
use anlg_llm_client::Image;
use base64::{Engine as _, prelude::BASE64_STANDARD};
use image::{DynamicImage, RgbImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::Value;

const MOST: usize = 10;
const LARGEST: usize = 128 * 1024;
const LARGEST_TOGETHER: usize = 768 * 1024;
const LARGEST_SOURCE: usize = 8 * 1024 * 1024;
const LONGEST_SIDE: u32 = 1280;
const SHORTEST_SIDE: u32 = 512;
const QUALITIES: [u8; 4] = [82, 72, 62, 52];

/// A picture that a text shows: a file of the note, or the bytes themselves.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    /// The names that the file can have, the likeliest first.
    File(Vec<String>),
    Inside(Image),
}

/// The pictures of a document, in order.
pub fn pictures_in(document: &Value) -> Vec<Picture> {
    let mut found = Vec::new();
    collect(document, &mut found);
    found
}

fn collect(node: &Value, found: &mut Vec<Picture>) {
    let attrs = &node["attrs"];
    let text = |name: &str| attrs[name].as_str().unwrap_or_default();
    let kind = node["type"].as_str().unwrap_or_default();
    let is_picture = kind == "image"
        || (kind == "fileAttachment"
            && (text("mimeType").starts_with("image/") || media_type(text("src")).is_some()));
    if is_picture {
        let inside = inside(text("src"));
        let names = [
            Some(text("attachmentId").to_owned()),
            file_name(text("src")),
            file_name(text("path")),
        ];
        let names: Vec<_> = names
            .into_iter()
            .flatten()
            .filter(|it| !it.is_empty())
            .collect();
        if let Some(image) = inside {
            found.push(Picture::Inside(image));
        } else if !names.is_empty() {
            found.push(Picture::File(names));
        }
    }
    for child in node["content"].as_array().into_iter().flatten() {
        collect(child, found);
    }
}

/// The pictures of a text in Markdown, or in the editor's format.
pub fn pictures_in_text(text: &str) -> Vec<Picture> {
    static PICTURE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"!\[[^\]]*]\((<[^>]+>|[^)\s]+)(?:\s+"[^"]*")?\)"#).unwrap());
    if text.trim_start().starts_with('{') {
        return serde_json::from_str(text).map_or_else(|_| Vec::new(), |it| pictures_in(&it));
    }
    PICTURE
        .captures_iter(text)
        .filter_map(|found| {
            let src = found[1].trim_matches(['<', '>']);
            inside(src)
                .map(Picture::Inside)
                .or_else(|| Some(Picture::File(vec![file_name(src)?])))
        })
        .collect()
}

/// The name of a file of the app, not of a page on the web.
fn file_name(src: &str) -> Option<String> {
    let src = src.trim();
    let ours = src.starts_with("asset:") || src.starts_with("file:");
    if !ours && (src.contains("://") || !src.replace('\\', "/").contains("/attachments/")) {
        return None;
    }
    let path = percent_decode_str(src)
        .decode_utf8_lossy()
        .replace('\\', "/");
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .map(str::to_owned)
}

fn media_type(name: &str) -> Option<&'static str> {
    let (_, ending) = name.rsplit_once('.')?;
    Some(match ending.to_ascii_lowercase().as_str() {
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        _ => return None,
    })
}

fn inside(src: &str) -> Option<Image> {
    let (kind, data) = src.strip_prefix("data:")?.split_once(";base64,")?;
    let kind = kind.to_ascii_lowercase();
    let media_type = media_type(&kind.replace('/', "."))?;
    let bytes = BASE64_STANDARD.decode(data).ok()?;
    (bytes.len() <= LARGEST_SOURCE).then(|| Image {
        media_type: media_type.into(),
        bytes,
    })
}

/// Reads the pictures of a note, and makes smaller the ones that are too large.
/// Takes a while, so not where others wait.
pub fn read_pictures(files: &FsSyncCore, note: &str, pictures: &[Picture]) -> Vec<Image> {
    let mut read: Vec<(usize, Image)> = Vec::new();
    let mut seen = Vec::new();
    let mut total = 0;
    for index in spread(pictures.len()) {
        let image = match &pictures[index] {
            Picture::Inside(image) => Some(image.clone()),
            Picture::File(names) => names.iter().find_map(|name| {
                let media_type = media_type(name)?.to_owned();
                let bytes = files.attachment_read(note, name).ok()?;
                (bytes.len() <= LARGEST_SOURCE && !seen.contains(name)).then(|| {
                    seen.push(name.clone());
                    Image { media_type, bytes }
                })
            }),
        };
        let room = LARGEST.min(LARGEST_TOGETHER - total);
        let Some(image) = image.and_then(|image| fitted(image, room)) else {
            continue;
        };
        total += image.bytes.len();
        read.push((index, image));
        if read.len() == MOST || total == LARGEST_TOGETHER {
            break;
        }
    }
    read.sort_by_key(|(index, _)| *index);
    read.into_iter().map(|(_, image)| image).collect()
}

/// All of them in order, but first some from every part of a long note.
fn spread(count: usize) -> Vec<usize> {
    if count <= MOST {
        return (0..count).collect();
    }
    let step = |at: usize| (at * (count - 1) + (MOST - 1) / 2) / (MOST - 1);
    let mut order: Vec<_> = (0..MOST).map(step).collect();
    let rest: Vec<_> = (0..count).filter(|index| !order.contains(index)).collect();
    order.extend(rest);
    order
}

fn fitted(source: Image, room: usize) -> Option<Image> {
    if source.bytes.len() <= room {
        return Some(source);
    }
    let picture = image::load_from_memory(&source.bytes).ok()?;
    let mut side = LONGEST_SIDE;
    while side >= SHORTEST_SIDE {
        let smaller = if picture.width().max(picture.height()) > side {
            flat(&picture.resize(side, side, FilterType::Triangle))
        } else {
            flat(&picture)
        };
        for quality in QUALITIES {
            let mut bytes = Vec::new();
            let encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
            smaller.write_with_encoder(encoder).ok()?;
            if bytes.len() <= room {
                let media_type = "image/jpeg".into();
                return Some(Image { media_type, bytes });
            }
        }
        side = side * 3 / 4;
    }
    None
}

/// A JPEG can't be seen through.
fn flat(picture: &DynamicImage) -> RgbImage {
    let picture = picture.to_rgba8();
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [colors @ .., alpha] = picture.get_pixel(x, y).0;
        let alpha = u32::from(alpha);
        image::Rgb(colors.map(|it| ((u32::from(it) * alpha + 255 * (255 - alpha)) / 255) as u8))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const NOTE: &str = "5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33";

    #[test]
    fn the_pictures_of_a_note_are_found_and_made_to_fit() {
        let folder = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(folder.path()).unwrap();
        let files = store.files();
        // Noise doesn't compress.
        let mut seed = 7_u32;
        let noise = RgbImage::from_fn(900, 600, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_be_bytes();
            image::Rgb([a, b, c])
        });
        let mut large = std::io::Cursor::new(Vec::new());
        noise.write_to(&mut large, image::ImageFormat::Png).unwrap();
        let large = files
            .attachment_save(NOTE, large.get_ref(), "large.png")
            .unwrap();
        let document = json!({ "type": "doc", "content": [
            { "type": "image", "attrs": { "attachmentId": large.attachment_id } },
            { "type": "paragraph", "content": [
                { "type": "image", "attrs": { "src": "https://example.com/web.png" } },
                { "type": "image", "attrs": { "src": "data:image/png;base64,AAAA" } },
            ] },
        ] });
        let found = pictures_in(&document);
        assert_eq!(found.len(), 2);
        let read = read_pictures(&files, NOTE, &found);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].media_type, "image/jpeg");
        assert!(read[0].bytes.len() <= LARGEST);
        assert_eq!(read[1].bytes, [0, 0, 0]);

        let text = "![a](https://b.c/d.png) ![e](</x/attachments/my%20file.png>)";
        assert_eq!(
            pictures_in_text(text),
            [Picture::File(vec!["my file.png".into()])]
        );
        let order = spread(40);
        assert_eq!((order.len(), order[0], order[MOST - 1]), (40, 0, 39));
    }
}
