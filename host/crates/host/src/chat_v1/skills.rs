//! The person's skills in a turn (contract 1.37.0), read from Open WebUI, the one place they are
//! kept while it stays, and applied as b17's chat applies them today (`earendel_chat::composer`):
//! every active skill is either mentioned on a question of the branch (`Message.skills`) or listed
//! for `view_skill`, appended to the system message after Arc's head and notes and before the
//! chats the turn reads (b17: inlet filters, then skills, then the source context).

use earendel_chat::composer::{mention_prefix, skills_effect, Skill, SkillsEffect};
use earendel_chat::model::{Message, Role};
use earendel_chat::service::TurnSink;

/// What the skills add to one turn.
pub struct SkillsTurn {
    skills: Vec<Skill>,
    pub effect: SkillsEffect,
}

impl SkillsTurn {
    /// The names a question's mentions read as, before its words ("" when it names none).
    pub fn prefix(&self, m: &Message) -> String {
        if m.role == Role::User {
            mention_prefix(&self.skills, &m.skills)
        } else {
            String::new()
        }
    }
}

/// The skills of this turn: None without Open WebUI or without any active skill. Open WebUI not
/// answering leaves a turn that names no skill as it was; one that names a skill fails saying why,
/// since the person asked for something the turn cannot read.
pub fn read(sink: &TurnSink, history: &[Message]) -> Result<Option<SkillsTurn>, String> {
    let mut mentioned: Vec<String> = Vec::new();
    for id in history.iter().filter(|m| m.role == Role::User).flat_map(|m| &m.skills) {
        if !mentioned.contains(id) {
            mentioned.push(id.clone());
        }
    }
    let skills = match sink.skills(&mentioned) {
        None => return Ok(None),
        Some(Ok(skills)) => skills,
        Some(Err(_)) if mentioned.is_empty() => return Ok(None),
        Some(Err(e)) => return Err(earendel_i18n::trf!("Non ho potuto leggere le skill da Open WebUI: {}", e)),
    };
    if skills.is_empty() {
        return Ok(None);
    }
    let effect = skills_effect(&skills, &mentioned);
    Ok(Some(SkillsTurn { skills, effect }))
}

/// A `view_skill` call: Open WebUI's answer as today's tool gives it, and whether it found the skill.
pub fn view(sink: &TurnSink, args: &serde_json::Value) -> (bool, String) {
    let id = match &args["id"] {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    let output = match sink.open_webui() {
        Some(webui) => earendel_chat::composer::view_skill(webui.as_ref(), &id),
        None => earendel_chat::composer::skill_not_found(&id),
    };
    (!output.starts_with("{\"error\""), output)
}
