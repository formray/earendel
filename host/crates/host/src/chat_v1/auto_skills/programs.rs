//! General MIDI charts often start at one. Wire values start at zero.
//! Only bind an explicitly requested voice and a compatible track name.
use serde_json::{json, Value};

struct Voice {
    program: u8,
    names: &'static [&'static str],
}

// Zero-based GM1 programs. Do not infer a patch from generic "strings",
// "bass", "guitar" or "piano" alone.
const VOICES: &[Voice] = &[
    Voice {
        program: 0,
        names: &[
            "acoustic piano",
            "pianoforte acustico",
            "grand piano",
            "pianoforte a coda",
        ],
    },
    Voice {
        program: 24,
        names: &["classical guitar", "chitarra classica", "nylon guitar"],
    },
    Voice {
        program: 32,
        names: &["acoustic bass", "basso acustico"],
    },
    Voice {
        program: 40,
        names: &["violin", "violino"],
    },
    Voice {
        program: 41,
        names: &["viola"],
    },
    Voice {
        program: 42,
        names: &["cello", "violoncello"],
    },
    Voice {
        program: 43,
        names: &["double bass", "contrabbasso"],
    },
    Voice {
        program: 46,
        names: &["harp", "arpa"],
    },
    Voice {
        program: 56,
        names: &["trumpet", "tromba"],
    },
    Voice {
        program: 57,
        names: &["trombone"],
    },
    Voice {
        program: 68,
        names: &["oboe"],
    },
    Voice {
        program: 71,
        names: &["clarinet", "clarinetto"],
    },
    Voice {
        program: 73,
        names: &["flute", "flauto"],
    },
];

#[derive(Default)]
pub(super) struct Instruments {
    voices: Vec<&'static Voice>,
    bass_alias: bool,
}

impl Instruments {
    pub(super) fn requested(words: &[&str]) -> Self {
        if words.iter().any(|w| {
            matches!(
                *w,
                "non"
                    | "no"
                    | "senza"
                    | "tranne"
                    | "eccetto"
                    | "not"
                    | "without"
                    | "except"
                    | "instead"
                    | "or"
                    | "oppure"
                    | "program"
                    | "programs"
                    | "programma"
                    | "programmi"
                    | "preset"
                    | "patch"
                    | "bank"
                    | "banco"
                    | "gm"
                    | "soundfont"
                    | "pizzicato"
                    | "muted"
                    | "sordina"
                    | "synth"
                    | "synthetic"
                    | "tremolo"
                    | "transpose"
                    | "trasponi"
                    | "modifica"
                    | "edit"
            )
        }) {
            return Self::default();
        }
        let phrase = format!(" {} ", words.join(" "));
        let voices = VOICES
            .iter()
            .filter(|v| {
                v.names.iter().any(|name| {
                    phrase.contains(&format!(" {name} "))
                        && !phrase.contains(&format!(" {name} mid "))
                        && !phrase.contains(&format!(" {name} midi "))
                })
            })
            .collect();
        let bass_alias = !words.iter().any(|w| {
            matches!(
                *w,
                "electric"
                    | "elettrico"
                    | "elettrica"
                    | "double"
                    | "contrabbasso"
                    | "slap"
                    | "fretless"
                    | "finger"
                    | "pick"
            )
        });
        Self { voices, bass_alias }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.voices.is_empty()
    }

    pub(super) fn apply(&self, score: &mut Value) -> bool {
        let Some(tracks) = score.get_mut("tracks").and_then(Value::as_array_mut) else {
            return false;
        };
        let mut changed = false;
        for voice in &self.voices {
            let mut candidates = tracks.iter_mut().filter(|track| {
                let name = track["name"].as_str().unwrap_or("").trim().to_lowercase();
                voice.names.contains(&name.as_str())
                    || (voice.program == 32
                        && self.bass_alias
                        && matches!(name.as_str(), "bass" | "basso"))
            });
            let Some(track) = candidates.next() else {
                continue;
            };
            if candidates.next().is_some()
                || !matches!(track["channel"].as_u64(), Some(1..=9 | 11..=16))
            {
                continue;
            }
            if track["program"].as_u64() == Some(u64::from(voice.program) + 1) {
                track["program"] = json!(voice.program);
                changed = true;
            }
        }
        changed
    }
}
