//! What a recording kept beside its movie, as the preview shows it. The Mac's
//! exporter (`CaptureTracks.swift`) does the same sums, and both are tested
//! with the same numbers, so the preview shows what the export writes.

use anlg_capture_engine::{
    CameraMove, CameraPlace, VideoClick, VideoEdit, VideoKeyPress, VideoParts, VideoVolumes,
};

use super::layout::{Size, ease};

const CLICK_MS: f64 = 500.;
/// Shares of the picture's shorter side, and how dark things are.
const RING_RADIUS: (f64, f64) = (0.012, 0.034);
pub const RING_LINE: f64 = 0.005;
pub const RING_ALPHA: f64 = 0.9;
pub const RING_EDGE: f64 = 0.4;
const KEYS_MS: f64 = 1400.;
const KEYS_FADE_MS: f64 = 250.;
pub const KEYS_SIZE: f64 = 0.045;
pub const KEYS_BELOW: f64 = 0.06;
pub const KEYS_ALPHA: f64 = 0.72;
/// Shares of the letters' size.
pub const KEYS_PADDING: f64 = 0.45;
pub const KEYS_RADIUS: f64 = 0.4;

/// The clicks that show at `ms` and how far through each is, 0 to 1.
pub fn clicks_at(clicks: &[VideoClick], ms: f64) -> impl Iterator<Item = (VideoClick, f64)> {
    clicks.iter().filter_map(move |click| {
        let age = ms - f64::from(click.t_ms);
        (0. ..CLICK_MS)
            .contains(&age)
            .then_some((*click, age / CLICK_MS))
    })
}

pub fn click_radius(progress: f64) -> f64 {
    let (from, to) = RING_RADIUS;
    from + (to - from) * ease(progress)
}

/// The last shortcut before `ms` while it shows, and its opacity.
pub fn keys_at(presses: &[VideoKeyPress], ms: f64) -> Option<(&[String], f64)> {
    let last = presses.iter().rfind(|press| f64::from(press.t_ms) <= ms)?;
    let left = f64::from(last.t_ms) + KEYS_MS - ms;
    (left > 0.).then(|| (last.keys.as_slice(), (left / KEYS_FADE_MS).min(1.)))
}

/// Where the camera is at `ms`: where the edit put it, else as recorded.
pub fn camera_at(moves: &[CameraMove], fixed: Option<CameraPlace>, ms: f64) -> Option<CameraPlace> {
    fixed.or_else(|| {
        let at = moves.iter().rfind(|moved| f64::from(moved.t_ms) <= ms);
        at.or(moves.first()).map(|moved| moved.place)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTrack {
    Sound,
    Microphone,
    System,
}

impl SoundTrack {
    fn of(self, volumes: &mut VideoVolumes) -> &mut f64 {
        match self {
            Self::Sound => &mut volumes.sound,
            Self::Microphone => &mut volumes.microphone,
            Self::System => &mut volumes.system,
        }
    }
}

/// The sounds that can be set apart: one for a recording without them.
pub fn sound_tracks(parts: &VideoParts) -> &'static [SoundTrack] {
    if parts.microphone.is_some() && parts.system.is_some() {
        &[SoundTrack::Microphone, SoundTrack::System]
    } else {
        &[SoundTrack::Sound]
    }
}

pub fn volume_of(edit: &VideoEdit, track: SoundTrack) -> f64 {
    if edit.muted {
        0.
    } else {
        *track.of(&mut edit.volumes.clone())
    }
}

/// With all the sound off, only the track that is turned up comes back.
pub fn set_volume(edit: &mut VideoEdit, track: SoundTrack, volume: f64) {
    if std::mem::take(&mut edit.muted) {
        edit.volumes = VideoVolumes {
            sound: 0.,
            microphone: 0.,
            system: 0.,
        };
    }
    *track.of(&mut edit.volumes) = volume;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraShape {
    Circle,
    Rounded,
    Square,
    Wide,
}

impl CameraShape {
    /// Its width by its height, and its corners.
    fn sums(self) -> (f64, f64) {
        match self {
            Self::Circle => (1., 0.5),
            Self::Rounded => (1., 0.18),
            Self::Square => (1., 0.),
            Self::Wide => (16. / 9., 0.1),
        }
    }
}

pub fn camera_shape(place: CameraPlace, picture: Size) -> CameraShape {
    let aspect = (place.width * picture.width) / (place.height * picture.height);
    if aspect > 1.3 {
        CameraShape::Wide
    } else if place.radius > 0.4 {
        CameraShape::Circle
    } else if place.radius > 0.05 {
        CameraShape::Rounded
    } else {
        CameraShape::Square
    }
}

pub const SMALLEST: f64 = 0.08;
pub const LARGEST: f64 = 0.9;

pub fn move_camera(place: CameraPlace, dx: f64, dy: f64) -> CameraPlace {
    let fit = |start: f64, length: f64| start.clamp(0., (1. - length).max(0.));
    CameraPlace {
        x: fit(place.x + dx, place.width),
        y: fit(place.y + dy, place.height),
        ..place
    }
}

/// The camera with another `height` (a share of the picture's), around the same
/// centre and never over the picture's edges.
pub fn resize_camera(place: CameraPlace, picture: Size, height: f64) -> CameraPlace {
    let (aspect, _) = camera_shape(place, picture).sums();
    fitted(place, picture, height, aspect, place.radius)
}

pub fn reshape_camera(place: CameraPlace, picture: Size, shape: CameraShape) -> CameraPlace {
    let (aspect, radius) = shape.sums();
    fitted(place, picture, place.height, aspect, radius)
}

fn fitted(place: CameraPlace, picture: Size, height: f64, aspect: f64, radius: f64) -> CameraPlace {
    let tallest = LARGEST.min((LARGEST * picture.width) / (aspect * picture.height));
    let height = height.max(SMALLEST).min(tallest);
    let width = (height * aspect * picture.height) / picture.width;
    let grown = CameraPlace {
        x: place.x + (place.width - width) / 2.,
        y: place.y + (place.height - height) / 2.,
        width,
        height,
        radius,
    };
    move_camera(grown, 0., 0.)
}

#[cfg(test)]
mod tests {
    use super::{super::layout::empty_edit, *};

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.00005
    }

    fn press(t_ms: u32, key: &str) -> VideoKeyPress {
        VideoKeyPress {
            t_ms,
            keys: vec!["⌘".into(), key.into()],
        }
    }

    const CORNER: CameraPlace = CameraPlace {
        x: 0.8,
        y: 0.7,
        width: 0.1,
        height: 0.2,
        radius: 0.5,
    };
    const MIDDLE: CameraPlace = CameraPlace {
        x: 0.4,
        y: 0.4,
        width: 0.2,
        height: 0.2,
        radius: 0.18,
    };

    // The first two cases are the ones of `CaptureTracksTests.swift`.
    #[test]
    fn the_ring_of_a_click_opens_and_the_caption_of_a_shortcut_fades() {
        let clicks =
            [(1000, 0.5, 0.5), (1200, 0., 1.)].map(|(t_ms, x, y)| VideoClick { t_ms, x, y });
        assert_eq!(clicks_at(&clicks, 900.).count(), 0);
        let progress: Vec<_> = clicks_at(&clicks, 1250.).map(|(_, done)| done).collect();
        assert_eq!(progress, [0.5, 0.1]);
        let left: Vec<_> = clicks_at(&clicks, 1500.)
            .map(|(click, _)| click.x)
            .collect();
        assert_eq!(left, [0.]);
        assert!(near(click_radius(0.5), 0.023));

        let keys = [press(1000, "C"), press(2000, "V")];
        assert_eq!(keys_at(&keys, 999.), None);
        assert_eq!(keys_at(&keys, 1500.).unwrap().0, ["⌘", "C"]);
        assert_eq!(keys_at(&keys, 2000.).unwrap().0, ["⌘", "V"]);
        assert!(near(keys_at(&keys, 3275.).unwrap().1, 0.5));
        assert_eq!(keys_at(&keys, 3400.), None);
    }

    #[test]
    fn the_camera_is_where_it_was_or_where_the_edit_puts_it() {
        let moves = [(40, CORNER), (5000, MIDDLE)].map(|(t_ms, place)| CameraMove { t_ms, place });
        assert_eq!(camera_at(&moves, None, 0.), Some(CORNER));
        assert_eq!(camera_at(&moves, None, 4999.), Some(CORNER));
        assert_eq!(camera_at(&moves, None, 5000.), Some(MIDDLE));
        assert_eq!(camera_at(&moves, Some(MIDDLE), 0.), Some(MIDDLE));
        assert_eq!(camera_at(&[], None, 0.), None);
    }

    #[test]
    fn the_camera_keeps_its_shape_as_it_grows_and_stays_on_the_picture() {
        // Twice as wide as tall: 0.1 by 0.2 is a square there.
        let picture = Size::new(2000., 1000.);
        assert_eq!(camera_shape(CORNER, picture), CameraShape::Circle);
        let grown = resize_camera(CORNER, picture, 0.5);
        assert!(near(grown.width, 0.25) && grown.radius == 0.5);
        assert!(grown.x + grown.width <= 1. && grown.y + grown.height <= 1.);
        let wide = reshape_camera(CORNER, picture, CameraShape::Wide);
        assert_eq!(camera_shape(wide, picture), CameraShape::Wide);
        assert!(near(wide.height, 0.2));
        let moved = move_camera(CORNER, 5., -5.);
        assert_eq!((moved.x, moved.y), (0.9, 0.));
    }

    #[test]
    fn each_sound_has_its_volume_and_one_track_has_only_one() {
        let mut parts = VideoParts::default();
        assert_eq!(sound_tracks(&parts), [SoundTrack::Sound]);
        parts.microphone = Some("/m.m4a".into());
        parts.system = Some("/s.m4a".into());
        let both = [SoundTrack::Microphone, SoundTrack::System];
        assert_eq!(sound_tracks(&parts), both);

        let mut edit = empty_edit(1000.);
        edit.muted = true;
        assert_eq!(volume_of(&edit, SoundTrack::Microphone), 0.);
        set_volume(&mut edit, SoundTrack::Microphone, 0.4);
        assert_eq!(both.map(|track| volume_of(&edit, track)), [0.4, 0.]);
    }
}
