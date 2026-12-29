use std::{
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    num::NonZero,
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

use anlg_audio::{AudioProvider, CaptureConfig, CaptureFrame, CaptureStream, Error};
use futures::stream;
use rodio::mixer::mixer;
use serde_json::{Value, json};

use super::{Output, OutputOf};

const RATE: u32 = 16_000;

/// A sound card that nobody hears and that plays faster than the real ones.
pub fn silent() -> OutputOf {
    OutputOf(|| {
        let (input, mut sound) = mixer(NonZero::<u16>::MIN, NonZero::new(RATE).unwrap());
        let open = Arc::new(());
        let still_open = Arc::downgrade(&open);
        std::thread::spawn(move || {
            while still_open.strong_count() > 0 {
                for _ in 0..RATE / 20 {
                    sound.next();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Ok(Output {
            mixer: input,
            stream: Box::new(open),
        })
    })
}

/// Writes a call as a WAV file: a tone that comes and goes on each side.
pub fn write_call(path: &Path, seconds: u32) -> io::Result<()> {
    let samples: Vec<i16> = (0..RATE * seconds)
        .flat_map(|at| {
            let time = at as f32 / RATE as f32;
            let tone = (time * 180. * std::f32::consts::TAU).sin();
            let level = |pace: f32| {
                let phrase = (time * pace).sin().max(0.);
                phrase * (0.35 + 0.65 * (time * pace * 7.3).sin().abs())
            };
            [level(0.9), level(-0.9)].map(|level| (tone * level * 20_000.) as i16)
        })
        .collect();
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(size as usize + 44);
    file.extend(b"RIFF");
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 4).to_le_bytes());
    file.extend(4_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    std::fs::write(path, file)
}

fn take_request(stream: &TcpStream) -> io::Result<Vec<u8>> {
    let mut request = BufReader::new(stream);
    let (mut length, mut in_pieces) = (0, false);
    loop {
        let mut line = String::new();
        request.read_line(&mut line)?;
        let line = line.trim().to_lowercase();
        if line.is_empty() {
            break;
        } else if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        in_pieces |= line == "transfer-encoding: chunked";
    }
    let mut body = Vec::new();
    while in_pieces {
        let mut size = String::new();
        request.read_line(&mut size)?;
        let size = u64::from_str_radix(size.trim(), 16).unwrap_or(0);
        request.by_ref().take(size).read_to_end(&mut body)?;
        io::copy(&mut request.by_ref().take(2), &mut io::sink())?;
        in_pieces = size > 0;
    }
    request.take(length).read_to_end(&mut body)?;
    Ok(body)
}

/// A transcription server of one's own, that gives an `answer` to each request:
/// the status and the text. Says its address.
pub fn serve_speech(
    mut answer: impl FnMut() -> (u16, String) + Send + 'static,
) -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/v1", listener.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if take_request(&stream).is_ok() {
                let (status, body) = answer();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len(),
                );
            }
        }
    });
    Ok(address)
}

/// What a text model does with a question.
#[derive(Clone)]
pub enum Answer {
    Write(String),
    /// Writes this and then nothing more, without an end.
    Begin(String),
    Refuse(u16),
    /// Asks for a tool by its name, with this input.
    Call(&'static str, Value),
}

/// A server with a text model of one's own, that gives an `answer` to what it is
/// asked, in the way of OpenAI. Says its address.
pub fn serve_model(answer: impl Fn(&str) -> Answer + Send + Sync + 'static) -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/v1", listener.local_addr()?);
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let answer = answer.clone();
            std::thread::spawn(move || {
                let Ok(request) = take_request(&stream) else {
                    return;
                };
                let request: Value = serde_json::from_slice(&request).unwrap_or_default();
                let asked: Vec<_> = request["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|message| match &message["content"] {
                        Value::String(text) => Some(text.clone()),
                        // With pictures it comes in parts.
                        parts @ Value::Array(_) => Some(parts.to_string()),
                        _ => None,
                    })
                    .collect();
                let mut call = None;
                let (text, ends) = match answer(&asked.join("\n\n")) {
                    Answer::Write(text) => (text, true),
                    Answer::Begin(text) => (text, false),
                    Answer::Call(name, input) => {
                        call = Some((name, input.to_string()));
                        (String::new(), true)
                    }
                    Answer::Refuse(status) => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status} No\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}",
                        );
                        return;
                    }
                };
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                            connection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
                for word in text.split_inclusive(' ') {
                    let piece =
                        json!({ "choices": [{ "index": 0, "delta": { "content": word } }] });
                    let _ = write!(stream, "data: {piece}\n\n");
                }
                if let Some((name, input)) = &call {
                    let id = format!(
                        "call-{}",
                        request["messages"].as_array().map_or(0, Vec::len)
                    );
                    let function = json!({ "name": name, "arguments": input });
                    let calls = json!([
                        { "index": 0, "id": id, "type": "function", "function": function },
                    ]);
                    let piece =
                        json!({ "choices": [{ "index": 0, "delta": { "tool_calls": calls } }] });
                    let _ = write!(stream, "data: {piece}\n\n");
                }
                if ends {
                    let why = if call.is_some() { "tool_calls" } else { "stop" };
                    let end = json!({
                        "choices": [{ "index": 0, "delta": {}, "finish_reason": why }],
                    });
                    let _ = write!(stream, "data: {end}\n\ndata: [DONE]\n\n");
                } else {
                    // Until whoever asked leaves.
                    let _ = stream.read(&mut [0]);
                }
            });
        }
    });
    Ok(address)
}

/// A server that transcribes a call while it goes on: it says each of the
/// `lines`, written by [`say_live`], to whoever listens then. Says its address.
pub fn serve_live(lines: mpsc::Receiver<String>) -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/v1", listener.local_addr()?);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Ok(mut socket) = tungstenite::accept(stream) else {
                continue;
            };
            let _ = socket
                .get_mut()
                .set_read_timeout(Some(Duration::from_millis(20)));
            loop {
                if let Ok(line) = lines.try_recv()
                    && socket.send(line.into()).is_err()
                {
                    break;
                }
                match socket.read() {
                    Ok(message) if message.to_text().is_ok_and(|it| it.contains("CloseStream")) => {
                        let _ = socket.close(None);
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(error))
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => break,
                }
            }
        }
    });
    Ok(address)
}

/// What the microphone's side says from a time in seconds. The words may still
/// change unless they are `sure`.
pub fn say_live(text: &str, start: f64, sure: bool) -> String {
    let words: Vec<_> = text
        .split_whitespace()
        .enumerate()
        .map(|(at, word)| {
            let start = start + at as f64 * 0.1;
            serde_json::json!({
                "word": word,
                "punctuated_word": word,
                "start": start,
                "end": start + 0.08,
                "confidence": 1.,
            })
        })
        .collect();
    let duration = words.len() as f64 * 0.1;
    let alternative = serde_json::json!({ "transcript": text, "words": words, "confidence": 1. });
    serde_json::json!({
        "type": "Results",
        "start": start,
        "duration": duration,
        "is_final": sure,
        "speech_final": sure,
        "from_finalize": false,
        "channel": { "alternatives": [alternative] },
        "metadata": {
            "request_id": "",
            "model_uuid": "",
            "model_info": { "name": "", "version": "", "arch": "" },
        },
        "channel_index": [0, 2],
    })
    .to_string()
}

/// A microphone and a computer where a tone always sounds, or that can't be
/// opened.
pub struct FakeSound {
    pub works: bool,
}

/// A microphone and a computer in a quiet room, where nobody speaks.
pub struct QuietRoom;

impl FakeSound {
    fn open(&self, rate: u32, size: usize) -> Result<CaptureStream, Error> {
        if !self.works {
            return Err(Error::MicStreamInitializationFailed("no microphone".into()));
        }
        let pace = Duration::from_secs_f64(size as f64 / f64::from(rate));
        Ok(CaptureStream::new(stream::unfold(
            0_usize,
            move |at| async move {
                tokio::time::sleep(pace).await;
                let samples: Arc<[f32]> = (at..at + size)
                    .map(|at| 0.4 * (at as f32 / rate as f32 * 220. * std::f32::consts::TAU).sin())
                    .collect();
                let frame = CaptureFrame {
                    raw_mic: samples.clone(),
                    raw_speaker: samples,
                    aec_mic: None,
                };
                Some((Ok(frame), at + size))
            },
        )))
    }
}

impl AudioProvider for QuietRoom {
    fn open_capture(&self, config: CaptureConfig) -> Result<CaptureStream, Error> {
        let (rate, size) = (config.sample_rate, config.chunk_size);
        let pace = Duration::from_secs_f64(size as f64 / f64::from(rate));
        let mut click = vec![0.; size];
        click[0] = 0.00002;
        Ok(CaptureStream::new(stream::unfold(
            click,
            move |now| async move {
                tokio::time::sleep(pace).await;
                let frame = CaptureFrame {
                    raw_mic: now.clone().into(),
                    raw_speaker: now.into(),
                    aec_mic: None,
                };
                Some((Ok(frame), vec![0.; size]))
            },
        )))
    }

    fn open_speaker_capture(&self, _: u32, _: usize) -> Result<CaptureStream, Error> {
        Err(Error::MicStreamInitializationFailed("nothing".into()))
    }

    fn open_mic_capture(
        &self,
        _: Option<String>,
        _: u32,
        _: usize,
    ) -> Result<CaptureStream, Error> {
        Err(Error::MicStreamInitializationFailed("nothing".into()))
    }

    fn default_device_name(&self) -> String {
        "Microphone".into()
    }

    fn list_mic_devices(&self) -> Vec<String> {
        vec![self.default_device_name()]
    }

    fn play_silence(&self) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn play_bytes(&self, _: &'static [u8]) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn probe_mic(&self, _: Option<String>) -> Result<(), Error> {
        Ok(())
    }

    fn probe_speaker(&self) -> Result<(), Error> {
        Ok(())
    }
}

impl AudioProvider for FakeSound {
    fn open_capture(&self, config: CaptureConfig) -> Result<CaptureStream, Error> {
        self.open(config.sample_rate, config.chunk_size)
    }

    fn open_speaker_capture(&self, rate: u32, size: usize) -> Result<CaptureStream, Error> {
        self.open(rate, size)
    }

    fn open_mic_capture(
        &self,
        _: Option<String>,
        rate: u32,
        size: usize,
    ) -> Result<CaptureStream, Error> {
        self.open(rate, size)
    }

    fn default_device_name(&self) -> String {
        "Microphone".into()
    }

    fn list_mic_devices(&self) -> Vec<String> {
        vec![self.default_device_name()]
    }

    fn play_silence(&self) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn play_bytes(&self, _: &'static [u8]) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn probe_mic(&self, _: Option<String>) -> Result<(), Error> {
        Ok(())
    }

    fn probe_speaker(&self) -> Result<(), Error> {
        Ok(())
    }
}
