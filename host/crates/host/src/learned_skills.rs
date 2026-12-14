//! Memoria › Cosa ho imparato: the skills Arc learned from jobs the person let stand
//! (`earendel_core::developer_skill_learning`, 2026-12-10). They are the Mac's, as Arc's skills are.
//!
//! - `GET ROUTE` → `{"on": bool, "skills": [{name, description, created, job, source?}]}`
//! - `POST ROUTE/<name>/archive` → the list, the skill moved to archived/ (never deleted)
//! - `POST ROUTE/<name>/restore` → the list, the archived skill back in use (Undo)

use earendel_core::developer_skill_learning::{self as dsl, Ctx};
use serde_json::{json, Value};

pub const ROUTE: &str = "/earendel/memory/skills";

pub fn is_route(route: &str) -> bool {
    route == ROUTE || route.starts_with(&format!("{ROUTE}/"))
}

fn list(ctx: &Ctx) -> Value {
    json!({"on": dsl::enabled(ctx).unwrap_or(false), "skills": dsl::in_use(ctx).unwrap_or_default()})
}

/// The page's answer for `ctx`'s learned skills.
pub fn answer(ctx: &Ctx, method: &str, route: &str) -> (i64, Value) {
    let rest = route.strip_prefix(ROUTE).unwrap_or(route).trim_end_matches('/');
    let act = |name: &str, done: Result<bool, String>| match done {
        Ok(true) => (200, list(ctx)),
        Ok(false) => (404, json!({"reason": "not_found", "name": name})),
        Err(e) => (500, json!({"reason": "unwritable", "detail": e})),
    };
    match (method, rest.rsplit_once('/')) {
        ("GET", _) if rest.is_empty() => (200, list(ctx)),
        ("POST", Some((name, "archive"))) => {
            let name = name.trim_start_matches('/');
            act(name, dsl::archive(ctx, name).map_err(|e| e.msg))
        }
        ("POST", Some((name, "restore"))) => {
            let name = name.trim_start_matches('/');
            act(name, dsl::restore(ctx, name).map_err(|e| e.msg))
        }
        _ => (404, json!({"reason": "not_found"})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_lists_archives_and_undoes() {
        let dir = std::env::temp_dir().join(format!("earendel-learned-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = Ctx { learned_dir: Some(dir.join("learned-skills").display().to_string()), home: dir.join("home"), today: "2026-12-10".into(), ..Ctx::default() };
        let promoted = dir.join("learned-skills/promoted");
        std::fs::create_dir_all(&promoted).unwrap();
        std::fs::write(promoted.join("csv-totals.md"), "description: Scripts that total a CSV by column.\n\nbody\n").unwrap();
        std::fs::write(promoted.join("csv-totals.json"), r#"{"created": "2026-12-09", "job": "job_1", "status": "learned"}"#).unwrap();
        let (code, page) = answer(&ctx, "GET", ROUTE);
        assert_eq!(code, 200);
        assert_eq!(page, json!({"on": true, "skills": [{"name": "csv-totals", "description": "Scripts that total a CSV by column.", "created": "2026-12-09", "job": "job_1"}]}));
        let (code, page) = answer(&ctx, "POST", &format!("{ROUTE}/csv-totals/archive"));
        assert_eq!((code, page["skills"].as_array().unwrap().len()), (200, 0));
        assert!(dir.join("learned-skills/archived/csv-totals.md").is_file(), "moved, not deleted");
        assert_eq!(answer(&ctx, "POST", &format!("{ROUTE}/csv-totals/archive")).0, 404);
        let (code, page) = answer(&ctx, "POST", &format!("{ROUTE}/csv-totals/restore"));
        assert_eq!((code, page["skills"][0]["name"].as_str()), (200, Some("csv-totals")));
        assert_eq!(answer(&ctx, "POST", &format!("{ROUTE}/..%2Fx/archive")).0, 404);
        assert_eq!(answer(&ctx, "DELETE", &format!("{ROUTE}/csv-totals")).0, 404, "never deleted from here");
        assert!(is_route(ROUTE) && is_route(&format!("{ROUTE}/a/archive")) && !is_route("/earendel/memory/skillsx"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
