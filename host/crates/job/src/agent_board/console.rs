//! A bounded preview for the local person, separate from both model and journal.
//! Display plain text only. Mask common credential-bearing lines before sending
//! them to the UI. Heuristics cannot recognise every application's private data.
fn plain(bytes: &[u8]) -> String {
    let source = String::from_utf8_lossy(bytes);
    let mut chars = source.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => { chars.find(|v| ('@'..='~').contains(v)); }
                Some(']' | 'P' | '^' | '_') => {
                    // Discard the whole embedded command (titles, links, etc.).
                    while let Some(v) = chars.next() {
                        if v == '\x07' || (v == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\n' => out.push('\n'),
            '\t' => out.push(' '),
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            _ if !c.is_control() => out.push(c),
            _ => {}
        }
    }
    out
}

fn private_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '"' | '\'')).collect();
    ["authorization:", "bearer", "password", "passwd", "secret", "token=", "token:", "apikey",
     "accesskey", "privatekey", "cookie:", "setcookie", "xauth", "githubpat", "connectionstring"]
        .iter().any(|key| compact.contains(key))
        || ["sk-", "ghp_", "ghs_", "xoxb-", "xoxp-", "eyJ", "AKIA", "AIza"].iter().any(|key| line.contains(key))
        || line.split_whitespace().any(|v| v.contains("://") && (v.contains('@') || v.contains('?')))
        || line.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '/' | '-' | '+'))
            .any(|token| token.len() >= 40)
}

pub(super) fn display(bytes: &[u8], truncated: bool) -> (String, bool) {
    // A clipped first line may be the value half of a credential assignment.
    let bytes = if truncated { bytes.splitn(2, |&b| b == b'\n').nth(1).unwrap_or_default() } else { bytes };
    let plain = plain(bytes);
    let mut redacted = false;
    let mut pem = false;
    let mut output = String::new();
    for line in plain.split_inclusive('\n') {
        if line.contains("-----BEGIN ") { pem = true; }
        if pem || private_line(line) {
            redacted = true;
            if !output.ends_with("[…]\n") { output.push_str("[…]\n"); }
        } else {
            output.push_str(line);
        }
        if line.contains("-----END ") { pem = false; }
    }
    let local = crate::developer_tools::redact_diagnostic_paths(&output);
    redacted |= local != output;
    (local, redacted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_masks_private_values_and_escape_sequences_before_rendering() {
        let bytes = b"part of a secret\n\x1b[32mREADY\x1b[0m\n\x1b]8;;https://bad\x07ok\nAPI_\x1b[1mKEY=fake\nAuthorization: Bearer nope\nhttp://name:pw@127.0.0.1\n-----BEGIN PRIVATE KEY-----\nbody\n-----END PRIVATE KEY-----\nhttp://127.0.0.1:8080/\n";
        let (shown, redacted) = display(bytes, true);
        assert!(redacted);
        assert_eq!(shown, "READY\nok\n[…]\nhttp://127.0.0.1:8080/\n");
        assert!(display(b"cut fragment", true).0.is_empty());
        assert_eq!(display("caffè\n2 files\n".as_bytes(), false), ("caffè\n2 files\n".into(), false));
    }
}
