//! Connectors to apps installed on this Mac (docs/research/desktop-connectors.md): Blender now,
//! Unity and Unreal Engine later in the same shape.
//!
//! - [`find`] says which of the known apps are installed, from their bundles' `Info.plist`: the
//!   Connettori page shows a desktop connector only for an app that is there, and the first meeting
//!   with Arc asks the same function (`GET /earendel/connectors/apps`).
//! - Installing is the person's choice after reading [`Plan`]: what is downloaded (each piece at a
//!   pinned version with its SHA-256), where it is written, what the app is asked to do. The host
//!   installs only when the request carries that plan's [`Plan::token`].
//! - The connector's MCP server runs under `sandbox-exec` ([`profile`]): it reads its own files and
//!   Earendel's Python, writes only its work folder, and reaches only the app's port on 127.0.0.1.
//!   What the app then runs is the app's: every tool that is not read-only (Blender's
//!   `execute_blender_code` above all) waits for the person's confirmation in the chat
//!   (connectors.rs), and these connectors never write without asking.
//!
//! Blender: the official server of Blender Lab, `lab/blender_mcp` v1.0.3 (GPL-3.0-or-later,
//! 2026-09-11), as two release assets: `blender-1.0.3.mcpb` (the server, Python) and
//! `mcp-1.0.3.zip` (the add-on, a Blender extension for 5.1 and later). The server needs `mcp<2`
//! and PyYAML, which Earendel's Python already has for the chat (packaging/open-webui/
//! requirements.txt: mcp 1.27.2, pyyaml 6.0.3), and docutils, pinned here from PyPI. SHA-256s
//! checked on the downloaded files on 2026-11-01.

pub mod scene;
pub mod unity;

use super::install::{sha256_hex, Pin};
use crate::language::{tr, trf};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// An app a desktop connector reaches, as macOS knows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct App {
    pub id: &'static str,
    pub title: &'static str,
    /// `CFBundleIdentifier` prefixes (Unity's editor carries its major version in the id).
    pub bundles: &'static [&'static str],
    /// Whether Earendel has a connector for it yet; the others are listed but not offered.
    pub ready: bool,
    /// Why not, for the page and the first meeting (Italian).
    pub later: &'static str,
}

pub const APPS: &[App] = &[
    App { id: "blender", title: "Blender", bundles: &["org.blenderfoundation.blender"], ready: true, later: "" },
    App {
        id: "unity",
        title: "Unity",
        bundles: &["com.unity3d.UnityEditor"],
        ready: true,
        later: "",
    },
    App {
        id: "unreal",
        title: "Unreal Engine",
        bundles: &["com.epicgames.UnrealEditor"],
        ready: false,
        later: "Il connettore per Unreal Engine arriverà: passerà dal Python già incluso nell'editor.",
    },
];

/// One installed copy of a known app.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub app: &'static App,
    pub path: PathBuf,
    pub version: String,
}

/// Where apps live: /Applications, ~/Applications and the Epic launcher's engines (Unity Hub puts
/// its editors under /Applications/Unity/Hub/Editor).
pub fn roots(home: &Path) -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), home.join("Applications"), PathBuf::from("/Users/Shared/Epic Games")]
}

/// Folders below a root searched for bundles: deep enough for
/// `UE_5.6/Engine/Binaries/Mac/UnrealEditor.app` and `Unity/Hub/Editor/6000.2.1f1/Unity.app`.
const DEPTH: usize = 5;
/// Folders looked at in all, so a huge tree cannot stall the page.
const MAX_VISITS: usize = 20_000;

/// The known apps installed under `roots`, newest version first for each app. Only names and
/// `Info.plist` are read; nothing inside an app is opened, links are not followed.
pub fn find(roots: &[PathBuf]) -> Vec<Found> {
    let mut found = Vec::new();
    let mut visits = 0;
    for root in roots {
        walk(root, 0, &mut visits, &mut found);
    }
    found.sort_by(|a, b| a.app.id.cmp(b.app.id).then_with(|| newer(&b.version, &a.version)).then_with(|| a.path.cmp(&b.path)));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn walk(dir: &Path, depth: usize, visits: &mut usize, found: &mut Vec<Found>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        *visits += 1;
        if *visits > MAX_VISITS {
            return;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "app") {
            if let Some(f) = identify(&path) {
                found.push(f);
            }
        } else if depth + 1 < DEPTH {
            walk(&path, depth + 1, visits, found);
        }
    }
}

/// The app a bundle is, by its identifier.
fn identify(bundle: &Path) -> Option<Found> {
    let plist = bundle.join("Contents/Info.plist");
    let id = plist_value(&plist, "CFBundleIdentifier")?;
    let app = APPS.iter().find(|a| a.bundles.iter().any(|b| id.starts_with(b)))?;
    let version = plist_value(&plist, "CFBundleShortVersionString").unwrap_or_default();
    // The same bundle reached through a link is one app.
    let path = std::fs::canonicalize(bundle).unwrap_or_else(|_| bundle.to_path_buf());
    Some(Found { app, path, version })
}

/// One string of a property list, XML or binary (the system's `plutil`).
fn plist_value(plist: &Path, key: &str) -> Option<String> {
    if !plist.is_file() {
        return None;
    }
    let out = earendel_child::command("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(plist).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// Whether version `a` is after `b`, number by number (`5.10` after `5.9`).
fn newer(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |v: &str| v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a).cmp(&parts(b))
}

/// `GET /earendel/connectors/apps`: the known apps and whether each is installed, for the
/// Connettori page and the first meeting with Arc.
pub fn listing(found: &[Found]) -> Value {
    let apps: Vec<Value> = APPS
        .iter()
        .map(|app| {
            let copies: Vec<&Found> = found.iter().filter(|f| f.app.id == app.id).collect();
            let first = copies.first();
            json!({
                "id": app.id,
                "title": app.title,
                "installed": first.is_some(),
                "version": first.map(|f| f.version.clone()),
                "path": first.map(|f| f.path.display().to_string()),
                "copies": copies.len(),
                "ready": app.ready,
                "later": (!app.ready).then(|| later(app)),
            })
        })
        .collect();
    json!({"apps": apps})
}

// ---------------------------------------------------------------------------------------------
// Blender

pub const BLENDER_SERVER: Pin = Pin {
    name: "blender-mcp-server",
    version: "1.0.3",
    url: "https://projects.blender.org/lab/blender_mcp/releases/download/v1.0.3/blender-1.0.3.mcpb",
    sha256: "d6fe04dd17767f7c7fb452142f1f0e6787db575db49f3976a166142683b5b97e",
    license: "GPL-3.0-or-later",
};

pub const BLENDER_ADDON: Pin = Pin {
    name: "mcp",
    version: "1.0.3",
    url: "https://projects.blender.org/lab/blender_mcp/releases/download/v1.0.3/mcp-1.0.3.zip",
    sha256: "a7a9da816192502e5a0a202a396444e266b47d8fc4f74ad4698048bd43040707",
    license: "GPL-3.0-or-later",
};

pub const DOCUTILS: Pin = Pin {
    name: "docutils",
    version: "0.23",
    url: "https://files.pythonhosted.org/packages/32/91/30151a39f7570f448ed84529390628a651d7f27c87d73c9b887f8189695e/docutils-0.23-py3-none-any.whl",
    sha256: "25d013af9bf23bc1c7b2b093dff4208166c53a94786c9e447808335ef1185fea",
    license: "BSD-2-Clause, public domain (COPYING.rst)",
};

/// No download is larger than this.
pub const MAX_DOWNLOAD: usize = super::install::MAX_ARCHIVE;

/// Whether an app's connector is installed under `root` (its connector folder).
pub fn installed(app: &str, root: &Path) -> bool {
    match app {
        "blender" => Layout { root: root.to_path_buf() }.installed(),
        "unity" => unity::Layout { root: root.to_path_buf() }.installed(),
        _ => false,
    }
}

/// The connector's version its receipt records.
pub fn installed_version(app: &str, root: &Path) -> Option<String> {
    match app {
        "blender" => Layout { root: root.to_path_buf() }.version(),
        "unity" => unity::Layout { root: root.to_path_buf() }.version(),
        _ => None,
    }
}

/// The version the page offers to install.
pub fn offered_version(app: &str) -> Option<&'static str> {
    match app {
        "blender" => Some(BLENDER_SERVER.version),
        "unity" => Some(unity::VERSION),
        _ => None,
    }
}

/// The add-on's socket in Blender (its default; the server is told the same).
pub const BLENDER_PORT: u16 = 9876;
/// The add-on's id in Blender's own extensions repository.
const BLENDER_EXTENSION: &str = "user_default.mcp";
/// Blender installing or removing an extension in the background.
const BLENDER_CLI_TIMEOUT: Duration = Duration::from_secs(180);

/// Tools of the official server that Earendel never offers: it starts another Blender in the
/// background, which the sandbox forbids anyway.
pub const BLENDER_HIDDEN: &[&str] = &["execute_blender_code_for_cli"];
/// Tools the server calls read-only that write a file where the model says: a write here.
pub const BLENDER_WRITES: &[&str] = &["render_viewport_to_path"];

/// Started by Earendel's Python with `-I -B`: the server's folders first, the chat's packages
/// (mcp, PyYAML) last, nothing from the person's environment.
const LAUNCHER: &str = "import sys\nsys.path[0:0] = [sys.argv[1], sys.argv[2]]\nsys.path.append(sys.argv[3])\ndel sys.argv[1:4]\nfrom blmcp import main\nsys.exit(main())\n";

/// What [`install`] lays out under the connector's folder (`connectors/blender`).
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn server(&self) -> PathBuf {
        self.root.join("server")
    }
    pub fn deps(&self) -> PathBuf {
        self.root.join("deps")
    }
    pub fn addon(&self) -> PathBuf {
        self.root.join("addon").join(format!("mcp-{}.zip", BLENDER_ADDON.version))
    }
    pub fn launcher(&self) -> PathBuf {
        self.root.join("run.py")
    }
    /// The only folder the server may write.
    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }
    pub fn receipt(&self) -> PathBuf {
        self.root.join("installed.json")
    }
    pub fn installed(&self) -> bool {
        self.receipt().is_file() && self.launcher().is_file() && self.server().join("blmcp/__init__.py").is_file()
    }
    pub fn version(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.receipt()).ok()?;
        serde_json::from_str::<Value>(&text).ok()?.get("version")?.as_str().map(str::to_string)
    }
}

/// The program that runs Blender's command line inside its bundle.
pub fn blender_program(app: &Path) -> PathBuf {
    app.join("Contents/MacOS/Blender")
}

/// Blender's preferences folder for a version (`5.2.1` → `.../Blender/5.2`).
pub fn blender_user_dir(home: &Path, version: &str) -> PathBuf {
    let short: Vec<&str> = version.split('.').take(2).collect();
    home.join("Library/Application Support/Blender").join(short.join("."))
}

/// What installing does, in the person's words, before they say yes.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub steps: Vec<String>,
    /// After the installation, in Blender.
    pub then: Vec<String>,
}

impl Plan {
    /// The plan's identity: an install request must carry it, so the host installs only what
    /// the person read.
    pub fn token(&self) -> String {
        sha256_hex(json!({"steps": self.steps, "then": self.then}).to_string().as_bytes())[..16].to_string()
    }

    pub fn json(&self) -> Value {
        json!({"steps": self.steps, "then": self.then, "token": self.token()})
    }
}

pub fn blender_plan(app: &Found, root: &Path, home: &Path) -> Plan {
    let user = blender_user_dir(home, &app.version);
    let tilde = |p: &Path| match p.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    };
    Plan {
        steps: vec![
            trf!(
                "Scarica da projects.blender.org il server MCP ufficiale di Blender Lab e l'add-on «MCP», versione {} (licenza GPL-3.0-or-later), e da PyPI docutils {}, che serve al server: controlla l'impronta SHA-256 di ogni file e si ferma se non corrisponde.",
                BLENDER_SERVER.version, DOCUTILS.version
            ),
            trf!("Scrive il server in {}. Gira in un recinto: legge solo i suoi file e il Python di Earendel, e si collega solo a Blender su 127.0.0.1:{}.", tilde(root), BLENDER_PORT),
            trf!(
                "Controlla che {} sia firmato dalla Blender Foundation, poi apre Blender {} in background, senza finestra, per installare e attivare l'add-on: Blender lo copia in {} e lo segna attivo nelle sue preferenze.",
                app.path.display(),
                app.version,
                tilde(&user.join("extensions/user_default/mcp"))
            ),
            tr("Arc potrà leggere la scena da sola; ogni modifica e ogni codice Python da eseguire in Blender ti verrà mostrato prima, e partirà solo con il tuo sì.").into(),
            tr("«Disinstalla» toglie l'add-on da Blender e cancella la cartella del server.").into(),
        ],
        then: vec![
            tr("In Blender: Preferenze › Sistema › Rete › «Allow Online Access» (l'add-on lo chiede anche se usa solo una porta locale).").into(),
            tr("Poi Preferenze › Add-on › MCP › «Start» (o «Auto Start» per averlo a ogni avvio).").into(),
            trf!("Finché l'add-on è avviato, qualsiasi programma di questo Mac può mandare codice a Blender sulla porta {}: fermalo quando non ti serve.", BLENDER_PORT),
        ],
    }
}

/// What an app not ready yet says, in Earendel's language.
fn later(app: &App) -> &'static str {
    match app.id {
        "unreal" => tr("Il connettore per Unreal Engine arriverà: passerà dal Python già incluso nell'editor."),
        _ => app.later,
    }
}

/// Runs a program and gives back (success, output): Blender's command line in the app, a fake in the tests.
pub type Runner<'a> = &'a dyn Fn(&Path, &[String]) -> Result<(bool, String), String>;

/// The Blender Foundation's Apple Developer team (`Developer ID Application: Stichting Blender
/// Foundation (68UA947AUU)`, read from Blender 5.2.1's signature on 2026-11-01).
pub const BLENDER_TEAM: &str = "68UA947AUU";

/// The code requirement a program must meet before Earendel runs it: signed through Apple by `team`.
pub fn requirement(team: &str) -> String {
    format!("anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
}

/// Runs Blender's own program, after checking that it is the Blender Foundation's: a bundle that
/// only claims Blender's identifier in its Info.plist is never run. `--ignore-resources` because an
/// installed Blender changes files inside its bundle (a strict check fails on the real 5.2.1); the
/// program itself and its signer are still checked.
pub fn run_blender(program: &Path, args: &[String]) -> Result<(bool, String), String> {
    let checked = earendel_child::command("/usr/bin/codesign")
        .arg("--verify")
        .arg("--ignore-resources")
        .arg(format!("-R={}", requirement(BLENDER_TEAM)))
        .arg(program)
        .output()
        .map_err(|e| e.to_string())?;
    if !checked.status.success() {
        return Err(trf!("{} non è firmato dalla Blender Foundation: Earendel non lo esegue", program.display()));
    }
    run(program, args)
}

fn run(program: &Path, args: &[String]) -> Result<(bool, String), String> {
    let mut child = earendel_child::command(program)
        .args(args)
        .env_clear()
        .env("HOME", earendel_sandbox::workspace::home())
        .env("PATH", "/usr/bin:/bin")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let tail: String = text.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
            return Ok((status.success(), tail));
        }
        if started.elapsed() > BLENDER_CLI_TIMEOUT {
            let _ = child.kill();
            return Err(tr("Blender non ha finito in tempo").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Installs Blender's connector into `layout` and the add-on into `app`. Every download is checked
/// against its pin before anything is written; the server's folder is replaced only by a complete
/// one; the receipt is written last, so a half install is never taken for a whole one.
pub fn install_blender(app: &Found, layout: &Layout, fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>, runner: Runner) -> Result<Value, String> {
    let mut bytes = Vec::new();
    for pin in [&BLENDER_SERVER, &BLENDER_ADDON, &DOCUTILS] {
        let body = fetch(pin.url)?;
        if body.len() > super::install::MAX_ARCHIVE {
            return Err(trf!("{}: archivio troppo grande", pin.name));
        }
        let digest = sha256_hex(&body);
        if digest != pin.sha256 {
            return Err(trf!("{} scaricato non corrisponde alla versione fissata (SHA-256 {})", pin.name, digest));
        }
        bytes.push(body);
    }
    std::fs::create_dir_all(&layout.root).map_err(|e| e.to_string())?;
    let work = layout.root.join(format!(".install-{}", super::oauth::random_token(8)));
    std::fs::create_dir(&work).map_err(|e| e.to_string())?;
    let outcome = lay_out(app, layout, &work, &bytes, runner);
    let _ = std::fs::remove_dir_all(&work);
    outcome
}

fn lay_out(app: &Found, layout: &Layout, work: &Path, bytes: &[Vec<u8>], runner: Runner) -> Result<Value, String> {
    let server = work.join("server");
    unzip(&bytes[0], work, "server.mcpb", &server, &["blmcp/*", "manifest.json", "README.md"], &[])?;
    if !server.join("blmcp/__init__.py").is_file() {
        return Err(tr("il server non contiene blmcp").into());
    }
    let deps = work.join("deps");
    unzip(&bytes[2], work, "docutils.whl", &deps, &["docutils/*", "docutils-0.23.dist-info/*"], &[])?;
    let addon = work.join("addon");
    std::fs::create_dir(&addon).map_err(|e| e.to_string())?;
    std::fs::write(addon.join(format!("mcp-{}.zip", BLENDER_ADDON.version)), &bytes[1]).map_err(|e| e.to_string())?;
    std::fs::write(work.join("run.py"), LAUNCHER).map_err(|e| e.to_string())?;
    // Into place, then Blender: the add-on is installed from the copy that stays here.
    for name in ["server", "deps", "addon", "run.py"] {
        let target = layout.root.join(name);
        if target.is_dir() {
            std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        }
        std::fs::rename(work.join(name), &target).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(layout.work()).map_err(|e| e.to_string())?;
    let args: Vec<String> = ["--background", "--command", "extension", "install-file", "--repo", "user_default", "--enable"]
        .iter()
        .map(|s| s.to_string())
        .chain([layout.addon().display().to_string()])
        .collect();
    let (ok, output) = runner(&blender_program(&app.path), &args)?;
    if !ok {
        return Err(trf!("Blender non ha installato l'add-on: {}", output.trim()));
    }
    let pins: Vec<Value> =
        [BLENDER_SERVER, BLENDER_ADDON, DOCUTILS].iter().map(|p| json!({"name": p.name, "version": p.version, "url": p.url, "sha256": p.sha256, "license": p.license})).collect();
    let receipt = json!({
        "app": app.app.id,
        "app_path": app.path.display().to_string(),
        "app_version": app.version,
        "version": BLENDER_SERVER.version,
        "pins": pins,
        "extension": BLENDER_EXTENSION,
        "installed_at": super::now_s(),
    });
    std::fs::write(layout.receipt(), receipt.to_string()).map_err(|e| e.to_string())?;
    Ok(receipt)
}

/// Takes out `members` of a zip (all when none), less `excluded`, into `out`, then refuses links.
fn unzip(bytes: &[u8], work: &Path, name: &str, out: &Path, members: &[&str], excluded: &[&str]) -> Result<(), String> {
    let file = work.join(name);
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    // The system's unzip skips `..` and absolute names; -o for a clean folder, -q quiet.
    let mut command = earendel_child::command("/usr/bin/unzip");
    command.arg("-q").arg("-o").arg(&file).args(members);
    if !excluded.is_empty() {
        command.arg("-x").args(excluded);
    }
    let ran = command.arg("-d").arg(out).output().map_err(|e| e.to_string())?;
    if !ran.status.success() {
        return Err(trf!("{} non leggibile: {}", name, String::from_utf8_lossy(&ran.stderr).trim()));
    }
    let _ = std::fs::remove_file(&file);
    no_links(out)
}

fn no_links(dir: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err(trf!("{} è un collegamento", entry.path().display()));
        }
        if kind.is_dir() {
            no_links(&entry.path())?;
        }
    }
    Ok(())
}

/// Takes the add-on out of Blender (when Blender is still there) and deletes the connector's folder.
pub fn uninstall_blender(app: Option<&Found>, layout: &Layout, runner: Runner) -> Result<(), String> {
    if let Some(app) = app {
        let args: Vec<String> = ["--background", "--command", "extension", "remove", BLENDER_EXTENSION].iter().map(|s| s.to_string()).collect();
        let (ok, output) = runner(&blender_program(&app.path), &args)?;
        if !ok {
            return Err(trf!("Blender non ha tolto l'add-on: {}", output.trim()));
        }
    }
    if layout.root.exists() {
        std::fs::remove_dir_all(&layout.root).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The sandbox

/// What the server needs to run: Earendel's Python and the chat's packages (mcp, PyYAML).
#[derive(Debug, Clone, PartialEq)]
pub struct Python {
    pub program: PathBuf,
    pub site_packages: PathBuf,
}

impl Python {
    /// From the host's environment (`EARENDEL_PYTHON`, `EARENDEL_OPENWEBUI_DIR`), as for the chat.
    pub fn from_env() -> Option<Python> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let program = PathBuf::from(var("EARENDEL_PYTHON")?);
        let site_packages = PathBuf::from(var("EARENDEL_OPENWEBUI_DIR")?).join("site-packages");
        Some(Python { program, site_packages })
    }

    /// Python's own folder (`.../python` for `.../python/bin/python3`).
    pub fn home(&self) -> PathBuf {
        self.program.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| self.program.clone())
    }
}

/// The arguments for Blender's server under [`Python`].
pub fn blender_args(layout: &Layout, python: &Python) -> Vec<String> {
    vec![
        "-I".into(),
        "-B".into(),
        layout.launcher().display().to_string(),
        layout.server().display().to_string(),
        layout.deps().display().to_string(),
        python.site_packages.display().to_string(),
    ]
}

/// The environment the server gets beyond the plain one: where Blender's add-on listens.
pub fn blender_env() -> Vec<(String, String)> {
    vec![
        ("BLENDER_MCP_HOST".into(), "127.0.0.1".into()),
        ("BLENDER_MCP_PORT".into(), BLENDER_PORT.to_string()),
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
    ]
}

/// The services a Python program looks up (the system log, user lookups).
const SERVICES: &[&str] = &["com.apple.logd", "com.apple.system.opendirectoryd.libinfo"];
const READS: &[&str] = &["/System", "/usr/lib", "/usr/share", "/private/var/db/dyld", "/private/var/db/timezone"];

/// A desktop connector's server (all paths real): it may run `program`, read and map code from
/// `reads`, write only `own`, and connect only to `ports` on this Mac. No proxy: nothing it does
/// goes beyond 127.0.0.1.
pub fn profile(program: &Path, reads: &[PathBuf], own: &Path, ports: &[u16]) -> String {
    let quote = |v: &str| earendel_sandbox::policy::quote(v);
    let program = program.to_string_lossy();
    let own = own.to_string_lossy();
    let mut readable: Vec<String> = READS.iter().map(|p| format!("(subpath {})", quote(p))).collect();
    let code: Vec<String> = reads.iter().map(|p| format!("(subpath {})", quote(&p.to_string_lossy()))).collect();
    readable.extend(code.iter().cloned());
    let services: Vec<String> = SERVICES.iter().map(|s| format!("(global-name {})", quote(s))).collect();
    let network: Vec<String> = ports.iter().map(|p| format!("(remote tcp {})", quote(&format!("localhost:{p}")))).collect();
    let mut lines = vec![
        "(version 1)".to_string(),
        "(deny default)".to_string(),
        format!("(allow process-exec (literal {}))", quote(&program)),
        "(allow sysctl-read)".to_string(),
        "(allow file-read-metadata)".to_string(),
        format!(
            "(allow file-read* (literal \"/\") (literal {}) (literal \"/dev/null\") (literal \"/dev/random\") (literal \"/dev/urandom\") {})",
            quote(&program),
            readable.join(" ")
        ),
        format!("(allow file-map-executable (literal {}) (subpath \"/usr/lib\") (subpath \"/System\") {})", quote(&program), code.join(" ")),
        format!("(allow file-read* file-write* (subpath {}))", quote(&own)),
        "(allow file-write* (literal \"/dev/null\"))".to_string(),
        format!("(allow mach-lookup {})", services.join(" ")),
    ];
    if !network.is_empty() {
        lines.push(format!("(allow network-outbound {})", network.join(" ")));
    }
    lines.join("\n")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("earendel-desktop-{name}-{}-{}", std::process::id(), super::super::oauth::random_token(6)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(std::fs::canonicalize(dir).unwrap())
    }

    /// A bundle as macOS lays it out, with an XML `Info.plist`.
    pub(crate) fn fake_app(root: &Path, relative: &str, id: &str, version: &str) -> PathBuf {
        let app = root.join(relative);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>\n"
        );
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        app
    }

    #[test]
    fn the_known_apps_are_found_by_bundle_id_wherever_they_are_installed() {
        let dir = scratch("find");
        let apps = dir.0.join("Applications");
        fake_app(&apps, "Blender.app", "org.blenderfoundation.blender", "5.2.1");
        fake_app(&apps, "Old/Blender 4.app", "org.blenderfoundation.blender", "4.5.3");
        fake_app(&apps, "Renamed.app", "org.blenderfoundation.blender", "5.10.0");
        fake_app(&apps, "Unity/Hub/Editor/6000.2.1f1/Unity.app", "com.unity3d.UnityEditor5.x", "6000.2.1f1");
        fake_app(&apps, "Unity Hub.app", "com.unity3d.unityhub", "3.14.0");
        fake_app(&apps, "Notes.app", "com.apple.Notes", "4.0");
        // An app inside an app is not looked at; a link is not followed.
        fake_app(&apps, "Notes.app/Contents/Blender.app", "org.blenderfoundation.blender", "9.9");
        std::os::unix::fs::symlink(&apps, dir.0.join("loop")).unwrap();
        let epic = dir.0.join("Epic Games");
        fake_app(&epic, "UE_5.6/Engine/Binaries/Mac/UnrealEditor.app", "com.epicgames.UnrealEditor", "5.6.1");
        let found = find(&[apps.clone(), epic, dir.0.join("loop"), dir.0.join("missing")]);
        let seen: Vec<(&str, &str)> = found.iter().map(|f| (f.app.id, f.version.as_str())).collect();
        assert_eq!(seen, [("blender", "5.10.0"), ("blender", "5.2.1"), ("blender", "4.5.3"), ("unity", "6000.2.1f1"), ("unreal", "5.6.1")]);
        let listed = listing(&found);
        assert_eq!(listed["apps"][0]["id"], json!("blender"));
        assert_eq!(listed["apps"][0]["installed"], json!(true));
        assert_eq!(listed["apps"][0]["version"], json!("5.10.0"));
        assert_eq!(listed["apps"][0]["copies"], json!(3));
        assert_eq!(listed["apps"][0]["ready"], json!(true));
        assert_eq!(listed["apps"][1]["ready"], json!(true));
        assert_eq!(listed["apps"][2]["ready"], json!(false));
        assert!(listed["apps"][2]["later"].as_str().unwrap().contains("Unreal"));
        let empty = listing(&find(&[dir.0.join("missing")]));
        assert!(empty["apps"].as_array().unwrap().iter().all(|a| a["installed"] == json!(false)));
    }

    #[test]
    fn the_plan_says_what_is_downloaded_and_where_it_writes_and_its_token_follows_it() {
        let home = Path::new("/Users/x");
        let app = Found { app: &APPS[0], path: PathBuf::from("/Applications/Blender.app"), version: "5.2.1".into() };
        let plan = blender_plan(&app, &home.join("Library/Application Support/Earendel/connectors/blender"), home);
        let text = plan.steps.join("\n");
        for needle in ["1.0.3", "GPL-3.0-or-later", "docutils 0.23", "SHA-256", "~/Library/Application Support/Earendel/connectors/blender", "127.0.0.1:9876", "~/Library/Application Support/Blender/5.2/extensions/user_default/mcp", "Disinstalla"] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
        assert_eq!(plan.token().len(), 16);
        let other = Found { version: "5.3.0".into(), ..app.clone() };
        assert_ne!(blender_plan(&other, Path::new("/x"), home).token(), plan.token(), "another Blender, another plan");
        let elsewhere = Found { path: PathBuf::from("/Users/Shared/Blender.app"), ..app.clone() };
        assert_ne!(blender_plan(&elsewhere, &home.join("Library/Application Support/Earendel/connectors/blender"), home).token(), plan.token(), "the app's path is part of what the person confirms");
        assert!(text.contains("/Applications/Blender.app") && text.contains("firmato dalla Blender Foundation"), "{text}");
        assert_eq!(blender_user_dir(home, "5.10.2"), home.join("Library/Application Support/Blender/5.10"));
    }

    #[test]
    fn the_pins_are_blender_labs_release_and_pypi_over_https() {
        for pin in [&BLENDER_SERVER, &BLENDER_ADDON] {
            assert!(pin.url.starts_with("https://projects.blender.org/lab/blender_mcp/releases/download/v1.0.3/"), "{}", pin.url);
        }
        assert!(DOCUTILS.url.starts_with("https://files.pythonhosted.org/") && DOCUTILS.url.ends_with("docutils-0.23-py3-none-any.whl"));
        for pin in [&BLENDER_SERVER, &BLENDER_ADDON, &DOCUTILS] {
            assert_eq!(pin.sha256.len(), 64);
            assert!(pin.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        }
    }

    /// Zip files made like the real ones (the system's zip).
    fn zip(dir: &Path, name: &str, files: &[(&str, &str)]) -> Vec<u8> {
        let src = dir.join(format!("src-{name}"));
        for (path, text) in files {
            let file = src.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let out = dir.join(name);
        let names: Vec<&str> = files.iter().map(|(p, _)| *p).collect();
        assert!(earendel_child::command("/usr/bin/zip").arg("-q").arg(&out).args(&names).current_dir(&src).status().unwrap().success());
        std::fs::read(out).unwrap()
    }

    pub(crate) fn release(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let server = zip(dir, "server.zip", &[("blmcp/__init__.py", "def main(): pass\n"), ("manifest.json", "{}"), ("README.md", "r"), ("blmcp/data/x.rst", "doc"), ("other.txt", "not taken")]);
        let addon = zip(dir, "addon.zip", &[("blender_manifest.toml", "id = \"mcp\"\n"), ("__init__.py", "")]);
        let docutils = zip(dir, "docutils.zip", &[("docutils/__init__.py", ""), ("docutils-0.23.dist-info/METADATA", "m")]);
        vec![(BLENDER_SERVER.url.to_string(), server), (BLENDER_ADDON.url.to_string(), addon), (DOCUTILS.url.to_string(), docutils)]
    }

    #[test]
    fn a_wrong_download_writes_nothing_and_touches_no_app() {
        let dir = scratch("wrong");
        let layout = Layout { root: dir.0.join("connectors/blender") };
        let app = Found { app: &APPS[0], path: dir.0.join("Blender.app"), version: "5.2.1".into() };
        let files = release(&dir.0);
        let fetch = |url: &str| Ok(files.iter().find(|(u, _)| u == url).map(|(_, b)| b.clone()).unwrap());
        let ran = std::cell::Cell::new(false);
        let runner = |_: &Path, _: &[String]| {
            ran.set(true);
            Ok((true, String::new()))
        };
        let error = install_blender(&app, &layout, &fetch, &runner).unwrap_err();
        assert!(error.contains("non corrisponde alla versione fissata"), "{error}");
        assert!(!ran.get(), "Blender is never run with an unverified add-on");
        assert!(!layout.root.exists());
        assert!(!layout.installed());
    }

    /// The release with the test's own bytes standing in for the pinned ones: the same code path,
    /// pins swapped through a fetch that answers the real URLs.
    #[test]
    fn a_verified_install_lays_out_the_server_and_asks_blender_to_install_the_addon() {
        let dir = scratch("ok");
        let layout = Layout { root: dir.0.join("connectors/blender") };
        let app = Found { app: &APPS[0], path: dir.0.join("Blender.app"), version: "5.2.1".into() };
        let files = release(&dir.0);
        let calls = std::cell::RefCell::new(Vec::new());
        let runner = |program: &Path, args: &[String]| {
            calls.borrow_mut().push((program.to_path_buf(), args.to_vec()));
            Ok((true, "installed".into()))
        };
        // The digests the code checks are the pins'; this test checks the layout with them out of the way.
        let bytes: Vec<Vec<u8>> = files.iter().map(|(_, b)| b.clone()).collect();
        std::fs::create_dir_all(&layout.root).unwrap();
        let work = layout.root.join(".install-test");
        std::fs::create_dir(&work).unwrap();
        let receipt = lay_out(&app, &layout, &work, &bytes, &runner).unwrap();
        assert!(layout.installed());
        assert_eq!(layout.version().as_deref(), Some("1.0.3"));
        assert_eq!(receipt["app_version"], json!("5.2.1"));
        assert!(layout.server().join("blmcp/data/x.rst").is_file());
        assert!(!layout.server().join("other.txt").exists(), "only the named members");
        assert!(layout.deps().join("docutils/__init__.py").is_file());
        assert!(layout.addon().is_file() && layout.work().is_dir());
        assert_eq!(std::fs::read_to_string(layout.launcher()).unwrap(), LAUNCHER);
        let calls = calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, app.path.join("Contents/MacOS/Blender"));
        assert_eq!(
            calls[0].1,
            ["--background", "--command", "extension", "install-file", "--repo", "user_default", "--enable", &layout.addon().display().to_string()]
        );
        assert!(!calls[0].1.iter().any(|a| a == "--factory-startup"), "the person's preferences are kept");
    }

    #[test]
    fn blender_refusing_the_addon_leaves_no_receipt_and_uninstall_removes_both() {
        let dir = scratch("refused");
        let layout = Layout { root: dir.0.join("connectors/blender") };
        let app = Found { app: &APPS[0], path: dir.0.join("Blender.app"), version: "5.0.1".into() };
        let bytes: Vec<Vec<u8>> = release(&dir.0).into_iter().map(|(_, b)| b).collect();
        std::fs::create_dir_all(&layout.root).unwrap();
        let work = layout.root.join(".install-test");
        std::fs::create_dir(&work).unwrap();
        let refused = |_: &Path, _: &[String]| Ok((false, "Error: requires Blender 5.1.0".to_string()));
        let error = lay_out(&app, &layout, &work, &bytes, &refused).unwrap_err();
        assert!(error.contains("5.1.0"), "{error}");
        assert!(!layout.installed());
        let removed = std::cell::RefCell::new(Vec::new());
        let runner = |_: &Path, args: &[String]| {
            removed.borrow_mut().push(args.to_vec());
            Ok((true, String::new()))
        };
        uninstall_blender(Some(&app), &layout, &runner).unwrap();
        assert_eq!(removed.borrow()[0], ["--background", "--command", "extension", "remove", "user_default.mcp"]);
        assert!(!layout.root.exists());
    }

    #[test]
    fn a_bundle_that_only_claims_to_be_blender_is_never_run() {
        let dir = scratch("unsigned");
        let fake = fake_app(&dir.0, "Blender.app", "org.blenderfoundation.blender", "5.2.1");
        std::fs::write(blender_program(&fake), "#!/bin/sh\ntouch \"$0.ran\"\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(blender_program(&fake), std::fs::Permissions::from_mode(0o755)).unwrap();
        let refused = run_blender(&blender_program(&fake), &["--background".into()]).unwrap_err();
        assert!(refused.contains("non è firmato dalla Blender Foundation"), "{refused}");
        assert!(!fake.join("Contents/MacOS/Blender.ran").exists());
        // An Apple program is signed, but not by Blender's team.
        assert!(run_blender(Path::new("/usr/bin/true"), &[]).is_err());
        assert_eq!(requirement(BLENDER_TEAM), "anchor apple generic and certificate leaf[subject.OU] = \"68UA947AUU\"");
    }

    #[test]
    fn the_profile_runs_python_reads_its_code_writes_its_work_folder_and_reaches_only_blender() {
        let text = profile(
            Path::new("/App/python/bin/python3.12"),
            &[PathBuf::from("/App/python"), PathBuf::from("/App/site-packages"), PathBuf::from("/S/connectors/blender")],
            Path::new("/S/connectors/blender/work"),
            &[9876],
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "(deny default)");
        let network: Vec<&&str> = lines.iter().filter(|l| l.contains("network")).collect();
        assert_eq!(network, [&"(allow network-outbound (remote tcp \"localhost:9876\"))"]);
        let writes: Vec<&&str> = lines.iter().filter(|l| l.contains("file-write")).collect();
        assert_eq!(writes.len(), 2);
        assert!(writes[0].contains("(subpath \"/S/connectors/blender/work\")") && !writes[0].contains("site-packages"));
        assert!(!text.contains("process-fork") && !text.contains("(subpath \"/Users\")"), "{text}");
        assert!(text.contains("(allow process-exec (literal \"/App/python/bin/python3.12\"))"));
        assert!(text.contains("(allow file-map-executable") && text.contains("(subpath \"/App/site-packages\")"));
        assert!(!profile(Path::new("/p"), &[], Path::new("/o"), &[]).contains("network"), "no port, no network");
    }
}
