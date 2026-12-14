//! Every text swap the levels apply still finds its source text, in the order it is applied.
//!
//! Study 2026-12-08 (output/studio-post-x-2026-12-08/RAPPORTO.md, row 22): the Open, Strict and
//! guide variants are built by `str::replace` on the base texts, and a replace whose source sentence
//! changed does nothing, silently. Each fold below is the one the job runs ([`instruction_with`],
//! [`skill_for`], [`open_tools`]); a step that leaves its text unchanged fails here, also when an
//! earlier swap of the same fold ate its source.

use super::*;
use std::path::Path;

/// The indices of the swaps in `swaps` that change `text` when they are applied in order.
fn changing(text: &str, swaps: &[(&str, &str)]) -> Vec<usize> {
    let mut text = text.to_string();
    let mut changed = Vec::new();
    for (i, (from, to)) in swaps.iter().enumerate() {
        let next = text.replace(from, to);
        if next != text {
            changed.push(i);
        }
        text = next;
    }
    changed
}

#[test]
fn every_open_passage_changes_the_instruction_it_is_written_for() {
    let swaps: Vec<(&str, &str)> = OPEN_PASSAGES.to_vec();
    let shell = changing(TOOL_INSTRUCTION, &swaps);
    let no_shell = changing(NO_SHELL_INSTRUCTION, &swaps);
    let lost: Vec<&str> = (0..swaps.len()).filter(|i| !shell.contains(i) && !no_shell.contains(i)).map(|i| swaps[i].0).collect();
    assert!(lost.is_empty(), "open swaps that change neither instruction: {lost:#?}");
    // Which instruction each swap is for, so a passage lost from one of the two is seen too: the
    // terminal, Rust and Python passages are the shell job's; the no-shell text (the bench's
    // --no-shell) already names the offline mirror, so its two library swaps are its own.
    assert_eq!(shell, vec![0, 1, 2, 3], "open swaps that change the shell instruction");
    assert_eq!(no_shell, vec![3, 4, 5], "open swaps that change the no-shell instruction");
}

#[test]
fn every_strict_passage_changes_the_shell_instruction() {
    let swaps: Vec<(&str, &str)> = STRICT_PASSAGES.to_vec();
    let walled = TOOL_INSTRUCTION.replace(TERMINAL_WALL, TERMINAL_WALL_STRICT);
    assert_ne!(walled, TOOL_INSTRUCTION, "the strict wall sentence is swapped");
    assert_eq!(changing(&walled, &swaps), (0..swaps.len()).collect::<Vec<_>>(), "strict swaps that no longer find their text");
}

#[test]
fn every_open_guide_passage_changes_its_guide() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/developer-skills");
    let mut lost = Vec::new();
    let mut guides: Vec<&str> = OPEN_SKILL_PASSAGES.iter().map(|(guide, _, _)| *guide).collect();
    guides.dedup();
    guides.sort();
    guides.dedup();
    for guide in guides {
        let text = std::fs::read_to_string(dir.join(format!("{guide}.md"))).unwrap_or_else(|e| panic!("{guide}: {e}"));
        let swaps: Vec<(&str, &str)> = OPEN_SKILL_PASSAGES.iter().filter(|(g, _, _)| *g == guide).map(|(_, from, to)| (*from, *to)).collect();
        let changed = changing(&text, &swaps);
        lost.extend((0..swaps.len()).filter(|i| !changed.contains(i)).map(|i| format!("{guide}: {}", swaps[i].0)));
        // The open text is what skill_for gives, and the index line it shows is the guide's first line.
        assert_eq!(skill_for(guide, &text, "open"), swaps.iter().fold(text.clone(), |t, (from, to)| t.replace(from, to)));
    }
    assert!(lost.is_empty(), "guide swaps that no longer find their text: {lost:#?}");
}

#[test]
fn every_open_tool_word_changes_a_tool_description() {
    let swaps: Vec<(&str, &str)> = OPEN_TOOL_WORDS.to_vec();
    let mut descriptions: Vec<String> = tools().as_array().unwrap().iter().map(|t| t["function"]["description"].as_str().unwrap_or("").to_string()).collect();
    // observe_app is held apart and put back per job, its words swapped then (restore_window_observation).
    let window = WINDOW_OBSERVATION.get().expect("tools() keeps the window tool apart");
    descriptions.push(window["function"]["description"].as_str().unwrap_or("").to_string());
    let mut found = std::collections::BTreeSet::new();
    for description in &descriptions {
        found.extend(changing(description, &swaps));
    }
    let lost: Vec<&str> = (0..swaps.len()).filter(|i| !found.contains(i)).map(|i| swaps[i].0).collect();
    assert!(lost.is_empty(), "open tool words that change no tool description: {lost:#?}");
}
