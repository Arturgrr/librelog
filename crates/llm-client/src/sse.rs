/// The last event of OpenAI's responses repeats the whole answer.
const MAX_EVENT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct TooLarge;

/// Splits a stream of server-sent events into the data of each.
#[derive(Default)]
pub struct Events {
    line: Vec<u8>,
    data: Vec<u8>,
}

impl Events {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, TooLarge> {
        let mut events = Vec::new();
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            if self.line.len() + self.data.len() + piece.len() > MAX_EVENT_BYTES {
                return Err(TooLarge);
            }
            self.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                events.extend(self.end_line());
            }
        }
        Ok(events)
    }

    /// The last event, when the stream ended without the blank line after it.
    pub fn finish(&mut self) -> Vec<String> {
        let mut events: Vec<String> = self.end_line().into_iter().collect();
        events.extend(self.end_event());
        events
    }

    fn end_line(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.line);
        let line = line.trim_ascii_end();
        if line.is_empty() {
            return self.end_event();
        }
        // Some servers answer 200 with a bare JSON error instead of a stream.
        let data = if line.starts_with(b"{") {
            line
        } else {
            line.strip_prefix(b"data:")?.trim_ascii_start()
        };
        if !self.data.is_empty() {
            self.data.push(b'\n');
        }
        self.data.extend_from_slice(data);
        None
    }

    fn end_event(&mut self) -> Option<String> {
        let data = std::mem::take(&mut self.data);
        (!data.is_empty()).then(|| String::from_utf8_lossy(&data).into_owned())
    }
}
