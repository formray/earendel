//! A score from the portable music skill must also be writable in the native chat.
use earendel_chat_tools::write::{content_type, prepare};

const SCORE: &str = r#"{"bpm":120,"tracks":[{"name":"Bass","channel":1,"program":33,"notes":[[0,1,36,95],[1,1,36,87]]},{"name":"Kit","channel":10,"notes":[[0,0.25,36,100]]}]}"#;

#[test]
fn a_score_writes_an_editable_multitrack_midi() {
    let (name, data) = prepare("Loop.mid", SCORE, None).expect("a valid MIDI score");
    assert_eq!(content_type(&name), "audio/midi");
    assert_eq!(&data[..14], b"MThd\x00\x00\x00\x06\x00\x01\x00\x03\x01\xe0");
    assert_eq!(data.windows(4).filter(|s| *s == b"MTrk").count(), 3);
    assert_eq!(data.windows(3).filter(|s| *s == [0xff, 0x2f, 0]).count(), 3);
    assert!(data.windows(6).any(|s| s == [0xff, 0x51, 3, 7, 0xa1, 0x20]));
    assert!(data.windows(3).any(|s| s == [0x99, 36, 100]));
    assert_eq!(prepare("Song.midi", SCORE, None).unwrap().1, data);
}

#[test]
fn malformed_or_overlapping_notes_never_become_text_with_a_midi_suffix() {
    for s in ["a song".to_string(), SCORE.replace("120", "0"), SCORE.replace("1,1,36", "0.5,1,36"),
              SCORE.replace("10,", "1,"), SCORE.replace("95", "128"), SCORE.replace("0.25", "-1"),
              SCORE.replace("36,87", "36,0"), SCORE.replace("1,36,95", "0,36,95")] {
        assert!(prepare("Song.mid", &s, None).is_err(), "{s}");
    }
}

use earendel_chat_tools::midi::{describe, render, transpose};

const BARS: &str = r#"{"bpm":120,"tracks":[{"name":"Bass","channel":4,"program":33,"notes":[[3,2,48,95],[4,1,55,80],[7,2,60,99],[9,3,60,87]]},{"name":"Keys","channel":1,"notes":[[4,4,55,80]]}]}"#;

#[test]
fn scoped_transposition_pairs_releases_by_onset_and_preserves_every_other_byte() {
    let source = render(BARS).unwrap();
    let summary = describe(&source).unwrap();
    assert!(summary.contains("4/4") && summary.contains("3 bars") && summary.contains("120 BPM"));
    assert!(summary.contains("channel 4: \"Bass\"") && summary.contains("channel 1: \"Keys\""));
    let revised = transpose(&source, 4, 2, 2, -12).unwrap();
    // A regenerated score sorts simultaneous releases by their new pitch.
    // The edit must retain their exact order and even the running status.
    let mut expected = source.clone();
    for (offset, pitch) in [(76, 55), (84, 55), (89, 60), (94, 60)] {
        assert_eq!(expected[offset], pitch);
        expected[offset] -= 12;
    }
    assert_eq!(revised, expected);
    assert_eq!(source.iter().zip(&revised).filter(|(a,b)| a != b).count(), 4);
    assert_eq!(transpose(&revised, 4, 2, 2, 12).unwrap(), source);
    let looped = render(SCORE).unwrap();
    assert_eq!(transpose(&looped, 1, 1, 1, 7).unwrap(), render(&SCORE.replace("1,36,", "1,43,")).unwrap());
}

#[test]
fn invalid_scopes_and_pitch_collisions_fail_atomically() {
    let source = render(BARS).unwrap();
    for (channel, start, end, shift) in [
        (4,0,1,-1), (4,1,4,1), (4,2,1,-1), (4,2,u32::MAX,-1), (4,2,2,0),
        (0,1,2,-1), (2,1,2,-1), (17,1,2,-1), (1,1,1,-1), (1,3,3,1),
        (4,2,2,-7), (4,1,1,7), (4,1,2,-49), (4,2,2,68), (4,2,2,i16::MAX),
    ] {
        assert!(transpose(&source, channel, start, end, shift).is_err(), "{channel} {start} {end} {shift}");
    }
}

#[test]
fn malformed_or_unsupported_midi_is_never_repaired_by_an_edit() {
    let source = render(BARS).unwrap();
    let mut wrong_meter = source.clone();
    let meter = source.windows(4).position(|w| w == [0xff, 0x58, 4, 4]).unwrap();
    wrong_meter[meter+3] = 3;
    let mut unpaired = source.clone();
    let release = source.windows(3).position(|w| w == [0x83, 48, 64]).unwrap();
    unpaired[release + 1] = 47;
    for bad in [vec![], source[..source.len()-1].to_vec(), [source,vec![1]].concat(), wrong_meter, unpaired] {
        assert!(describe(&bad).is_err());
        assert!(transpose(&bad, 4, 2, 2, -12).is_err());
    }
}
