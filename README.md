<p align="center">
  <img src="assets/readme/hero.svg" alt="Earendel. An agent harness for your Mac. The models run here." width="100%">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide/en.md">English guide</a> ·
  <a href="docs/guide/italiano.md">Guida italiana</a> ·
  <a href="docs/releases/0.8.0-rc.1.md">0.8.0 RC1</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="docs/LEARNINGS.md">What we learned</a>
</p>

Earendel is a local agent harness for your Mac. Its assistant, **Arc**, runs open-weight models on the Mac
itself: it answers in the chat, reads your documents, and builds or changes programs in your
projects. For offline work, download your models and dependencies first, then choose a local model and turn off web search.

## Release status

[Download Earendel 0.8.0 RC1](https://github.com/formray/earendel/releases/tag/v0.8.0-rc.1) for Apple Silicon. Compare local models, choose a Hugging Face download and edit a project across multiple turns. Optional cloud settings show recent usage and cost estimates. [Changes and known issues](docs/releases/0.8.0-rc.1.md)

The 0.3.1 alpha was tried on one 64 GB MacBook Pro M2 Max. A previous candidate returned an existing file through Download, delivered playable video and audio, and answered with each selected local model. A generated HTML guide opened and worked but missed explicit content requirements. Earlier builds were used for the broader 29-case acceptance run and the clean first-start measurements. [Trial results and known limits](docs/releases/0.3.1-alpha.md)

## How a job goes

<p align="center">
  <img src="assets/readme/job.svg" alt="A person asks Arc for a small tool. Arc plans, writes, runs the tests and the tool, and delivers what ran and what came out. The person asks for a change and Arc makes it." width="100%">
</p>

You ask in plain words. Arc makes a project, writes the files, builds and runs them, and delivers
with the facts: which commands ran and what came out of them. Arc does not grade its own work.
You look at the result, and if something is off you say so in the same chat and Arc changes it.

## What is inside

| | |
|---|---|
| **Arc** | Choose a local model in Settings › Models. The engine runs Q8_0 weights using llama.cpp. |
| **Projects** | A project folder holds the files and action journal. Follow-up jobs can change the same project. The side panel shows the changes, the project's files in an editor where you can edit and save them, the terminal and the jobs at work. |
| **Documents** | Attach a PDF, spreadsheet or Word file and ask about its contents. |
| **Voice** | Dictation, reading aloud and spoken conversation run on the Mac. Not tried in the alpha trials. |
| **Web search** | Arc can query web providers when the Mac has network access. |
| **Offline libraries** | A local copy of selected Python, Node and Rust packages, for jobs without a network. It downloads only when you turn on Protected or Ask in Settings › Security (about 0.25 GB to download, 1.2 GB on disk). |
| **Terminal** | The job's terminal is your Mac's own: Open is the default, and jobs run with your account's shell environment, tools, network and file permissions, installing with `npm install`, `pip install` or `cargo add`. Settings › Security offers Protected and Ask, which fence the terminal. |
| **Cloud models** | Optional providers have separate authorization and budget settings. |

## Quick start

You need a Mac with Apple Silicon and macOS 14 or later. The alpha was tried on macOS 27.

1. Download `Earendel-0.8.0-rc.1.zip` and `Earendel-0.8.0-rc.1.zip.sha256` from the [GitHub prerelease](https://github.com/formray/earendel/releases/tag/v0.8.0-rc.1). In the download folder, run `shasum -a 256 -c Earendel-0.8.0-rc.1.zip.sha256` and check for `OK` before extracting.
2. Unzip the archive, copy `Earendel.app` to Applications and open it.
3. Setup downloads models for your Mac. Allow about 72 GB of disk on a 64 GB Mac. Voice weights download separately when needed.
4. Ask a question or attach a file. Try a project in a disposable folder first. Open terminal access and web search are enabled by default. Review Security and Capabilities before granting access to other windows.

The default models are Gemma 4 E4B (Light), Inkling 2 Mini (Medium) and Qwen4 35B-A3B (Heavy), all Q8_0. The engine estimates how much context fits at load time. These are plans for typical memory budgets. The test machine was a 64 GB M2 Max.

| Unified memory | Planned working model |
|---|---|
| 16 GB | Gemma 4 E4B |
| 24–36 GB | Gemma 4 12B |
| 48 GB | Inkling 2 Mini |
| 64 GB and up | Qwen4 35B-A3B |

Settings › Models shows alternatives and context estimates for your Mac. [Model catalog](host/crates/engine/src/catalog.rs)

The chat and engine are bundled. A job uses the tools available to the Mac's terminal. When a job needs Node.js, Rust or Apple's command-line tools and they are missing, Arc asks in the chat whether to download them; this was not tried on a clean Mac. Offline projects need their dependencies to be present locally. A job can take minutes and report completion with an incorrect file. Open and use the result before relying on it. [Known limits](docs/releases/0.8.0-rc.1.md#before-testing)

## Developing Earendel

```text
   shell/       the Tauri macOS shell
   chat-ui/     Earendel’s React chat
   packaging/   macOS resources and the Swift build stage
   host/        the Rust workspace: earendel-host, earendel-engine, earendel-setup
   bench/       Arc Bench: tasks with hidden verifiers, and their results
   docs/        architecture, the guide, release notes, what we learned
   scripts/     build, notarize, check
```

- People and AI sessions start with [AGENTS.md](AGENTS.md), the operating manual, then
  [ROADMAP.md](ROADMAP.md). An AI session can begin from
  [docs/prompts/continue.md](docs/prompts/continue.md).
- How it works: [docs/architecture.md](docs/architecture.md). How progress is measured:
  [bench/](bench/).
- Build the web chat in `chat-ui/` with `npm ci` and `npm run build`. From the project root, run
  `EARENDEL_VOICE_WEIGHTS=download EARENDEL_CHAT_UI_DIST="$PWD/chat-ui/dist" bash shell/build-app.sh`.
  See [AGENTS.md](AGENTS.md) for signing and notarization.
  Checks: `scripts/check.sh` (Rust, Python 3.11 or later, Node 22 or later).
- Most of this code was written by AI sessions under one person's direction. The manual, the
  prompts and the session log are in the repository because that is how the work is done.

To contribute, see [CONTRIBUTING.md](CONTRIBUTING.md). To report a security problem, see
[SECURITY.md](SECURITY.md).

## License

Earendel is free software under the [GNU Affero General Public License, version 3](LICENSE).
Third-party components keep their own licenses: the app carries them in its `licenses` folder and
next to each bundled component, and [docs/third-party/](docs/third-party/) lists the Rust crates
added for documents and tables. Alongside its own chat, Earendel bundles
[Open WebUI](https://github.com/open-webui/open-webui), under the Open WebUI License. The models
Arc downloads are open-weight models under their authors' licenses.

<p align="center">
  <sub>Made by <a href="https://formray.io">Formray</a>. Technology, thoughtfully.</sub>
</p>
