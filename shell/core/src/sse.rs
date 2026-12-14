//! Server-sent events as the host's streams send them (chat protocol §5): `id:`, `event:` and `data:`
//! lines, a blank line ends an event, `:` lines are keep-alive comments. Fed in pieces as they arrive.

/// One event.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Event {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
}

#[derive(Default)]
pub struct Parser {
    pending: Vec<u8>,
    current: Event,
    has_data: bool,
}

impl Parser {
    /// The events completed by these bytes.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.pending.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(at) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=at).collect();
            let line = String::from_utf8_lossy(&line[..line.len() - 1]);
            let line = line.strip_suffix('\r').unwrap_or(&line);
            if line.is_empty() {
                if self.has_data || !self.current.event.is_empty() {
                    out.push(std::mem::take(&mut self.current));
                }
                self.has_data = false;
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').map(|(f, v)| (f, v.strip_prefix(' ').unwrap_or(v))).unwrap_or((line, ""));
            match field {
                "id" => self.current.id = Some(value.to_string()),
                "event" => self.current.event = value.to_string(),
                "data" => {
                    if self.has_data {
                        self.current.data.push('\n');
                    }
                    self.current.data.push_str(value);
                    self.has_data = true;
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_split_anywhere_and_comments_are_skipped() {
        let raw = b"event: hello\ndata: {\"seq\":1}\n\n: keep-alive\n\nid: 2\r\nevent: job.finished\r\ndata: {\"a\":\r\ndata: 1}\r\n\r\n";
        let whole = Parser::default().feed(raw);
        assert_eq!(whole, vec![
            Event { id: None, event: "hello".into(), data: "{\"seq\":1}".into() },
            Event { id: Some("2".into()), event: "job.finished".into(), data: "{\"a\":\n1}".into() },
        ]);
        let mut p = Parser::default();
        let mut pieces = Vec::new();
        for b in raw.chunks(3) {
            pieces.extend(p.feed(b));
        }
        assert_eq!(pieces, whole);
    }
}
