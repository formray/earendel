//! A turn reads the person's skills from Open WebUI on every turn, so an edit there applies at the
//! next one; to keep that read cheap (coordinator, 2026-12-04: p95 under about 20 ms), Open WebUI's
//! list is asked again only when the host's mark of its skills changed, and a mentioned skill's text
//! only when its `updated_at` changed. Without a mark every turn asks.

use earendel_chat::composer::{turn_skills, SkillCache};
use earendel_chat::service::OpenWebUi;
use serde_json::{json, Value};
use std::sync::Mutex;

struct Counting {
    mark: Mutex<Option<String>>,
    skills: Mutex<Vec<Value>>,
    asked: Mutex<Vec<String>>,
}

impl OpenWebUi for Counting {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.asked.lock().unwrap().push(path.to_string());
        let skills = self.skills.lock().unwrap().clone();
        match path.strip_prefix("/api/v1/skills/id/") {
            Some(id) => skills.into_iter().find(|s| s["id"] == id).ok_or_else(|| "HTTP Error 404: Not Found".into()),
            None => Ok(Value::Array(skills)),
        }
    }
    fn stamp(&self, table: &str) -> Option<String> {
        assert_eq!(table, "skill");
        self.mark.lock().unwrap().clone()
    }
}

fn skill(content: &str, at: i64) -> Value {
    json!({"id": "brevity", "name": "Brevity", "description": "Short answers", "is_active": true, "updated_at": at, "content": content})
}

#[test]
fn the_list_and_a_text_are_asked_again_only_when_they_changed() {
    let webui = Counting { mark: Mutex::new(Some("1:1".into())), skills: Mutex::new(vec![skill("One line.", 1)]), asked: Mutex::new(vec![]) };
    let cache = SkillCache::default();
    let mentioned = vec!["brevity".to_string()];
    let content = |cache: &SkillCache| turn_skills(&webui, &mentioned, cache).unwrap()[0].content.clone();

    assert_eq!(content(&cache), "One line.");
    assert_eq!(content(&cache), "One line.");
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/", "/api/v1/skills/id/brevity"], "the second turn asks nothing");

    // Edited in Open WebUI: its mark and the skill's updated_at move; both are read again.
    *webui.skills.lock().unwrap() = vec![skill("Two lines.", 2)];
    *webui.mark.lock().unwrap() = Some("1:2".into());
    webui.asked.lock().unwrap().clear();
    assert_eq!(content(&cache), "Two lines.");
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/", "/api/v1/skills/id/brevity"]);

    // No mark (the host cannot tell): every turn asks for the list.
    *webui.mark.lock().unwrap() = None;
    webui.asked.lock().unwrap().clear();
    content(&cache);
    content(&cache);
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/", "/api/v1/skills/"], "the text, unchanged, is kept");
}
