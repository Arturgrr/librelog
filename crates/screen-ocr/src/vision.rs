//! Apple's Vision. The request's options are Hex's at 96d8ed31 (`src/screenshot_ocr.swift`), MIT,
//! Copyright (c) 2026 Christopher Langton.

use std::time::Instant;

use image::RgbaImage;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::CFData;
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use crate::{Error, Rect, TextLine};

pub fn available() -> Result<(), Error> {
    Ok(())
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Failed(error.to_string())
}

fn picture(image: &RgbaImage) -> Option<objc2_core_foundation::CFRetained<CGImage>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let data = CFData::from_bytes(image.as_raw());
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let space = CGColorSpace::new_device_rgb()?;
    unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            Some(&space),
            CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// Vision has no deadline of its own, and usually answers in well under a second: a late answer
/// is dropped rather than waited out by a second reader.
pub fn recognize(
    image: &RgbaImage,
    languages: &[String],
    deadline: Instant,
) -> Result<Vec<TextLine>, Error> {
    let (width, height) = (image.width() as f32, image.height() as f32);
    let lines = autoreleasepool(|_| {
        let picture = picture(image).ok_or_else(|| failed("the picture could not be read"))?;
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        // Names, addresses and code are kept as they are, not spell-checked.
        request.setUsesLanguageCorrection(false);
        request.setAutomaticallyDetectsLanguage(true);
        if !languages.is_empty() {
            let supported = unsafe { request.supportedRecognitionLanguagesAndReturnError() }
                .map(|supported| supported.to_vec())
                .unwrap_or_default();
            let known: Vec<Retained<NSString>> = languages
                .iter()
                .filter_map(|wanted| {
                    let code = wanted.split(['-', '_']).next()?.to_lowercase();
                    supported
                        .iter()
                        .find(|tag| {
                            tag.to_string()
                                .split('-')
                                .next()
                                .is_some_and(|tag| tag.eq_ignore_ascii_case(&code))
                        })
                        .cloned()
                })
                .collect();
            if !known.is_empty() {
                request.setRecognitionLanguages(&NSArray::from_retained_slice(&known));
            }
        }
        let handler = unsafe {
            VNImageRequestHandler::initWithCGImage_options(
                VNImageRequestHandler::alloc(),
                &picture,
                &NSDictionary::new(),
            )
        };
        let base: Retained<VNRequest> = Retained::into_super(Retained::into_super(request.clone()));
        handler
            .performRequests_error(&NSArray::from_retained_slice(&[base]))
            .map_err(|error| failed(error.localizedDescription()))?;
        let mut lines = Vec::new();
        for found in request.results().iter().flat_map(|found| found.iter()) {
            let Some(best) = found.topCandidates(1).firstObject() else {
                continue;
            };
            // From 0 to 1 with its origin at the bottom left.
            let place = unsafe { found.boundingBox() };
            let (x, y) = (place.origin.x as f32, place.origin.y as f32);
            let (w, h) = (place.size.width as f32, place.size.height as f32);
            lines.push(TextLine {
                text: best.string().to_string(),
                rect: Rect {
                    x: x * width,
                    y: (1.0 - y - h) * height,
                    width: w * width,
                    height: h * height,
                },
                confidence: Some(best.confidence()),
            });
        }
        Ok(lines)
    })?;
    if Instant::now() > deadline {
        return Err(Error::TimedOut);
    }
    Ok(lines)
}
