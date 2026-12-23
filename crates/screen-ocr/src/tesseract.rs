//! The system's Tesseract, run as a child: the picture goes in on stdin and the words come back
//! on stdout, so neither touches the disk. The child's handling is ported from Hex at
//! 96d8ed31 (`src/screenshot_ocr/tesseract.rs`), MIT, Copyright (c) 2026 Christopher Langton.
//!
//! It is the engine here because distributions package it with a file for each language, accents
//! included, and it reads a window in about half a second; bundled ONNX models would need a
//! detector, their own post-processing and a file for each script.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use image::imageops::{self, FilterType};
use image::{GrayImage, RgbaImage};

use crate::{Error, Rect, TextLine};

const PROGRAM: &str = "tesseract";
const POLL: Duration = Duration::from_millis(10);
/// Interface text is around 13 px tall, and Tesseract is trained on about 30: a picture up to
/// this wide is doubled.
const DOUBLED_UP_TO: u32 = 2000;
/// Words Tesseract itself doubts are mostly icons read as letters.
const LEAST_CONFIDENCE: f32 = 40.0;

const INSTALL: &str = "Reading text from the screen needs Tesseract: on Fedora `sudo dnf install tesseract tesseract-langpack-por`, on Debian or Ubuntu `sudo apt install tesseract-ocr tesseract-ocr-por`.";

pub fn available() -> Result<(), Error> {
    binary()
        .map(drop)
        .ok_or_else(|| Error::Unavailable(INSTALL.into()))
}

fn binary() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let standard = ["/usr/local/bin", "/usr/bin", "/run/current-system/sw/bin"].map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(standard)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(|file| {
            file.metadata()
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        })
}

/// The language data installed, once it has any.
fn installed(program: &PathBuf) -> &'static [String] {
    static INSTALLED: OnceLock<Vec<String>> = OnceLock::new();
    if let Some(known) = INSTALLED.get() {
        return known;
    }
    let mut command = Command::new(program);
    command.arg("--list-langs");
    let listed = run(command, Vec::new(), Instant::now() + Duration::from_secs(5))
        .map(|output| languages_listed(&output))
        .unwrap_or_default();
    if listed.is_empty() {
        return &[];
    }
    INSTALLED.get_or_init(|| listed)
}

fn languages_listed(output: &str) -> Vec<String> {
    output
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != "osd")
        .map(str::to_owned)
        .collect()
}

/// Tesseract's names for `wanted`, of those `installed`, with English for the names and code
/// most screens show. None leaves Tesseract its own default.
fn languages(wanted: &[String], installed: &[String]) -> Option<String> {
    let names: HashMap<&str, &str> = HashMap::from([
        ("ar", "ara"),
        ("bg", "bul"),
        ("ca", "cat"),
        ("cs", "ces"),
        ("da", "dan"),
        ("de", "deu"),
        ("el", "ell"),
        ("en", "eng"),
        ("es", "spa"),
        ("et", "est"),
        ("fi", "fin"),
        ("fr", "fra"),
        ("he", "heb"),
        ("hi", "hin"),
        ("hr", "hrv"),
        ("hu", "hun"),
        ("id", "ind"),
        ("it", "ita"),
        ("ja", "jpn"),
        ("ko", "kor"),
        ("lt", "lit"),
        ("lv", "lav"),
        ("nl", "nld"),
        ("no", "nor"),
        ("pl", "pol"),
        ("pt", "por"),
        ("ro", "ron"),
        ("ru", "rus"),
        ("sk", "slk"),
        ("sl", "slv"),
        ("sv", "swe"),
        ("th", "tha"),
        ("tr", "tur"),
        ("uk", "ukr"),
        ("vi", "vie"),
        ("zh", "chi_sim"),
    ]);
    let mut chosen: Vec<&str> = Vec::new();
    let code = |tag: &String| tag.split(['-', '_']).next().unwrap_or("").to_lowercase();
    let wanted = wanted.iter().map(code).chain(["en".to_owned()]);
    for name in wanted.filter_map(|code| names.get(code.as_str()).copied()) {
        if installed.iter().any(|have| have == name) && !chosen.contains(&name) {
            chosen.push(name);
        }
    }
    // More than a few make it slower, and worse.
    chosen.truncate(3);
    (!chosen.is_empty()).then(|| chosen.join("+"))
}

pub fn recognize(
    image: &RgbaImage,
    wanted: &[String],
    deadline: Instant,
) -> Result<Vec<TextLine>, Error> {
    let program = binary().ok_or_else(|| Error::Unavailable(INSTALL.into()))?;
    let (picture, scale) = prepared(image);
    let mut command = Command::new(&program);
    command.args(["stdin", "stdout"]);
    // Text anywhere, in no particular order: a screen is not a page.
    command.args(["--psm", "11"]);
    let installed = installed(&program);
    if installed.is_empty() {
        return Err(Error::Unavailable(INSTALL.into()));
    }
    // Without English or a wanted one, whatever there is.
    let chosen = languages(wanted, installed).unwrap_or_else(|| installed[0].clone());
    command.args(["-l", &chosen, "tsv"]);
    let output = run(command, pgm(&picture), deadline)?;
    Ok(lines(&output, scale))
}

/// The picture as Tesseract reads it best: grey, dark on light, and large enough.
fn prepared(image: &RgbaImage) -> (GrayImage, f32) {
    let mut grey = imageops::grayscale(image);
    let sum: u64 = grey.pixels().map(|pixel| u64::from(pixel.0[0])).sum();
    if sum / (u64::from(grey.width()) * u64::from(grey.height())).max(1) < 110 {
        imageops::invert(&mut grey);
    }
    if grey.width() > DOUBLED_UP_TO {
        return (grey, 1.0);
    }
    let (width, height) = grey.dimensions();
    let doubled = imageops::resize(&grey, width * 2, height * 2, FilterType::CatmullRom);
    (doubled, 2.0)
}

fn pgm(image: &GrayImage) -> Vec<u8> {
    let mut bytes = format!("P5\n{} {}\n255\n", image.width(), image.height()).into_bytes();
    bytes.extend_from_slice(image.as_raw());
    bytes
}

/// The words of Tesseract's TSV put back into lines. Its columns: level, page, block, paragraph,
/// line, word, left, top, width, height, confidence, text.
fn lines(tsv: &str, scale: f32) -> Vec<TextLine> {
    let mut lines: Vec<TextLine> = Vec::new();
    let mut words: Vec<f32> = Vec::new();
    let mut last = None;
    for row in tsv.lines().skip(1) {
        let cells: Vec<&str> = row.splitn(12, '\t').collect();
        let [
            level,
            page,
            block,
            paragraph,
            line,
            _,
            left,
            top,
            width,
            height,
            confidence,
            text,
        ] = cells[..]
        else {
            continue;
        };
        let text = text.trim();
        let confidence: f32 = confidence.parse().unwrap_or(-1.0);
        if level != "5" || text.is_empty() || confidence < LEAST_CONFIDENCE {
            continue;
        }
        let number = |cell: &str| cell.parse::<f32>().unwrap_or(0.0) / scale;
        let rect = Rect {
            x: number(left),
            y: number(top),
            width: number(width),
            height: number(height),
        };
        let place = (page, block, paragraph, line);
        match lines.last_mut() {
            Some(current) if last == Some(place) => {
                current.text.push(' ');
                current.text.push_str(text);
                current.rect = current.rect.union(rect);
                words.push(confidence);
                current.confidence = Some(words.iter().sum::<f32>() / words.len() as f32 / 100.0);
            }
            _ => {
                words = vec![confidence];
                lines.push(TextLine {
                    text: text.to_owned(),
                    rect,
                    confidence: Some(confidence / 100.0),
                });
            }
        }
        last = Some(place);
    }
    lines
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Failed(error.to_string())
}

/// Ends the child however the caller leaves.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run(mut command: Command, input: Vec<u8>, deadline: Instant) -> Result<String, Error> {
    // One thread: Tesseract's own threads fight over the cores and make it many times slower
    // on a busy computer.
    command.env("OMP_THREAD_LIMIT", "1");
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let mut child = Running(child);
    let (Some(mut stdin), Some(mut stdout)) = (child.0.stdin.take(), child.0.stdout.take()) else {
        return Err(failed("no pipes"));
    };
    // Tesseract may stop early; its exit says why.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        stdout.read_to_end(&mut text).map(|_| text)
    });
    let status = loop {
        if let Some(status) = child.0.try_wait().map_err(failed)? {
            break status;
        }
        if Instant::now() >= deadline {
            return Err(Error::TimedOut);
        }
        std::thread::sleep(POLL);
    };
    let _ = writer.join();
    let output = reader
        .join()
        .map_err(|_| failed("its output could not be read"))?
        .map_err(failed)?;
    if !status.success() {
        return Err(failed(status));
    }
    String::from_utf8(output).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_put_back_into_lines_at_the_pictures_own_size() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t2560\t1440\t-1\t\n\
            5\t1\t1\t1\t1\t1\t80\t60\t40\t30\t96.0\tAna\n\
            5\t1\t1\t1\t1\t2\t130\t60\t60\t32\t90.0\tSouza\n\
            5\t1\t1\t1\t1\t3\t200\t60\t20\t30\t12.0\t|\n\
            5\t1\t2\t1\t1\t1\t80\t200\t70\t30\t88.0\tFalando\n";
        let read = lines(tsv, 2.0);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].text, "Ana Souza");
        assert_eq!(
            read[0].rect,
            Rect {
                x: 40.0,
                y: 30.0,
                width: 55.0,
                height: 16.0
            }
        );
        assert!((read[0].confidence.unwrap() - 0.93).abs() < 0.001);
        assert_eq!(read[1].text, "Falando");
    }

    #[test]
    fn only_installed_languages_are_asked_for() {
        let installed = ["eng", "por"].map(str::to_owned);
        let wanted = ["pt-BR", "ja"].map(str::to_owned);
        assert_eq!(languages(&wanted, &installed).as_deref(), Some("por+eng"));
        assert_eq!(languages(&wanted, &["spa".to_owned()]), None);
    }
}
