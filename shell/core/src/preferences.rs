//! The Swift app's preferences, carried once into the host's `/preferences` (chat protocol 1.21.0,
//! S2's a77599c5b): the 16 keys keep today's UserDefaults names. On the first open of the chat the shell
//! reads them from the Swift domain and sends what today's app shows for each (a value it would not
//! show is sent as what it shows instead, e.g. an archive period it does not offer is «never»), only
//! for the keys the Swift app saved. The host refuses a whole PATCH for one bad value, so
//! `EarendelTerminalEnv` goes in a PATCH of its own, without the lines today's app skips
//! (`WorkspaceSettings.parse`). Nothing is sent when the person already changed a preference in 0.6.0.

use serde_json::{json, Map, Value};

/// The keys, as the Swift app and the host name them.
pub const KEYS: [&str; 16] = [
    "notifyWhenArcFinishes",
    "EarendelNotify.approval",
    "EarendelNotify.needsAnswer",
    "EarendelNotify.replyReady",
    "EarendelNotify.failed",
    "EarendelNotify.background",
    "keepMacAwakeWhileArcWorks",
    "EarendelShortcuts",
    "EarendelAutoArchiveDays",
    "EarendelWorkFolder",
    "EarendelRepoRoots",
    "EarendelRepoExcludes",
    "EarendelVoiceDictation",
    "EarendelVoiceLanguage",
    "EarendelVoiceMaxSeconds",
    "EarendelTerminalEnv",
];

/// The host's preferences before anyone changed them (`Preferences::default`, today's app's).
pub fn defaults() -> Value {
    json!({
        "notifyWhenArcFinishes": true, "EarendelNotify.approval": false, "EarendelNotify.needsAnswer": false,
        "EarendelNotify.replyReady": true, "EarendelNotify.failed": true, "EarendelNotify.background": true,
        "keepMacAwakeWhileArcWorks": true, "EarendelShortcuts": {}, "EarendelAutoArchiveDays": 0,
        "EarendelWorkFolder": "", "EarendelRepoRoots": [],
        "EarendelRepoExcludes": ["node_modules", ".build", "build", "target", "Library", ".Trash"],
        "EarendelVoiceDictation": true, "EarendelVoiceLanguage": "auto", "EarendelVoiceMaxSeconds": 0,
        "EarendelTerminalEnv": ""
    })
}

/// The two PATCH bodies: everything but the terminal's variables, then those alone.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub main: Option<Value>,
    pub terminal_env: Option<Value>,
}

/// `swift`: the Swift domain's values for [`KEYS`]. `host`: the host's `GET /preferences`. None when
/// there is nothing to send (no Swift values, or the person already changed something in 0.6.0).
pub fn plan(swift: &Map<String, Value>, host: &Value) -> Option<Plan> {
    if changed_key(host).is_some() {
        return None;
    }
    let mut main = Map::new();
    for key in KEYS.iter().filter(|k| **k != "EarendelTerminalEnv") {
        let Some(value) = swift.get(*key) else { continue };
        if let Some(shown) = shown(key, value) {
            main.insert(key.to_string(), shown);
        }
    }
    let terminal_env = terminal_env_plan(swift, host);
    if main.is_empty() && terminal_env.is_none() {
        return None;
    }
    Some(Plan { main: (!main.is_empty()).then_some(Value::Object(main)), terminal_env })
}

/// The first of [`KEYS`] whose value is not the host's default (a key the host adds later is not
/// looked at): None while nobody chose anything in 0.6.0.
pub fn changed_key(host: &Value) -> Option<&'static str> {
    let defaults = defaults();
    KEYS.iter().copied().find(|k| host.get(*k) != defaults.get(*k))
}

/// The terminal variables' PATCH alone: also tried again on a later launch when the first PATCH went
/// and this one did not, while the host still has none of the person's own.
pub fn terminal_env_plan(swift: &Map<String, Value>, host: &Value) -> Option<Value> {
    if host.get("EarendelTerminalEnv").and_then(Value::as_str) != Some("") {
        return None;
    }
    let text = kept_lines(swift.get("EarendelTerminalEnv").and_then(Value::as_str)?);
    text.lines().any(|l| !l.trim().is_empty() && !l.trim().starts_with('#')).then(|| json!({ "EarendelTerminalEnv": text }))
}

/// What today's app shows for `key` when the Swift domain holds `value` (None: a value of a kind the
/// app does not read for it, which it shows as the default, so nothing is sent).
fn shown(key: &str, value: &Value) -> Option<Value> {
    let int = || value.as_i64().or_else(|| value.as_f64().map(|f| f as i64));
    let choice = |choices: &[i64]| int().map(|n| json!(if choices.contains(&n) { n } else { 0 }));
    let strings = |keep: &dyn Fn(&str) -> bool| value.as_array().map(|a| json!(a.iter().filter_map(Value::as_str).filter(|s| keep(s)).take(200).collect::<Vec<_>>()));
    match key {
        // `dictionary(forKey:) as? [String: String]`: one value of another kind and the app shows
        // every default; a stored key it cannot read is no shortcut.
        "EarendelShortcuts" => value.as_object().filter(|m| m.values().all(Value::is_string)).map(|m| {
            Value::Object(
                m.iter()
                    .filter(|(id, _)| !id.is_empty() && id.len() <= 64)
                    .take(200)
                    .map(|(id, v)| (id.clone(), json!(v.as_str().and_then(stored_shortcut).unwrap_or_default())))
                    .collect(),
            )
        }),
        "EarendelAutoArchiveDays" => choice(&[0, 7, 14, 30, 60, 90]),
        "EarendelVoiceMaxSeconds" => choice(&[0, 30, 60, 120, 300]),
        "EarendelVoiceLanguage" => value.as_str().map(|l| json!(if ["auto", "it", "en"].contains(&l) { l } else { "auto" })),
        "EarendelWorkFolder" => value.as_str().filter(|f| absolute(f)).map(|f| json!(f)),
        "EarendelRepoRoots" => strings(&absolute),
        "EarendelRepoExcludes" => strings(&|n: &str| !n.trim().is_empty() && n.len() <= 255 && !n.contains('/') && !n.contains('\0')),
        // The rest are switches: `bool(forKey:)` reads a number as well.
        _ => value.as_bool().or_else(|| value.as_f64().map(|n| n != 0.0)).map(Value::Bool),
    }
}

fn absolute(path: &str) -> bool {
    path.starts_with('/') && path.len() <= 4096 && !path.contains('\0')
}

/// A shortcut as the app reads it (QuickEntry.swift `init?(stored:)`: modifier names, then a key code
/// below 128, joined by `+`), written again as the app writes it (`stored`); None when the app cannot
/// read it.
fn stored_shortcut(v: &str) -> Option<String> {
    const ORDER: [&str; 4] = ["control", "option", "shift", "command"];
    // Swift's `split(separator:)` leaves out empty parts.
    let mut parts: Vec<&str> = v.split('+').filter(|p| !p.is_empty()).collect();
    let code = parts.pop()?.parse::<u32>().ok().filter(|c| *c < 128)?;
    if !parts.iter().all(|m| ORDER.contains(m)) {
        return None;
    }
    let mut out: Vec<String> = ORDER.iter().filter(|m| parts.contains(m)).map(|m| m.to_string()).collect();
    out.push(code.to_string());
    Some(out.join("+"))
}

/// The second batch (6b's table s6b-userdefaults-keys.md, rows «→ add», and EarendelTerminalHeight):
/// the look, the window's parts and a few one-time notes, under today's names, which the host keeps
/// since chat protocol 1.24.0 ([`more_plan`]), with the language choice as `EarendelLanguage`.
/// `EarendelSetupSky` (the introduction's backdrop) the host keeps since 1.29.0; a 1.24 host leaves it
/// for a later launch. `settingsLastSection` stays local; `EarendelOnboardingMemory` went with the onboarding
/// answers (migrate.rs).
pub const MORE_KEYS: [&str; 41] = [
    "EarendelTheme", "EarendelAccent", "EarendelInterfaceFont", "EarendelInterfaceScale", "EarendelChatTextSize",
    "EarendelLineSpacing", "EarendelCodeFont", "EarendelCodeSize", "EarendelDensity", "EarendelComposerStyle",
    "EarendelChatWidth", "EarendelTranscriptView", "EarendelReasoningOpen", "EarendelDiffView", "EarendelReduceMotion",
    "EarendelViewMode", "EarendelPersonAvatar", "EarendelPersonInitials", "EarendelArcAvatar", "EarendelTerminalFont",
    "EarendelQuickEntryEnabled", "EarendelQuickEntryShortcut", "EarendelRightColumn", "EarendelWebSidebar",
    "EarendelSessionsHidden", "EarendelSidebarWidth", "EarendelPanelWidth", "EarendelTerminalHeight",
    "EarendelTerminalShown", "EarendelTerminalBottom", "EarendelSessionGrouping", "EarendelSessionOrder",
    "EarendelSessionState", "EarendelSessionArchived", "EarendelSessionTabs", "EarendelSessionSelected",
    "EarendelPanelTabs", "EarendelPanelSelected", "EarendelAddedModels", "EarendelChatGPTPlanWelcomed", "EarendelSetupSky",
];

/// How today's app reads a key, and what it shows when the value is not one it takes.
enum Read {
    /// `string(forKey:)` into an enum: one of these, else the first.
    Choice(&'static [&'static str]),
    /// `integer(forKey:)`, one of these, else the default.
    Size(&'static [i64], i64),
    /// `bool(forKey:)`.
    Switch,
    /// `object(forKey:) as? Bool ?? default`: only a number counts.
    SwitchOr(bool),
    /// `object(forKey:) as? Double ?? default`, kept within the range.
    Length(f64, f64, f64),
    /// `string(forKey:)` as written.
    Text,
}

fn read_rule(key: &str) -> Option<Read> {
    use Read::*;
    Some(match key {
        "EarendelTheme" => Choice(&["earendel", "notte", "carta", "ardesia", "catppuccin", "solarized", "everforest", "nord", "rosepine", "tokyonight", "one"]),
        "EarendelAccent" => Choice(&["earendel", "indigo", "sage", "plum", "graphite"]),
        "EarendelInterfaceFont" => Choice(&["system", "rounded", "serif", "avenir", "charter"]),
        // 110 % unless chosen (founder, 2026-12-04): a value the app does not offer is 110, an explicit 100 stays.
        "EarendelInterfaceScale" => Size(&[90, 100, 110, 125, 150, 175], 110),
        "EarendelChatTextSize" => Size(&[85, 100, 115, 130, 150], 100),
        "EarendelLineSpacing" => Choice(&["normal", "tight", "airy"]),
        "EarendelCodeFont" => Choice(&["sfMono", "menlo", "monaco", "courier"]),
        "EarendelCodeSize" => Size(&[12, 13, 14, 15, 16, 18], 14),
        "EarendelDensity" => Choice(&["comfortable", "compact"]),
        "EarendelComposerStyle" => Choice(&["claude", "codex"]),
        "EarendelChatWidth" => Choice(&["medium", "narrow", "full"]),
        "EarendelTranscriptView" => Choice(&["normal", "reasoning", "detailed"]),
        "EarendelDiffView" => Choice(&["open", "closed", "hidden"]),
        "EarendelViewMode" => Choice(&["simple", "advanced"]),
        "EarendelArcAvatar" => Choice(&["circle", "particles"]),
        "EarendelSessionGrouping" => Choice(&["date", "project"]),
        "EarendelSessionOrder" => Choice(&["recent", "title"]),
        "EarendelSessionState" => Choice(&["all", "working", "unread", "attention", "quiet"]),
        "EarendelSetupSky" => Choice(&["nebulosa", "polvere"]),
        "EarendelReasoningOpen" | "EarendelReduceMotion" | "EarendelRightColumn" | "EarendelWebSidebar" | "EarendelSessionsHidden"
        | "EarendelTerminalBottom" | "EarendelSessionArchived" | "EarendelChatGPTPlanWelcomed" => Switch,
        "EarendelQuickEntryEnabled" | "EarendelTerminalShown" => SwitchOr(true),
        // PaneWidths: sidebar 200-420 (260), panel 320-760 (320), bottom terminal 120-640 (220).
        "EarendelSidebarWidth" => Length(200.0, 420.0, 260.0),
        "EarendelPanelWidth" => Length(320.0, 760.0, 320.0),
        "EarendelTerminalHeight" => Length(120.0, 640.0, 220.0),
        "EarendelPersonInitials" | "EarendelTerminalFont" => Text,
        _ => return None,
    })
}

/// `string(forKey:)`: text, or a number's text.
fn defaults_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `integer(forKey:)`: a number, or text that starts with one; else 0.
fn defaults_integer(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::Bool(b) => *b as i64,
        Value::String(s) => {
            let t = s.trim_start();
            let end = t.char_indices().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+'))).map(|(i, c)| i + c.len_utf8()).last().unwrap_or(0);
            t[..end].parse().unwrap_or(0)
        }
        _ => 0,
    }
}

/// `bool(forKey:)`: a number not 0; text starting with Y, y, T, t or a digit 1-9 (NSString.boolValue).
fn defaults_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => s.trim_start().trim_start_matches(['+', '-']).trim_start_matches('0').chars().next().is_some_and(|c| "YyTt123456789".contains(c)),
        _ => false,
    }
}

/// A whole number as an integer, else as it is.
fn number(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        json!(f as i64)
    } else {
        json!(f)
    }
}

/// The second batch as today's app shows it, only for the keys the Swift app saved.
/// `person_picture`: `<support>/avatar-person.png` exists (without it the app shows the initials).
pub fn shown_more(swift: &Map<String, Value>, person_picture: bool) -> Map<String, Value> {
    let mut out = Map::new();
    for key in MORE_KEYS {
        let Some(value) = swift.get(key) else { continue };
        let shown = match key {
            "EarendelPersonAvatar" => json!(if defaults_string(value).as_deref() == Some("image") && person_picture { "image" } else { "initials" }),
            // QuickEntryShortcut(stored:), else the standard key (⌃⌥Space), which the host keeps as "".
            "EarendelQuickEntryShortcut" => json!(defaults_string(value).as_deref().and_then(stored_shortcut).unwrap_or_default()),
            // stringArray(forKey:): nil when one entry is not text.
            // The host keeps absolute paths only (a file the app added always is one).
            "EarendelAddedModels" => json!(value.as_array().filter(|a| a.iter().all(Value::is_string)).map(|a| a.iter().filter_map(Value::as_str).filter(|p| absolute(p)).take(200).collect::<Vec<_>>()).unwrap_or_default()),
            // TerminalFont.chosen: empty is the bundled family.
            // A family's name is one line (the host refuses a control character since 1.29.0).
            "EarendelTerminalFont" => match defaults_string(value).filter(|f| host_text(f) && !f.chars().any(char::is_control)) {
                Some(f) if f.is_empty() => json!(BUNDLED_TERMINAL_FONT),
                Some(f) => json!(f),
                None => continue,
            },
            "EarendelSessionTabs" | "EarendelSessionSelected" | "EarendelPanelTabs" | "EarendelPanelSelected" => continue,
            _ => match read_rule(key) {
                Some(Read::Choice(choices)) => json!(defaults_string(value).filter(|s| choices.contains(&s.as_str())).unwrap_or_else(|| choices[0].to_string())),
                Some(Read::Size(sizes, default)) => json!(Some(defaults_integer(value)).filter(|n| sizes.contains(n)).unwrap_or(default)),
                Some(Read::Switch) => json!(defaults_bool(value)),
                Some(Read::SwitchOr(default)) => json!(match value {
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
                    _ => default,
                }),
                Some(Read::Length(low, high, default)) => {
                    let f = value.as_f64().unwrap_or(default);
                    number(if f.is_finite() { f.clamp(low, high) } else { low })
                }
                Some(Read::Text) => match defaults_string(value).unwrap_or_default() {
                    t if host_text(&t) => json!(t),
                    _ => continue,
                },
                None => continue,
            },
        };
        out.insert(key.to_string(), shown);
    }
    // SessionTabs.init: [String], at most 10, each once ("" a new session's tab); malformed or empty is
    // one new session's tab; a selection out of range is the first.
    if swift.contains_key("EarendelSessionTabs") || swift.contains_key("EarendelSessionSelected") {
        let mut tabs: Vec<String> = Vec::new();
        if let Some(names) = swift.get("EarendelSessionTabs").and_then(Value::as_array).filter(|a| a.iter().all(Value::is_string)) {
            for name in names.iter().filter_map(Value::as_str).take(10) {
                if !tabs.iter().any(|t| t == name) {
                    tabs.push(name.to_string());
                }
            }
        }
        let selected = swift.get("EarendelSessionSelected").map(defaults_integer).unwrap_or(0);
        let shown_tab = usize::try_from(selected).ok().and_then(|i| tabs.get(i)).or(tabs.first()).cloned();
        // An id the host would refuse (longer than 128 bytes) is no conversation of its own: left out,
        // the shown tab staying the shown one.
        tabs.retain(|t| t.len() <= 128 && !t.contains('\0'));
        if !tabs.is_empty() {
            out.insert("EarendelSessionTabs".into(), json!(tabs));
        }
        let index = shown_tab.and_then(|t| tabs.iter().position(|x| *x == t)).unwrap_or(0);
        out.insert("EarendelSessionSelected".into(), json!(index));
    }
    // L10n.choice: appLanguage, else the old chat language, else «like the Mac».
    if swift.contains_key("appLanguage") || swift.contains_key("chatLocale") {
        let text = |k: &str| swift.get(k).and_then(defaults_string);
        let choice = match text("appLanguage").as_deref() {
            Some(l @ ("it" | "en" | "system")) => l.to_string(),
            _ => match text("chatLocale").as_deref() {
                Some("it-IT") => "it".into(),
                Some("en-US") => "en".into(),
                _ => "system".into(),
            },
        };
        out.insert("EarendelLanguage".into(), json!(choice));
    }
    // ChatPanelHost: known sections, each once; the selection one of them, else the first, else none.
    if swift.contains_key("EarendelPanelTabs") {
        const PANELS: [&str; 5] = ["changes", "browser", "files", "terminal", "activity"];
        let mut open: Vec<&str> = Vec::new();
        for name in swift.get("EarendelPanelTabs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if PANELS.contains(&name) && !open.contains(&name) {
                open.push(name);
            }
        }
        let selected = swift.get("EarendelPanelSelected").and_then(Value::as_str).filter(|s| open.contains(s)).or(open.first().copied());
        out.insert("EarendelPanelTabs".into(), json!(open));
        if let Some(selected) = selected {
            out.insert("EarendelPanelSelected".into(), json!(selected));
        }
    }
    out
}

/// The host's defaults for the second batch (chat protocol 1.24.0, S2's 7f3232528, `Preferences::default`):
/// today's app's. `EarendelLanguage` is the Swift app's `appLanguage`; `EarendelSetupSky` since 1.29.0 (953b26990).
/// `EarendelInterfaceScale` 110 since 1.45.4 (founder, 2026-12-04: 110 % unless chosen); `EarendelTranscriptView`
/// «reasoning» since 1.51.2 (6c, rc.1 3.14); `EarendelSessionGrouping` «project» since 1.60.0 (the sidebar's projects).
pub fn more_defaults() -> Value {
    json!({
        "EarendelLanguage": "system", "EarendelPersonAvatar": "initials", "EarendelPersonInitials": "", "EarendelArcAvatar": "circle",
        "EarendelTheme": "earendel", "EarendelAccent": "earendel", "EarendelInterfaceFont": "system", "EarendelInterfaceScale": 110,
        "EarendelChatTextSize": 100, "EarendelLineSpacing": "normal", "EarendelCodeFont": "sfMono", "EarendelCodeSize": 14,
        "EarendelDensity": "comfortable", "EarendelComposerStyle": "claude", "EarendelChatWidth": "medium",
        "EarendelTranscriptView": "reasoning", "EarendelReasoningOpen": false, "EarendelDiffView": "open", "EarendelReduceMotion": false,
        "EarendelViewMode": "simple", "EarendelTerminalFont": BUNDLED_TERMINAL_FONT, "EarendelRightColumn": false,
        "EarendelWebSidebar": false, "EarendelSessionsHidden": false, "EarendelSidebarWidth": 260.0, "EarendelPanelWidth": 320.0,
        "EarendelTerminalHeight": 220.0, "EarendelSessionGrouping": "project", "EarendelSessionOrder": "recent",
        "EarendelSessionState": "all", "EarendelSessionArchived": false, "EarendelTerminalBottom": false, "EarendelTerminalShown": true,
        "EarendelSessionTabs": [], "EarendelSessionSelected": 0, "EarendelPanelTabs": [], "EarendelPanelSelected": "",
        "EarendelQuickEntryEnabled": true, "EarendelQuickEntryShortcut": "", "EarendelAddedModels": [],
        "EarendelChatGPTPlanWelcomed": false, "EarendelSetupSky": "nebulosa"
    })
}

/// The second batch's PATCH and the keys it settles. `shown`: [`shown_more`]. `done`: the keys settled on
/// an earlier launch. A key the host keeps and `done` lacks is settled now, whatever happens to it; its
/// value goes only when the host still has its default and the Swift app showed something else, so a
/// choice made in 0.6.0 stays. A key the host does not keep yet waits for a host that does.
pub fn more_plan(shown: &Map<String, Value>, host: &Value, done: &[String]) -> (Map<String, Value>, Vec<String>) {
    let defaults = more_defaults();
    let mut patch = Map::new();
    let mut settled = Vec::new();
    for (key, default) in defaults.as_object().into_iter().flatten() {
        let Some(now) = host.get(key).filter(|_| !done.contains(key)) else { continue };
        settled.push(key.clone());
        if let Some(value) = shown.get(key).filter(|v| same(now, default) && !same(v, now)) {
            patch.insert(key.clone(), value.clone());
        }
    }
    (patch, settled)
}

/// Equal values, a number written as 260 or 260.0 alike.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// TerminalFont.bundledFamily: what the app shows when nothing was chosen.
const BUNDLED_TERMINAL_FONT: &str = "JetBrainsMono Nerd Font Mono";

/// The host's bound on a free text (PersonInitials, TerminalFont): a longer one would refuse the PATCH.
fn host_text(s: &str) -> bool {
    s.chars().count() <= 1000 && !s.contains('\0')
}

/// The Swift app's keys that v1 `/settings` keeps (and the old chat language, read when `appLanguage`
/// is not there).
pub const SETTINGS_KEYS: [&str; 7] =
    ["appLanguage", "chatLocale", "EarendelAppearance", "EarendelToolView", "EarendelVoiceReadAloud", "EarendelVoiceName", "EarendelOnboardingSeen"];

/// Kokoro's voices the Swift app offers (ArcSettings.voices): another name is no choice.
const SWIFT_VOICES: [&str; 4] = ["it", "im_nicola", "af_heart", "am_michael"];

/// One `PATCH /settings` with what today's app shows for language, look, tool calls, reading aloud and
/// the introduction, each only where the host still has its default (`default_settings`) and the
/// value differs. `swift`: the Swift domain's values, any key of it (an empty map: no Swift app here, so
/// nothing, not even its defaults). `language_file`: `<support>/language` exists, which the Swift app
/// writes at every launch and the host reads, so the language is already there.
pub fn settings_plan(swift: &Map<String, Value>, host: &Value, language_file: bool) -> Option<Value> {
    if swift.is_empty() {
        return None;
    }
    let text = |k: &str| swift.get(k).and_then(defaults_string);
    let mut patch = Map::new();
    if !language_file && host.get("language").and_then(Value::as_str) == Some("en") {
        // L10n.choice: appLanguage, else the old chatLocale; «like the Mac» stays the host's own.
        let chosen = match text("appLanguage").as_deref() {
            Some(l @ ("it" | "en")) => Some(l.to_string()),
            Some("system") => None,
            _ => match text("chatLocale").as_deref() {
                Some("it-IT") => Some("it".into()),
                Some("en-US") => Some("en".into()),
                _ => None,
            },
        };
        if let Some(l) = chosen.filter(|l| l != "en") {
            patch.insert("language".into(), json!(l));
        }
    }
    // WorkspacePrefs.appearance: dark unless the person chose (the host starts with the Mac's look).
    let appearance = text("EarendelAppearance").filter(|a| ["system", "light", "dark"].contains(&a.as_str())).unwrap_or_else(|| "dark".into());
    if host.get("appearance").and_then(Value::as_str) == Some("system") && appearance != "system" {
        patch.insert("appearance".into(), json!(appearance));
    }
    // ToolView: technical, or product (the host's "simple").
    if text("EarendelToolView").as_deref() == Some("product") && host.get("tool_calls").and_then(Value::as_str) == Some("technical") {
        patch.insert("tool_calls".into(), json!("simple"));
    }
    // Reading aloud is off until the person turns it on (the host starts with it on); the voice only
    // when it is one the app offers.
    let voice = host.get("voice");
    let at_default = voice.and_then(|v| v.get("enabled")).and_then(Value::as_bool) == Some(true)
        && voice.and_then(|v| v.get("voice")).is_none_or(Value::is_null)
        && voice.and_then(|v| v.get("interruption")).and_then(Value::as_bool) == Some(true);
    if at_default {
        let enabled = swift.get("EarendelVoiceReadAloud").is_some_and(defaults_bool);
        let chosen = text("EarendelVoiceName").filter(|v| SWIFT_VOICES.contains(&v.as_str()));
        if !enabled || chosen.is_some() {
            patch.insert("voice".into(), json!({"enabled": enabled, "voice": chosen, "interruption": true}));
        }
    }
    // OnboardingStore.shouldShow: false once the key is set (the marker file the host reads is the other half).
    if swift.get("EarendelOnboardingSeen").is_some_and(defaults_bool) && host.get("onboarding_seen").and_then(Value::as_bool) == Some(false) {
        patch.insert("onboarding_seen".into(), json!(true));
    }
    (!patch.is_empty()).then_some(Value::Object(patch))
}

/// `PATCH /settings {avatar}` with the person's picture (`<support>/avatar-person.png`) as it is, in a
/// data URL the host takes (PNG, JPEG, GIF or WebP by its first bytes, at most 2 MB); None when it is
/// none of those, too large, or the host already has a picture.
pub fn avatar_plan(bytes: &[u8], host: &Value) -> Option<Value> {
    if host.get("avatar").is_some_and(|a| !a.is_null()) {
        return None;
    }
    let kind = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return None;
    };
    let url = format!("data:image/{kind};base64,{}", base64(bytes));
    (url.len() <= 2 * 1024 * 1024).then(|| json!({ "avatar": url }))
}

/// Standard base64 with padding (RFC 4648).
pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The variables text without the lines today's app skips with a problem (`WorkspaceSettings.parse`,
/// the host's `preference_env`); blank lines and comments stay as the person wrote them.
pub fn kept_lines(text: &str) -> String {
    let kept: Vec<&str> = text.lines().filter(|raw| {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            return true;
        }
        let Some((name, _)) = line.split_once('=') else { return false };
        let name = name.trim();
        let mut chars = name.chars();
        let named = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && name.len() <= 64;
        let upper = name.to_ascii_uppercase();
        let reserved = ["PATH", "HOME", "SHELL", "PWD", "OLDPWD", "TERM", "TERM_PROGRAM", "USER", "LOGNAME", "TMPDIR"].contains(&name) || name.starts_with("EARENDEL_");
        let runs_code = ["DYLD_", "LD_", "PYTHON", "PERL", "RUBY", "NODE_", "GIT_", "BASH_", "ZDOTDIR", "PROMPT_COMMAND", "PS4"].iter().any(|p| upper.starts_with(p))
            || ["ENV", "PAGER", "MANPAGER", "EDITOR", "VISUAL", "SHELLOPTS", "IFS", "FPATH", "LESSOPEN", "LESSCLOSE"].contains(&upper.as_str())
            || upper.ends_with("_PAGER")
            || upper.ends_with("_EDITOR");
        let secret = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"].iter().any(|w| upper.contains(w));
        named && !reserved && !runs_code && !secret
    }).collect();
    let text = kept.join("\n");
    // The host takes at most 16 KB: whole lines up to that.
    if text.len() <= 16 * 1024 {
        return text;
    }
    let mut out = String::new();
    for line in kept {
        if out.len() + line.len() + 1 > 16 * 1024 {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_key() -> Map<String, Value> {
        json!({
            "notifyWhenArcFinishes": false, "EarendelNotify.approval": true, "EarendelNotify.needsAnswer": 1,
            "EarendelNotify.replyReady": false, "EarendelNotify.failed": false, "EarendelNotify.background": false,
            "keepMacAwakeWhileArcWorks": false,
            "EarendelShortcuts": {"newSession": "command+shift+45", "quit": "", "find": "hyper+3", "zoomIn": "command+200"},
            "EarendelAutoArchiveDays": 45,
            "EarendelWorkFolder": "/Users/p/Work",
            "EarendelRepoRoots": ["/Users/p/Code", "relative/dir", "/Users/p/Other"],
            "EarendelRepoExcludes": ["node_modules", "a/b", "  ", "dist"],
            "EarendelVoiceDictation": false, "EarendelVoiceLanguage": "fr", "EarendelVoiceMaxSeconds": 60,
            "EarendelTerminalEnv": "# mine\nFOO=bar baz\nAPI_TOKEN=secret\nPATH=/x\nnot a line\n\nLANG=it_IT.UTF-8\nDYLD_INSERT_LIBRARIES=/x.dylib"
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn every_key_comes_over_as_todays_app_shows_it() {
        let plan = plan(&every_key(), &defaults()).expect("a Mac with the Swift app's preferences");
        assert_eq!(
            plan.main,
            Some(json!({
                "notifyWhenArcFinishes": false, "EarendelNotify.approval": true, "EarendelNotify.needsAnswer": true,
                "EarendelNotify.replyReady": false, "EarendelNotify.failed": false, "EarendelNotify.background": false,
                "keepMacAwakeWhileArcWorks": false,
                // A stored key the app cannot read is shown as no shortcut; one it reads is written as
                // the app writes it (`stored`).
                "EarendelShortcuts": {"newSession": "shift+command+45", "quit": "", "find": "", "zoomIn": ""},
                // 45 is not one of the app's periods: it shows «never».
                "EarendelAutoArchiveDays": 0,
                "EarendelWorkFolder": "/Users/p/Work",
                "EarendelRepoRoots": ["/Users/p/Code", "/Users/p/Other"],
                "EarendelRepoExcludes": ["node_modules", "dist"],
                "EarendelVoiceDictation": false, "EarendelVoiceLanguage": "auto", "EarendelVoiceMaxSeconds": 60
            }))
        );
        assert_eq!(
            plan.terminal_env,
            Some(json!({"EarendelTerminalEnv": "# mine\nFOO=bar baz\n\nLANG=it_IT.UTF-8"})),
            "the lines today's app skips are left out: a secret's name, a reserved one, no =, one that runs code"
        );
    }

    #[test]
    fn nothing_is_sent_twice_or_over_the_persons_choices() {
        assert_eq!(plan(&Map::new(), &defaults()), None, "a Mac without the Swift app");
        let mut changed = defaults();
        changed["EarendelAutoArchiveDays"] = json!(30);
        assert_eq!(plan(&every_key(), &changed), None, "the person already changed something in 0.6.0");
        let only_env = json!({"EarendelTerminalEnv": "API_KEY=x"}).as_object().unwrap().clone();
        assert_eq!(plan(&only_env, &defaults()), None, "every terminal line would be skipped: nothing to send");
        let only_bool = json!({"keepMacAwakeWhileArcWorks": false}).as_object().unwrap().clone();
        assert_eq!(plan(&only_bool, &defaults()), Some(Plan { main: Some(json!({"keepMacAwakeWhileArcWorks": false})), terminal_env: None }));
    }

    #[test]
    fn a_host_with_more_keys_than_these_still_gets_them() {
        let mut host = defaults();
        host["SomeLaterKey"] = json!(true);
        let plan = plan(&every_key(), &host).expect("a key the host added later is not a choice of the person");
        assert!(plan.main.is_some());
        let mut changed = host.clone();
        changed["EarendelVoiceDictation"] = json!(false);
        assert_eq!(changed_key(&changed), Some("EarendelVoiceDictation"));
    }

    #[test]
    fn shortcuts_are_read_as_the_swift_app_reads_them() {
        // `saved` is `dictionary(forKey:) as? [String: String]`: one value of another kind and the app
        // shows every default, so nothing is sent.
        let mixed = json!({"EarendelShortcuts": {"newSession": "command+45", "quit": 3}}).as_object().unwrap().clone();
        assert_eq!(plan(&mixed, &defaults()), None);
        // Swift's `split` leaves out empty parts.
        let doubled = json!({"EarendelShortcuts": {"newSession": "command++45"}}).as_object().unwrap().clone();
        // Sent as the app writes it (`stored`: control, option, shift, command, then the key), which is what
        // the host takes.
        assert_eq!(plan(&doubled, &defaults()).unwrap().main, Some(json!({"EarendelShortcuts": {"newSession": "command+45"}})));
        let unordered = json!({"EarendelShortcuts": {"find": "command+shift+command+3"}}).as_object().unwrap().clone();
        assert_eq!(plan(&unordered, &defaults()).unwrap().main, Some(json!({"EarendelShortcuts": {"find": "shift+command+3"}})));
    }

    #[test]
    fn the_terminal_variables_are_tried_again_alone_after_the_rest_went() {
        let mut host = defaults();
        host["EarendelAutoArchiveDays"] = json!(30);
        assert_eq!(terminal_env_plan(&every_key(), &host), Some(json!({"EarendelTerminalEnv": "# mine\nFOO=bar baz\n\nLANG=it_IT.UTF-8"})));
        host["EarendelTerminalEnv"] = json!("MINE=1");
        assert_eq!(terminal_env_plan(&every_key(), &host), None, "the person already wrote their own in 0.6.0");
    }

    fn more_keys() -> Map<String, Value> {
        json!({
            "EarendelTheme": "nord", "EarendelAccent": "teal", "EarendelInterfaceFont": "serif", "EarendelInterfaceScale": 125,
            "EarendelChatTextSize": "115", "EarendelLineSpacing": "airy", "EarendelCodeFont": "menlo", "EarendelCodeSize": 17,
            "EarendelDensity": "compact", "EarendelComposerStyle": "codex", "EarendelChatWidth": "full", "EarendelTranscriptView": "detailed",
            "EarendelReasoningOpen": true, "EarendelDiffView": "closed", "EarendelReduceMotion": "YES", "EarendelViewMode": "advanced",
            "EarendelPersonAvatar": "image", "EarendelPersonInitials": "GA", "EarendelArcAvatar": "particles",
            "EarendelTerminalFont": "", "EarendelQuickEntryEnabled": false, "EarendelQuickEntryShortcut": "command+option+49",
            "EarendelRightColumn": 1, "EarendelWebSidebar": false, "EarendelSessionsHidden": true,
            "EarendelSidebarWidth": 1000.5, "EarendelPanelWidth": 400, "EarendelTerminalHeight": "300", "EarendelTerminalShown": false,
            "EarendelTerminalBottom": true, "EarendelSessionGrouping": "date", "EarendelSessionOrder": "title",
            "EarendelSessionState": "busy", "EarendelSessionArchived": 0,
            "EarendelSessionTabs": ["a", "", "a", "b"], "EarendelSessionSelected": 7,
            "EarendelPanelTabs": ["files", "nope", "terminal", "files"], "EarendelPanelSelected": "terminal",
            "EarendelAddedModels": ["/m/one.gguf", 3], "EarendelChatGPTPlanWelcomed": true, "EarendelSetupSky": "polvere",
            "settingsLastSection": "voice", "EarendelOnboardingMemory": {"name": "x"}
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn the_second_batch_is_read_as_todays_app_shows_it() {
        assert_eq!(
            Value::Object(shown_more(&more_keys(), false)),
            json!({
                "EarendelTheme": "nord",
                // An accent the app does not offer is its default.
                "EarendelAccent": "earendel",
                "EarendelInterfaceFont": "serif", "EarendelInterfaceScale": 125,
                // `integer(forKey:)` reads a number written as text.
                "EarendelChatTextSize": 115,
                "EarendelLineSpacing": "airy", "EarendelCodeFont": "menlo",
                // 17 is not one of the sizes: 14.
                "EarendelCodeSize": 14,
                "EarendelDensity": "compact", "EarendelComposerStyle": "codex", "EarendelChatWidth": "full",
                "EarendelTranscriptView": "detailed", "EarendelReasoningOpen": true, "EarendelDiffView": "closed",
                // `bool(forKey:)` reads "YES".
                "EarendelReduceMotion": true, "EarendelViewMode": "advanced",
                // The picture is not there: the app shows the initials.
                "EarendelPersonAvatar": "initials", "EarendelPersonInitials": "GA", "EarendelArcAvatar": "particles",
                // Empty is the bundled font (TerminalFont.chosen), which the host names.
                "EarendelTerminalFont": "JetBrainsMono Nerd Font Mono",
                "EarendelQuickEntryEnabled": false,
                // Written as the app writes it.
                "EarendelQuickEntryShortcut": "option+command+49",
                "EarendelRightColumn": true, "EarendelWebSidebar": false, "EarendelSessionsHidden": true,
                // Widths and heights are kept within the app's limits; text is not a number there.
                "EarendelSidebarWidth": 420, "EarendelPanelWidth": 400, "EarendelTerminalHeight": 220,
                "EarendelTerminalShown": false, "EarendelTerminalBottom": true,
                "EarendelSessionGrouping": "date", "EarendelSessionOrder": "title",
                "EarendelSessionState": "all", "EarendelSessionArchived": false,
                // At most 10, each once, "" a new session's tab; a selection out of range is the first.
                "EarendelSessionTabs": ["a", "", "b"], "EarendelSessionSelected": 0,
                "EarendelPanelTabs": ["files", "terminal"], "EarendelPanelSelected": "terminal",
                // `stringArray(forKey:)` is nil when one entry is not text.
                "EarendelAddedModels": [],
                "EarendelChatGPTPlanWelcomed": true, "EarendelSetupSky": "polvere"
            })
        );
    }

    #[test]
    fn the_second_batch_sends_only_what_the_swift_app_saved() {
        assert_eq!(shown_more(&Map::new(), false), Map::new());
        let picture = json!({"EarendelPersonAvatar": "image"}).as_object().unwrap().clone();
        assert_eq!(Value::Object(shown_more(&picture, true)), json!({"EarendelPersonAvatar": "image"}));
        // A selection without tabs saved is about the one new session's tab.
        let selected = json!({"EarendelPanelSelected": "files", "EarendelSessionSelected": 2}).as_object().unwrap().clone();
        assert_eq!(Value::Object(shown_more(&selected, false)), json!({"EarendelSessionSelected": 0}));
        let unreadable = json!({"EarendelQuickEntryShortcut": "hyper+3", "EarendelTerminalShown": "no", "EarendelPanelTabs": "files"}).as_object().unwrap().clone();
        assert_eq!(Value::Object(shown_more(&unreadable, false)), json!({"EarendelQuickEntryShortcut": "", "EarendelTerminalShown": true, "EarendelPanelTabs": []}));
    }

    fn host_settings() -> Value {
        json!({"language": "en", "appearance": "system", "tool_calls": "technical",
            "voice": {"enabled": true, "interruption": true}, "web_search_default": false,
            "person": {"name": "", "call_name": "", "about": ""}, "onboarding_seen": false})
    }

    #[test]
    fn a_mac_that_used_the_swift_app_keeps_its_look_voice_and_introduction() {
        let swift = json!({"appLanguage": "it", "EarendelAppearance": "light", "EarendelToolView": "product",
            "EarendelVoiceReadAloud": 1, "EarendelVoiceName": "im_nicola", "EarendelOnboardingSeen": true})
            .as_object().unwrap().clone();
        let plan = settings_plan(&swift, &host_settings(), false).expect("something to carry over");
        assert_eq!(plan, json!({"language": "it", "appearance": "light", "tool_calls": "simple",
            "voice": {"enabled": true, "voice": "im_nicola", "interruption": true}, "onboarding_seen": true}));
    }

    #[test]
    fn what_the_swift_app_shows_by_default_comes_over_too() {
        // A Mac that ran the Swift app and never chose: today's app shows dark and does not read aloud,
        // where a new host would start with the Mac's look and reading aloud on.
        let used = json!({"EarendelOnboardingSeen": true}).as_object().unwrap().clone();
        assert_eq!(
            settings_plan(&used, &host_settings(), true),
            Some(json!({"appearance": "dark", "voice": {"enabled": false, "voice": null, "interruption": true}, "onboarding_seen": true}))
        );
        // The language file the Swift app writes at each launch already told the host; an unknown voice
        // is no choice; the old chatLocale counts only without appLanguage.
        let swift = json!({"chatLocale": "it-IT", "EarendelVoiceName": "pippo", "EarendelAppearance": "sepia"}).as_object().unwrap().clone();
        assert_eq!(
            settings_plan(&swift, &host_settings(), true),
            Some(json!({"appearance": "dark", "voice": {"enabled": false, "voice": null, "interruption": true}}))
        );
        assert_eq!(settings_plan(&swift, &host_settings(), false).unwrap()["language"], json!("it"));
        let both = json!({"appLanguage": "system", "chatLocale": "it-IT"}).as_object().unwrap().clone();
        assert_eq!(settings_plan(&both, &host_settings(), false).unwrap().get("language"), None, "«like the Mac» is the host's own choice");
    }

    #[test]
    fn nothing_over_a_choice_made_in_0_6_0_or_without_the_swift_app() {
        assert_eq!(settings_plan(&Map::new(), &host_settings(), false), None, "a Mac without the Swift app");
        let swift = json!({"EarendelAppearance": "light", "EarendelVoiceReadAloud": false, "EarendelToolView": "product", "EarendelOnboardingSeen": true})
            .as_object().unwrap().clone();
        let mut chosen = host_settings();
        chosen["appearance"] = json!("dark");
        chosen["voice"] = json!({"enabled": true, "voice": "af_heart", "interruption": false});
        chosen["tool_calls"] = json!("transcript");
        chosen["onboarding_seen"] = json!(true);
        assert_eq!(settings_plan(&swift, &chosen, true), None);
    }

    #[test]
    fn the_picture_goes_as_it_is_or_not_at_all() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
        assert_eq!(avatar_plan(&png, &host_settings()), Some(json!({"avatar": "data:image/png;base64,iVBORw0KGgoBAgM="})));
        assert!(avatar_plan(b"\xff\xd8\xffjpeg", &host_settings()).unwrap()["avatar"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
        assert_eq!(avatar_plan(b"not a picture", &host_settings()), None);
        assert_eq!(avatar_plan(&vec![0x89; 2 * 1024 * 1024], &host_settings()), None, "over the host's 2 MB");
        let mut has = host_settings();
        has["avatar"] = json!("data:image/png;base64,AAAA");
        assert_eq!(avatar_plan(&png, &has), None, "a picture already chosen in 0.6.0");
    }

    #[test]
    fn base64_as_the_standard_writes_it() {
        for (raw, b64) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(raw.as_bytes()), b64);
        }
    }

    #[test]
    fn the_language_choice_comes_over_as_the_app_reads_it() {
        let read = |v: Value| shown_more(v.as_object().unwrap(), false).get("EarendelLanguage").cloned();
        assert_eq!(read(json!({"appLanguage": "it"})), Some(json!("it")));
        assert_eq!(read(json!({"appLanguage": "system", "chatLocale": "it-IT"})), Some(json!("system")));
        // L10n.choice: an unknown choice falls to the old chat language, then to «like the Mac».
        assert_eq!(read(json!({"appLanguage": "de", "chatLocale": "en-US"})), Some(json!("en")));
        assert_eq!(read(json!({"chatLocale": "it-IT"})), Some(json!("it")));
        assert_eq!(read(json!({"chatLocale": "fr-FR"})), Some(json!("system")));
        assert_eq!(read(json!({"EarendelTheme": "nord"})), None, "neither key saved");
    }

    #[test]
    fn values_the_host_would_refuse_are_left_out_not_sent() {
        // The host refuses the whole change for one of these (PatchPreferences' rules).
        let long = "x".repeat(1001);
        let swift = json!({
            "EarendelPersonInitials": long, "EarendelTerminalFont": "Mono\u{0}",
            "EarendelSessionTabs": ["a", "y".repeat(129), "b"], "EarendelSessionSelected": 2,
            "EarendelAddedModels": ["/m/one.gguf", "relative.gguf"]
        });
        let swift = swift.as_object().unwrap().clone();
        assert_eq!(
            Value::Object(shown_more(&swift, false)),
            // The shown tab stays the shown one.
            json!({"EarendelSessionTabs": ["a", "b"], "EarendelSessionSelected": 1, "EarendelAddedModels": ["/m/one.gguf"]})
        );
        // A font family's name is one line (1.29.0): a line break would refuse it all.
        let font = json!({"EarendelTerminalFont": "Mono\nBold"}).as_object().unwrap().clone();
        assert_eq!(shown_more(&font, false), Map::new());
    }

    #[test]
    fn the_interface_scale_is_110_unless_the_swift_app_saved_one() {
        // Founder, 2026-12-04: 110 % unless chosen. Never saved: nothing goes, the host's 110 stays.
        assert_eq!(shown_more(&Map::new(), false).get("EarendelInterfaceScale"), None);
        let saved = |v: Value| shown_more(json!({"EarendelInterfaceScale": v}).as_object().unwrap(), false)["EarendelInterfaceScale"].clone();
        // An explicit 100 stays 100; a value the app does not offer (0, 120) is 110.
        assert_eq!(saved(json!(100)), json!(100));
        assert_eq!(saved(json!(0)), json!(110));
        assert_eq!(saved(json!(120)), json!(110));
        // A host at its default (110, 1.45.4) takes the Swift app's choice, 100 included; 110 is not sent.
        let mut host = defaults();
        for (k, v) in more_defaults().as_object().unwrap() {
            host[k] = v.clone();
        }
        assert_eq!(host["EarendelInterfaceScale"], json!(110));
        for (swift, sent) in [(json!(125), Some(json!(125))), (json!(100), Some(json!(100))), (json!(0), None)] {
            let shown = shown_more(json!({"EarendelInterfaceScale": swift}).as_object().unwrap(), false);
            assert_eq!(more_plan(&shown, &host, &[]).0.get("EarendelInterfaceScale").cloned(), sent);
        }
    }

    #[test]
    fn the_transcript_view_a_05_person_chose_goes_over_the_hosts_reasoning_default() {
        // Host 1.51.2 (S2's 47361e83b): a new Mac shows the reasoning. A view saved in 0.5 still goes over it,
        // and a 0.5 that saved none leaves «reasoning».
        let mut host = defaults();
        for (k, v) in more_defaults().as_object().unwrap() {
            host[k] = v.clone();
        }
        host["EarendelTranscriptView"] = json!("reasoning");
        for (swift, sent) in [(Some("detailed"), Some(json!("detailed"))), (Some("normal"), Some(json!("normal"))), (Some("reasoning"), None), (None, None)] {
            let saved = swift.map_or(json!({}), |v| json!({"EarendelTranscriptView": v}));
            let shown = shown_more(saved.as_object().unwrap(), false);
            assert_eq!(more_plan(&shown, &host, &[]).0.get("EarendelTranscriptView").cloned(), sent, "{swift:?}");
        }
    }

    #[test]
    fn each_key_goes_once_and_only_over_the_hosts_default() {
        let shown = shown_more(&more_keys(), false);
        // A host before 1.24 keeps none of them: nothing sent, nothing marked.
        assert_eq!(more_plan(&shown, &defaults(), &[]), (Map::new(), vec![]));
        let mut host = defaults();
        for (k, v) in more_defaults().as_object().unwrap() {
            host[k] = v.clone();
        }
        // The person already chose a theme in 0.6.0; the host writes widths as decimals.
        host["EarendelTheme"] = json!("carta");
        let (patch, considered) = more_plan(&shown, &host, &["EarendelAccent".to_string()]);
        let mut want = shown.clone();
        // Kept: chosen in 0.6.0; marked done before; the host's default already; the host has no such key.
        for k in ["EarendelTheme", "EarendelAccent", "EarendelWebSidebar", "EarendelSessionState", "EarendelSessionArchived", "EarendelTerminalHeight",
            "EarendelSessionSelected", "EarendelCodeSize", "EarendelPersonAvatar", "EarendelTerminalFont", "EarendelAddedModels"] {
            want.remove(k);
        }
        assert_eq!(Value::Object(patch), Value::Object(want));
        let mut keys: Vec<&str> = MORE_KEYS.iter().copied().filter(|k| *k != "EarendelAccent").collect();
        keys.push("EarendelLanguage");
        keys.sort();
        let mut considered = considered;
        considered.sort();
        assert_eq!(considered, keys, "every key the host keeps, but not the ones marked before");
        // A width at the host's default, written as 260.0, is the default.
        let mut at = Map::new();
        at.insert("EarendelSidebarWidth".into(), json!(260));
        assert_eq!(more_plan(&at, &host, &[]).0, Map::new());
        // A 1.24 host, before it kept the sky: the sky waits, not settled.
        let mut older = host.clone();
        older.as_object_mut().unwrap().remove("EarendelSetupSky");
        let (patch, settled) = more_plan(&shown, &older, &[]);
        assert!(!patch.contains_key("EarendelSetupSky") && !settled.iter().any(|k| k == "EarendelSetupSky"));
        // Then the next launch, on 1.29, sends it alone.
        let done: Vec<String> = settled;
        let (patch, settled) = more_plan(&shown, &host, &done);
        assert_eq!((Value::Object(patch), settled), (json!({"EarendelSetupSky": "polvere"}), vec!["EarendelSetupSky".to_string()]));
    }

}
