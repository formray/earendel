//! The Swift app's onboarding answers, carried once into the host (agreed with S2, chat protocol 1.12+):
//! the 0.5 app kept the person's name, call name, about, projects folder and the ids of the memory
//! rows its presentation wrote in its own preferences (`com.formray.earendel`), which the host does not
//! read. On the first open of the chat the shell sends what the host does not have yet as one
//! `PATCH /settings {person}` (the whole person: the host's fields with the missing ones filled) and writes `<support>/chat/onboarding-memory.json`, so a later «Redo»
//! edits those rows instead of adding new ones. The host is the source of truth: a field it already
//! has is never overwritten, and the Swift keys are never deleted.

use serde_json::{Map, Value};

/// The Swift app's preferences domain (packaging/Info.plist).
pub const SWIFT_DOMAIN: &str = "com.formray.earendel";

/// (Swift key, `Settings.person` field), Onboarding.swift's keys.
pub const PERSON_KEYS: [(&str, &str); 4] =
    [("EarendelPersonName", "name"), ("EarendelCallName", "call_name"), ("EarendelAbout", "about"), ("EarendelProjectsFolder", "projects_folder")];

/// The ids of the memory rows the presentation wrote: {"name": id, "language": id, "about": id, "folder": id}.
pub const MEMORY_KEY: &str = "EarendelOnboardingMemory";

/// Every key read from the Swift domain.
pub fn keys() -> Vec<&'static str> {
    PERSON_KEYS.iter().map(|(k, _)| *k).chain([MEMORY_KEY]).collect()
}

/// What to send and write.
#[derive(Debug, PartialEq)]
pub struct Plan {
    /// `{"person": {...}}`: the host's person with the fields it lacks filled in (the host replaces the
    /// whole person); None when it lacks none.
    pub patch: Option<Value>,
    /// The contents of `onboarding-memory.json`; None when the Swift app wrote no rows.
    pub memory: Option<Value>,
}

/// `swift`: the Swift domain's values for `keys()` (strings, and a dictionary of strings for the
/// memory ids). `host_person`: the host's `settings.person`. None when the Swift app left nothing.
pub fn plan(swift: &Map<String, Value>, host_person: Option<&Value>) -> Option<Plan> {
    let has = |field: &str| host_person.and_then(|p| p.get(field)).and_then(Value::as_str).is_some_and(|v| !v.trim().is_empty());
    let mut found = false;
    let mut filled = false;
    // The host replaces the whole person on PATCH: its own fields go back with what is filled in.
    let mut person: Map<String, Value> =
        host_person.and_then(Value::as_object).map(|p| p.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    for (key, field) in PERSON_KEYS {
        let Some(value) = swift.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()) else { continue };
        found = true;
        if !has(field) {
            person.insert(field.to_string(), Value::String(value.to_string()));
            filled = true;
        }
    }
    let memory: Map<String, Value> = swift
        .get(MEMORY_KEY)
        .and_then(Value::as_object)
        .map(|rows| rows.iter().filter(|(_, id)| id.as_str().is_some_and(|s| !s.is_empty())).map(|(k, id)| (k.clone(), id.clone())).collect())
        .unwrap_or_default();
    if !found && memory.is_empty() {
        return None;
    }
    Some(Plan {
        patch: filled.then(|| serde_json::json!({ "person": person })),
        memory: (!memory.is_empty()).then_some(Value::Object(memory)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn swift(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn the_host_gets_only_what_it_lacks() {
        let from_swift = swift(json!({
            "EarendelPersonName": "Giulia Rossi", "EarendelCallName": "Giulia", "EarendelAbout": "  I build drivers. ",
            "EarendelProjectsFolder": "/Users/g/Progetti",
            "EarendelOnboardingMemory": {"name": "m1", "language": "m2", "about": "m3", "folder": "", "junk": 4}
        }));
        let host = json!({"name": "Giulia R.", "call_name": "", "about": null, "email": "g@example.com", "bio": "Drivers."});
        let plan = plan(&from_swift, Some(&host)).unwrap();
        // `PATCH /settings {person}` replaces the whole person (contract: «The whole person»; live on 1.36.1 a
        // person with only `about` emptied the name): what the host has goes back with it.
        assert_eq!(
            plan.patch,
            Some(json!({"person": {"name": "Giulia R.", "call_name": "Giulia", "about": "I build drivers.", "projects_folder": "/Users/g/Progetti", "email": "g@example.com", "bio": "Drivers."}})),
            "the host's fields stay; empty and missing fields are filled, trimmed"
        );
        assert_eq!(plan.memory, Some(json!({"name": "m1", "language": "m2", "about": "m3"})), "only ids that are strings");
    }

    #[test]
    fn nothing_to_carry_is_nothing_to_do() {
        assert_eq!(plan(&swift(json!({})), None), None, "a Mac without the Swift app");
        assert_eq!(plan(&swift(json!({"EarendelPersonName": "  ", "EarendelOnboardingMemory": {}})), None), None, "blank answers");
        let full = json!({"name": "A", "call_name": "B", "about": "C", "projects_folder": "/p"});
        let p = plan(&swift(json!({"EarendelPersonName": "X", "EarendelCallName": "Y"})), Some(&full)).unwrap();
        assert_eq!(p, Plan { patch: None, memory: None }, "the host already has everything: done, nothing sent");
        assert_eq!(keys().len(), 5);
    }
}
