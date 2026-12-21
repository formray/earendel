//! Exercise the real local skill writer on a single document from a test project.
//! Use an idle, isolated local engine with one loaded chat model. This process
//! has no access to the app's admission lock. Run sequentially with the A/B jobs.
//! cargo run -p earendel-host --example draft_source_skill -- PORT MODEL FILE NEW_DIR
//! Review the resulting candidate before passing it to compare-learned-skill.mjs.
//! This example neither approves nor promotes the draft.
use earendel_core::developer_skill_learning::{self as learning, sources};
use earendel_host::{chat_agent::CHAT_MODELS, developer_runtime::learn::native};
use earendel_job::skill_sources;
use serde_json::json;
use std::env;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [port, model, input, out] = args.as_slice() else {
        return Err("expected PORT MODEL FILE NEW_DIR".into());
    };
    let port: u16 = port.parse()?;
    if port == 0 || !CHAT_MODELS.contains(&model.as_str()) {
        return Err("supply a loopback engine port and a local chat model".into());
    }
    let file = Path::new(input);
    if !file.symlink_metadata()?.is_file() {
        return Err("expected one regular source file".into());
    }
    let scripts = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts")
        .canonicalize()?;
    // Refuse existing homes, even if they look empty. Set the writer's paths
    // before constructing its context or starting its runtime.
    fs::DirBuilder::new().mode(0o700).create(out)?;
    let home = fs::canonicalize(out)?;
    let support = home.join("support");
    let skills = support.join("learned-skills");
    env::set_var("HOME", &home);
    env::set_var("EARENDEL_SUPPORT_DIR", &support);
    env::set_var(learning::ENV_DIR, &skills);
    env::set_var(learning::ENV_SWITCH, "1");
    env::remove_var(learning::ENV_CANDIDATES);
    let ctx = native::ctx(&scripts);
    if learning::base(&ctx).map_err(|e| e.msg)? != skills {
        return Err("unexpected skill directory".into());
    }
    let source = skill_sources::gather(&file.canonicalize()?, sources::SOURCE_DIGEST_CHARS)
        .map_err(|e| format!("source refused: {e:?}"))?;
    sources::queue_source(
        &ctx,
        &source.label,
        &source.digest,
        &format!("/learn {input}"),
        &json!(model),
    )
    .map_err(|e| e.msg)?
    .ok_or("learning disabled")?;
    let setup = native::Setup {
        scripts,
        port,
        idle: Box::new(|| true),
        lease: None,
        wait_s: 0.0,
        poll_s: 1.0,
    };
    let records = native::drain_now(setup, Default::default())?;
    println!("{}", serde_json::to_string_pretty(&records)?);
    let [record] = records.as_slice() else {
        return Err("expected one writer result".into());
    };
    let name = record["name"].as_str().ok_or("no candidate produced")?;
    if record["outcome"] != "candidate"
        || !sources::awaiting_approval(&ctx, name).map_err(|e| e.msg)?
        || skills.join("promoted").join(format!("{name}.md")).exists()
    {
        return Err("expected an unapproved candidate only".into());
    }
    Ok(())
}
