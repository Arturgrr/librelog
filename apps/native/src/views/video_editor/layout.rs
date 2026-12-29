//! The sums of the video editor. The Mac's exporter (`CaptureEditModel.swift`)
//! does the same ones, and both are tested with the same numbers, so the
//! preview shows what the export writes.

use anlg_capture_editor::{Rect, shaped};
use anlg_capture_engine::{Backdrop, VideoClick, VideoClip, VideoEdit, VideoZoom};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    pub fn shorter(self) -> f64 {
        self.width.min(self.height)
    }
}

/// How long a zoom takes to close in, and to open again.
const RAMP: f64 = 600.;
/// The shortest clip or zoom that can be left.
pub const SHORTEST: f64 = 200.;
/// Encoders' limit for a side: 4K.
const LONGEST_SIDE: f64 = 3840.;

pub fn empty_edit(duration: f64) -> VideoEdit {
    VideoEdit {
        clips: vec![VideoClip {
            start_ms: 0.,
            end_ms: duration,
        }],
        backdrop: Backdrop {
            angle: 135.,
            ..Backdrop::default()
        },
        aspect: "auto".into(),
        ..VideoEdit::default()
    }
}

pub fn has_backdrop(backdrop: &Backdrop) -> bool {
    !backdrop.colors.is_empty() || backdrop.image.as_ref().is_some_and(|path| !path.is_empty())
}

pub fn frame_padding(edit: &VideoEdit) -> f64 {
    if has_backdrop(&edit.backdrop) {
        edit.backdrop.padding
    } else {
        0.
    }
}

/// Where the picture goes in the output.
pub fn video_frame(video: Size, output: Size, padding: f64) -> Rect {
    let inset = padding.clamp(0., 0.4) * output.shorter();
    let fit = ((output.width - 2. * inset) / video.width)
        .min((output.height - 2. * inset) / video.height);
    let (width, height) = (video.width * fit, video.height * fit);
    Rect::new(
        (output.width - width) / 2.,
        (output.height - height) / 2.,
        width,
        height,
    )
}

/// The smallest output that holds the video in the shape of the edit.
pub fn output_shape(video: Size, aspect: &str) -> Size {
    let (width, height) = shaped(video.width, video.height, aspect);
    Size { width, height }
}

pub fn ease(value: f64) -> f64 {
    let t = value.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn amount(zoom: &VideoZoom, ms: f64) -> f64 {
    if ms <= zoom.start_ms || ms >= zoom.end_ms {
        return 0.;
    }
    let ramp = RAMP.min((zoom.end_ms - zoom.start_ms) / 2.);
    ease(((ms - zoom.start_ms) / ramp).min((zoom.end_ms - ms) / ramp))
}

pub const WHOLE: Rect = Rect {
    x: 0.,
    y: 0.,
    width: 1.,
    height: 1.,
};

/// The part of the picture that shows at `ms`, 0 to 1 from its corner.
pub fn viewport(zooms: &[VideoZoom], ms: f64) -> Rect {
    let Some(zoom) = zooms
        .iter()
        .find(|zoom| ms > zoom.start_ms && ms < zoom.end_ms)
    else {
        return WHOLE;
    };
    let scale = 1. + (zoom.scale.clamp(1., 5.) - 1.) * amount(zoom, ms);
    aimed(zoom, 1. / scale)
}

/// The part of the picture, with sides of `side`, that a zoom closes in on.
pub fn aimed(zoom: &VideoZoom, side: f64) -> Rect {
    let start = |focus: f64| (focus - side / 2.).max(0.).min(1. - side);
    Rect::new(start(zoom.x), start(zoom.y), side, side)
}

pub fn edited_duration(clips: &[VideoClip]) -> f64 {
    clips.iter().map(|clip| clip.end_ms - clip.start_ms).sum()
}

/// How far into the edited movie the original's `ms` is.
pub fn edited_time(clips: &[VideoClip], ms: f64) -> f64 {
    let mut before = 0.;
    for clip in clips {
        if ms < clip.start_ms {
            return before;
        }
        if ms <= clip.end_ms {
            return before + ms - clip.start_ms;
        }
        before += clip.end_ms - clip.start_ms;
    }
    before
}

/// Where playing goes on from `ms`: there, or the next part that stays; `None`
/// past the last one.
pub fn playable(clips: &[VideoClip], ms: f64) -> Option<f64> {
    clips
        .iter()
        .find(|clip| ms < clip.end_ms)
        .map(|clip| ms.max(clip.start_ms))
}

/// Cuts the clip under `ms` in two; `None` when there is no room.
pub fn split(clips: &[VideoClip], ms: f64) -> Option<Vec<VideoClip>> {
    let at = clips
        .iter()
        .position(|clip| ms - clip.start_ms >= SHORTEST && clip.end_ms - ms >= SHORTEST)?;
    let mut clips = clips.to_vec();
    let end_ms = std::mem::replace(&mut clips[at].end_ms, ms);
    clips.insert(
        at + 1,
        VideoClip {
            start_ms: ms,
            end_ms,
        },
    );
    Some(clips)
}

/// What has a start and an end on the timeline.
pub trait Span: Clone {
    fn ends(&self) -> (f64, f64);
    fn moved(self, start: f64, end: f64) -> Self;
}

impl Span for VideoClip {
    fn ends(&self) -> (f64, f64) {
        (self.start_ms, self.end_ms)
    }

    fn moved(self, start_ms: f64, end_ms: f64) -> Self {
        Self { start_ms, end_ms }
    }
}

impl Span for VideoZoom {
    fn ends(&self) -> (f64, f64) {
        (self.start_ms, self.end_ms)
    }

    fn moved(self, start_ms: f64, end_ms: f64) -> Self {
        Self {
            start_ms,
            end_ms,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    End,
    All,
}

/// `spans[index]` with an edge, or all of it, moved by `by`: within the movie,
/// clear of its neighbours and no shorter than [`SHORTEST`].
pub fn drag_span<T: Span>(spans: &mut [T], index: usize, part: Part, by: f64, duration: f64) {
    let Some(span) = spans.get(index) else {
        return;
    };
    let (mut start, mut end) = span.ends();
    let before = index.checked_sub(1).and_then(|at| spans.get(at));
    let low = before.map_or(0., |span| span.ends().1);
    let high = spans.get(index + 1).map_or(duration, |span| span.ends().0);
    let clamp = |value: f64, min: f64, max: f64| value.max(min).min(min.max(max));
    match part {
        Part::Start => start = clamp(start + by, low, end - SHORTEST),
        Part::End => end = clamp(end + by, start + SHORTEST, high),
        Part::All => {
            let length = end - start;
            start = clamp(start + by, low, high - length);
            end = start + length;
        }
    }
    spans[index] = span.clone().moved(start, end);
}

/// A zoom at `ms`, and its place among the others; `None` where another one is
/// in the way.
pub fn add_zoom(
    zooms: &[VideoZoom],
    ms: f64,
    duration: f64,
    (x, y): (f64, f64),
) -> Option<(Vec<VideoZoom>, usize)> {
    if zooms
        .iter()
        .any(|zoom| ms >= zoom.start_ms && ms < zoom.end_ms)
    {
        return None;
    }
    let index = zooms.iter().take_while(|zoom| zoom.start_ms <= ms).count();
    let next = zooms.get(index).map_or(duration, |zoom| zoom.start_ms);
    let before = index
        .checked_sub(1)
        .map_or(0., |before| zooms[before].end_ms);
    let end_ms = (ms + 2500.).min(next);
    let start_ms = ms.min(end_ms - 1000.).max(before);
    if end_ms - start_ms < SHORTEST {
        return None;
    }
    let mut zooms = zooms.to_vec();
    zooms.insert(
        index,
        VideoZoom {
            start_ms,
            end_ms,
            scale: 2.,
            x,
            y,
        },
    );
    Some((zooms, index))
}

/// Clicks this close in time belong to one zoom.
const TOGETHER: f64 = 2500.;
/// And this close on the picture.
const NEAR: f64 = 0.3;

/// Zooms on where the person clicked: each starts a little before its first
/// click and stays a moment after its last.
pub fn zooms_on_clicks(clicks: &[VideoClick], duration: f64) -> Vec<VideoZoom> {
    let mut clicks = clicks.to_vec();
    clicks.sort_by_key(|click| click.t_ms);
    let mut groups: Vec<Vec<VideoClick>> = Vec::new();
    for click in clicks {
        let together = groups.last_mut().filter(|group| {
            let (first, last) = (group[0], group[group.len() - 1]);
            f64::from(click.t_ms - last.t_ms) < TOGETHER
                && (click.x - first.x).hypot(click.y - first.y) < NEAR
        });
        match together {
            Some(group) => group.push(click),
            None => groups.push(vec![click]),
        }
    }
    let mut zooms: Vec<VideoZoom> = Vec::new();
    for group in groups {
        let free = zooms.last().map_or(0., |zoom| zoom.end_ms);
        let start_ms = (f64::from(group[0].t_ms) - 800.).max(free);
        let end_ms = (f64::from(group[group.len() - 1].t_ms) + 1500.).min(duration);
        if end_ms - start_ms < 1000. {
            continue;
        }
        let mean =
            |axis: fn(&VideoClick) -> f64| group.iter().map(axis).sum::<f64>() / group.len() as f64;
        zooms.push(VideoZoom {
            start_ms,
            end_ms,
            scale: 1.8,
            x: mean(|click| click.x),
            y: mean(|click| click.y),
        });
    }
    zooms
}

/// The export's pixels: even sides, `lines` at most, never grown.
pub fn output_size(video: Size, aspect: &str, lines: Option<u32>) -> (u32, u32) {
    let size = output_shape(video, aspect);
    // A tall movie's "1080p" is its shorter side.
    let factor = lines
        .map_or(1., |lines| f64::from(lines) / size.shorter())
        .min(LONGEST_SIDE / size.width.max(size.height))
        .min(1.);
    let even = |value: f64| ((value * factor / 2.).round() * 2.).max(2.) as u32;
    (even(size.width), even(size.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.005
    }

    fn clip(start_ms: f64, end_ms: f64) -> VideoClip {
        VideoClip { start_ms, end_ms }
    }

    fn click(t_ms: u32, x: f64, y: f64) -> VideoClick {
        VideoClick { t_ms, x, y }
    }

    // The first two are the same cases as `CaptureEditModelTests.swift`.
    #[test]
    fn centres_the_picture_inside_its_padding() {
        let frame = video_frame(Size::new(1600., 1000.), Size::new(1920., 1080.), 0.1);
        assert!(near(frame.height, 864.) && near(frame.width, 1382.4));
        assert!(near(frame.x, 268.8) && near(frame.y, 108.));
    }

    #[test]
    fn closes_a_zoom_in_holds_and_opens_again_without_leaving_the_picture() {
        let zooms = [VideoZoom {
            start_ms: 1000.,
            end_ms: 4000.,
            scale: 2.,
            x: 0.9,
            y: 0.5,
        }];
        assert_eq!(viewport(&zooms, 500.), WHOLE);
        let held = viewport(&zooms, 2500.);
        assert!(near(held.width, 0.5) && near(held.x, 0.5) && near(held.y, 0.25));
        assert!(near(viewport(&zooms, 1300.).width, 1. / 1.5));
        assert!(near(viewport(&zooms, 3700.).width, 1. / 1.5));
    }

    #[test]
    fn plays_only_what_stays() {
        let clips = [clip(1000., 2000.), clip(5000., 6000.)];
        let next = [0., 2000., 5500., 6000.].map(|ms| playable(&clips, ms));
        assert_eq!(next, [Some(1000.), Some(5000.), Some(5500.), None]);
        assert_eq!(edited_time(&clips, 5500.), 1500.);
        assert_eq!(edited_time(&clips, 3000.), 1000.);
        assert_eq!(edited_duration(&clips), 2000.);
    }

    #[test]
    fn splits_a_clip_and_keeps_dragged_edges_clear_of_its_neighbours() {
        let clips = split(&[clip(0., 5000.)], 2000.).unwrap();
        assert_eq!(clips, [clip(0., 2000.), clip(2000., 5000.)]);
        assert_eq!(split(&clips, 2100.), None);
        let dragged = |index, part, by| {
            let mut clips = clips.clone();
            drag_span(&mut clips, index, part, by, 5000.);
            clips
        };
        assert_eq!(dragged(1, Part::Start, -900.), clips);
        assert_eq!(dragged(0, Part::End, -5000.)[0].end_ms, 200.);
        assert_eq!(dragged(1, Part::End, 900.), clips);
    }

    #[test]
    fn zooms_once_on_clicks_made_together_and_never_over_another_zoom() {
        let clicks = [
            click(2000, 0.2, 0.2),
            click(3000, 0.3, 0.2),
            click(4000, 0.9, 0.9),
        ];
        let zooms = zooms_on_clicks(&clicks, 10_000.);
        let ends: Vec<_> = zooms.iter().map(Span::ends).collect();
        assert_eq!(ends, [(1200., 4500.), (4500., 5500.)]);
        assert!(near(zooms[0].x, 0.25));
        assert_eq!(add_zoom(&zooms, 2000., 10_000., (0., 0.)), None);
        let (added, index) = add_zoom(&zooms, 6000., 10_000., (0., 0.)).unwrap();
        assert_eq!((added.len(), index), (3, 2));
        let (first, index) = add_zoom(&zooms, 0., 10_000., (0., 0.)).unwrap();
        assert_eq!((first[0].ends(), index), ((0., 1200.), 0));
    }

    #[test]
    fn sizes_the_export_by_its_shape_its_lines_and_what_encoders_take() {
        let video = Size::new(2880., 1800.);
        assert_eq!(output_size(video, "auto", Some(1080)), (1728, 1080));
        assert_eq!(output_size(video, "9:16", Some(1080)), (1080, 1920));
        let large = Size::new(5120., 2880.);
        assert_eq!(output_size(large, "auto", None), (3840, 2160));
    }
}
