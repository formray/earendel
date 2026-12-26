//! How much a model thinks: what each model family's chat template understands, the levels a
//! person can choose for it, the defaults per model, and what a request really ran with.
//!
//! One table ([`FAMILIES`]) for the engine (which maps a request onto what the template reads), the
//! host (the chat's menu, a job's setting) and the job (its journal). A new family is one line there:
//! its template's control, its level names, its defaults. It lives in `earendel-core`, not in the
//! engine crate, because the engine depends on the host.
//!
//! Founder decisions (2026-11-29): a level menu appears only where the model really has levels (a
//! named effort its template reads); a model with only on and off offers Automatic, On and Off.
//! Earendel no longer caps how much a model thinks: when it reasons, it reasons as far as it needs,
//! bounded only by the model itself. A model is never sent a variable its template does not read.

use serde_json::{json, Map, Value};

/// A level a person can choose: its id, its plain names, and the value its template reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub id: &'static str,
    pub en: &'static str,
    pub it: &'static str,
    pub hint_en: &'static str,
    pub hint_it: &'static str,
    /// The value of `reasoning_effort` for a named effort; `None` for Off and On.
    pub effort: Option<&'static str>,
}

/// No thinking: the answer starts at once.
pub const OFF: &str = "spento";
/// The person has not chosen: the host decides per message whether to reason (chat) or keeps the
/// job's own rules (jobs).
pub const AUTO: &str = "auto";
/// Thinking on, as far as the model needs (the template's own default effort where it has one).
pub const ON: &str = "acceso";
/// The chat's token levels of builds before 2026-11-29 (and «Massimo» of this branch's first
/// version), still stored in chats and sent by older pages: each means [`ON`].
pub const OLD_LEVELS: [&str; 5] = ["minimo", "basso", "medio", "alto", "massimo"];

pub const OFF_LEVEL: Level = Level { id: OFF, en: "Off", it: "Spento", hint_en: "answers at once", hint_it: "risponde subito", effort: None };
pub const ON_LEVEL: Level = Level { id: ON, en: "On", it: "Acceso", hint_en: "thinks as long as it needs", hint_it: "pensa quanto gli serve", effort: None };

/// What a template reads to change how much the model thinks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    /// `enable_thinking` true or false. `default_on` is what the template alone does when it is
    /// absent (Qwen: on unless false; Gemma 4: off unless true); llama-server b12649 passes true when
    /// the caller says nothing, so with nothing sent every such family thinks ([`Family::server_default_on`]).
    Switch { default_on: bool },
    /// A named effort in `reasoning_effort`: `off` is its lowest level, sent for «off»; `values` are the
    /// levels verified for this family, lowest first (empty: only on/off is verified, and on leaves the
    /// template's own default effort). `off_floor`: thinking tokens the model still writes at `off`, for
    /// a model that never turns fully off; the engine adds them to a call's own output bound when that
    /// call asks for no thinking (translate.rs), so the answer is not cut. 0 when not measured.
    Effort { off: &'static str, off_floor: u32, values: &'static [Level] },
    /// `enable_thinking` turns thinking off; on, a named effort in `reasoning_effort` (`values`, lowest
    /// first) sets how much (Qwen3.8: low, medium, xhigh; any other effort raises in its template, so off is
    /// never an effort).
    SwitchEffort { values: &'static [Level] },
    /// No switch in the template: it thinks the way it was trained.
    Fixed,
    /// A family not in the table whose template reads both `enable_thinking` and `reasoning_effort`:
    /// each is sent (on/off only), as for a template not read.
    Both,
    /// A template not read (no metadata, a test): both variables as before 2026-11-29, on/off only.
    Unknown,
}

/// One line per model family, keyed by lower-case pieces of the GGUF's `general.architecture` or
/// `general.name` (never the caller's name: `qwen3.8:27b` is Gemma 4 since 2026-11-25).
/// `chat_default` and `job_default` are what a person who never chooses gets: [`AUTO`] is the
/// behaviour before 2026-11-29 (chat: the host decides per message; jobs: think when the model can).
/// Set from measurements (output/ragionamento-2026-11-29/RAPPORTO.md); the person's choice always wins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Family {
    pub id: &'static str,
    pub title: &'static str,
    pub architectures: &'static [&'static str],
    pub names: &'static [&'static str],
    pub control: Control,
    /// Whether the model thinks when the request sends no control: what the server does, which may
    /// differ from the template's own default (Gemma 4: template off, llama-server on).
    pub server_default_on: bool,
    pub chat_default: &'static str,
    pub job_default: &'static str,
    /// Where the control was read: a template on this Mac, or not verified.
    pub source: &'static str,
}

const fn level(id: &'static str, en: &'static str, it: &'static str, hint_en: &'static str, hint_it: &'static str) -> Level {
    Level { id, en, it, hint_en, hint_it, effort: Some(id) }
}

/// Inkling 2 Mini's efforts accepted by ggml-org's Q8_0 on llama.cpp b12649 (ragionamento-2026-11-29
/// measures.jsonl: first answer after 11.5 / 15.6 / 26.5 / 42.2 s on a short question at 32K).
pub const INKLING_LEVELS: [Level; 4] = [
    level("low", "Low", "Basso", "reasons briefly", "ragiona poco"),
    level("medium", "Medium", "Medio", "reasons more", "ragiona di più"),
    level("high", "High", "Alto", "its default", "il suo predefinito"),
    level("max", "Max", "Massimo", "reasons longest", "ragiona più a lungo"),
];

/// Qwen3.8 27B's efforts, the only ones its template accepts (unsloth Q8_0 4af51b35; measured 2026-11-29:
/// first answer after 7.6 / 15.8 / 36.6 s on a short question).
pub const QWEN38_LEVELS: [Level; 3] = [
    level("low", "Low", "Basso", "reasons briefly", "ragiona poco"),
    level("medium", "Medium", "Medio", "reasons more", "ragiona di più"),
    level("xhigh", "Extra high", "Altissimo", "its default, the longest", "il suo predefinito, il più lungo"),
];

/// Qwen4-35B-A3B's efforts, the only ones its template accepts besides off (ggml-org Q8_0 06c1bf24).
pub const QWEN4_LEVELS: [Level; 3] = [
    level("low", "Low", "Basso", "reasons briefly", "ragiona poco"),
    level("high", "High", "Alto", "its default", "il suo predefinito"),
    level("xhigh", "Extra high", "Altissimo", "reasons longest", "ragiona più a lungo"),
];

/// Muse Glimmer 1.5 requires one of these four efforts. Its template rejects "none".
pub const MUSE_LEVELS: [Level; 4] = [
    level("low", "Low", "Basso", "reasons briefly", "ragiona poco"),
    level("medium", "Medium", "Medio", "reasons more", "ragiona di più"),
    level("high", "High", "Alto", "reasons at length", "ragiona a lungo"),
    level("xhigh", "Extra high", "Altissimo", "reasons longest", "ragiona più a lungo"),
];

pub const FAMILIES: [Family; 8] = [
    Family { id: "qwen3.5", title: "Qwen3.5", architectures: &["qwen35"], names: &["qwen3.5"],
        control: Control::Switch { default_on: true }, server_default_on: true, chat_default: AUTO, job_default: AUTO,
        source: "tokenizer.chat_template of Qwen3.5-4B-Q8_0.gguf (ggml-org 8d43d974), read 2026-11-29; misura-ragionamento step 1" },
    Family { id: "qwen3.6", title: "Qwen3.6", architectures: &["qwen35moe"], names: &["qwen3.6"],
        control: Control::Switch { default_on: true }, server_default_on: true, chat_default: AUTO, job_default: AUTO,
        source: "tokenizer.chat_template of qwen3.6 35b-a3b-mtp-q8_0 (blob e143bcc4), read 2026-11-29; misura-ragionamento step 1" },
    // The template defaults to off (`enable_thinking | default(false)`) but llama-server b12649
    // renders it on when nothing is sent; `reasoning_effort` leaves its prompt byte-identical
    // (misura-ragionamento, /apply-template, output/ragionamento-2026-11-29/templates/render-gemma26q8.json).
    Family { id: "gemma4", title: "Gemma 4", architectures: &["gemma4"], names: &["gemma-4", "gemma 4"],
        // Jobs off by default (measured 2026-11-29: off 8/16 in 49 s, on 4/8 in 345 s); the person can turn them on.
        control: Control::Switch { default_on: false }, server_default_on: true, chat_default: AUTO, job_default: OFF,
        source: "tokenizer.chat_template of gemma-4-26B-A4B-it-Q8_0.gguf (ggml-org 1ca99aae), read 2026-11-29; rendered by llama-server b12649" },
    // Reads `reasoning_effort` (card: none … max, default 0.9), not `enable_thinking`. The accepted
    // values are not verified in the app: on/off only until they are; then they go in `values`, lowest
    // first, and the menu shows them. ggml-org's Q8_0 says `inkling2_loop`. At «none» it still reasons:
    // 200-260 tokens on a short question (Q8_0, ragionamento-2026-11-29 measures.jsonl), 89-706 in IQ4_NL
    // (docs/research/inkling-2-mini.md); routing as the only model lost 7 of 68 at a 320-token bound.
    Family { id: "inkling2", title: "Inkling 2", architectures: &["inkling2", "inkling2_loop"], names: &["inkling"],
        control: Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS }, server_default_on: true, chat_default: "medium", job_default: "medium",
        source: "not verified here: docs/research/inkling-2-mini.md (model card); off = \"none\" measured 2026-11-24" },
    // Drops «Reasoning effort is set to xhigh» when `enable_thinking` is false (LEARNINGS 2026-11-24);
    // a public listing names low, medium and xhigh, not verified here: on/off only.
    // unsloth's Q8_0 declares Qwen3.5's architecture (`qwen35`): told apart by its name. Its template reads
    // `enable_thinking` (false = off) and `reasoning_effort` low, medium or xhigh (default xhigh).
    Family { id: "qwen3.8", title: "Qwen3.8", architectures: &["qwen38", "qwen35"], names: &["qwen3.8"],
        control: Control::SwitchEffort { values: &QWEN38_LEVELS }, server_default_on: true, chat_default: "medium", job_default: "medium",
        source: "tokenizer.chat_template of Qwen3.8-27B-Q8_0.gguf (unsloth 4af51b35), read 2026-11-29; levels measured that day" },
    Family { id: "qwen3-vl", title: "Qwen3-VL", architectures: &["qwen3vl"], names: &["qwen3-vl"],
        control: Control::Fixed, server_default_on: true, chat_default: AUTO, job_default: AUTO,
        source: "tokenizer.chat_template of qwen3-vl 8b (blob 9c3e4853): no switch, read 2026-11-29" },
    // Qwen4-35B-A3B (`qwen4exp`): `reasoning_effort` off, low, high (default) or xhigh, any other raises;
    // `enable_thinking` true with effort off raises too, and llama-server b12977 passes true when the caller
    // says nothing: so off is `enable_thinking` false (the template then sets effort off), a level is true plus
    // its effort (setup stopped on candidate 3b85678da, 2026-12-05).
    // It has no «medium», so a job keeps its own default, high («medium where the model has it, otherwise its
    // own default», founder 2026-12-05). In the catalog since 2026-12-05 (docs/models/qwen4-m2/).
    // The template writes «Reasoning effort is set to …» as the prompt's first line, so Automatico (off
    // for a lookup, on for a question) made a follow-up read the whole chat again: 75 s to the first word
    // on a 35K-token document instead of 4.6 s with a held level (candidate 7b26d9fb8, 2026-12-05). The
    // chat holds its own default, «high», unless the person chooses.
    Family { id: "qwen4", title: "Qwen4", architectures: &["qwen4exp", "qwen4_moe"], names: &["qwen4"],
        control: Control::SwitchEffort { values: &QWEN4_LEVELS }, server_default_on: true, chat_default: "high", job_default: AUTO,
        source: "tokenizer.chat_template of Qwen4-35B-A3B-Q8_0 (ggml-org 06c1bf24), read 2026-12-04" },
    Family { id: "muse-glimmer", title: "Muse Glimmer", architectures: &["muse-glimmer"], names: &["muse-glimmer-1.5", "muse glimmer 1.5"],
        control: Control::Effort { off: "low", off_floor: 0, values: &MUSE_LEVELS }, server_default_on: true, chat_default: "medium", job_default: "medium",
        source: "tokenizer.chat_template of Muse-Glimmer-1.5-30B-Q8_0.gguf (unsloth 3fd47b68), read 2026-12-23" },
];

/// The family of a GGUF from its metadata: a line of [`FAMILIES`] by architecture, then by name;
/// otherwise one made from what its template reads (on/off only).
pub fn family_of(metadata: Option<&Map<String, Value>>) -> Family {
    let Some(meta) = metadata else { return unknown() };
    let text = |k: &str| meta.get(k).and_then(Value::as_str).unwrap_or("").to_lowercase();
    let (arch, name) = (text("general.architecture"), text("general.name"));
    // Architecture and name together first: two families can share an architecture (Qwen3.8 27B's
    // file declares Qwen3.5's `qwen35`).
    if let Some(f) = FAMILIES.iter().find(|f| f.architectures.contains(&arch.as_str()) && f.names.iter().any(|n| name.contains(n))) {
        return *f;
    }
    if let Some(f) = FAMILIES.iter().find(|f| f.architectures.contains(&arch.as_str())) {
        return *f;
    }
    if let Some(f) = FAMILIES.iter().find(|f| f.names.iter().any(|n| name.contains(n))) {
        return *f;
    }
    let template = meta.get("tokenizer.chat_template").and_then(Value::as_str);
    Family { control: control_from_template(template), ..unknown() }
}

/// A template's control when its family is not in the table: on/off by the variable it reads.
pub fn control_from_template(template: Option<&str>) -> Control {
    match template {
        None => Control::Unknown,
        Some(t) if t.contains("reasoning_effort") && t.contains("enable_thinking") => Control::Both,
        Some(t) if t.contains("reasoning_effort") => Control::Effort { off: "none", off_floor: 0, values: &[] },
        Some(t) if t.contains("enable_thinking") => Control::Switch { default_on: !t.contains("enable_thinking | default(false)") },
        Some(_) => Control::Fixed,
    }
}

fn unknown() -> Family {
    Family { id: "", title: "", architectures: &[], names: &[], control: Control::Unknown, server_default_on: true,
             chat_default: AUTO, job_default: AUTO, source: "not verified: on/off only" }
}

/// Whether a model can think, from what its template reads (its family's line, else the variables
/// in the template), never from a literal marker: Gemma 4 writes `<|think|>`, not `<think>`, and was
/// reported as not thinking, so a job on Medium never reasoned (misura-ragionamento, 2026-11-29).
/// A template that is not read keeps the caller's old guess (`fallback`).
pub fn can_think(metadata: Option<&Map<String, Value>>, fallback: bool) -> bool {
    match family_of(metadata).control {
        Control::Switch { .. } | Control::Effort { .. } | Control::SwitchEffort { .. } | Control::Both => true,
        Control::Fixed => metadata
            .and_then(|m| m.get("tokenizer.chat_template").and_then(Value::as_str))
            .is_some_and(|t| t.contains("<think>") || t.contains("reasoning_content")),
        Control::Unknown => fallback,
    }
}

/// The levels a person can choose for a family, Automatic aside: Off and On for a model with only
/// a switch; Off and its own named efforts for one with verified efforts; On alone for a model that
/// cannot be turned off.
pub fn levels(control: Control) -> Vec<Level> {
    match control {
        Control::Effort { off, values, .. } if !values.is_empty() => {
            // A minimum that is itself a named level cannot turn reasoning off.
            if values.first().and_then(|l| l.effort) == Some(off) {
                return values.to_vec();
            }
            let mut all = vec![Level { effort: Some(off), ..OFF_LEVEL }];
            all.extend_from_slice(values);
            all
        }
        Control::SwitchEffort { values } if !values.is_empty() => {
            let mut all = vec![OFF_LEVEL];
            all.extend_from_slice(values);
            all
        }
        Control::Fixed => vec![ON_LEVEL],
        _ => vec![OFF_LEVEL, ON_LEVEL],
    }
}

/// Whether a family's menu offers named levels (beyond on and off).
pub fn has_named_levels(control: Control) -> bool {
    matches!(control, Control::Effort { values, .. } | Control::SwitchEffort { values } if !values.is_empty())
}

/// A level id as it arrives (a header, a stored choice): the old token levels mean On.
pub fn normalize(id: &str) -> &str {
    if OLD_LEVELS.contains(&id) { ON } else { id }
}

/// The nearest level a model has to a level of another model (a chat that changes model): the same
/// id when it has it, else On for a named effort on a model with only on/off, else the effort at the
/// same share of the way from the least to the most.
pub fn nearest(control: Control, from: Control, id: &str) -> &'static str {
    let id = normalize(id);
    if id == AUTO {
        return AUTO;
    }
    let to = levels(control);
    if let Some(l) = to.iter().find(|l| l.id == id) {
        return l.id;
    }
    if id == OFF {
        // A model that has named efforts but no Off starts at its lowest effort.
        return to.first().filter(|l| l.effort.is_some()).map_or(AUTO, |l| l.id);
    }
    // On, carried to a model with named efforts: it decides per message.
    if id == ON {
        return AUTO;
    }
    let thinking_to: Vec<_> = to.iter().filter(|l| l.id != OFF).collect();
    let mine: Vec<_> = levels(from).into_iter().filter(|l| l.id != OFF).collect();
    let Some(at) = mine.iter().position(|l| l.id == id) else {
        // On, carried to a model with named efforts: it decides per message.
        return if has_named_levels(control) { AUTO } else { thinking_to.first().map_or(AUTO, |l| l.id) };
    };
    let share = if mine.len() <= 1 { 1.0 } else { at as f64 / (mine.len() - 1) as f64 };
    let j = (share * thinking_to.len().saturating_sub(1) as f64).round() as usize;
    thinking_to.get(j).map_or(AUTO, |l| l.id)
}

/// What the engine sends for a request, and what it ran with.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// Template variables (`chat_template_kwargs`) to add.
    pub vars: Map<String, Value>,
    /// llama-server's top-level `reasoning_effort` (the named effort, when one is sent).
    pub effort: Option<String>,
    /// A cap on thinking tokens the caller asked for (the host's own internal calls); never one of
    /// the engine's.
    pub tokens: Option<u64>,
    /// What ran: [`OFF`], [`ON`] or a named effort's id.
    pub level: String,
}

impl Applied {
    /// The record callers keep: `{"model", "level", "tokens", "effort"}`.
    pub fn record(&self, model: &str) -> Value {
        json!({"model": model, "level": self.level, "tokens": self.tokens, "effort": self.effort})
    }
}

/// Map a request's `think` (bool, a level id, or an effort the template reads; absent: the server's
/// default) onto what the family's template reads. `cap`: the caller's own cap on thinking tokens.
pub fn apply(control: Control, think: &Value, cap: Option<u64>) -> Applied {
    let mut vars = Map::new();
    let asked = match think {
        Value::Bool(b) => Some(if *b { ON.to_string() } else { OFF.to_string() }),
        Value::String(s) => Some(normalize(&s.trim().to_lowercase()).to_string()),
        _ => None,
    };
    let off_asked = asked.as_deref().is_some_and(|a| a == OFF || a == "none" || a == "off" || a == "false");
    if off_asked {
        match control {
            Control::Switch { .. } | Control::SwitchEffort { .. } => {
                vars.insert("enable_thinking".into(), json!(false));
            }
            Control::Effort { off, values, .. } => {
                vars.insert("reasoning_effort".into(), json!(off));
                if let Some(min) = values.first().filter(|l| l.effort == Some(off)) {
                    // Startup, the router and old chats can still request Off.
                    // Report what the template actually receives, also on the direct wire.
                    return Applied { vars, effort: Some(off.into()), tokens: cap, level: min.id.into() };
                }
            }
            Control::Unknown | Control::Both => {
                vars.insert("enable_thinking".into(), json!(false));
                vars.insert("reasoning_effort".into(), json!("none"));
            }
            // Cannot be turned off: it thinks.
            Control::Fixed => return on(Map::new(), cap),
        }
        return Applied { vars, effort: None, tokens: None, level: OFF.into() };
    }
    // No `think`: nothing sent (as before); llama-server then renders with thinking on, even for
    // Gemma 4 (misura-ragionamento, 2026-11-29).
    let Some(asked) = asked else { return on(vars, cap) };
    match control {
        Control::Switch { .. } | Control::Both => {
            vars.insert("enable_thinking".into(), json!(true));
        }
        Control::Unknown => {
            vars.insert("enable_thinking".into(), json!(true));
            // A template not read: a word that is no level of ours goes on as the effort, as before.
            if asked != ON {
                vars.insert("reasoning_effort".into(), json!(asked));
                let mut a = on(vars, cap);
                a.effort = Some(asked.clone());
                a.level = asked;
                return a;
            }
        }
        Control::SwitchEffort { values } => {
            vars.insert("enable_thinking".into(), json!(true));
            if let Some(v) = values.iter().find(|l| l.id == asked || l.effort == Some(asked.as_str())) {
                let effort = v.effort.unwrap_or(v.id).to_string();
                vars.insert("reasoning_effort".into(), json!(effort));
                let mut a = on(vars, cap);
                a.effort = Some(effort);
                a.level = v.id.into();
                return a;
            }
        }
        Control::Effort { values, .. } => {
            if let Some(v) = values.iter().find(|l| l.id == asked || l.effort == Some(asked.as_str())) {
                let effort = v.effort.unwrap_or(v.id).to_string();
                vars.insert("reasoning_effort".into(), json!(effort));
                let mut a = on(vars, cap);
                a.effort = Some(effort);
                a.level = v.id.into();
                return a;
            }
            // On, or an effort not verified for the family: the template's own default effort.
        }
        Control::Fixed => {}
    }
    on(vars, cap)
}

fn on(vars: Map<String, Value>, cap: Option<u64>) -> Applied {
    Applied { vars, effort: None, tokens: cap, level: ON.into() }
}

/// A level's plain name for a person, in English or Italian.
pub fn name(id: &str, english: bool) -> String {
    let id = normalize(id);
    let found = [OFF_LEVEL, ON_LEVEL].iter().chain(FAMILIES.iter().flat_map(|f| match f.control {
        Control::Effort { values, .. } | Control::SwitchEffort { values } => values.iter(),
        _ => [].iter(),
    })).find(|l| l.id == id).copied();
    match (found, id) {
        (Some(l), _) => (if english { l.en } else { l.it }).to_string(),
        (None, AUTO) => (if english { "Automatic" } else { "Automatico" }).to_string(),
        (None, other) => other.to_string(),
    }
}

/// The table for the page and Settings: a family's levels and defaults.
pub fn describe(family: &Family) -> Value {
    let levels: Vec<Value> = levels(family.control).iter().map(|l| json!({
        "id": l.id, "en": l.en, "it": l.it, "hint_en": l.hint_en, "hint_it": l.hint_it,
    })).collect();
    let (control, template_default_on) = match family.control {
        Control::Switch { default_on } => ("switch", Some(default_on)),
        Control::Effort { values, .. } if !values.is_empty() => ("effort", None),
        Control::Effort { .. } => ("effort_on_off", None),
        Control::SwitchEffort { values } if !values.is_empty() => ("effort", None),
        Control::SwitchEffort { .. } => ("switch", None),
        Control::Fixed => ("fixed", None),
        Control::Both => ("switch_and_effort", None),
        Control::Unknown => ("unknown", None),
    };
    json!({"family": family.id, "control": control, "named_levels": has_named_levels(family.control), "levels": levels,
           "template_default_on": template_default_on, "server_default_on": family.server_default_on,
           "chat_default": family.chat_default, "job_default": family.job_default, "source": family.source})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(arch: &str, name: &str, template: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("general.architecture".into(), json!(arch));
        m.insert("general.name".into(), json!(name));
        m.insert("tokenizer.chat_template".into(), json!(template));
        m
    }

    const VALUES: [Level; 2] = [
        Level { id: "low", en: "Low", it: "Poco", hint_en: "", hint_it: "", effort: Some("low") },
        Level { id: "high", en: "High", it: "Molto", hint_en: "", hint_it: "", effort: Some("high") },
    ];

    #[test]
    fn the_family_comes_from_the_file_not_the_callers_name() {
        // Arc's Medium is called qwen3.8:27b but its file is Gemma 4.
        assert_eq!(family_of(Some(&meta("gemma4", "gemma-4-26B-A4B-it", ""))).id, "gemma4");
        assert_eq!(family_of(Some(&meta("qwen35moe", "", ""))).id, "qwen3.6");
        assert_eq!(family_of(Some(&meta("qwen35", "Qwen3.5-4B", ""))).id, "qwen3.5");
        assert_eq!(family_of(Some(&meta("inkling2", "Inkling-2-Mini", ""))).id, "inkling2");
        // ggml-org's Inkling 2 Mini GGUF says `inkling2_loop` (candidati/ggml-org--Inkling-2-Mini-GGUF.json),
        // whatever its general.name says.
        assert_eq!(family_of(Some(&meta("inkling2_loop", "", ""))).id, "inkling2");
        // A file the table does not know: on/off by what its template reads.
        let other = family_of(Some(&meta("llama", "x", "{% if reasoning_effort %}")));
        assert_eq!(other.control, Control::Effort { off: "none", off_floor: 0, values: &[] });
        let other = family_of(Some(&meta("llama", "x", "{%- set enable_thinking = enable_thinking | default(false) -%}")));
        assert_eq!(other.control, Control::Switch { default_on: false });
        assert_eq!(family_of(Some(&meta("llama", "x", "plain"))).control, Control::Fixed);
        // A new family whose template reads both: each control is sent.
        let both = family_of(Some(&meta("newarch", "x", "{% if enable_thinking %}{{ reasoning_effort }}{% endif %}"))).control;
        assert_eq!(both, Control::Both);
        assert_eq!(Value::Object(apply(both, &json!(false), None).vars), json!({"enable_thinking": false, "reasoning_effort": "none"}));
        assert_eq!(Value::Object(apply(both, &json!(true), None).vars), json!({"enable_thinking": true}));
        assert_eq!(family_of(None).control, Control::Unknown);
    }

    /// Gemma 4's template marks reasoning with `<|think|>` and reads `enable_thinking`: it thinks.
    #[test]
    fn thinking_support_comes_from_what_the_template_reads_not_a_marker() {
        let gemma = meta("gemma4", "gemma-4-26B-A4B-it", "{%- set enable_thinking = enable_thinking | default(false) -%}{{- '<|think|>' -}}");
        assert!(can_think(Some(&gemma), false));
        let new_family = meta("newarch", "New Model", "{%- if enable_thinking %}<|channel|>{% endif %}");
        assert!(can_think(Some(&new_family), false), "a family not in the table, read from its template");
        assert!(!can_think(Some(&meta("newarch", "x", "plain")), true));
        assert!(can_think(Some(&meta("newarch", "x", "<think></think>")), false));
        assert!(can_think(None, true) && !can_think(None, false), "not read: the caller's guess");
    }

    /// Founder, 2026-11-29: a model with only on and off has no level menu; one with named efforts
    /// shows them. Earendel's token caps are not levels of a model.
    #[test]
    fn levels_are_only_what_the_model_really_has() {
        let ids = |c: Control| levels(c).iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(Control::Switch { default_on: true }), [OFF, ON]);
        assert_eq!(ids(Control::Effort { off: "none", off_floor: 0, values: &[] }), [OFF, ON], "efforts not verified: on/off");
        assert_eq!(ids(Control::Effort { off: "none", off_floor: 0, values: &VALUES }), [OFF, "low", "high"]);
        assert_eq!(ids(Control::Fixed), [ON]);
        // Named efforts only where they were measured on this Mac (2026-11-29): Inkling 2 and Qwen3.8; on the
        // Qwen4 trial branch also Qwen4, whose «low» the trial measures (docs/models/qwen4-35b-a3b-trial.md).
        for f in FAMILIES {
            assert_eq!(has_named_levels(f.control), ["inkling2", "qwen3.8", "qwen4", "muse-glimmer"].contains(&f.id), "{}", f.id);
        }
        assert_eq!(FAMILIES.iter().find(|f| f.id == "gemma4").map(|f| (f.control, f.server_default_on)),
                   Some((Control::Switch { default_on: false }, true)), "template off, server on");
    }

    #[test]
    fn a_model_is_never_sent_a_variable_its_template_does_not_read() {
        let qwen = Control::Switch { default_on: true };
        let inkling = FAMILIES[3].control;
        let off = apply(qwen, &json!(false), None);
        assert_eq!(Value::Object(off.vars), json!({"enable_thinking": false}));
        let off = apply(inkling, &json!(false), None);
        assert_eq!(Value::Object(off.vars), json!({"reasoning_effort": "none"}));
        let on = apply(inkling, &json!(true), None);
        assert!(on.vars.is_empty(), "Inkling on keeps its own default effort: {:?}", on.vars);
        let on = apply(qwen, &json!(true), None);
        assert_eq!(Value::Object(on.vars.clone()), json!({"enable_thinking": true}));
        assert_eq!((on.tokens, on.level.as_str()), (None, ON), "no cap of Earendel's");
        // An unknown template keeps both, as before.
        let off = apply(Control::Unknown, &json!(false), None);
        assert_eq!(Value::Object(off.vars), json!({"enable_thinking": false, "reasoning_effort": "none"}));
    }

    /// Qwen4-35B-A3B (ggml-org 06c1bf24, read 2026-12-04): `qwen4exp`. Its template raises on any effort but
    /// xhigh, high, low and off, and on `enable_thinking` true with effort off. Read from the template alone,
    /// off was the effort `off` alone; but llama-server b12977 passes `enable_thinking` true when the caller
    /// does not, so that raised in the app (2026-12-05). Off is the switch; a level is the switch plus its effort.
    #[test]
    fn qwen4_is_turned_off_with_the_switch_its_server_accepts() {
        let template = "{%- set enable_thinking = enable_thinking | default(none) -%}{%- set reasoning_effort = reasoning_effort | default(none) -%}";
        let f = family_of(Some(&meta("qwen4exp", "Qwen4-35B-A3B", template)));
        assert_eq!(f.id, "qwen4");
        assert_eq!(Value::Object(apply(f.control, &json!(false), None).vars), json!({"enable_thinking": false}));
        assert_eq!(Value::Object(apply(f.control, &json!("spento"), None).vars), json!({"enable_thinking": false}));
        assert_eq!(Value::Object(apply(f.control, &json!(true), None).vars), json!({"enable_thinking": true}), "on: the template's own default effort");
        assert!(apply(f.control, &Value::Null, None).vars.is_empty());
        // Its efforts are the template's own; «medium» is not one of them, so a job keeps the model's own
        // default (high): «medium where the model has it, otherwise its own default» (founder, 2026-12-05).
        assert!(has_named_levels(f.control));
        for effort in ["low", "high", "xhigh"] {
            assert_eq!(Value::Object(apply(f.control, &json!(effort), None).vars), json!({"enable_thinking": true, "reasoning_effort": effort}));
        }
        assert_eq!(f.job_default, AUTO);
    }

    #[test]
    fn old_levels_still_arrive_and_mean_on() {
        let qwen = Control::Switch { default_on: true };
        for old in OLD_LEVELS {
            let a = apply(qwen, &json!(old), None);
            assert_eq!((a.level.as_str(), Value::Object(a.vars)), (ON, json!({"enable_thinking": true})), "{old}");
            assert_eq!(normalize(old), ON);
        }
        assert_eq!(name("alto", true), "On");
    }

    #[test]
    fn what_ran_is_reported_not_what_was_asked() {
        let qwen = Control::Switch { default_on: true };
        // The host's own call with its own cap keeps it and says so.
        let routed = apply(qwen, &json!(true), Some(384));
        assert_eq!((routed.level.as_str(), routed.tokens), (ON, Some(384)));
        // No `think`: llama-server turns thinking on even for Gemma 4.
        let absent = apply(Control::Switch { default_on: false }, &Value::Null, None);
        assert_eq!((absent.level.as_str(), absent.tokens), (ON, None));
        assert!(absent.vars.is_empty());
        // A model that cannot be turned off reports that it thought.
        assert_eq!(apply(Control::Fixed, &json!(false), None).level, ON);
    }

    #[test]
    fn named_efforts_are_sent_only_when_verified() {
        let effort = Control::Effort { off: "none", off_floor: 0, values: &VALUES };
        let a = apply(effort, &json!("high"), None);
        assert_eq!((Value::Object(a.vars), a.effort.as_deref(), a.level.as_str()), (json!({"reasoning_effort": "high"}), Some("high"), "high"));
        let a = apply(effort, &json!("xhigh"), None);
        assert!(a.vars.is_empty() && a.effort.is_none(), "an effort not verified: the template's default, {a:?}");
        // On a model with only a switch an effort is just on.
        let a = apply(Control::Switch { default_on: true }, &json!("high"), None);
        assert_eq!((Value::Object(a.vars), a.level.as_str()), (json!({"enable_thinking": true}), ON));
    }

    /// unsloth's Qwen3.8 27B Q8_0 declares `qwen35`, Qwen3.5's architecture, with `general.name`
    /// «Qwen3.8-27B» (read from the file, 2026-11-29): it was taken for Qwen3.5, a switch with no levels,
    /// so a job could only send `think: true` and the template fell back to xhigh.
    #[test]
    fn qwen3_8_is_told_from_qwen3_5_by_its_name_and_has_its_levels() {
        let q38 = family_of(Some(&meta("qwen35", "Qwen3.8-27B", "")));
        assert_eq!(q38.id, "qwen3.8");
        assert_eq!(family_of(Some(&meta("qwen35", "Qwen3.5-4B", ""))).id, "qwen3.5");
        let ids: Vec<&str> = levels(q38.control).iter().map(|l| l.id).collect();
        assert_eq!(ids, [OFF, "low", "medium", "xhigh"]);
        // A level: thinking on with that effort; off: the switch, never an effort the template refuses.
        let a = apply(q38.control, &json!("medium"), None);
        assert_eq!((Value::Object(a.vars), a.level.as_str()), (json!({"enable_thinking": true, "reasoning_effort": "medium"}), "medium"));
        let off = apply(q38.control, &json!(false), None);
        assert_eq!((Value::Object(off.vars), off.level.as_str()), (json!({"enable_thinking": false}), OFF));
        let on = apply(q38.control, &json!(true), None);
        assert_eq!(Value::Object(on.vars), json!({"enable_thinking": true}), "On: the template's own default effort");
        assert!(can_think(Some(&meta("qwen35", "Qwen3.8-27B", "")), false) && has_named_levels(q38.control));
    }

    /// Inkling 2 Mini's efforts, each accepted by ggml-org's Q8_0 on this Mac (measures.jsonl, 2026-11-29:
    /// none, low, medium, high, max).
    #[test]
    fn inkling_2_offers_its_measured_efforts() {
        let ink = family_of(Some(&meta("inkling2_loop", "Inkling 2 Mini", "")));
        let ids: Vec<&str> = levels(ink.control).iter().map(|l| l.id).collect();
        assert_eq!(ids, [OFF, "low", "medium", "high", "max"]);
        let a = apply(ink.control, &json!("medium"), None);
        assert_eq!(Value::Object(a.vars), json!({"reasoning_effort": "medium"}));
        assert_eq!(Value::Object(apply(ink.control, &json!(false), None).vars), json!({"reasoning_effort": "none"}));
    }

    #[test]
    fn changing_model_keeps_the_nearest_level() {
        let qwen = Control::Switch { default_on: true };
        let effort = Control::Effort { off: "none", off_floor: 0, values: &VALUES };
        assert_eq!(nearest(qwen, qwen, ON), ON);
        assert_eq!(nearest(qwen, qwen, "alto"), ON, "an old level is On");
        assert_eq!(nearest(qwen, effort, "high"), ON);
        assert_eq!(nearest(effort, qwen, ON), AUTO, "On on a model with efforts: it decides per message");
        assert_eq!(nearest(effort, qwen, OFF), OFF);
        assert_eq!(nearest(qwen, effort, AUTO), AUTO);
        assert_eq!(nearest(Control::Fixed, qwen, OFF), AUTO, "cannot be turned off: Automatic");
    }

    /// Measured 2026-11-29 (output/ragionamento-2026-11-29/RAPPORTO.md): Gemma 4 jobs off 8/16 in 49 s,
    /// on 4/8 in 345 s, so its jobs stay off now that it is known to think; Qwen3.6 jobs think as before
    /// (Automatico: the job thinks when the model can); the chat was not measured and stays Automatico.
    /// Founder decision 2026-12-05: a model with levels works at «medium» unless the person chooses
    /// (Inkling 2 Mini at «low» passed 5 of 5 quick-bench jobs in 32.8 min against 118.7 at its
    /// default, S3 docs/0.5.0/s3-ab); a model without levels keeps its own default. Since 2026-12-05 the
    /// chat holds the same level on models whose template writes it first (a change re-reads the chat).
    #[test]
    fn the_defaults_are_the_measured_ones() {
        let default = |id: &str| FAMILIES.iter().find(|f| f.id == id).map(|f| (f.chat_default, f.job_default));
        assert_eq!(default("gemma4"), Some((AUTO, OFF)), "fixing Gemma's detection must not turn its jobs on");
        assert_eq!(default("qwen3.6"), Some((AUTO, AUTO)));
        // Their templates also render the level before the messages (as Qwen4's): the chat holds one.
        assert_eq!(default("inkling2"), Some(("medium", "medium")));
        assert_eq!(default("qwen3.8"), Some(("medium", "medium")));
        assert_eq!(default("qwen4"), Some(("high", AUTO)), "a level change rewrites Qwen4's first prompt line");
        assert_eq!(default("muse-glimmer"), Some(("medium", "medium")));
        for f in FAMILIES.iter().filter(|f| !["gemma4", "inkling2", "qwen3.8", "qwen4", "muse-glimmer"].contains(&f.id)) {
            assert_eq!((f.chat_default, f.job_default), (AUTO, AUTO), "{}", f.id);
        }
        // Every job default with levels is one of the model's own levels.
        for f in FAMILIES.iter() {
            if let Control::Effort { values, .. } | Control::SwitchEffort { values } = f.control {
                assert!(f.job_default == AUTO || values.iter().any(|l| l.id == f.job_default), "{}", f.id);
            }
        }
        assert_eq!(describe(&FAMILIES[2])["job_default"], OFF);
    }

    /// Qwen4-35B-A3B under llama-server b12977: the server passes `enable_thinking` true when the caller
    /// says nothing, and the template raises on true with effort «off» (setup stopped at «Arc Light did not
    /// load», candidate 3b85678da, 2026-12-05). Off is `enable_thinking` false, which the template renders
    /// as «Reasoning effort is set to off» with an empty think block; a level is true plus its effort.
    #[test]
    fn qwen4_turns_off_with_the_switch_and_never_sends_effort_off_alone() {
        let qwen4 = family_of(Some(&meta("qwen4exp", "Qwen4-35B-A3B", "{{ reasoning_effort }}{{ enable_thinking }}")));
        assert_eq!(qwen4.id, "qwen4");
        let off = apply(qwen4.control, &json!(false), None);
        assert_eq!((Value::Object(off.vars), off.level.as_str()), (json!({"enable_thinking": false}), OFF));
        let low = apply(qwen4.control, &json!("low"), None);
        assert_eq!(Value::Object(low.vars), json!({"enable_thinking": true, "reasoning_effort": "low"}));
        let on = apply(qwen4.control, &json!(true), None);
        assert_eq!(Value::Object(on.vars), json!({"enable_thinking": true}));
        let ids: Vec<&str> = levels(qwen4.control).iter().map(|l| l.id).collect();
        assert_eq!(ids, [OFF, "low", "high", "xhigh"]);
    }

    #[test]
    fn muse_glimmer_startup_and_chat_send_only_supported_efforts() {
        let f = family_of(Some(&meta("muse-glimmer", "Muse-Glimmer-1.5-30B", "{{ reasoning_effort }}")));
        let allowed = ["low", "medium", "high", "xhigh"];
        for v in [json!(false), json!("spento"), json!("none"), json!("off"), json!("false")] {
            let startup = apply(f.control, &v, None);
            assert_eq!(Value::Object(startup.vars), json!({"reasoning_effort": "low"}), "{v}");
            assert_eq!(startup.level, "low");
            assert_eq!(startup.effort.as_deref(), Some("low"));
        }
        assert_eq!(levels(f.control).iter().map(|l| l.id).collect::<Vec<_>>(), allowed);
        assert_eq!(nearest(f.control, Control::Unknown, OFF), "low");
        for effort in allowed {
            let sent = apply(f.control, &json!(effort), None);
            assert_eq!(sent.level, effort);
            assert_eq!(sent.effort.as_deref(), Some(effort));
            assert_eq!(Value::Object(sent.vars), json!({"reasoning_effort":effort}));
        }
        assert_eq!((f.chat_default, f.job_default), ("medium", "medium"));
        assert!(apply(f.control, &Value::Null, None).vars.is_empty());
    }
}
