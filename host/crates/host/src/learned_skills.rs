//! Memoria › Cosa ho imparato: the skills Arc learned from jobs the person let stand
//! (`earendel_core::developer_skill_learning`, 2026-12-10). They are the Mac's, as Arc's skills are.
//!
//! - `GET ROUTE` → `{"on": bool, "skills": [{name, description, created, job, source?}], "archived"?: [...]}`
//! - `GET ROUTE/experience/drafts` → pending guides, decided by POST .../<token>/{approve,dismiss}
//! - `GET ROUTE/<name>/revisions` → current and previous learned texts plus a review token
//! - `POST ROUTE/<name>/rollback-<token>` → archive the current text and restore the reviewed one
//! - `POST ROUTE/<name>/archive` → the list, the skill moved to archived/ (never deleted)
//! - `POST ROUTE/<name>/restore` → the list, the archived skill back in use (Undo)

use earendel_core::developer_skill_learning::{self as dsl, Ctx};
use serde_json::{json, Value};

pub(crate) mod checks;

pub const ROUTE: &str = "/earendel/memory/skills";

pub fn is_route(route: &str) -> bool {
    route == ROUTE || route.starts_with(&format!("{ROUTE}/"))
}

pub(crate) fn requires_chat(route: &str) -> bool {
    let route = route.trim_end_matches('/');
    route.starts_with(&format!("{ROUTE}/checks/project/"))
        || route.starts_with(&format!("{ROUTE}/experience/"))
        || route.ends_with("/revisions")
        || route.rsplit('/').next().is_some_and(|s| s.starts_with("rollback-"))
}

fn list(ctx: &Ctx) -> Value {
    let (active, archived) = dsl::memory_page(ctx).unwrap_or_default();
    let mut page = json!({"on": dsl::enabled(ctx).unwrap_or(false), "skills": active});
    if !archived.is_empty() {
        page["archived"] = json!(archived);
    }
    page
}

/// The page's answer for `ctx`'s learned skills.
pub fn answer(ctx: &Ctx, method: &str, route: &str) -> (i64, Value) {
    let rest = route.strip_prefix(ROUTE).unwrap_or(route).trim_end_matches('/');
    if let Some(path) = rest.strip_prefix("/checks/project/") {
        return checks::answer_for(ctx, method, path);
    }
    if let Some(path) = rest.strip_prefix("/experience/") {
        let mut page = match (method, path.split('/').collect::<Vec<_>>().as_slice()) {
            ("GET", ["drafts"]) => json!({}),
            ("POST", ["drafts", token, action @ ("approve" | "dismiss")]) => {
                match dsl::experience::decide(ctx, token, *action == "approve") {
                    Ok(true) => list(ctx),
                    Ok(false) => return (409, json!({"reason":"review_again"})),
                    Err(_) => return (500, json!({"reason":"unwritable"})),
                }
            }
            _ => return (404, json!({"reason":"not_found"})),
        };
        return match dsl::experience::drafts(ctx) {
            Ok(drafts) => {
                page["drafts"] = json!(drafts);
                (200, page)
            }
            Err(_) => (500, json!({"reason":"unreadable"})),
        };
    }
    let act = |name: &str, done: Result<bool, String>| match done {
        Ok(true) => (200, list(ctx)),
        Ok(false) => (404, json!({"reason": "not_found", "name": name})),
        Err(e) => (500, json!({"reason": "unwritable", "detail": e})),
    };
    match (method, rest.rsplit_once('/')) {
        ("GET", _) if rest.is_empty() => (200, list(ctx)),
        ("GET", Some((name, "revisions"))) => {
            dsl::revisions::review(ctx, name.trim_start_matches('/'))
                .map(|pair| (200, pair)).unwrap_or_else(|| (404, json!({"reason":"not_found"})))
        }
        ("POST", Some((name, action))) if action.starts_with("rollback-") => {
            let name = name.trim_start_matches('/');
            match dsl::revisions::rollback(ctx, name, &action["rollback-".len()..]) {
                Ok(false) => (409, json!({"reason":"review_again"})),
                result => act(name, result.map_err(|e| e.msg)),
            }
        }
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
    fn review_and_rollback_the_exact_patch_without_losing_either_version() {
        let dir = std::env::temp_dir().join(format!("learned-rollback-{}", earendel_chat::store::new_id()));
        let ctx = Ctx { learned_dir: Some(dir.display().to_string()), home: dir.join("home"), today: "2026-12-15".into(), ..Ctx::default() };
        let current = dir.join("promoted");
        let archive = dir.join("archived");
        std::fs::create_dir_all(&current).unwrap();
        std::fs::create_dir_all(&archive).unwrap();
        let write = |folder: &std::path::Path, body: &str, meta: Value| {
            std::fs::write(folder.join("local-records.md"), format!("description: Local records\n\n{body}\n")).unwrap();
            std::fs::write(folder.join("local-records.json"), meta.to_string()).unwrap();
        };
        let first = json!({"status":"archived","was":"learned","action":"create","job":"j1","confirmed_by":"person","archived_why":"replaced"});
        write(&archive, "Original", first.clone());
        write(&current, "Updated", json!({"status":"learned","action":"patch","job":"j2","confirmed_by":"person"}));
        let url = format!("{ROUTE}/local-records");
        let review = || answer(&ctx, "GET", &format!("{url}/revisions"));
        let rollback = |r:&Value| answer(&ctx, "POST", &format!("{url}/rollback-{}",r["token"].as_str().unwrap()));
        let read = || earendel_core::developer_skills::read_with(&ctx.skills_dir, &json!("local-records"), &ctx).unwrap();
        assert!(requires_chat(&format!("{url}/revisions/")));
        assert!(requires_chat(&format!("{url}/rollback-token")));
        assert!(requires_chat(&format!("{ROUTE}/checks/project/abc")));
        assert!(requires_chat(&format!("{ROUTE}/experience/drafts")));
        assert!(requires_chat(&format!("{ROUTE}/experience/drafts/token/approve")));
        assert!(!requires_chat(&format!("{url}/archive")));
        let (code, snapshot) = review();
        assert_eq!(code, 200);
        assert!(snapshot["previous"].as_str().unwrap().contains("Original"));
        assert_eq!(snapshot["current"], read());
        write(&archive, "Changed", first.clone());
        assert_eq!(rollback(&snapshot).0, 409);
        assert!(read().contains("Updated"));
        write(&archive, "Original", first.clone());
        let next = rollback(&review().1);
        assert_eq!(next.0, 200);
        assert_eq!(next.1["skills"][0]["job"], "j1");
        assert!(read().contains("Original"));
        assert_eq!(rollback(&snapshot).0, 409);
        assert_eq!(rollback(&review().1).0, 200);
        assert!(read().contains("Updated"));
        assert_eq!(answer(&ctx, "POST", &format!("{url}/archive")).0, 200);
        assert_eq!(answer(&ctx, "POST", &format!("{url}/restore")).0, 200);
        assert_eq!(rollback(&review().1).0, 200);
        assert!(read().contains("Original"));
        let mut reference = first;
        reference["source"] = json!("manual");
        write(&archive, "Forbidden", reference);
        assert_eq!(review().0, 404);
        assert_eq!(answer(&ctx, "GET", &format!("{ROUTE}/../revisions")).0, 404);
        std::fs::remove_dir_all(dir).unwrap();
    }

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
        let hidden = json!([{"name":"csv-totals","description":"Scripts that total a CSV by column.","created":"2026-12-09","job":"job_1"}]);
        assert_eq!(page["archived"], hidden);
        let archived = dir.join("learned-skills/archived");
        for reason in ["replaced", "rollback"] {
            std::fs::write(archived.join(format!("{reason}.md")), "description: Prior version\n\nprivate body").unwrap();
            std::fs::write(archived.join(format!("{reason}.json")), json!({"status":"archived","archived_why":reason}).to_string()).unwrap();
        }
        std::fs::write(archived.join("invalid.md"), "description: Old draft\n").unwrap();
        std::fs::write(archived.join("invalid.json"), "[]").unwrap();
        assert_eq!(answer(&ctx, "GET", ROUTE).1, page, "Undo survives a fresh page without exposing old revisions");
        assert!(dsl::in_use(&ctx).unwrap().is_empty());
        assert!(dir.join("learned-skills/archived/csv-totals.md").is_file(), "moved, not deleted");
        assert_eq!(answer(&ctx, "POST", &format!("{ROUTE}/csv-totals/archive")).0, 404);
        let (code, page) = answer(&ctx, "POST", &format!("{ROUTE}/csv-totals/restore"));
        assert_eq!((code, page["skills"][0]["name"].as_str()), (200, Some("csv-totals")));
        assert!(page.get("archived").is_none());
        assert_eq!(answer(&ctx, "POST", &format!("{ROUTE}/..%2Fx/archive")).0, 404);
        assert_eq!(answer(&ctx, "DELETE", &format!("{ROUTE}/csv-totals")).0, 404, "never deleted from here");
        assert!(is_route(ROUTE) && is_route(&format!("{ROUTE}/a/archive")) && !is_route("/earendel/memory/skillsx"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
