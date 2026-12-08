<p align="center">
  <img src="assets/readme/hero.svg" alt="Earendel. An agent harness for your Mac. The models run here." width="100%">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide/en.md">English guide</a> ·
  <a href="docs/guide/italiano.md">Guida italiana</a> ·
  <a href="docs/releases/0.5.0.md">0.5.0 candidate</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="docs/LEARNINGS.md">What we learned</a>
</p>

Earendel is a local agent harness for your Mac. Its assistant, **Arc**, runs open-weight models on the Mac
itself: it answers in the chat, reads your documents, and builds or changes programs in your
projects. Local chat is meant to work offline after the model download; this alpha was not tried without a network.

## Release status

The Apple Silicon release candidate is [0.5.0-rc.1](https://github.com/formray/earendel/releases/tag/v0.5.0-rc.1), the speed release: the features of 0.4.0, faster. [Measured speed and known limits](docs/releases/0.5.0.md) · [0.4.0 qualification](docs/releases/0.4.0.md)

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

1. Download `Earendel-0.5.0-rc.1.zip` and `Earendel-0.5.0-rc.1.zip.sha256` from the [GitHub prerelease](https://github.com/formray/earendel/releases/tag/v0.5.0-rc.1). In the download folder, run `shasum -a 256 -c Earendel-0.5.0-rc.1.zip.sha256` and check for `OK` before extracting.
2. Unzip the archive, copy `Earendel.app` to Applications and open it.
3. On a fresh installation, setup checks the Mac's memory and starts the bundled services. The engine downloads Arc Light first (about 8.1 GB); the chat is ready when it is in, and Arc Light answers until the working model arrives. Then come the working model and the document and image models. On the 64 GB test Mac that was 44.6 GB in about 16 minutes, so allow about 48 GB of free disk with the app. Other model levels download when you choose them; voice downloads only when you choose it, and the package copy only at a fenced terminal level.
4. When the chat is ready, send a question or attach a file. Ask Arc to build a program to start a project.

The default catalog assigns Gemma 4 E4B to Light, Qwen3.8 27B to Medium and Inkling 2 Mini to Heavy. The automatic plan chooses these working models by Mac memory. All use Q8_0 weights.

| Memory | Arc works on (Q8) | Beside it |
|---|---|---|
| 16 to 24 GB | Gemma 4 E4B (Light) | nothing |
| 32 GB | Gemma 4 12B | nothing |
| 36 and 48 GB | Gemma 4 12B | Gemma 4 E4B |
| 64 GB | Inkling 2 Mini (Heavy) | nothing: one model at a time |
| 96 GB and more | Inkling 2 Mini (Heavy) | Gemma 4 E4B |

Light serves a 32K context window. On the 64 GB test Mac, Inkling 2 Mini loaded alone with a 256K window and handled chat and jobs. The other memory sizes in the table are engine plans. A physical run on each size is still open. Settings › Models lists alternatives. [Model catalog](host/crates/engine/src/catalog.rs)

The chat and engine are bundled. A job uses the tools available to the Mac's terminal. When a job needs Node.js, Rust or Apple's command-line tools and they are missing, Arc asks in the chat whether to download them; this was not tried on a clean Mac. Offline projects need their dependencies to be present locally. A job can take minutes and report completion with an incorrect file. Open and use the result before relying on it. [Known limits](docs/releases/0.4.0.md#known-issues)

## Developing Earendel

```text
   packaging/   the macOS app (Swift) and the chat page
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
- Build: `bash scripts/build-mac-app.sh`, then `bash scripts/notarize-mac-app.sh <dist-dir>`.
  Checks: `scripts/check.sh` (Rust, Python 3.11 or later, Node 22 or later).
- Most of this code was written by AI sessions under one person's direction. The manual, the
  prompts and the session log are in the repository because that is how the work is done.

To contribute, see [CONTRIBUTING.md](CONTRIBUTING.md). To report a security problem, see
[SECURITY.md](SECURITY.md).

## License

Earendel is free software under the [GNU Affero General Public License, version 3](LICENSE).
Third-party components keep their own licenses: the app carries them in its `licenses` folder and
next to each bundled component, and [docs/third-party/](docs/third-party/) lists the Rust crates
added for documents and tables. The chat inside the app is
[Open WebUI](https://github.com/open-webui/open-webui), under the Open WebUI License. The models
Arc downloads are open-weight models under their authors' licenses.

<p align="center">
  <sub>Made by <a href="https://formray.io">Formray</a>. Technology, thoughtfully.</sub>
</p>
