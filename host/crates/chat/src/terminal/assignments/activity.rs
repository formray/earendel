//! Ephemeral progress from Codex's JSONL stream. Only fixed labels, a count
//! and the time of receipt may cross the process boundary into the UI.
use super::{now_ms, Deserialize, Serialize, VecDeque, MAX_CAPTURE};

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct AssignmentActivity {
    last_event_at: i64,
    event_count: u64,
    last_event: &'static str,
}

pub(super) struct CodexEvents {
    // Index into the existing, bounded stdout tail. None means the start
    // of an oversized line fell out of the tail. Discard its entire suffix.
    next_line: Option<usize>,
    pub(super) latest: Option<AssignmentActivity>,
}

impl CodexEvents {
    pub(super) fn new() -> Self {
        Self {
            next_line: Some(0),
            latest: None,
        }
    }

    pub(super) fn append(&mut self, tail: &mut VecDeque<u8>, bytes: &[u8]) {
        let old_len = tail.len();
        tail.extend(bytes);
        if let Some(newline) = bytes.iter().rposition(|b| *b == b'\n') {
            let end = old_len + newline + 1;
            let start = self.next_line.unwrap_or(old_len);
            let lines = tail.make_contiguous()[start..end].split_inclusive(|b| *b == b'\n');
            for line in lines.skip(usize::from(self.next_line.is_none())) {
                if let Some(last_event) = label(line) {
                    self.latest = Some(AssignmentActivity {
                        last_event_at: now_ms(),
                        event_count: self.latest.map_or(1, |a| a.event_count.saturating_add(1)),
                        last_event,
                    });
                }
            }
            self.next_line = Some(end);
        }
        if tail.len() > MAX_CAPTURE {
            let trim = tail.len() - MAX_CAPTURE;
            tail.drain(..trim);
            self.next_line = self.next_line.and_then(|start| start.checked_sub(trim));
        }
    }
}

fn label(line: &[u8]) -> Option<&'static str> {
    // Skip all other JSON fields, including commands, arguments and text.
    #[derive(Deserialize)]
    struct Event<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        #[serde(borrow)]
        item: Option<Item<'a>>,
    }
    #[derive(Deserialize)]
    struct Item<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        phase: Option<&'a str>,
    }
    let event: Event<'_> = serde_json::from_slice(line).ok()?;
    let item = event.item.as_ref().map(|i| i.kind);
    Some(match (event.kind, item) {
        ("thread.started" | "turn.started", _) => "started",
        ("item.started", Some("command_execution")) => "command_started",
        ("item.completed", Some("command_execution")) => "command_completed",
        ("item.started", Some("mcp_tool_call")) => "tool_started",
        ("item.completed", Some("mcp_tool_call")) => "tool_completed",
        ("item.completed", Some("agent_message")) => {
            if event.item?.phase == Some("commentary") {
                "update"
            } else {
                "response"
            }
        }
        ("turn.completed", _) => "finished",
        ("error" | "turn.failed", _) => "error",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_complete_public_event_kinds_count_once_across_pipe_reads() {
        let mut events = CodexEvents::new();
        let mut tail = VecDeque::new();
        let trace = br#"{"type":"thread.started","thread_id":"secret"}
{"type":"item.started","item":{"type":"mcp_tool_call","arguments":{"s":"secret"}}}
{"type":"item.completed","item":{"type":"mcp_tool_call","result":"secret"}}
{"type":"item.completed","item":{"type":"agent_message","phase":"commentary","text":"secret"}}
{"type":"item.completed","item":{"type":"reasoning","text":"secret"}}
{"type":"item.completed","item":{"type":"secret"}}
{"type":"error","message":"broken"
{"type":"turn.failed","error":{"message":"secret"}}"#;
        for bytes in trace.chunks(7) {
            events.append(&mut tail, bytes);
        }
        let latest = events.latest.unwrap();
        assert_eq!(
            json!(latest),
            json!({"event_count":4,"last_event":"update","last_event_at":latest.last_event_at})
        );
        events.append(&mut tail, b"\n");
        assert_eq!(events.latest.unwrap().event_count, 5);
        assert_eq!(events.latest.unwrap().last_event, "error");
        assert_eq!(tail.make_contiguous().strip_suffix(b"\n"), Some(&trace[..]));
    }

    #[test]
    fn skip_oversized_line_even_if_its_tail_looks_like_an_event() {
        let mut events = CodexEvents::new();
        let mut tail = VecDeque::new();
        events.append(&mut tail, &vec![b'x'; MAX_CAPTURE + 1]);
        events.append(&mut tail, b"{\"type\":\"turn.started\"}\n{\"type\":\"item.");
        assert!(events.latest.is_none());
        events.append(
            &mut tail,
            b"started\",\"item\":{\"type\":\"command_execution\"}}\n",
        );
        assert_eq!(events.latest.unwrap().last_event, "command_started");
        assert_eq!(events.latest.unwrap().event_count, 1);
        assert_eq!(tail.len(), MAX_CAPTURE);
    }
}
