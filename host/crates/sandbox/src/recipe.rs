//! Project recipes: how to build, test and run a project Arc did not create.
//!
//! When a folder is imported, the host reads its manifests (Cargo.toml, pyproject.toml or
//! requirements.txt, package.json, Makefile, CMakeLists.txt, Package.swift, go.mod), its own check
//! script and its README/AGENTS/CLAUDE files, and writes `.earendel/recipe.json` plus a readable
//! `.earendel/RECIPE.md` into the copy. No model is involved: the same files always give the same
//! recipe. A step whose tool is not installed keeps the project's own command and says the tool is
//! missing; nothing is swapped for a command that happens to run. The person may edit the
//! commands; the developer job runs them as its mandatory checks (`Workspace::run_recipe`).
//!
//! Precedence per step: the project's check script, then Makefile and package.json scripts, then
//! commands written in the documentation, then the ecosystem's defaults. Between competing test
//! targets, a declared invocation corroborated by the project instructions takes precedence.

use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

pub const FILE: &str = ".earendel/recipe.json";
pub const DOC: &str = ".earendel/RECIPE.md";
pub const STEPS: [&str; 3] = ["build", "test", "run"];
pub const MAX_LINE: usize = 500;
/// Source of a command the person wrote.
pub const PERSON: &str = "persona";

/// What detection may look at: the project's files and this Mac's installed programs.
pub trait Project {
    /// Every file of the project, relative, `/`-separated.
    fn paths(&self) -> Vec<String>;
    /// A file's text, None when unreadable.
    fn read(&self, path: &str) -> Option<String>;
    /// The installed program's path, None when it is not installed.
    fn program(&self, name: &str) -> Option<String>;
    /// Whether the Python the sandbox runs can import this module.
    fn python_module(&self, name: &str) -> bool;
    /// Whether a declared dependency is available offline (local cache or installed), None when
    /// the host cannot tell for this ecosystem.
    fn package(&self, _ecosystem: &str, _name: &str) -> Option<bool> {
        None
    }
}

const CHECK_SCRIPTS: &[&str] = &["scripts/check.sh", "check.sh", "scripts/test.sh", "test.sh"];
const DOCS: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "README.md",
    "README",
    "README.rst",
    "README.txt",
];
/// Programs counted as part of another (ctest ships with cmake).
const ALIASES: &[(&str, &str)] = &[
    ("ctest", "cmake"),
    ("npx", "npm"),
    ("python", "python3"),
    ("bash", "sh"),
    ("gofmt", "go"),
];
/// Words in command position that are not tools a project needs installed.
const BUILTINS: &[&str] = &[
    "cd", "export", "echo", "test", "[", "true", "false", "set", "exit", "env", "mkdir", "rm",
    "cp", "mv", "ls", "cat", "printf", "time",
];
/// First words of documented commands worth reading.
const DOC_TOOLS: &[&str] = &[
    "cargo", "python", "python3", "pytest", "npm", "npx", "pnpm", "yarn", "node", "make", "cmake",
    "ctest", "swift", "go", "sh", "bash",
];
const INSTALL_WORDS: &[&str] = &[
    "install", "add", "ci", "clone", "publish", "login", "init", "fmt", "clippy", "lint", "format",
];

struct Candidate {
    step: &'static str,
    line: String,
    source: String,
}

fn has(paths: &[String], path: &str) -> bool {
    paths.iter().any(|p| p == path)
}

fn has_dir(paths: &[String], dir: &str) -> bool {
    let prefix = format!("{dir}/");
    paths.iter().any(|p| p.starts_with(&prefix))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A declared npm script, excluding the placeholder emitted by npm init.
pub fn package_script<'a>(manifest: &'a Value, name: &str) -> Option<&'a str> {
    manifest["scripts"][name].as_str().filter(|s| !s.trim().is_empty() && !s.contains("no test specified"))
}

fn declares_node_test(text: Option<String>) -> bool {
    text.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .is_some_and(|p| package_script(&p, "test").is_some())
}

/// Called when the root declares no test script. With multiple packages, running one
/// component's command (or only a recursive smoke test) cannot report the project suite.
fn nested_test_manifest<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    read: impl Fn(&str) -> Option<String>,
) -> std::result::Result<Option<&'a str>, crate::WorkspaceError> {
    let mut manifests = paths.into_iter().filter(|p| {
        p.ends_with("/package.json") && !p.split('/').any(|dir| dir == "vendor")
    }).peekable();
    let Some(first) = manifests.next() else { return Ok(None) };
    let has_test = |path| declares_node_test(read(path));
    if manifests.peek().is_none() {
        return Ok(has_test(first).then_some(first));
    }
    if has_test(first) || manifests.any(has_test) {
        return Err(crate::WorkspaceError::AmbiguousNodeTestScope);
    }
    Ok(None)
}

fn npm_test_args(manifest: &str) -> Vec<String> {
    match manifest.strip_suffix("/package.json") {
        Some(dir) => vec!["--prefix".into(), format!("./{dir}"), "test".into()],
        None => vec!["test".into()],
    }
}

/// The recipe for a project (see the module comment).
pub fn detect(project: &dyn Project) -> Value {
    let mut recipe = detected_commands(project);
    if let Some(dependencies) = recipe["dependencies"].as_array_mut() {
        for item in dependencies {
            *item = with_uncached(project, item.take());
        }
    }
    assess_all(&mut recipe, project);
    recipe
}

/// Resolve commands and their origins from project sources. Reading an older stored plan
/// need not probe installed Python modules or package caches for unrelated dependencies.
fn detected_commands(project: &dyn Project) -> Value {
    let paths = project.paths();
    let mut ecosystems: Vec<&str> = Vec::new();
    let mut dependencies: Vec<Value> = Vec::new();
    let mut explicit: Vec<Candidate> = Vec::new();
    let mut defaults: Vec<Candidate> = Vec::new();
    let read = |path: &str| project.read(path).unwrap_or_default();

    if let Some(script) = CHECK_SCRIPTS.iter().find(|p| has(&paths, p)) {
        explicit.push(Candidate {
            step: "test",
            line: format!("sh {script}"),
            source: (*script).into(),
        });
    }
    if has(&paths, "Cargo.toml") {
        ecosystems.push("rust");
        let manifest = read("Cargo.toml");
        let source = "Cargo.toml".to_string();
        defaults.push(Candidate {
            step: "build",
            line: "cargo build --offline".into(),
            source: source.clone(),
        });
        defaults.push(Candidate {
            step: "test",
            line: "cargo test --offline".into(),
            source: source.clone(),
        });
        if has(&paths, "src/main.rs") || has_dir(&paths, "src/bin") || manifest.contains("[[bin]]")
        {
            defaults.push(Candidate {
                step: "run",
                line: "cargo run --offline".into(),
                source,
            });
        }
        let names = toml_dependencies(&manifest);
        if !names.is_empty() {
            dependencies.push(json!({"ecosystem": "rust", "names": names}));
        }
    }
    let python_manifests: Vec<&str> = ["pyproject.toml", "requirements.txt", "setup.py"]
        .into_iter()
        .filter(|p| has(&paths, p))
        .collect();
    if !python_manifests.is_empty() {
        ecosystems.push("python");
        let mut names = BTreeSet::new();
        for manifest in &python_manifests {
            let text = read(manifest);
            match *manifest {
                "pyproject.toml" => names.extend(pyproject_dependencies(&text)),
                "requirements.txt" => names.extend(text.lines().filter_map(requirement_name)),
                _ => {}
            }
        }
        let source = python_manifests[0].to_string();
        let pytest = names.contains("pytest")
            || has(&paths, "conftest.py")
            || has(&paths, "pytest.ini")
            || read("pyproject.toml").contains("[tool.pytest");
        let tests_dir = paths.iter().any(|p| {
            p.starts_with("tests/") && file_name(p).starts_with("test") && p.ends_with(".py")
        });
        let root_tests = paths
            .iter()
            .any(|p| !p.contains('/') && p.starts_with("test") && p.ends_with(".py"));
        if pytest {
            defaults.push(Candidate {
                step: "test",
                line: "python3 -m pytest -q -p no:cacheprovider".into(),
                source: source.clone(),
            });
        } else if tests_dir {
            defaults.push(Candidate {
                step: "test",
                line: "python3 -m unittest discover -s tests".into(),
                source: source.clone(),
            });
        } else if root_tests {
            defaults.push(Candidate {
                step: "test",
                line: "python3 -m unittest discover".into(),
                source: source.clone(),
            });
        }
        if paths.iter().any(|p| p.ends_with(".py")) {
            defaults.push(Candidate {
                step: "build",
                line: "python3 -m compileall -q .".into(),
                source: source.clone(),
            });
        }
        if let Some(entry) = ["main.py", "app.py", "__main__.py"]
            .into_iter()
            .find(|p| has(&paths, p))
        {
            defaults.push(Candidate {
                step: "run",
                line: format!("python3 {entry}"),
                source,
            });
        }
        if !names.is_empty() {
            dependencies.push(
                json!({"ecosystem": "python", "names": names.into_iter().collect::<Vec<_>>()}),
            );
        }
    }
    if has(&paths, "package.json") {
        ecosystems.push("node");
        let package: Value = serde_json::from_str(&read("package.json")).unwrap_or(Value::Null);
        let script = |name| package_script(&package, name);
        let source = "package.json".to_string();
        if script("build").is_some() {
            explicit.push(Candidate {
                step: "build",
                line: "npm run build".into(),
                source: source.clone(),
            });
        }
        if script("test").is_some() {
            explicit.push(Candidate {
                step: "test",
                line: "npm test".into(),
                source: source.clone(),
            });
        }
        if script("start").is_some() {
            explicit.push(Candidate {
                step: "run",
                line: "npm start".into(),
                source: source.clone(),
            });
        } else if let Some(main) = package["main"]
            .as_str()
            .filter(|m| has(&paths, m))
            .map(str::to_string)
            .or_else(|| has(&paths, "index.js").then(|| "index.js".into()))
        {
            defaults.push(Candidate {
                step: "run",
                line: format!("node {main}"),
                source: source.clone(),
            });
        }
        let mut names = BTreeSet::new();
        for key in ["dependencies", "devDependencies"] {
            if let Some(map) = package[key].as_object() {
                names.extend(map.keys().cloned());
            }
        }
        if !names.is_empty() {
            dependencies
                .push(json!({"ecosystem": "node", "names": names.into_iter().collect::<Vec<_>>()}));
        }
    }
    if has(&paths, "go.mod") {
        ecosystems.push("go");
        let source = "go.mod".to_string();
        defaults.push(Candidate {
            step: "build",
            line: "go build ./...".into(),
            source: source.clone(),
        });
        if paths.iter().any(|p| p.ends_with("_test.go")) {
            defaults.push(Candidate {
                step: "test",
                line: "go test ./...".into(),
                source: source.clone(),
            });
        }
        let main = paths
            .iter()
            .filter(|p| !p.contains('/') && p.ends_with(".go"))
            .any(|p| read(p).lines().any(|l| l.trim() == "package main"));
        if main {
            defaults.push(Candidate {
                step: "run",
                line: "go run .".into(),
                source,
            });
        }
    }
    if has(&paths, "Package.swift") {
        ecosystems.push("swift");
        let manifest = read("Package.swift");
        let source = "Package.swift".to_string();
        let flags = "--scratch-path build/swift --disable-sandbox";
        defaults.push(Candidate {
            step: "build",
            line: format!("swift build {flags}"),
            source: source.clone(),
        });
        if has_dir(&paths, "Tests") {
            defaults.push(Candidate {
                step: "test",
                line: format!("swift test {flags}"),
                source: source.clone(),
            });
        }
        if manifest.contains(".executableTarget")
            || paths
                .iter()
                .any(|p| p.starts_with("Sources/") && p.ends_with("/main.swift"))
        {
            defaults.push(Candidate {
                step: "run",
                line: format!("swift run {flags}"),
                source,
            });
        }
    }
    if has(&paths, "CMakeLists.txt") {
        ecosystems.push("cmake");
        let manifest = read("CMakeLists.txt");
        let source = "CMakeLists.txt".to_string();
        let build = "cmake -S . -B build/cmake && cmake --build build/cmake";
        defaults.push(Candidate {
            step: "build",
            line: build.into(),
            source: source.clone(),
        });
        if manifest.contains("enable_testing") || manifest.contains("add_test") {
            defaults.push(Candidate {
                step: "test",
                line: format!("{build} && ctest --test-dir build/cmake --output-on-failure"),
                source,
            });
        }
    }
    let instructions: Vec<String> = DOCS
        .iter()
        .filter_map(|d| {
            paths
                .iter()
                .find(|p| !p.contains('/') && p.eq_ignore_ascii_case(d))
                .cloned()
        })
        .collect::<Vec<_>>();
    let mut instructions_unique: Vec<String> = Vec::new();
    for name in instructions {
        if !instructions_unique.contains(&name) {
            instructions_unique.push(name);
        }
    }
    let mut documented_candidates = Vec::new();
    let mut documented: Vec<String> = Vec::new();
    for doc in &instructions_unique {
        for (step, line) in documented_commands(&read(doc)) {
            if !documented.contains(&line) {
                documented.push(line.clone());
                documented_candidates.push(Candidate {
                    step,
                    line,
                    source: doc.clone(),
                });
            }
        }
    }

    if let Some(makefile) = ["Makefile", "makefile", "GNUmakefile"]
        .into_iter()
        .find(|p| has(&paths, p))
    {
        ecosystems.push("make");
        let targets = make_targets(&read(makefile));
        let source = makefile.to_string();
        if targets.iter().any(|t| t == "build") {
            explicit.push(Candidate {
                step: "build",
                line: "make build".into(),
                source: source.clone(),
            });
        } else if !targets.is_empty() {
            explicit.push(Candidate {
                step: "build",
                line: "make".into(),
                source: source.clone(),
            });
        }
        // A named test/check target keeps its usual precedence. Also admit a
        // documented test invocation when its single target exists in this Makefile.
        for target in ["test", "check"].into_iter().chain(
            documented_candidates.iter()
                .filter(|c| c.step == "test")
                .filter_map(|c| c.line.strip_prefix("make "))
                .filter(|t| !matches!(*t, "test" | "check"))
        ).filter(|t| targets.iter().any(|x| x == t)) {
            explicit.push(Candidate {
                step: "test",
                line: format!("make {target}"),
                source: source.clone(),
            });
        }
        if targets.iter().any(|t| t == "run") {
            explicit.push(Candidate {
                step: "run",
                line: "make run".into(),
                source,
            });
        }
    }

    // A command already declared by the project and also named in its instructions wins
    // over a competing package script. A dedicated project check script still comes first.
    explicit.sort_by_key(|candidate| {
        if CHECK_SCRIPTS.contains(&candidate.source.as_str()) { 0 }
        else if candidate.step == "test" && documented.contains(&candidate.line) { 1 }
        else { 2 }
    });

    // A component check is a fallback for projects without a project-wide test command.
    if !explicit.iter().any(|c| c.step == "test" && c.source == "package.json") {
        if let Ok(Some(manifest)) = nested_test_manifest(paths.iter().map(String::as_str), |p| project.read(p)) {
            let line = format!("npm {}", pycompat::shlex::join(&npm_test_args(manifest)));
            if valid_line(&line) {
                if !ecosystems.contains(&"node") { ecosystems.push("node"); }
                defaults.push(Candidate { step: "test", line, source: manifest.to_owned() });
            }
        }
    }

    let mut commands = Map::new();
    for candidate in explicit
        .into_iter()
        .chain(documented_candidates)
        .chain(defaults)
    {
        if commands.contains_key(candidate.step) {
            continue;
        }
        commands.insert(
            candidate.step.into(),
            json!({"line": candidate.line, "source": candidate.source}),
        );
    }
    json!({
        "format": 1,
        "ecosystems": ecosystems,
        "commands": Value::Object(commands),
        "missing": [],
        "dependencies": dependencies,
        "documented": documented,
        "instructions": instructions_unique,
        "edited": false,
    })
}

/// The tools a command line needs: the words in command position that are not shell built-ins
/// or paths, folded by [`ALIASES`]; `python3 -m pytest` needs the pytest module.
pub fn tools_of(line: &str) -> Vec<String> {
    // A generated component command has exactly one tool. Its quoted directory can
    // contain shell punctuation, which is ordinary filename data in this argv.
    if line.starts_with("npm --prefix ") {
        if let Ok(args) = pycompat::shlex::split(line, false) {
            if matches!(args.as_slice(), [_, _, _, action] if action == "test") && pycompat::shlex::join(&args) == line {
                return vec!["npm".into()];
            }
        }
    }
    let mut tools: Vec<String> = Vec::new();
    for segment in line.split(|c| c == ';' || c == '|' || c == '&') {
        let words: Vec<&str> = segment
            .split_whitespace()
            .skip_while(|w| w.contains('=') && !w.starts_with('-'))
            .collect();
        let Some(first) = words.first() else { continue };
        if first.contains('/') || BUILTINS.contains(first) {
            continue;
        }
        let name = ALIASES
            .iter()
            .find(|(from, _)| from == first)
            .map(|(_, to)| *to)
            .unwrap_or(first)
            .to_string();
        if !tools.contains(&name) {
            tools.push(name.clone());
        }
        if name == "python3"
            && words.windows(2).any(|w| w == ["-m", "pytest"])
            && !tools.iter().any(|t| t == "pytest")
        {
            tools.push("pytest".into());
        }
    }
    tools
}

fn available(tool: &str, project: &dyn Project) -> bool {
    match tool {
        "pytest" => project.python_module("pytest"),
        _ => project.program(tool).is_some(),
    }
}

/// Fill `tool`/`available` of every command and rebuild `missing`, asking the Mac again.
fn assess_all(recipe: &mut Value, project: &dyn Project) {
    let mut missing: Vec<(String, Vec<&str>)> = Vec::new();
    for step in STEPS {
        let Some(command) = recipe["commands"].get_mut(step) else {
            continue;
        };
        let line = command["line"].as_str().unwrap_or("").to_string();
        let tools = tools_of(&line);
        let absent: Vec<String> = tools
            .iter()
            .filter(|t| !available(t, project))
            .cloned()
            .collect();
        command["tool"] = json!(tools.first().cloned().unwrap_or_else(|| "sh".into()));
        command["available"] = json!(absent.is_empty());
        for tool in absent {
            match missing.iter_mut().find(|(t, _)| *t == tool) {
                Some((_, steps)) => steps.push(step),
                None => missing.push((tool, vec![step])),
            }
        }
    }
    recipe["missing"] = Value::Array(
        missing
            .into_iter()
            .map(|(tool, steps)| json!({"tool": tool, "steps": steps}))
            .collect(),
    );
}

fn valid_line(line: &str) -> bool {
    line.chars().count() <= MAX_LINE && !line.chars().any(|c| c == '\n' || c == '\r' || c == '\0')
}

/// The person's changes: `{step: line}`, an empty line removes the step. Tools are checked again.
pub fn edit(recipe: &Value, changes: &Value, project: &dyn Project) -> Result<Value, &'static str> {
    let changes = changes.as_object().ok_or("invalid_recipe_edit")?;
    let mut out = parse(&recipe.to_string())?;
    for (step, line) in changes {
        let step = STEPS
            .iter()
            .find(|s| *s == step)
            .ok_or("invalid_recipe_step")?;
        let line = line.as_str().ok_or("invalid_recipe_line")?;
        if !valid_line(line) {
            return Err("invalid_recipe_line");
        }
        let commands = out["commands"].as_object_mut().ok_or("invalid_recipe")?;
        let line = line.trim();
        if line.is_empty() {
            commands.remove(*step);
        } else {
            commands.insert((*step).into(), json!({"line": line, "source": PERSON}));
        }
    }
    out["edited"] = json!(true);
    assess_all(&mut out, project);
    Ok(out)
}

/// A stored recipe, checked: the person may have edited the file by hand.
pub fn parse(text: &str) -> Result<Value, &'static str> {
    let value: Value = serde_json::from_str(text).map_err(|_| "invalid_recipe")?;
    if value["format"] != json!(1) {
        return Err("invalid_recipe");
    }
    let commands = value["commands"].as_object().ok_or("invalid_recipe")?;
    for (step, command) in commands {
        let line = command["line"].as_str().ok_or("invalid_recipe")?;
        if !STEPS.contains(&step.as_str()) || !valid_line(line) {
            return Err("invalid_recipe");
        }
    }
    for key in [
        "ecosystems",
        "missing",
        "dependencies",
        "documented",
        "instructions",
    ] {
        if !(value[key].is_null() || value[key].is_array()) {
            return Err("invalid_recipe");
        }
    }
    Ok(value)
}

fn step_label(step: &str) -> &'static str {
    match step {
        "build" => "Build",
        "test" => "Test",
        _ => earendel_i18n::tr("Avvio"),
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The readable `RECIPE.md` (Italian: the person reads it).
const MAX_UNCACHED: usize = 20;

/// Adds `uncached`: the declared names the host knows are not available offline.
fn with_uncached(project: &dyn Project, mut item: Value) -> Value {
    let ecosystem = item["ecosystem"].as_str().unwrap_or("").to_string();
    // Names come from the project's files and reach the prompt: plain package names only, a few.
    let plain = |name: &String| {
        (1..=64).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let uncached: Vec<String> = strings(&item["names"])
        .into_iter()
        .filter(plain)
        .filter(|name| project.package(&ecosystem, name) == Some(false))
        .take(MAX_UNCACHED)
        .collect();
    if !uncached.is_empty() {
        item["uncached"] = json!(uncached);
    }
    item
}

pub fn render(recipe: &Value) -> String {
    let mut out = String::from(earendel_i18n::tr("# Ricetta del progetto\n\n"));
    out.push_str(if recipe["edited"] == json!(true) {
        earendel_i18n::tr("Comandi modificati dalla persona. Earendel li usa per costruire e controllare il progetto.\n")
    } else {
        earendel_i18n::tr("Earendel ha ricavato questi comandi dai file del progetto, senza modello, e li usa per costruirlo e controllarlo. Puoi modificarli da Progetti → Ricetta.\n")
    });
    let commands = recipe["commands"].as_object().cloned().unwrap_or_default();
    if commands.is_empty() {
        out.push_str(earendel_i18n::tr("\nNessun comando di build, test o avvio riconosciuto.\n"));
    } else {
        out.push('\n');
        for step in STEPS {
            if let Some(command) = commands.get(step) {
                let mark = if command["available"] == json!(false) {
                    earendel_i18n::tr(" — non eseguibile qui")
                } else {
                    ""
                };
                out.push_str(&earendel_i18n::trf!(
                    "- **{}**: `{}` (da {}){}\n",
                    step_label(step),
                    command["line"].as_str().unwrap_or(""),
                    command["source"].as_str().unwrap_or("?"),
                    mark
                ));
            }
        }
    }
    let missing = recipe["missing"].as_array().cloned().unwrap_or_default();
    if !missing.is_empty() {
        out.push_str(earendel_i18n::tr("\n## Strumenti mancanti\n\n"));
        for item in missing {
            let steps: Vec<&str> = strings(&item["steps"])
                .iter()
                .map(|s| step_label(s))
                .collect();
            out.push_str(&earendel_i18n::trf!(
                "- `{}` non è installato su questo Mac e offline non si può installare: {} non verificabile.\n",
                item["tool"].as_str().unwrap_or("?"),
                steps.join(", ").to_lowercase()
            ));
        }
    }
    let dependencies = recipe["dependencies"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !dependencies.is_empty() {
        out.push_str(earendel_i18n::tr("\n## Dipendenze dichiarate\n\nOffline non si scaricano: devono essere già installate o nella cache locale.\n\n"));
        for item in dependencies {
            out.push_str(&format!(
                "- {}: {}\n",
                item["ecosystem"].as_str().unwrap_or("?"),
                strings(&item["names"]).join(", ")
            ));
            let uncached = strings(&item["uncached"]);
            if !uncached.is_empty() {
                out.push_str(&earendel_i18n::trf!(
                    "  Non sono nella cache locale, quindi build e test offline non possono riuscire: {}.\n",
                    uncached.join(", ")
                ));
            }
        }
    }
    let instructions = strings(&recipe["instructions"]);
    if !instructions.is_empty() {
        out.push_str(&earendel_i18n::trf!(
            "\n## Istruzioni del progetto\n\n{}\n",
            instructions.join(", ")
        ));
    }
    let documented = strings(&recipe["documented"]);
    if !documented.is_empty() {
        out.push_str(earendel_i18n::tr("\n## Comandi citati nella documentazione\n\n"));
        for line in documented {
            out.push_str(&format!("- `{line}`\n"));
        }
    }
    out
}

/// The short block the developer job's prompt gets (generic, a few lines).
pub fn prompt_block(recipe: &Value) -> String {
    let mut lines = Vec::new();
    for step in STEPS {
        if let Some(command) = recipe["commands"].get(step) {
            let line: String = command["line"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(160)
                .collect();
            lines.push(format!("{step}: {line}"));
        }
    }
    let missing: Vec<String> = recipe["missing"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["tool"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !missing.is_empty() {
        lines.push(format!(
            "not installed, cannot be installed offline: {}",
            missing.join(", ")
        ));
    }
    let uncached: Vec<String> = recipe["dependencies"]
        .as_array()
        .map(|a| a.iter().flat_map(|d| strings(&d["uncached"])).collect())
        .unwrap_or_default();
    if !uncached.is_empty() {
        lines.push(format!(
            "dependencies not in the local cache, offline build and test cannot succeed: {}",
            uncached.join(", ")
        ));
    }
    let instructions = strings(&recipe["instructions"]);
    if !instructions.is_empty() {
        lines.push(format!(
            "project instructions to read first: {}",
            instructions.join(", ")
        ));
    }
    // Command lines can come from the project's README: no tag of theirs may close this block.
    let lines: Vec<String> = lines
        .into_iter()
        .map(|l| l.replace(['<', '>'], ""))
        .collect();
    format!(
        "<project_recipe note=\"How this project builds and tests, from its own files. The host runs build and test as the mandatory checks; run_check with profile recipe and path build or test runs one.\">\n{}\n</project_recipe>",
        lines.join("\n")
    )
}

/// The script the sandbox runs for a recipe line, inside the fresh copy `build/recipe-src`: tools
/// that write next to the sources (Cargo.lock, object files, caches) write into the copy, shared
/// caches go to build/ (the only writable folder), and every tool stays offline.
pub fn script(line: &str) -> String {
    format!(
        "B=\"$(cd .. && pwd)\"; mkdir -p \"$B/go-tmp\"; export CARGO_TARGET_DIR=\"$B/cargo-target\" CARGO_NET_OFFLINE=true \
PYTHONPYCACHEPREFIX=\"$B/pycache\" GOPROXY=off GOTOOLCHAIN=local GOTMPDIR=\"$B/go-tmp\" npm_config_cache=\"$B/npm-cache\" \
npm_config_offline=true npm_config_update_notifier=false; {{ {line}\n}}"
    )
}

/// Where a recipe step runs: a copy of the sources the host writes before every run.
pub const COPY: &str = "build/recipe-src";

/// Programs that come with a recipe tool and must be on the run's PATH too.
pub fn companions(tool: &str) -> &'static [&'static str] {
    match tool {
        "cargo" => &["cargo", "rustc", "rustdoc", "cc"],
        "cmake" => &["cmake", "ctest", "cc", "c++", "ar", "ranlib", "make"],
        "make" => &["make", "cc", "c++", "ar", "ranlib"],
        "npm" => &["npm", "npx", "node"],
        "go" => &["go", "gofmt"],
        "swift" => &["swift", "swiftc"],
        "sh" => &["cargo", "rustc", "make", "npm", "node", "go"],
        _ => &[],
    }
}

fn toml_dependencies(text: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            for table in ["dependencies.", "dev-dependencies.", "build-dependencies."] {
                if let Some(name) = section.strip_prefix(table) {
                    names.insert(name.trim_matches('"').to_string());
                }
            }
            continue;
        }
        // `[dependencies]` and platform tables such as `[target.'cfg(unix)'.dev-dependencies]`.
        if ["dependencies", "dev-dependencies", "build-dependencies"]
            .iter()
            .any(|k| section == *k || section.ends_with(&format!(".{k}")))
        {
            if let Some((name, _)) = line.split_once('=') {
                let name = name.trim().trim_matches('"');
                if !name.is_empty() && !name.starts_with('#') {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names.into_iter().collect()
}

/// `requests>=2 ; python_version > "3"` → `requests`.
fn requirement_name(line: &str) -> Option<String> {
    let line = line.split('#').next()?.trim();
    if line.is_empty() || line.starts_with('-') {
        return None;
    }
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        .unwrap_or(line.len());
    let name = line[..end].to_ascii_lowercase().replace('_', "-");
    (!name.is_empty()).then_some(name)
}

/// The quoted names of `dependencies = [...]` and `[project.optional-dependencies]` lists.
fn pyproject_dependencies(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut section = String::new();
    let mut in_list = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && !in_list {
            section = line.to_string();
            continue;
        }
        let collects = section == "[project]" && line.starts_with("dependencies")
            || section == "[project.optional-dependencies]";
        if !in_list && collects && line.contains('[') {
            in_list = true;
        }
        if in_list {
            for quoted in line.split('"').skip(1).step_by(2) {
                names.extend(requirement_name(quoted));
            }
            if line.contains(']') && !line.ends_with('[') {
                in_list = false;
            }
        }
    }
    names
}

fn make_targets(text: &str) -> Vec<String> {
    let mut targets = Vec::new();
    for line in text.lines() {
        if line.starts_with(|c: char| c.is_whitespace())
            || line.starts_with('.')
            || line.starts_with('#')
        {
            continue;
        }
        let Some((head, rest)) = line.split_once(':') else {
            continue;
        };
        if rest.starts_with('=') || head.contains('=') || head.contains('$') || head.contains('%') {
            continue;
        }
        for target in head.split_whitespace() {
            if !targets.iter().any(|t| t == target) {
                targets.push(target.to_string());
            }
        }
    }
    targets
}

/// Build/test/run commands written in a README or agent file: lines inside fenced or indented
/// code, `$ ` prompts removed, starting with a known tool, never install or setup lines.
fn documented_commands(text: &str) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    let mut fenced = false;
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let indented = raw.starts_with("    ") || raw.starts_with('\t');
        if !fenced && !indented {
            continue;
        }
        let line = raw.trim().trim_start_matches("$ ").trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        let script = first.starts_with("./") && !first.contains("..");
        if !(DOC_TOOLS.contains(first) || script)
            || !valid_line(line)
            || words
                .iter()
                .skip(1)
                .take(2)
                .any(|w| INSTALL_WORDS.contains(w))
        {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let any = |keys: &[&str]| {
            keys.iter().any(|k| {
                lower
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| w == *k)
            })
        };
        let interpreter_on_file = ["python", "python3", "node"].contains(first)
            && words
                .get(1)
                .is_some_and(|w| w.ends_with(".py") || w.ends_with(".js"));
        let step = if any(&[
            "test", "tests", "check", "pytest", "unittest", "ctest", "spec",
        ]) {
            "test"
        } else if any(&["build", "compile"]) || (*first == "make" && words.len() == 1) {
            "build"
        } else if any(&["run", "start", "serve"]) || interpreter_on_file {
            "run"
        } else {
            continue;
        };
        found.push((step, line.to_string()));
    }
    found
}

// ---------------------------------------------------------------------------------------------
// The workspace side: detect on import, read, edit, run.

use crate::runs::{Argv, Input, Report};
use crate::sweep::py_realpath;
use crate::workspace::{executable_file, home, Result, Workspace, SHELL_COMMAND};
use std::collections::BTreeMap;
use std::time::Duration;

/// Where recipe tools are looked up (the Python the sandbox runs and the host's rustc, cargo and
/// node come from the workspace's own discovery).
fn program_dirs() -> Vec<String> {
    vec![
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/local/go/bin".into(),
        format!("{}/.cargo/bin", home()),
        "/usr/bin".into(),
        "/bin".into(),
    ]
}

/// The folders a recipe tool runs its own helpers from (go's compiler, rustup's toolchain, the
/// Command Line Tools behind /usr/bin shims). Never a folder that holds other software too.
pub fn exec_roots<'a>(programs: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    // HOME, ~/.cargo and ~/.rustup may be links (or CARGO_HOME/RUSTUP_HOME elsewhere): compare
    // resolved paths, or a linked ~/.cargo would pass as a folder outside the home.
    let home = home();
    let env_dir = |name: &str, default: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| format!("{home}/{default}"))
    };
    let mut closed: Vec<String> = vec![
        home.clone(),
        py_realpath(&home),
        py_realpath(&env_dir("CARGO_HOME", ".cargo")),
    ];
    closed.extend(
        [format!("{home}/.cargo"), format!("{home}/.rustup")]
            .iter()
            .map(|p| py_realpath(p)),
    );
    let rustup = env_dir("RUSTUP_HOME", ".rustup");
    let toolchains: Vec<String> = [
        format!("{rustup}/toolchains"),
        format!("{home}/.rustup/toolchains"),
    ]
    .iter()
    .map(|p| py_realpath(p) + "/")
    .collect();
    let mut roots = BTreeSet::new();
    for path in programs {
        let real = py_realpath(path);
        if real.starts_with("/usr/bin/") || real.starts_with("/bin/") {
            roots.insert("/Library/Developer/CommandLineTools".to_string());
            continue;
        }
        let parts: Vec<&str> = real.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() < 5 {
            continue;
        }
        let root = format!("/{}", parts[..parts.len() - 2].join("/"));
        // Under the home folder only a rustup toolchain: ~/.cargo holds credentials and config.
        let toolchain = toolchains.iter().any(|base| {
            root.strip_prefix(base.as_str())
                .is_some_and(|name| !name.is_empty() && !name.contains('/'))
        });
        let in_closed = closed
            .iter()
            .any(|c| root == *c || root.starts_with(&format!("{c}/")));
        if (!in_closed || toolchain)
            && ![
                "/opt/homebrew",
                "/opt/homebrew/lib",
                "/usr/local",
                "/usr/local/lib",
                "/usr",
                "/opt",
            ]
            .contains(&root.as_str())
        {
            roots.insert(root);
        }
    }
    roots.into_iter().collect()
}

/// A workspace as [`Project`]: its sources and this Mac's programs.
struct Sources<'a>(&'a Workspace);

impl Project for Sources<'_> {
    fn paths(&self) -> Vec<String> {
        self.0
            .list_files()
            .map(|rows| rows.into_iter().map(|r| r.path).collect())
            .unwrap_or_default()
    }
    fn read(&self, path: &str) -> Option<String> {
        self.0.read_file(path).ok()
    }
    fn program(&self, name: &str) -> Option<String> {
        self.0.recipe_program(name)
    }
    fn python_module(&self, name: &str) -> bool {
        let python = self.0.tools.python.clone();
        let code = "import importlib.util,sys; sys.exit(0 if importlib.util.find_spec(sys.argv[1]) else 1)";
        crate::host::run(
            &[&python, "-I", "-c", code, name],
            Some(&[("PATH", "/usr/bin:/bin")]),
            Duration::from_secs(10),
        )
        .is_ok_and(|out| out.code == 0)
    }
    fn package(&self, ecosystem: &str, name: &str) -> Option<bool> {
        match ecosystem {
            "rust" => {
                // Path, git, renamed or workspace dependencies are not crates.io downloads: no claim.
                let special = |line: &str| {
                    ["path", "git", "package", "workspace"].iter().any(|k| {
                        line.contains(&format!("{k} =")) || line.contains(&format!("{k}="))
                    })
                };
                let manifests = self
                    .paths()
                    .into_iter()
                    .filter(|p| p == "Cargo.toml" || p.ends_with("/Cargo.toml"));
                for manifest in manifests {
                    let text = self.read(&manifest).unwrap_or_default();
                    if text.contains(&format!(".{name}]"))
                        || text.lines().any(|l| {
                            l.trim_start().starts_with(&format!("{name} ")) && special(l)
                                || l.trim() == format!("name = \"{name}\"")
                        })
                    {
                        return None;
                    }
                }
                Some(cargo_cached(name))
            }
            "python" => {
                let code = "import importlib.metadata as m,sys\ntry: m.distribution(sys.argv[1])\nexcept Exception: sys.exit(1)";
                let out = crate::host::run(
                    &[&self.0.tools.python, "-I", "-c", code, name],
                    Some(&[("PATH", "/usr/bin:/bin")]),
                    Duration::from_secs(10),
                )
                .ok()?;
                Some(out.code == 0)
            }
            _ => None,
        }
    }
}

/// Whether cargo's local registry cache holds any version of this crate (`<name>-<version>.crate`).
fn cargo_cached(name: &str) -> bool {
    let cargo_home = std::env::var("CARGO_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("{}/.cargo", home()));
    let Ok(registries) = std::fs::read_dir(format!("{cargo_home}/registry/cache")) else {
        return false;
    };
    let prefix = format!("{name}-");
    registries.flatten().any(|registry| {
        std::fs::read_dir(registry.path()).is_ok_and(|files| {
            files.flatten().any(|f| {
                let file = f.file_name().to_string_lossy().into_owned();
                file.strip_prefix(&prefix).is_some_and(|rest| {
                    rest.starts_with(|c: char| c.is_ascii_digit()) && rest.ends_with(".crate")
                })
            })
        })
    })
}

impl Workspace {
    /// npm runs all three hooks in the package directory. The profile and
    /// the inferred recipe must examine the same commands before starting npm.
    fn npm_test_outside_project(&self, path: &str) -> Result<bool> {
        let manifest: Value = serde_json::from_str(&self.read_file(path)?).unwrap_or_default();
        let depth = path.matches('/').count();
        Ok(["pretest", "test", "posttest"].iter().any(|name| {
            manifest["scripts"][*name].as_str().is_some_and(|script|
                crate::command_risk::outside_project_at(script, self.root(), depth))
        }))
    }

    /// Keep discovery independent of whether running this script is allowed.
    fn default_npm_test_manifest(&self) -> Result<Option<String>> {
        let read = |p: &str| self.read_file(p).ok();
        if declares_node_test(read("package.json")) {
            return Ok(Some("package.json".into()));
        }
        let rows = self.sources()?;
        Ok(nested_test_manifest(rows.iter().map(|r| r.path.as_str()), read)?.map(str::to_owned))
    }

    /// npm's argv is shared with the recipe writer; --prefix makes npm run the script
    /// in that package, including scripts using relative imports and local binaries.
    pub(crate) fn default_npm_test_args(&self) -> Result<Option<Vec<String>>> {
        let Some(path) = self.default_npm_test_manifest()? else { return Ok(None) };
        if self.npm_test_outside_project(&path)? {
            return Err(crate::WorkspaceError::CommandPathOutsideProject.into());
        }
        Ok(Some(npm_test_args(&path)))
    }

    /// The installed program a recipe line names, or None.
    pub fn recipe_program(&self, name: &str) -> Option<String> {
        match name {
            "python3" | "python" => Some(self.tools.python.clone()).filter(|p| !p.is_empty()),
            "rustc" | "cargo" | "node" => self.tool_path(name),
            // Never the rustup proxy in ~/.cargo/bin: the binary next to the selected rustc.
            "rustdoc" => self
                .tool_path("rustc")
                .map(|rustc| {
                    format!(
                        "{}/rustdoc",
                        rustc.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
                    )
                })
                .filter(|p| executable_file(p)),
            "sh" => Some(SHELL_COMMAND[0].to_owned()),
            // npm beside the job's own node (the toolchain pack's on a Mac without Node), as run_shell
            // and the terminals take it; else a search of the usual folders.
            "npm" | "npx" => self
                .tool_path("node")
                .and_then(|node| crate::offline::npm_scripts(&node).into_iter().find(|(n, _)| *n == name))
                .map(|(_, script)| script)
                .or_else(|| program_dirs().into_iter().map(|dir| format!("{dir}/{name}")).find(|p| executable_file(p))),
            _ if name.is_empty() || name.contains('/') => None,
            _ => program_dirs()
                .into_iter()
                .map(|dir| format!("{dir}/{name}"))
                .find(|p| executable_file(p) && !py_realpath(p).ends_with("/rustup")),
        }
    }

    /// Detect the recipe from the current sources and write both files (host-owned .earendel/).
    pub fn write_recipe(&mut self) -> Result<Value> {
        let recipe = detect(&Sources(self));
        self.store_recipe(&recipe)?;
        Ok(recipe)
    }

    fn store_recipe(&mut self, recipe: &Value) -> Result<()> {
        let text = serde_json::to_string_pretty(recipe).unwrap_or_default() + "\n";
        self.root.atomic(FILE, text.as_bytes(), true, 0o600)?;
        self.root
            .atomic(DOC, render(recipe).as_bytes(), true, 0o600)?;
        Ok(())
    }

    /// The stored recipe, None when there is none or it is not a valid recipe.
    pub fn read_recipe(&self) -> Result<Option<Value>> {
        match self.root.bytes(FILE, true, 64 * 1024) {
            Ok(payload) => {
                let Some(mut recipe) = String::from_utf8(payload).ok().and_then(|text| parse(&text).ok()) else { return Ok(None) };
                // Format 1 records the origin of each inferred step and any manual edit.
                // Keep personal commands and old records without this provenance verbatim.
                if recipe["edited"] == false {
                    let old = &recipe["commands"]["test"];
                    let docs = strings(&recipe["documented"]);
                    let competing = old["source"] == "package.json" && old["line"] == "npm test"
                        && !docs.is_empty() && !docs.iter().any(|line| line == "npm test");
                    let missing = old.is_null() && self.default_npm_test_manifest().ok().flatten().is_some_and(|path| path.contains('/'));
                    if competing || missing {
                        let current = detected_commands(&Sources(self));
                        let test = &current["commands"]["test"];
                        let documented = competing && test["line"].as_str().is_some_and(|line| docs.iter().any(|doc| doc == line));
                        let component = missing && test["source"].as_str().is_some_and(|p| p.ends_with("/package.json"));
                        if documented || component {
                            recipe["commands"]["test"] = test.clone();
                            if component { recipe["ecosystems"] = current["ecosystems"].clone(); }
                            assess_all(&mut recipe, &Sources(self));
                        }
                    }
                }
                Ok(Some(recipe))
            }
            Err(crate::fsops::FsError::Workspace(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The person's edit (`{step: line}`); `Err` carries the refusal reason.
    pub fn edit_recipe(
        &mut self,
        changes: &Value,
    ) -> Result<std::result::Result<Value, &'static str>> {
        let current = match self.read_recipe()? {
            Some(recipe) => recipe,
            None => detect(&Sources(self)),
        };
        let edited = match edit(&current, changes, &Sources(self)) {
            Ok(edited) => edited,
            Err(reason) => return Ok(Err(reason)),
        };
        self.store_recipe(&edited)?;
        Ok(Ok(edited))
    }

    /// Run one recipe step in run_shell's sandbox (no network, writes only build/), with the
    /// step's tools on the PATH. Tools are checked again first: a missing one is reported by name.
    pub fn run_recipe(
        &mut self,
        step: &str,
        cancel: Option<&crate::exec::Event>,
        timeout: f64,
    ) -> Result<Report> {
        let base = Report::base(true);
        let Some(recipe) = self.read_recipe()? else {
            return Ok(base.with_reason("recipe_missing"));
        };
        let Some(line) = recipe["commands"]
            .get(step)
            .and_then(|c| c["line"].as_str())
            .map(str::to_string)
        else {
            return Ok(base.with_reason("recipe_step_missing"));
        };
        // Keep the person's own recipe commands under the existing policy.
        if recipe["edited"] == false {
            let package = recipe["commands"][step]["source"].as_str()
                .filter(|p| step == "test" && file_name(p) == "package.json");
            if crate::command_risk::outside_project(&line, self.root())
                || package.map(|p| self.npm_test_outside_project(p)).transpose()?.unwrap_or(false)
            {
                return Ok(base.with_reason(crate::WorkspaceError::CommandPathOutsideProject.code()));
            }
        }
        let tools = tools_of(&line);
        let project = Sources(self);
        let absent: Vec<String> = tools
            .iter()
            .filter(|t| !available(t, &project))
            .cloned()
            .collect();
        if !absent.is_empty() {
            let names = absent
                .iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Report {
                stderr: earendel_i18n::trf!("{}: non installato su questo Mac; offline non si può installare. `{}` non è eseguibile.", names, line),
                ..base.with_reason("recipe_tool_missing")
            });
        }
        let mut extra = BTreeMap::new();
        for tool in &tools {
            for name in std::iter::once(tool.as_str()).chain(companions(tool).iter().copied()) {
                if name == "python3" || name == "sh" {
                    continue;
                }
                if let Some(path) = self.recipe_program(name) {
                    extra.insert(name.to_string(), path);
                }
            }
        }
        self.copy_sources()?;
        let mut argv: Vec<String> = SHELL_COMMAND.iter().map(|s| (*s).to_owned()).collect();
        argv.push(script(&line));
        self.run_command_as(
            &Argv::Strings(argv),
            cancel,
            timeout,
            COPY,
            Some(crate::MAX_ARCHIVE_BYTES as i128),
            &Input::None,
            true,
            &extra,
        )
    }

    /// Replace [`COPY`] with the current sources, through the no-follow writers (a run may have
    /// left links in build/).
    fn copy_sources(&mut self) -> Result<()> {
        self.remove_output(COPY)?;
        for row in self.list_files()? {
            let payload = self.source_bytes(&row.path)?;
            self.root.atomic(
                &format!("{COPY}/{}", row.path),
                &payload,
                true,
                if row.executable { 0o700 } else { 0o600 },
            )?;
        }
        self.root.mkdir(COPY)?;
        Ok(())
    }
}
