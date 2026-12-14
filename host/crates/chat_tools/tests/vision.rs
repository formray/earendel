//! `scripts/see_image_filter.py` in Rust, with tests/test_see_image_filter_models.py and the filter's
//! own behaviour: the request, the reply, the marker, the failures and both languages.

use earendel_chat_tools::vision::*;
use serde_json::json;

/// Since 2026-12-11 (founder) the chat's own model reads the photo with its projector (until then the images model
/// qwen3-vl:8b at 256K, kept 2 minutes). No window or keep_alive of its own: a duration would end a level kept in
/// memory, a window would load it again; the loaded model serves the reading as it is.
#[test]
fn the_chats_own_model_is_asked_for_the_visible_facts_and_the_question() {
    let body = earendel_i18n::in_language(false, || request("qwen3.6:35b-coding", &["AAAA".into()], "Che cosa dice il cartello?"));
    assert_eq!(body["model"], "qwen3.6:35b-coding");
    assert_eq!(body["stream"], false);
    assert!(body.get("keep_alive").is_none() && body.get("options").and_then(|o| o.get("num_ctx")).is_none(), "{body}");
    assert_eq!(body["messages"][0]["images"], json!(["AAAA"]));
    assert_eq!(body["messages"][0]["content"], format!("{DESCRIBE}\n{QUESTION} Che cosa dice il cartello?"));
    let body = earendel_i18n::in_language(true, || request("qwen3.5:9b", &["AAAA".into()], ""));
    assert_eq!(body["messages"][0]["content"], "Describe precisely what can be seen, every text included. Only the visible facts.");
}

#[test]
fn the_reply_gives_the_description_or_why_there_is_none() {
    assert_eq!(description(br#"{"message":{"content":"  Un cartello: VIETATO SOSTARE.  "}}"#), Ok("Un cartello: VIETATO SOSTARE.".into()));
    assert_eq!(description(br#"{"message":{"content":"  "}}"#), Err(Failure::Empty));
    assert_eq!(description(b"<html>"), Err(Failure::Invalid));
    earendel_i18n::in_language(false, || assert_eq!(Failure::TimedOut.sentence(), TIMED_OUT));
    earendel_i18n::in_language(true, || assert_eq!(Failure::NoAnswer.sentence(), "The photo could not be read: the model does not answer."));
}

#[test]
fn the_reading_follows_the_question_under_its_marker_and_is_never_read_twice() {
    let said = earendel_i18n::in_language(false, || attach(" Che cosa dice? ", "VIETATO SOSTARE"));
    assert_eq!(said, "Che cosa dice?\n\nFoto allegata, letta sul Mac:\nVIETATO SOSTARE");
    assert!(read_already(&said));
    let said = earendel_i18n::in_language(true, || attach("", "NO PARKING"));
    assert_eq!(said, "Photo attached, read on the Mac:\nNO PARKING");
    assert!(read_already(&said));
    assert!(!read_already("What does it say?"));
}

#[test]
fn base64_is_the_standard_one() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
}

/// A level reads pictures only when the engine lists it with `earendel_vision` (its projector on disk). One listed
/// without it (an install from before 2026-12-11 whose projector has not arrived) is not asked: the engine would
/// answer 200 with its «not yet» sentence and that sentence would be kept as the photo's reading.
#[test]
fn a_level_listed_without_its_projector_is_not_asked_and_the_reason_is_said() {
    let tags = json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.6:35b-coding"}]});
    assert!(listed_reading(&tags, "qwen3.5:9b"));
    assert!(!listed_reading(&tags, "qwen3.6:35b-coding"));
    assert!(!listed_reading(&json!({}), "qwen3.6:35b-coding"), "nothing listed: not known to read pictures");
    earendel_i18n::in_language(true, || {
        assert_eq!(
            missing_module("Gemma 4 E4B", Some(559_874_848)),
            "The photo could not be read: reading photos needs the picture module of Gemma 4 E4B (560 MB), which downloads by itself once there is a network."
        );
        assert!(missing_module("Gemma 4 E4B", None).contains("of Gemma 4 E4B, which"), "no size known: none said");
    });
}
