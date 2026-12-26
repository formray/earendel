//! The native PDF viewer accepts a chat attachment id, never a path or a URL.
use earendel_chat::store;
use serde_json::{json, Value};
use std::io::Read;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    id: String,
    page: u32,
}

fn parse(body: &[u8]) -> Option<Page> {
    let request: Page = serde_json::from_slice(body).ok()?;
    (request.page > 0 && store::valid_id(&request.id)).then_some(request)
}

pub fn answer(method: &str, body: &[u8]) -> (i64, Value) {
    let failed = || json!({"ok":false});
    if method != "POST" || body.len() > 1024 {
        return (400, failed());
    }
    let Some(page) = parse(body) else {
        return (400, failed());
    };
    let Some(chat) = super::service() else {
        return (503, failed());
    };
    let db = chat.store_of_row("attachments", &page.id);
    let Ok(a) = db.read(|c| store::get_attachment(c, &page.id)) else {
        return (404, failed());
    };
    if a.media_type != "application/pdf"
        || a.sha256.len() != 64
        || !a.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return (415, failed());
    }
    let path = db.bytes_path(&a.sha256);
    let mut magic = [0; 5];
    if !path
        .symlink_metadata()
        .is_ok_and(|f| f.is_file() && f.len() == a.size as u64)
        || std::fs::File::open(&path)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_err()
        || &magic != b"%PDF-"
    {
        return (422, failed());
    }
    match earendel_media::pdf_page(&path, page.page) {
        Ok(image) => (200, image),
        Err(_) => (422, failed()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_local_attachment_and_a_positive_page() {
        assert!(parse(br#"{"id":"doc","page":1}"#).is_some());
        for body in [
            r#"{"id":"/tmp/doc","page":1}"#,
            r#"{"id":"doc","page":0}"#,
            r#"{"id":"doc","page":-2}"#,
            r#"{"id":"doc","page":1,"path":"/tmp/doc"}"#,
        ] {
            assert!(parse(body.as_bytes()).is_none());
        }
    }
}
