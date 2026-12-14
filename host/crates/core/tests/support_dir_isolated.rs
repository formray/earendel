//! An isolated host (`EARENDEL_SUPPORT_DIR` set) reads the Capacità switch from, and learns skills
//! and counts their use in, that support folder: the same developer-settings.json the host's
//! jobs read, never `$HOME`'s `Library/Application Support/Earendel`.

use std::path::PathBuf;

#[test]
fn an_isolated_hosts_skill_learning_stays_in_its_support_folder() {
    let dir = std::env::temp_dir().join(format!("earendel-core-support-isolated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (support, home) = (dir.join("support"), dir.join("home"));
    std::fs::create_dir_all(&support).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("HOME", &home);
    std::env::remove_var(earendel_core::developer_skill_learning::ENV_DIR);

    let ctx = earendel_core::developer_skill_learning::Ctx::from_env(&dir, "2026-12-04");
    assert_eq!(ctx.settings, Some(support.join("developer-settings.json")));
    assert_eq!(earendel_core::developer_skill_learning::base(&ctx).unwrap(), support.join("learned-skills"));
    assert_eq!(ctx.usage_default, support.join("SkillUsage/usage.json"));
    assert_eq!(earendel_core::skill_usage::default_file(), support.join("SkillUsage/usage.json"));

    // Without the variable: the home's folder, as before.
    std::env::remove_var("EARENDEL_SUPPORT_DIR");
    let ctx = earendel_core::developer_skill_learning::Ctx::from_env(&dir, "2026-12-04");
    let home_support: PathBuf = home.join("Library/Application Support/Earendel");
    assert_eq!(ctx.settings, Some(home_support.join("developer-settings.json")));
    assert_eq!(ctx.usage_default, home_support.join("SkillUsage/usage.json"));
    let _ = std::fs::remove_dir_all(&dir);
}
