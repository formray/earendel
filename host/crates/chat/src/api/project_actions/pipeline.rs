//! The HTTP panel and confirmed chat delegations use the same validation.
//! Durable authorization and recovery live with the assignment transaction.
use super::{Assign, ChatService, Reply};
use crate::{
    store::{StoreError, R},
    terminal::assignments::Assignment,
};
use rusqlite::OptionalExtension;
use std::collections::BTreeMap;

pub(super) fn validate(a: &Assign) -> R<()> {
    // Leave room for the review instruction in the 8,000-character CLI task.
    if a.mode.as_deref() == Some("edit") && a.task.trim().chars().count() > 7400 {
        return Err(StoreError::invalid(
            "Limit an edit request to 7400 characters.",
        ));
    }
    if a.auto_repair && a.reviewer.as_deref() != Some("claude") {
        return Err(StoreError::invalid(
            "Automatic correction requires a Claude Code review.",
        ));
    }
    if let Some(name) = a.reviewer.as_deref() {
        if a.agent != "codex"
            || a.mode.as_deref() != Some("edit")
            || a.source_id.is_some()
            || !matches!(name, "claude" | "grok")
        {
            return Err(StoreError::invalid(
                "Select an editor and a supported reviewer.",
            ));
        }
    }
    Ok(())
}

fn unavailable() -> Reply {
    Reply::error(
        503,
        "review_unavailable",
        "The automatic review could not be scheduled. Check assignment history.",
    )
}

impl ChatService {
    pub(super) fn review_plans(
        &self,
        chat: &str,
        items: &[Assignment],
    ) -> Result<BTreeMap<String, String>, Reply> {
        let db = self.store_of(chat).conn();
        let mut query = db
            .prepare("SELECT reviewer FROM external_review_plans WHERE assignment_id=?1")
            .map_err(|_| unavailable())?;
        let mut plans = BTreeMap::new();
        for row in items.iter().filter(|item| item.mode == "edit") {
            if let Some(agent) = query
                .query_row([&row.id], |r| r.get::<_, String>(0))
                .optional()
                .map_err(|_| unavailable())?
            {
                plans.insert(row.id.clone(), agent);
            }
        }
        Ok(plans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::assignments::REVIEW;
    use serde_json::json;

    #[test]
    fn only_a_specific_cloud_edit_can_authorize_an_independent_review() {
        let mut a: Assign = serde_json::from_value(json!({
            "conversation_id":"chat","project":"p","task":"change the title",
            "agent":"codex","mode":"edit","reviewer":"claude"
        }))
        .unwrap();
        assert!(validate(&a).is_ok());
        a.reviewer = Some("grok".into());
        assert!(validate(&a).is_ok());
        a.source_id = Some("another".into());
        assert!(validate(&a).is_err());
        a.source_id = None;
        a.mode = None;
        assert!(validate(&a).is_err());
        a.mode = Some("edit".into());
        a.agent = "codex-local".into();
        assert!(validate(&a).is_err());
        a.agent = "codex".into();
        a.reviewer = Some("codex".into());
        assert!(validate(&a).is_err());
    }

    #[test]
    fn review_instructions_never_truncate_the_accepted_edit() {
        let mut a: Assign = serde_json::from_value(json!({
            "conversation_id":"chat","project":"p","task":"€".repeat(7400),
            "agent":"codex","mode":"edit","reviewer":"claude"
        }))
        .unwrap();
        assert!(validate(&a).is_ok());
        assert!(format!("{REVIEW}{}", a.task).chars().count() <= 8000);
        a.task.push('€');
        assert!(validate(&a).is_err());
    }
}

#[test]
fn automatic_correction_requires_express_consent_for_codex_and_claude() {
    let parse = |reviewer: &str| {
        serde_json::from_value::<Assign>(serde_json::json!({
            "conversation_id":"chat","project":"p","task":"change the title",
            "agent":"codex","mode":"edit","reviewer":reviewer,"auto_repair":true
        }))
        .unwrap()
    };
    assert!(validate(&parse("claude")).is_ok());
    assert!(validate(&parse("grok")).is_err());
}
