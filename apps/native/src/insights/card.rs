use anyhow::Context as _;
use resvg::{tiny_skia, usvg};

const WIDTH: u32 = 1200;
const HEIGHT: u32 = 630;
const PADDING: u32 = 64;

const FONTS: [&[u8]; 2] = [
    include_bytes!("../../assets/fonts/Inter_400Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter_600SemiBold.ttf"),
];

pub struct CardSection {
    pub heading: String,
    /// The name and the value of up to four figures.
    pub metrics: Vec<(String, String)>,
}

/// A picture to share, made only of totals: it has no titles, names, apps nor
/// text of meetings or dictations.
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<CardSection>,
    pub footer: String,
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn text(x: u32, y: u32, value: &str, size: u32, weight: u32, fill: &str) -> String {
    format!(
        r#"<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" fill="{fill}">{}</text>"#,
        escaped(value)
    )
}

impl Card {
    pub fn svg(&self) -> String {
        let mut parts = vec![
            format!(r##"<rect width="{WIDTH}" height="{HEIGHT}" rx="32" fill="#111113"/>"##),
            text(PADDING, 104, &self.title, 48, 600, "#fafafa"),
            text(PADDING, 148, &self.subtitle, 24, 400, "#a1a1aa"),
        ];
        let column = (WIDTH - PADDING * 2) / 4;
        for (row, section) in (0..2).zip(&self.sections) {
            let top = 220 + row * 170;
            let heading = section.heading.to_uppercase();
            parts.push(text(PADDING, top, &heading, 18, 600, "#71717a"));
            for (at, (label, value)) in (0..4).zip(&section.metrics) {
                let x = PADDING + at * column;
                parts.push(text(x, top + 64, value, 52, 600, "#fafafa"));
                parts.push(text(x, top + 100, label, 20, 400, "#a1a1aa"));
            }
        }
        parts.push(text(PADDING, HEIGHT - 48, &self.footer, 20, 400, "#71717a"));
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" font-family="Inter, -apple-system, 'Segoe UI', sans-serif">{}</svg>"#,
            parts.concat()
        )
    }

    /// The card as it looks, with the font of the app.
    pub fn picture(&self) -> anyhow::Result<image::RgbaImage> {
        let mut options = usvg::Options::default();
        for font in FONTS {
            options.fontdb_mut().load_font_data(font.to_vec());
        }
        let tree = usvg::Tree::from_str(&self.svg(), &options)?;
        let mut pixels = tiny_skia::Pixmap::new(WIDTH, HEIGHT).context("no room for the card")?;
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        let bytes = pixels
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect();
        image::RgbaImage::from_raw(WIDTH, HEIGHT, bytes).context("the card has another size")
    }
}
