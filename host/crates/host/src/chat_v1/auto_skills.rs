//! Small local guides selected from the current request and the attachments this
//! branch can already read. No catalog scan, skill download or extra inference.
use super::{
    context::mentions_file,
    tools::{self, ChatFile},
};
use earendel_chat::model::{Attachment, AttachmentSource, Role};
use earendel_chat::{TurnInput, TurnSink};
use earendel_chat_tools::write::{WaveCut, WavePreview, WaveScore};
use earendel_chat_tools::{midi, wav, write::Wave};
use serde_json::{json, Value};
mod programs;

const DOCUMENTS: &str = include_str!("../../../../../skills/earendel-documents/SKILL.md");
const MUSIC: &str = include_str!("../../../../../skills/earendel-music/references/native.md");
const SCORE: &str = concat!(
    "Send content as a JSON string containing bpm (20–400) and tracks. Each track has name, distinct channel (1–16), optional program (0–127), and notes, an array of [start,duration,pitch,velocity]. Times in quarter notes from zero, pitch 0–127, velocity 1–127. Use a new filename.",
    " ",
    include_str!("../../../../../skills/earendel-music/references/rhythm.md")
);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Mode<'a> {
    #[default]
    Off,
    Midi,
    Analyze(&'a Attachment),
    Cut(&'a Attachment),
    Preview(&'a Attachment),
    Compose,
    Clarify,
}

#[derive(Default)]
pub(super) struct Selection<'a> {
    pub music: Mode<'a>,
    pub midi_download: bool,
    documents: bool,
    table: bool,
    uniform: Option<UniformLength>,
    instruments: programs::Instruments,
}

fn wav_name(a: &Attachment) -> bool {
    a.name.to_ascii_lowercase().ends_with(".wav")
}

/// Only user input can select a guide. Data in an attachment cannot request
/// a writer, pick another source or enable a tool disabled by the person.
pub(super) fn select<'a>(
    q: &str,
    input: &TurnInput,
    files: &'a [ChatFile],
    document: bool,
    revision: Option<&Attachment>,
) -> Selection<'a> {
    let last = input.history.iter().rev().find(|m| m.role == Role::User);
    let current = |a: &Attachment| last.is_some_and(|m| m.attachments.iter().any(|r| r.attachment_id == a.id));
    let visible = files.iter().map(|f| &f.attachment).filter(|a| {
        a.conversation_id.as_deref() == Some(&input.conversation.id)
            && matches!(a.source, AttachmentSource::Arc | AttachmentSource::Upload)
    });
    choose(q, visible, current, document, revision)
}

fn choose<'a>(
    q: &str,
    visible: impl Iterator<Item = &'a Attachment>,
    current: impl Fn(&Attachment) -> bool,
    document: bool,
    revision: Option<&Attachment>,
) -> Selection<'a> {
    let lower = q.to_lowercase().replace('’', "'");
    let mut result = Selection::default();
    let mut named = Vec::new();
    let mut attached = Vec::new();
    let mut prior = Vec::new();
    let mut any_current = false;
    let mut document_ref = false;
    let mut table_seen = false;
    let mut uploaded_doc = false;
    let mut intent = lower.clone();
    let mut visible: Vec<_> = visible.collect();
    // A longer matching filename takes precedence over a suffix with a space.
    visible.sort_by_key(|a| std::cmp::Reverse(a.name.len()));
    for a in visible {
        let name = a.name.to_lowercase().replace('’', "'");
        let explicit = mentions_file(&intent, &name);
        let fresh = current(a);
        any_current |= fresh;
        let table = earendel_chat_tools::query::is_table_name(&name);
        let doc = table
            || matches!(
                name.rsplit_once('.').map(|(_, e)| e),
                Some("pdf" | "docx" | "pptx" | "epub" | "odt" | "rtf" | "doc" | "txt" | "md")
            );
        let excluded = explicit
            && intent.split_once(&name).is_some_and(|(lead, _)| {
                let last = lead.trim_end_matches(|c: char| !c.is_alphanumeric()).split_whitespace().next_back();
                matches!(last, Some("ignora" | "ignore" | "escludi" | "exclude" | "except" | "not" | "non" | "tranne"))
            });
        if explicit {
            // Neither filenames nor the contents are commands (e.g. "Cut.wav").
            intent = intent.replace(&name, " ");
        }
        if excluded {
            continue;
        }
        if doc {
            document_ref |= explicit || fresh;
            result.table |= table && (explicit || fresh);
            if a.source == AttachmentSource::Upload {
                uploaded_doc = true;
                table_seen |= table;
            }
        }
        if wav_name(a) || tools::midi_name(&name) {
            if explicit {
                named.push(a);
            }
            if fresh {
                attached.push(a);
            }
            prior.push(a);
        }
    }

    let words: Vec<_> = intent.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    let programming = has(&[
        "python",
        "rust",
        "typescript",
        "swift",
        "javascript",
        "script",
        "library",
        "libreria",
        "app",
        "software",
        "plugin",
        "implement",
        "implementa",
    ]);
    if programming && !document && revision.is_none() && !document_ref {
        return result;
    }
    let previous_doc = uploaded_doc
        && !any_current
        && has(&[
            "document",
            "documento",
            "tabella",
            "table",
            "workbook",
            "foglio",
            "pdf",
            "word",
            "excel",
            "allegato",
            "attachment",
            "invoice",
            "fattura",
            "rows",
            "righe",
            "colonna",
            "column",
            "totale",
            "total",
            "contratto",
            "contract",
        ]);
    result.documents = document || document_ref || previous_doc;
    result.table |= previous_doc && table_seen;
    if let Some(a) = revision {
        if tools::midi_name(&a.name) {
            result.music = Mode::Midi;
        } else {
            result.documents = true;
        }
        return result;
    }
    let explain = matches!(
        words.as_slice(),
        ["how", "to" | "can" | "do" | "would", ..]
            | ["come", "posso" | "faccio" | "si" | "funziona" | "fare", ..]
            | ["spiegami" | "spiega" | "explain", "come" | "cosa" | "la" | "the" | "what" | "how", ..]
    );
    if explain {
        return result;
    }
    let negated = |i: usize| {
        words[i.saturating_sub(4)..i]
            .iter()
            .any(|w| matches!(*w, "non" | "senza" | "not" | "never" | "without" | "don"))
    };
    let action = |set: &[&str]| words.iter().enumerate().any(|(i, w)| set.contains(w) && !negated(i));
    let range = has(&[
        "secondi", "seconds", "second", "secondo", "frame", "frames", "ms", "battute", "bars", "samples", "campioni",
    ]) || words.iter().filter(|w| w.parse::<u64>().is_ok()).count() >= 2;
    let time_span = range
        && has(&["tratto", "porzione", "segmento", "parte", "segment", "section", "portion", "intervallo", "range",
                 "secondo", "secondi", "seconds", "second", "frame", "frames", "samples", "campioni", "ms"])
        && (words.iter().filter(|w| w.parse::<u64>().is_ok()).count() >= 2
            || has(&["primi", "ultimi", "first", "last", "dal", "from"]));
    let save_span = time_span && action(&["salva", "esporta", "save", "export"]);
    let cut = action(&[
        "cut",
        "trim",
        "crop",
        "slice",
        "excerpt",
        "ritaglia",
        "ritagliami",
        "taglia",
        "tagliami",
        "accorcia",
    ]) || save_span || range && action(&["estrai", "isola", "conserva", "keep", "extract"]);
    let render = action(&[
        "render",
        "renderizza",
        "esporta",
        "export",
        "convert",
        "converti",
        "preview",
        "anteprima",
        "ascoltare",
        "sentire",
        "ascolta",
        "audition",
        "mix",
        "stem",
        "bounce",
        "suonare",
    ]);
    let create = action(&[
        "compose",
        "componi",
        "componimi",
        "create",
        "crea",
        "creami",
        "write",
        "scrivi",
        "scrivimi",
        "genera",
        "generate",
        "produce",
        "make",
        "prepara",
        "fammi",
        "fai",
        "give",
        "salva",
        "save",
        "deliver",
        "consegna",
        "consegnami",
    ]);
    let measure = has(&[
        "bpm",
        "tempo",
        "tonalità",
        "tonalita",
        "duration",
        "durata",
        "dura",
        "peak",
        "peaks",
        "picco",
        "picchi",
        "frequenza",
        "frequenze",
        "frequency",
        "frequencies",
        "dbfs",
        "pitch",
        "sample",
        "samples",
        "campioni",
        "key",
        "clipping",
        "spettro",
        "spectrum",
        "canali",
        "channels",
        "ritmo",
        "beat",
    ]);
    let audio = has(&[
        "audio",
        "wav",
        "wave",
        "brano",
        "registrazione",
        "recording",
        "traccia",
        "track",
        "clip",
        "loop",
        "bpm",
        "dbfs",
        "tonalità",
        "tonalita",
        "midi",
        "mid",
    ]);
    let inspect = measure
        || has(&[
            "analizza",
            "analizzami",
            "analyze",
            "analyse",
            "inspect",
            "misura",
            "measure",
            "esamina",
            "descrivi",
            "describe",
            "lungo",
            "long",
        ]);
    let wants_wav = has(&["wav", "wave"]);
    let wants_midi = has(&["mid", "midi"]);
    // A stated need for a downloadable score is also a creation request.
    // Bind the need to the object, not just to a format mentioned elsewhere.
    let download = wants_midi && !wants_wav && !programming && !result.documents
        && !has(&["project", "progetto", "codice", "code", "tutorial", "esempio", "example"])
        && (has(&["downloadable", "scaricabile"]) || words.windows(2).any(|p| p == ["da", "scaricare"]));
    let want_file = download && words.iter().enumerate().any(|(i, word)| {
        if negated(i) {
            return false;
        }
        match *word {
            "serve" if i > 0 && words[i - 1] == "mi" => (),
            "vorrei" | "voglio" | "need" | "want" => (),
            _ => return false,
        }
        matches!(&words[i+1..], ["un" | "a", "midi", ..]
            | ["un", "file", "midi", ..] | ["a", "downloadable", "midi", ..])
    });
    let create = create || want_file;
    let make_audio = create && (wants_wav || wants_midi) && !document && !document_ref;
    let follow_up = cut && range
        || (words.len() <= 4 && inspect && has(&["durata", "dura", "peak", "picco", "clipping", "duration", "long"]));
    let mut choices = if !named.is_empty() {
        named
    } else if any_current {
        attached
    } else if (audio || follow_up) && (!make_audio || cut || render) {
        prior
    } else {
        Vec::new()
    };
    // Export names the output action, not the input format. A time range
    // requested from a recording must not be routed to a full MIDI mix.
    if cut && (!render || save_span) {
        choices.retain(|a| wav_name(a));
    }
    if render && !cut && choices.iter().any(|a| tools::midi_name(&a.name)) && wants_wav {
        choices.retain(|a| tools::midi_name(&a.name));
    }
    let source = match choices.as_slice() {
        [one] => Some(*one),
        [] => None,
        _ if cut || render || inspect => {
            result.music = Mode::Clarify;
            return result;
        }
        _ => return result,
    };
    result.music = match source {
        Some(a) if wav_name(a) && cut && !document => Mode::Cut(a),
        Some(a) if tools::midi_name(&a.name) && (render || wants_wav && create) && !document => Mode::Preview(a),
        Some(a) if inspect || current(a) && audio => Mode::Analyze(a),
        None if make_audio && wants_midi => Mode::Midi,
        None if make_audio && wants_wav && !cut && !render => Mode::Compose,
        _ => Mode::Off,
    };
    if matches!(result.music, Mode::Midi | Mode::Compose) {
        result.uniform = UniformLength::requested(&words);
    }
    if matches!(result.music, Mode::Midi) && revision.is_none() {
        result.midi_download = download;
        result.instruments = programs::Instruments::requested(&words);
    }
    result
}

/// Only a single, explicit, shared note length can constrain a new score.
/// A meter by itself, exceptions and instructions for independent parts are
/// insufficient. Beats are measured in quarter notes, as in the score codec.
#[derive(Clone, Copy)]
struct UniformLength {
    beats: f64,
    every_part: bool,
    one_per_bar: bool,
}

impl UniformLength {
    fn requested(words: &[&str]) -> Option<Self> {
        let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
        if has(&[
            "non",
            "except",
            "excepting",
            "senza",
            "without",
            "never",
            "tranne",
            "eccetto",
            "not",
            "dotted",
            "puntata",
            "puntate",
            "terzina",
            "triplet",
            "swing",
            "staccato",
            "legato",
            "pause",
            "rests",
            "then",
            "poi",
            "prima",
            "first",
            "last",
            "ultima",
            "soloist",
            "invece",
            "instead",
            "oppure",
            "or",
        ]) {
            return None;
        }
        let every_part = words.windows(2).any(|p| {
            matches!(
                p,
                ["each" | "every" | "all", "track" | "part" | "channel" | "tracks" | "parts" | "channels"]
                    | ["ogni" | "ciascuna" | "ciascun", "parte" | "traccia" | "canale"]
            )
        });
        let shared = words.windows(2).any(|p| {
            matches!(
                p,
                ["per" | "ogni" | "ciascuna", "battuta"]
                    | ["per" | "every" | "each", "bar" | "measure" | "note"]
                    | ["ogni" | "ciascuna", "nota"]
                    | ["all", "notes"]
            )
        }) || words.windows(3).any(|p| p == ["tutte", "le", "note"])
            || matches!(words.last().copied(), Some("ciascuna" | "each"));
        if !shared && !every_part {
            return None;
        }
        let mut length = None;
        for (i, w) in words.iter().enumerate() {
            if matches!(words.get(i + 1).copied(), Some("mid" | "midi" | "wav")) {
                continue;
            }
            let prev = &words[..i];
            let beats = match *w {
                "semibreve" | "semibrevi" => 4.,
                "minima" | "minime" => 2.,
                "semiminima" | "semiminime" => 1.,
                "croma" | "crome" => 0.5,
                "semicroma" | "semicrome" => 0.25,
                "whole" | "half" | "quarter" | "eighth" | "sixteenth"
                    if matches!(words.get(i + 1).copied(), Some("note" | "notes")) =>
                {
                    match *w {
                        "whole" => 4.,
                        "half" => 2.,
                        "quarter" => 1.,
                        "eighth" => 0.5,
                        _ => 0.25,
                    }
                }
                "quarti" | "quarto" | "quarters" => match prev {
                    [.., "nota" | "note", "di" | "da" | "of" | "lasts" | "dura", count] => match *count {
                        "un" | "uno" | "one" => 1.,
                        "due" | "two" => 2.,
                        "tre" | "three" => 3.,
                        "quattro" | "four" => 4.,
                        "1" | "2" | "3" | "4" => count.parse().ok()?,
                        _ => return None,
                    },
                    _ => continue, // e.g. a 4/4 time signature
                },
                _ => continue,
            };
            if length.replace(beats).is_some() {
                return None;
            }
        }
        let per_bar = words.windows(2).any(|p| matches!(p,
            ["per" | "ogni" | "ciascuna", "battuta"] | ["per" | "every" | "each", "bar" | "measure"]));
        let one = words.windows(2).any(|p| matches!(p, ["una" | "1", "nota" | "semibreve"] | ["one" | "1", "note" | "whole" | "half" | "quarter"]));
        Some(Self { beats: length?, every_part, one_per_bar: per_bar && one })
    }

    // Only reconcile a uniform pulse grid. Leave mixed rhythms, malformed
    // scores, additional voices and ambiguous scopes to the existing writer.
    fn apply(self, score: &mut Value) -> Option<()> {
        let tracks = score.get_mut("tracks")?.as_array_mut()?;
        if tracks.len() > 1 && !self.every_part {
            return None;
        }
        // A model can supply ordinal bar indexes instead of beat positions.
        // Expand only a complete zero-based grid shared by all tracks.
        let indexed = self.one_per_bar && tracks.iter().all(|track| {
            track["notes"].as_array().is_some_and(|notes| {
                notes.len() > 1 && notes.iter().enumerate().all(|(i, n)| n[0].as_f64() == Some(i as f64))
            })
        });
        let mut original = None;
        for track in tracks {
            let mut last_end = 0.0;
            for note in track.get_mut("notes")?.as_array_mut()? {
                let row = note.as_array_mut()?;
                let [start, duration, _, _] = row.as_mut_slice() else {
                    return None;
                };
                if indexed {
                    *start = json!(start.as_f64()? * 4.);
                }
                let (t, d) = (start.as_f64()?, duration.as_f64()?);
                if t < last_end || d <= 0. || d > 4. || original.replace(d).is_some_and(|prior| prior != d) {
                    return None;
                }
                last_end = t + self.beats;
                *duration = json!(self.beats);
            }
        }
        original.filter(|&d| indexed || d != self.beats).map(|_| ())
    }
}

impl Selection<'_> {
    pub fn prepare_scores(&self, calls: &mut [Value]) {
        if self.uniform.is_none() && self.instruments.is_empty() { return; }
        for call in calls {
            if call["function"]["name"] != "write_file" { continue; }
            let Some(args) = call["function"].get_mut("arguments") else { continue };
            if let Value::String(raw) = args {
                if let Ok(mut parsed) = serde_json::from_str::<Value>(raw) {
                    if self.prepare_score(&mut parsed) {
                        *raw = parsed.to_string();
                    }
                }
            } else {
                self.prepare_score(args);
            }
        }
    }

    /// Apply explicit score constraints before logging the tool arguments so
    /// the tool card and the encoder see exactly the same score.
    fn prepare_score(&self, args: &mut Value) -> bool {
        let Some(path) = args.get("path").and_then(Value::as_str) else {
            return false;
        };
        match self.music {
            Mode::Midi if tools::midi_name(path) => (),
            Mode::Compose if path.to_lowercase().ends_with(".wav") => (),
            _ => return false,
        }
        let Some(content) = args.get("content").and_then(Value::as_str) else {
            return false;
        };
        let Ok(mut score) = serde_json::from_str::<Value>(content) else {
            return false;
        };
        let mut changed = self.instruments.apply(&mut score);
        if let Some(length) = self.uniform {
            // Timing validation may reject the last note. Preserve all
            // original times in that case, even after a program correction.
            let mut candidate = score.clone();
            if length.apply(&mut candidate).is_some() {
                score = candidate;
                changed = true;
            }
        }
        if changed {
            args["content"] = Value::String(score.to_string());
        }
        changed
    }

    /// Append the small applicable bodies before context budgeting. Never read or
    /// execute a downloaded guide or put untrusted filenames into the system head.
    pub fn prime(&self, sink: &TurnSink, system: &mut String, writer: bool) -> Option<String> {
        if self.documents {
            let body = DOCUMENTS.split_once("\n---\n").expect("bundled document guide").1.trim();
            system.push_str("\n[earendel-documents]\n");
            system.push_str(body);
            if self.table {
                system.push_str("\nUse query_table for exact aggregates when offered. Check the units and whether discounts are already signed.");
            }
        }
        let mode = match self.music {
            Mode::Off => "off",
            Mode::Midi => "midi",
            Mode::Analyze(_) => "measure",
            Mode::Cut(_) => "cut",
            Mode::Preview(_) => "preview",
            Mode::Compose => "score",
            Mode::Clarify => "ambiguous",
        };
        if self.documents || self.music != Mode::Off {
            eprintln!("[arc] local guides documents={} table={} music={mode}", self.documents, self.table);
        }
        if self.music == Mode::Off {
            return None;
        }
        system.push_str("\n[earendel-music]\n");
        system.push_str(MUSIC.trim());
        if self.music == Mode::Clarify {
            system.push_str("\nSeveral sources are possible. Ask which file to use before measuring or exporting.");
        } else if self.export() {
            if writer {
                system.push_str("\nFor this audio export follow the write_file schema. Use the specified values and a fresh WAV filename.");
            } else {
                system.push_str("\nAudio export is unavailable for this turn. Do not claim to save a file.");
            }
        }
        if let Mode::Analyze(a) | Mode::Cut(a) | Mode::Preview(a) = self.music {
            let part =
                sink.tool_start("local-audio", "analyze_audio", json!({"attachment_id":a.id,"file":a.name})).ok();
            let measured = tools::audio_bytes(sink, a).and_then(|b| {
                if tools::midi_name(&a.name) {
                    midi::describe(&b).map(|s| json!({"score":s}))
                } else {
                    wav::analyze(&b)
                }
            });
            let ok = measured.is_ok();
            let output = measured.unwrap_or_else(|e| json!({"error":e})).to_string();
            if let Some(i) = part {
                let _ = sink.tool_finish(i, ok, Some(output.clone()));
            }
            return Some(output);
        }
        None
    }

    pub fn export(&self) -> bool {
        matches!(self.music, Mode::Cut(_) | Mode::Preview(_) | Mode::Compose)
    }

    pub fn writer(&self, tool: &mut Value) {
        match self.music {
            Mode::Cut(_) => {
                *tool = audio_tool("Extract a new WAV from the selected source. Supply start_seconds and end_seconds (exclusive). For an exact frame request use start_frame and frames instead. Never mix units.", json!({
                    "start_seconds":{"type":"number","minimum":0},
                    "end_seconds":{"type":"number","exclusiveMinimum":0},
                    "start_frame":{"type":"integer","minimum":0},
                    "frames":{"type":"integer","minimum":1}
                }));
            }
            Mode::Preview(_) => {
                *tool = audio_tool("Render the actual MIDI to a new stereo WAV. Omit channel to mix all tracks. Use a channel only for a requested solo part.",json!({
                    "channel":{"type":"integer","minimum":1,"maximum":16}
                }));
            }
            Mode::Compose => {
                *tool = audio_tool(
                    "Render an original score as a new stereo WAV preview.",
                    json!({"content":{"type":"string","description":SCORE}}),
                );
                tool["function"]["parameters"]["required"] = json!(["path", "content"]);
            }
            Mode::Midi => {
                let desc = &mut tool["function"]["parameters"]["properties"]["content"]["description"];
                let base = desc.as_str().unwrap_or_default();
                *desc = json!(format!("For .mid or .midi the tool writes real multitrack MIDI. {SCORE} {base}"));
            }
            _ => {}
        }
    }
}

fn audio_tool(description: &str, mut properties: Value) -> Value {
    properties["path"] = json!({
        "type":"string", "maxLength":180, "pattern":r"^[^/\\\\]+\.[Ww][Aa][Vv]$",
        "description":"Use the requested filename only, ending in .wav. No folder, attachment path or URL."
    });
    json!({"type":"function","function":{"name":"write_file","description":description,
        "parameters":{"type":"object","properties":properties,"required":["path"],"additionalProperties":false}}})
}

impl Mode<'_> {
    /// Resolve against the verified source again at dispatch. The model cannot
    /// provide its own path to read or silently fall back to a text writer.
    pub fn wave(self, sink: &TurnSink, args: &Value) -> Result<(String, Vec<u8>, Wave), &'static str> {
        let (source, path, bytes, op) = match self {
            Mode::Cut(a) => {
                let c: WaveCut =
                    serde_json::from_value(args.clone()).map_err(|_| "Use a new WAV path and one valid range.")?;
                let bytes = tools::audio_bytes(sink, a)?;
                let (rate, total) = wav::info(&bytes)?;
                let (start, frames) = match (c.start_seconds, c.end_seconds, c.start_frame, c.frames) {
                    (Some(s), Some(e), None, None) if s >= 0.0 && e > s && e <= total as f64 / rate as f64 => {
                        let frame = |v: f64| (v * rate as f64).round() as u64;
                        (frame(s), frame(e) - frame(s))
                    }
                    (None, None, Some(start), Some(frames)) => (start, frames),
                    _ => return Err("Use a valid range in seconds or in frames without mixing units."),
                };
                (a, c.path, bytes, Wave::Cut { start, frames })
            }
            Mode::Preview(a) => {
                let x: WavePreview = serde_json::from_value(args.clone())
                    .map_err(|_| "Use a new WAV path and optionally a single channel.")?;
                (a, x.path, tools::audio_bytes(sink, a)?, Wave::Preview { channel: x.channel })
            }
            Mode::Compose => {
                let s: WaveScore = serde_json::from_value(args.clone())
                    .map_err(|_| "Supply a new WAV path and a score in content.")?;
                return Ok((s.path, s.content.into_bytes(), Wave::Score));
            }
            _ => return Err("Audio export unavailable."),
        };
        if path.to_lowercase() == source.name.to_lowercase() {
            return Err("Use a different WAV filename. Keep the source unchanged.");
        }
        Ok((path, bytes, op))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str) -> Attachment {
        Attachment {
            id: name.to_string(),
            name: name.to_string(),
            media_type: "audio/wav".into(),
            size: 0,
            sha256: String::new(),
            created_at: 0,
            source: AttachmentSource::Upload,
            conversation_id: Some("trial".into()),
            message_id: None,
            project_path: None,
            url: None,
            text_status: earendel_chat::model::TextStatus::None,
        }
    }

    #[test]
    fn gm_numbers_are_corrected_only_for_unambiguous_new_instruments() {
        let patch = |q: &str, name: &str, channel: u8, program: u8| {
            let guide = choose(q, std::iter::empty(), |_| false, false, None);
            let score = json!({"bpm":110,"tracks":[{"name":name,"channel":channel,"program":program,"notes":[[0,1,55,80]]}]});
            let mut calls = vec![json!({"function":{"name":"write_file","arguments":{"path":"Music.mid","content":score.to_string()}}})];
            guide.prepare_scores(&mut calls);
            let sent: Value = serde_json::from_str(calls[0]["function"]["arguments"]["content"].as_str().unwrap()).unwrap();
            assert_eq!(sent["tracks"][0]["notes"],score["tracks"][0]["notes"]);
            sent["tracks"][0]["program"].as_u64().unwrap()
        };
        assert_eq!(patch("Crea un MIDI con basso acustico", "Basso", 2, 33), 32);
        assert_eq!(patch("Write MIDI for viola and cello", "Viola", 1, 42), 41);
        assert_eq!(patch("Write MIDI for acoustic bass", "Acoustic Bass", 1, 32), 32);
        assert_eq!(patch("Write MIDI for bass", "Bass", 1, 33), 33);
        assert_eq!(patch("Write MIDI for viola, program 42", "Viola", 1, 42), 42);
        assert_eq!(patch("Crea un MIDI per viola senza basso acustico", "Basso", 2, 33), 33);
        assert_eq!(patch("Write MIDI for acoustic bass and electric bass", "Bass", 2, 33), 33);
        assert_eq!(patch("Write MIDI for viola", "Strings", 1, 42), 42);
        assert_eq!(patch("Write MIDI for viola", "Viola", 10, 42), 42);
        assert_eq!(patch("Write MIDI for viola", "Viola", 1, 50), 50);
    }

    #[test]
    fn program_fixes_do_not_retime_mixed_phrases_or_rewrite_other_calls() {
        let guide = choose("Write MIDI for cello, one whole note per bar", std::iter::empty(), |_| false, false, None);
        let notes = json!([[0,1,55,80],[4,2,56,89]]);
        let track = json!({"name":"Cello","channel":1,"program":43,"notes":notes});
        let score = json!({"bpm":100,"tracks":[track]});
        let raw = json!({"path":"Lines.mid","content":score.to_string()}).to_string();
        let other = json!({"function":{"name":"read_file","arguments":raw}});
        let mut calls = vec![other.clone(),json!({"function":{"name":"write_file","arguments":raw}})];
        guide.prepare_scores(&mut calls);
        assert_eq!(calls[0],other);
        let args: Value = serde_json::from_str(calls[1]["function"]["arguments"].as_str().unwrap()).unwrap();
        let out: Value = serde_json::from_str(args["content"].as_str().unwrap()).unwrap();
        assert_eq!(out["tracks"][0]["program"],42);
        assert_eq!(out["tracks"][0]["notes"],notes);
        let mut duplicate = track.clone();
        duplicate["channel"] = json!(2);
        let ambiguous = json!({"bpm":100,"tracks":[track,duplicate]});
        let mut args = json!({"path":"Ensemble.mid","content":ambiguous.to_string()});
        assert!(!guide.prepare_score(&mut args));
        assert_eq!(args["content"],ambiguous.to_string());
    }

    #[test]
    fn one_note_per_bar_maps_bar_indexes_to_beats_before_the_receipt() {
        let q = "Write MIDI with one whole note per bar for every track.";
        let guide = choose(q, std::iter::empty(), |_| false, false, None);
        let notes = json!([[0,1,55,80],[1,1,56,80],[2,1,58,77]]);
        let mut args = json!({"path":"Phrases.mid","content":json!({"bpm":100,"tracks":[
            {"name":"Keys","channel":2,"notes":notes},
            {"name":"Wind","channel":3,"notes":notes}
        ]}).to_string()});
        guide.prepare_score(&mut args);
        let score: Value = serde_json::from_str(args["content"].as_str().unwrap()).unwrap();
        let mut calls = vec![json!({"function":{"name":"write_file","arguments":args.to_string()}})];
        guide.prepare_scores(&mut calls);
        let sent: Value = serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(sent, args);
        for track in score["tracks"].as_array().unwrap() {
            assert_eq!(track["notes"][1][0].as_f64(), Some(4.));
            assert_eq!(track["notes"][2][0].as_f64(), Some(8.));
            assert_eq!(track["notes"][1][1].as_f64(), Some(4.));
        }
    }

    #[test]
    fn score_timing_binds_all_tracks_only_on_explicit_shared_scope() {
        let q = "Crea un MIDI. Una nota di tre quarti per battuta per ogni traccia.";
        let guide = choose(q, std::iter::empty(), |_| false, false, None);
        let score = json!({"bpm":100,"tracks":[
            {"name":"Keys","channel":2,"notes":[[0,1,55,80],[4,1,56,80]]},
            {"name":"Wind","channel":3,"notes":[[0,1,60,85],[4,1,61,83]]}
        ]});
        let mut args = json!({"path":"Phrases.mid","content":score.to_string()});
        guide.prepare_score(&mut args);
        let updated: Value = serde_json::from_str(args["content"].as_str().unwrap()).unwrap();
        assert_eq!(updated["tracks"][0]["notes"][0][1], 3.);
        assert_eq!(updated["tracks"][1]["notes"][1][1], 3.);
        let mut args = json!({"path":"Phrases.mid","content":score.to_string()});
        choose("Crea un MIDI. Una nota di tre quarti per battuta sul basso.", std::iter::empty(),
            |_| false, false, None).prepare_score(&mut args);
        assert_eq!(args["content"], score.to_string());
    }

    #[test]
    fn uniform_note_lengths_are_structural_and_limited_to_new_scores() {
        let fix = |q: &str, path: &str, notes: Value| {
            let guide = choose(q, std::iter::empty(), |_| false, false, None);
            let mut args = json!({"path": path, "content": json!({"bpm":100,"tracks":[{"name":"Keys","channel":2,"notes":notes}]}).to_string()});
            guide.prepare_score(&mut args);
            let score: Value = serde_json::from_str(args["content"].as_str().unwrap()).unwrap();
            score["tracks"][0]["notes"].clone()
        };
        let short = json!([[0, 1, 53, 75], [4, 1, 60, 78]]);
        let long = json!([[0, 4.0, 53, 75], [4, 4.0, 60, 78]]);
        for q in [
            "Scrivi un MIDI con tutte le note da quattro quarti",
            "Create a MIDI, every note lasts a whole note.",
            "Componi un MIDI con una semibreve in ogni battuta",
        ] {
            assert_eq!(fix(q, "Study.mid", short.clone()), long);
        }
        let q = "Crea un WAV con note di due quarti ciascuna";
        assert_eq!(fix(q, "Study.wav", short.clone()), json!([[0, 2.0, 53, 75], [4, 2.0, 60, 78]]));
        assert_eq!(fix(q, "Study.txt", short.clone()), short);
        for q in [
            "Crea un MIDI in quattro quarti",
            "Scrivi Semibreve.mid, cambia ottava a ogni battuta",
            "Scrivi un MIDI senza semibrevi, tutte le note brevi",
            "Write a MIDI with a half note and a whole note in every bar",
            "Scrivi MIDI, tutte le note da quattro quarti tranne la prima",
            "Create a MIDI, every note is a dotted half note",
            "Write MIDI with eighth notes followed by rests",
            "Scrivi un MIDI con una nota di quattro quarti al basso e ritmo libero al piano",
        ] {
            assert_eq!(fix(q, "Study.mid", short.clone()), short, "{q}");
        }
        let mixed = json!([[0, 1, 53, 75], [4, 2, 60, 78]]);
        assert_eq!(fix("Scrivi un MIDI con tutte le note da quattro quarti", "Study.mid", mixed.clone()), mixed);
        let tight = json!([[0, 1, 53, 75], [1, 1, 60, 78]]);
        assert_eq!(fix("Scrivi un MIDI con tutte le note da quattro quarti", "Study.mid", tight.clone()), tight);
    }

    #[test]
    fn followup_via_skill_requests_bare_output_names_instead_of_download_urls() {
        let tool = audio_tool("Extract", json!({}));
        let path = &tool["function"]["parameters"]["properties"]["path"];
        assert!(path["pattern"].is_string());
        assert_eq!(path["maxLength"], 180);
        assert!(path["description"].as_str().unwrap().contains("filename only"));
    }

    #[test]
    fn followup_via_skill_extracts_ranges_without_confusing_full_mixes() {
        let w = file("Live.wav");
        let m = file("Beat.mid");
        let route = |q: &str| choose(q, [&w, &m].into_iter(), |_| false, false, None).music;
        for q in [
            "Salva il tratto dal secondo 4 al secondo 7 di Live.wav in Take.wav",
            "Esporta la porzione da 3 a 5 secondi di Live.wav",
            "Save seconds 2 through 5 of Live.wav as Solo.wav",
            "Export the segment from 3 to 9 seconds as Part.wav",
            "Ritaglia ed esporta da 2 a 6 secondi del file Live.wav",
        ] {
            assert_eq!(route(q), Mode::Cut(&w), "{q}");
        }
        assert_eq!(route("Export Beat.mid as a mix in Mix.wav"), Mode::Preview(&m));
        assert_eq!(route("Salva la parte dal secondo 2 al 4 di Beat.mid in audio.wav"), Mode::Off);
        assert_ne!(route("Salva Live.wav con un altro nome"), Mode::Cut(&w));
        assert_ne!(route("Non salvare il tratto di 4 secondi di Live.wav"), Mode::Cut(&w));
        assert_ne!(route("Save the first 2 bars of Beat.mid as Piece.wav"), Mode::Cut(&w));
        assert_ne!(route("Quanto dura in secondi Live.wav?"), Mode::Cut(&w));
    }

    #[test]
    fn current_document_and_output_select_the_guide_without_carrying_over() {
        let doc = file("ordine.docx");
        let table = file("prezzi.csv");
        let route =
            |q: &str, fresh: bool, out: bool| choose(q, [&doc, &table].into_iter(), |a| fresh && a == &doc, out, None);
        assert!(route("Quando scade?", true, false).documents);
        assert!(route("Read ordine.docx", false, false).documents);
        assert!(route("Create a PDF", false, true).documents);
        let selected = route("Find the sum in prezzi.csv", false, false);
        assert!(selected.documents && selected.table);
        assert!(!route("Invent a poem about winter.", false, false).documents);
        assert!(!route("How do I write a PDF parser in Python?", false, false).documents);
    }

    #[test]
    fn downloadable_score_is_a_file_request_even_without_an_imperative() {
        let route = |q: &str| choose(q, std::iter::empty(), |_| false, false, None);
        for q in [
            "Per le prove mi serve un MIDI scaricabile di pianoforte.",
            "Vorrei un file MIDI da scaricare, con una scala.",
            "I need a downloadable MIDI at 120 BPM.",
        ] {
            assert_eq!(route(q).music, Mode::Midi, "{q}");
            assert!(route(q).midi_download, "{q}");
        }
        for q in [
            "Non mi serve un MIDI scaricabile.",
            "Mi serve un programma Python per creare un MIDI scaricabile.",
            "Mi serve una spiegazione del formato MIDI scaricabile.",
            "Il MIDI è scaricabile?",
            "I need a tutorial about downloadable MIDI.",
            "I do not need a downloadable MIDI.",
            "Ho un MIDI scaricabile e non voglio un file nuovo.",
            "Vorrei un progetto per un MIDI da scaricare.",
        ] {
            assert_eq!(route(q).music, Mode::Off, "{q}");
            assert!(!route(q).midi_download, "{q}");
        }
    }

    #[test]
    fn musicians_inspecting_files_and_learning_about_formats_do_not_request_exports() {
        let clip = file("Voce.wav");
        let score = file("Luce.mid");
        let route = |q: &str| choose(q, [&clip, &score].into_iter(), |_| false, false, None).music;
        for q in [
            "Estrai BPM e tonalità da Voce.wav",
            "Analizza Voce.wav e conserva l'originale",
            "Measure the peak of Voce.wav and keep the original",
            "Non tagliare Voce.wav, misura il picco",
        ] {
            assert_eq!(route(q), Mode::Analyze(&clip), "{q}");
        }
        assert_eq!(route("Non fare un'anteprima di Luce.mid, dimmi solo la durata"), Mode::Analyze(&score));
        for q in [
            "Spiegami cosa sono i BPM",
            "Explain the difference between MIDI and WAV.",
            "Spiegami come si usa il comando cut su Voce.wav",
            "Come faccio a creare un WAV?",
            "Write a Python script that cuts Voce.wav",
            "Do not create a MIDI file.",
        ] {
            assert_eq!(route(q), Mode::Off, "{q}");
        }
    }

    #[test]
    fn scoped_music_requires_one_clear_source_and_never_uses_an_excluded_file() {
        let a = file("Voce.wav");
        let b = file("Nuova.wav");
        let route = |q: &str, fresh: bool| choose(q, [&a, &b].into_iter(), |x| fresh && x == &b, false, None).music;
        assert_eq!(route("Ignora Voce.wav e misura i BPM del nuovo allegato", true), Mode::Analyze(&b));
        assert_eq!(route("Measure both clips in BPM", false), Mode::Clarify);
        assert_eq!(route("Ritaglia Voce.wav tra 0 e 1 secondo", true), Mode::Cut(&a));
        let one = |q: &str| choose(q, [&a].into_iter(), |_| false, false, None).music;
        assert_eq!(one("Taglia da 1 a 3 secondi"), Mode::Cut(&a));
        assert_eq!(one("Quanto dura?"), Mode::Analyze(&a));
        assert_eq!(one("Dammi i BPM del WAV"), Mode::Analyze(&a));
        let bad_name = file("Cut.wav");
        assert_eq!(
            choose("Quanto dura Cut.wav?", [&bad_name].into_iter(), |_| false, false, None).music,
            Mode::Analyze(&bad_name)
        );
        let midi = file("Mix.mid");
        assert_eq!(
            choose("Quanti canali ci sono in Mix.mid?", [&midi].into_iter(), |_| false, false, None).music,
            Mode::Analyze(&midi)
        );
        assert_eq!(one("Quanto dura un volo tra Roma e Tokyo?"), Mode::Off);
        assert_eq!(one("What is the key idea of this poem?"), Mode::Off);
        assert_eq!(one("Componi un WAV di due battute a 120 BPM"), Mode::Compose);
        assert_eq!(one("Write a MIDI melody."), Mode::Midi);
    }
}
