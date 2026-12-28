//! The HUD's picture: the scope and the live text beside it. It is the root of
//! the HUD's window, which advances it; a test draws it the same way.

use std::sync::Arc;

use anlg_dictation_engine::hud::{HudAppearance, HudEvent};
use gpui::{
    App, Bounds, Context, Corners, Div, Hsla, Pixels, RenderImage, Rgba, SharedString, TextRun,
    Window, canvas, div, font, point, prelude::*, px, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::{
    model::Model,
    paint::{self, Palette},
    place,
};
use crate::ui::theme::{SANS, is_dark, radius};

/// Shown in the live text's place for as long as a cancel waits for its second
/// press, or a spoken send for Escape.
const NOTICE_VISIBLE: f64 = 3.;
const TEXT_SIZE: f32 = 13.;
/// The plate of the live text: its height, its widest, and its sides.
const TEXT_HEIGHT: f32 = 32.;
const TEXT_WIDTH: f32 = 552.;
const TEXT_SIDES: f32 = 14.;
/// From the scope's middle to the near edge of the live text.
const TEXT_GAP: f32 = 19.;
/// More than ever fits, so a long dictation is not measured whole.
const MOST_SHOWN: usize = 400;
const TENTATIVE: u32 = 0x808080;

/// The words beside the scope: the stable ones and the tentative ones.
type Words = (SharedString, SharedString);

#[derive(Default)]
pub struct Indicator {
    model: Model,
    /// Seconds since this was made, as it was told.
    now: f64,
    stable: String,
    tentative: String,
    notice: Option<(String, f64)>,
    /// The look this dictation's settings chose; none for the usual one.
    look: Option<HudAppearance>,
    bottom: bool,
    /// The words as they fit, until they change.
    words: Option<Option<Words>>,
    picture: Option<Arc<RenderImage>>,
}

impl Indicator {
    pub fn tell(&mut self, event: &HudEvent, cx: &mut Context<Self>) {
        match event {
            HudEvent::Preview { stable, tentative } => {
                self.stable.clone_from(stable);
                self.tentative.clone_from(tentative);
            }
            HudEvent::Notice { text } => {
                self.notice = Some((text.clone(), self.now + NOTICE_VISIBLE));
            }
            event => {
                if let HudEvent::Started { appearance, .. } = event {
                    self.look = *appearance;
                    self.stable.clear();
                    self.tentative.clear();
                }
                // A notice outlives the recording only while its text is on
                // the way.
                if !matches!(event, HudEvent::Processing) {
                    self.notice = None;
                }
                let still = self.reduces_motion(cx);
                self.model.handle(event, self.now, still);
            }
        }
        self.words = None;
        cx.notify();
    }

    pub fn hear(&mut self, rms: f32) {
        self.model.meter(rms);
    }

    /// Whether the live text goes above the scope.
    pub fn set_bottom(&mut self, bottom: bool, cx: &mut Context<Self>) {
        if self.bottom != bottom {
            self.bottom = bottom;
            cx.notify();
        }
    }

    /// Advances by `time` seconds. False once there is nothing left to show.
    pub fn advance(&mut self, time: f64, cx: &mut Context<Self>) -> bool {
        self.now += time;
        let before = self.model.notice().is_some();
        let still = self.reduces_motion(cx);
        self.model.step(self.now, time, still);
        let over = self
            .notice
            .as_ref()
            .is_some_and(|(_, until)| self.now >= *until);
        if over {
            self.notice = None;
        }
        if over || before != self.model.notice().is_some() {
            self.words = None;
        }
        cx.notify();
        self.model.active()
    }

    fn reduces_motion(&self, cx: &App) -> bool {
        cx.reduce_motion() || self.look.is_some_and(|look| look.reduce_motion)
    }

    /// What goes beside the scope now, before it is cut.
    fn said(&self) -> Option<(&str, &str)> {
        if let Some(ending) = self.model.notice() {
            return Some((ending, ""));
        }
        if let Some((notice, _)) = &self.notice {
            return Some((notice, ""));
        }
        let stable = self.stable.trim();
        let tentative = if stable.is_empty() {
            self.tentative.trim_start()
        } else {
            &self.tentative
        };
        let any = !stable.is_empty() || !tentative.trim().is_empty();
        (self.model.recording() && any).then_some((stable, tentative))
    }

    fn words(&mut self, window: &Window) -> Option<Words> {
        if let Some(words) = &self.words {
            return words.clone();
        }
        let words = self.said().map(|(stable, tentative)| {
            let fits = |text: &str| {
                let run = TextRun {
                    len: text.len(),
                    font: font(SANS),
                    color: Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(
                    SharedString::from(text.replace('\n', " ")),
                    px(TEXT_SIZE),
                    &[run],
                    None,
                );
                line.width() <= px(TEXT_WIDTH - 2. * TEXT_SIDES)
            };
            let (stable, tentative) = newest(stable, tentative, fits);
            let line = |text: String| SharedString::from(text.replace('\n', " "));
            (line(stable), line(tentative))
        });
        self.words = Some(words.clone());
        words
    }

    fn live_text(&self, words: Words, colors: Palette, scale: f32, window: &Window) -> Div {
        let border = if window.scale_factor() < 2. { 1. } else { 0.5 };
        let text = Palette::new(is_dark(window), None).strong;
        div()
            .flex()
            .items_center()
            .h(px(TEXT_HEIGHT * scale))
            .px(px(TEXT_SIDES * scale))
            .rounded(radius::FULL)
            .border(px(border))
            .border_color(tone(colors.rim.0, colors.rim.1))
            .bg(tone(colors.plate, 1.))
            .font_family(SANS)
            .text_size(px(TEXT_SIZE * scale))
            .line_height(px(TEXT_SIZE * 1.25 * scale))
            .text_color(tone(text, 1.))
            .whitespace_nowrap()
            .child(words.0)
            .when(!words.1.is_empty(), |view| {
                view.child(div().text_color(gpui::rgb(TENTATIVE)).child(words.1))
            })
    }
}

fn tone([r, g, b]: [f32; 3], a: f32) -> Rgba {
    Rgba { r, g, b, a }
}

/// One line that fits: the newest words stay and the start gives way with "…".
fn newest(stable: &str, tentative: &str, fits: impl Fn(&str) -> bool) -> (String, String) {
    let full = format!("{stable}{tentative}");
    let mut starts: Vec<usize> = full.grapheme_indices(true).map(|(at, _)| at).collect();
    starts.push(full.len());
    let mut low = starts.len().saturating_sub(MOST_SHOWN + 1);
    let shown = |cut: usize| {
        let lead = if cut > 0 { "…" } else { "" };
        format!("{lead}{}", &full[cut..])
    };
    if low > 0 || !fits(&full) {
        low = low.max(1);
        let mut high = starts.len() - 1;
        while low < high {
            let middle = (low + high) / 2;
            if fits(&shown(starts[middle])) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
    }
    let cut = starts[low.min(starts.len() - 1)];
    if cut < stable.len() {
        let lead = shown(cut).len() - (full.len() - cut);
        let split = lead + stable.len() - cut;
        let mut words = shown(cut);
        let tentative = words.split_off(split);
        (words, tentative)
    } else {
        (String::new(), shown(cut))
    }
}

impl Render for Indicator {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let words = self.words(window);
        let scale = place::scale(self.look);
        let opacity = self
            .look
            .map_or(1., |look| f32::from(look.opacity.min(100)) / 100.);
        let color = self.look.and_then(|look| look.color);
        let colors = Palette::new(is_dark(window), color);
        let density = window.scale_factor();
        let frame = paint::draw(&self.model.scope, colors, density * scale, opacity);
        let (width, height) = frame.buffer().dimensions();
        let extent = size(width as f32 / density, height as f32 / density);
        let picture = Arc::new(RenderImage::new(vec![frame]));
        // The frame before stays until this one is in GPUI's atlas, or the
        // atlas would let go of its texture and make another for each frame.
        let mut before = self.picture.replace(picture.clone());
        let middle = place::plate_middle(scale);
        let middle = if self.bottom {
            window.viewport_size().height.as_f32() - middle
        } else {
            middle
        };
        let text = if self.bottom {
            middle - (TEXT_GAP + TEXT_HEIGHT) * scale
        } else {
            middle + TEXT_GAP * scale
        };
        div()
            .size_full()
            .relative()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<Pixels>, (), window, _| {
                        let center = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.;
                        let on_pixel = |at: f32| px((at * density).round() / density);
                        let bounds = Bounds::new(
                            point(
                                on_pixel(center - extent.width / 2.),
                                on_pixel(middle - extent.height / 2.),
                            ),
                            size(px(extent.width), px(extent.height)),
                        );
                        let drawn = window.paint_image(
                            bounds,
                            bounds,
                            Corners::default(),
                            picture,
                            0,
                            false,
                        );
                        if let Err(error) = drawn {
                            tracing::warn!(%error, "could not draw the dictation indicator");
                        }
                        if let Some(before) = before.take() {
                            let _ = window.drop_image(before);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .when_some(words, |view, words| {
                view.child(
                    div()
                        .absolute()
                        .top(px(text))
                        .w_full()
                        .flex()
                        .justify_center()
                        .opacity(opacity)
                        .child(self.live_text(words, colors, scale, window)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(stable: &str, tentative: &str, room: usize) -> (String, String) {
        newest(stable, tentative, |text| text.chars().count() <= room)
    }

    #[test]
    fn the_newest_words_stay_and_the_start_gives_way() {
        let words = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(cut("one two", " three", 40), words("one two", " three"));
        assert_eq!(cut("one two", " three", 10), words("…two", " three"));
        // Only tentative words fit: they carry the mark.
        assert_eq!(cut("one two", " three", 5), words("", "…hree"));
        assert_eq!(cut("ação útil", "", 5), words("…útil", ""));
        let long = "word ".repeat(1000);
        assert_eq!(cut(&long, "end", 9), words("…word ", "end"));
    }
}
