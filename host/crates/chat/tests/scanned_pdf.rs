//! An image-only PDF takes the same local OCR path for the search index and the chat.
#![cfg(unix)]
mod common;

use earendel_chat::documents::{text_for_chat, text_of};
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_scanned_attachment_is_searchable_and_keeps_its_page_in_the_chat() {
    // The test binary runs on its own. Use a deterministic substitute for macOS
    // Vision only. The PDF parser and the two public chat entry points are real.
    let helper = common::temp_dir("scanned").join("earendel-media");
    std::fs::write(
        &helper,
        r#"#!/bin/sh
test "$1" = ocr-pdf && test -s "$2" && test "$3" = 1 || exit 1
echo '{"pages":[{"page":1,"text":"Station E 702"}]}'
"#,
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::env::set_var("EARENDEL_MEDIA_BIN", &helper);
    let bytes = include_bytes!("../../documents/tests/fixtures/scan.pdf");
    assert_eq!(text_of("input.pdf", bytes).unwrap(), "Station E 702");
    assert_eq!(
        text_for_chat("input.pdf", bytes).unwrap(),
        "--- PDF page 1 ---\nStation E 702"
    );
}
