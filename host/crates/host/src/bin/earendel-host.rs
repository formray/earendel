//! `earendel-host`: the task module on 127.0.0.1:47321, a drop-in for `python3 task_loop.py`
//! (`earendel-host check` for `python3 task_loop.py check`). See `earendel_host::task_loop::app`.
//! `earendel-host mcp` is the MCP server (stdio, or `--http 127.0.0.1:PORT`; `mcp pair --name N`
//! pairs an HTTP client), see `earendel_host::mcp`; `earendel-host acp` is the Agent Client
//! Protocol agent for editors (`earendel_host::external::acp`). `earendel-host chat import-open-webui`
//! imports Open WebUI's chats into Earendel's own chat once (`earendel_host::chat_v1::cli`).
//! `earendel-host journal inspect <file>` prints what a job journal says (`earendel_job::journal`).
//! `earendel-host verification export --run-id ID --destination D` exports one verification run
//! (`earendel_verify::export`, was `portable_verification.py export`); `revision`, `resident` and
//! `diagnostics export` are in `earendel_host::task_loop::app::tool`.
//!
//! Built as a binary of `earendel-verify` (see host/Cargo.toml): the verification runner on the
//! native loop (`earendel_verify::native`) replaces the host's idle one.

fn main() {
    // Before anything else (no thread yet): the Tauri shell's confirmation key, when it started this
    // host with one (N12.31). A key the host cannot read stops it.
    if let Err(reason) = earendel_host::shell_key::read_at_start() {
        eprintln!("[earendel-host] {reason}");
        std::process::exit(78);
    }
    // A delegate's stdio client only forwards to its live assignment. Never initialize
    // the regular MCP tool catalog, profile or task server in this subprocess.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("delegate-connectors")) {
        let mut args = std::env::args_os().skip(2);
        let (Some(path), None) = (args.next(), args.next()) else { std::process::exit(2) };
        std::process::exit(earendel_host::delegate_connector_stdio(std::path::Path::new(&path)));
    }
    // First: `mcp`, `mcp pair` and `acp` below speak to the person too (English app, 2026-11-29).
    earendel_host::language::install();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("remote") {
        std::process::exit(earendel_host::remote::cli(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("mcp") {
        if args.get(2).map(String::as_str) == Some("pair") {
            std::process::exit(earendel_host::external::mcp_http::pair(&args[3..]));
        }
        std::process::exit(earendel_host::mcp::main_with(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("chat") {
        std::process::exit(earendel_host::chat_v1::cli(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("acp") {
        std::process::exit(earendel_host::external::acp::main_with(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("journal") {
        let (Some("inspect"), Some(file)) = (args.get(2).map(String::as_str), args.get(3)) else {
            eprintln!("usage: earendel-host journal inspect <file>");
            std::process::exit(2);
        };
        match earendel_job::journal::inspect(std::path::Path::new(file)) {
            Ok(report) => println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default()),
            Err(error) => {
                eprintln!("{file}: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("verification") {
        let scripts = earendel_host::task_loop::app::scripts_dir();
        std::process::exit(earendel_verify::export::main(&args[2..], scripts));
    }
    // Impostazioni › Generale › Lingua: the server writes its texts in the app's language.
    // Impostazioni › Sicurezza › Approvazione dei comandi: jobs and the chat ask through the host's store.
    earendel_host::command_approval::install();
    earendel_host::person_questions::install();
    let scripts = earendel_host::task_loop::app::scripts_dir();
    let mut extras = earendel_host::task_loop::app::Extras::native(&scripts);
    extras.verification = Box::new(earendel_verify::native::LoopVerification::new());
    std::process::exit(earendel_host::task_loop::app::main_with(&args, Some(extras)));
}
