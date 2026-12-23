//! Minimal server-sent events decoder.

/// Turns raw chunks into complete `data` payloads. Chunks may split lines and even
/// UTF-8 characters anywhere.
#[derive(Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
    data: Vec<String>,
}

impl SseDecoder {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(std::mem::take(&mut self.data).join("\n"));
                }
            } else if let Some(value) = line.strip_prefix("data:") {
                self.data.push(value.strip_prefix(' ').unwrap_or(value).to_owned());
            }
            // Comments (`: OPENROUTER PROCESSING`) and other fields are ignored.
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_events_split_anywhere() {
        let stream = ": OPENROUTER PROCESSING\n\ndata: {\"a\":\"é\"}\r\n\r\ndata: one\ndata: two\n\ndata: [DONE]\n\n";
        for size in 1..stream.len() {
            let mut decoder = SseDecoder::default();
            let events: Vec<_> =
                stream.as_bytes().chunks(size).flat_map(|c| decoder.push(c)).collect();
            assert_eq!(events, ["{\"a\":\"é\"}", "one\ntwo", "[DONE]"], "chunk size {size}");
        }
    }
}
