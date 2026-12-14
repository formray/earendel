# Architecture

Earendel is a local agent harness: the engine runs open-weight models, and the host gives them tools, a terminal and the person's projects. The native macOS window embeds Open WebUI in a WebKit view. A request from that view goes through the Rust host. It can forward ordinary chat traffic, handle a file action, or start a developer job. The engine runs models, while the host owns projects, job progress, tool calls and deliveries.

| Component | Responsibility | Implementation |
| --- | --- | --- |
| Native window | Chat, settings, workspace panels, setup and file dialogs | [EarendelWindow.swift](../packaging/EarendelWindow.swift) |
| Startup | Select the model engine, start local services, prepare models and configure the chat | [mac-setup.sh](../scripts/mac-setup.sh), [Rust setup](../host/crates/setup/src/) |
| Host | Serve the app on loopback port 47321 and dispatch requests | [Task loop](../host/crates/host/src/task_loop/) |
| Chat | Supervise the bundled Open WebUI service on loopback port 47322. Store conversations in SQLite and vectors in Chroma | [Chat and migration](chat.md) |
| Engine | Serve an Ollama-compatible API, manage model files and supervise llama.cpp. Start on port 11434 when available and record the selected port for callers | [Engine](../host/crates/engine/src/), [address resolution](../host/crates/address/src/) |
| Web search | Search through the configured providers and return results to the chat | [Host adapter](../host/crates/host/src/web_search.rs), [providers](../host/crates/web/src/) |

The embedded engine is the default. An installation can explicitly select its own Ollama service in `model-engine.json`. Docker is relevant only to importing conversations from older installations.

## Model selection and memory

| Role | Catalog default | Stable API name |
| --- | --- | --- |
| Light | Gemma 4 E4B | `qwen3.5:9b` |
| Medium | Inkling 2 Mini | `qwen3.8:27b` |
| Heavy | Qwen4 35B-A3B | `qwen3.6:35b-coding` |

The API name identifies the role and can survive a change of weights. The engine selects the highest-ranked working model that fits its memory budget. The automatic memory plan can keep a separate Light router alongside the working model. When only one fits, that model also handles routing. The catalog distinguishes a planning margin from the headroom used when actually loading the model. See the [catalog](../host/crates/engine/src/catalog.rs), [memory plan](../host/crates/engine/src/plan.rs) and [role overrides](../host/crates/engine/src/role_files.rs).

## Developer jobs

A project request enters the [job crate](../host/crates/job/src/). The tool loop lets the model inspect and edit project files, run commands and delegate parts of a build. The [job implementation](../host/crates/job/src/developer_job.rs) chooses checks for the actual project, including Cargo build and test for a Rust package. By default, commands run with the Mac account’s shell environment, tools and network. In Open, package installation and checks use ordinary project commands such as `npm install` and `npm test`. Settings › Security also offers Protected and Ask. [Terminal levels](../host/crates/sandbox/src/terminal.rs)

Several options are off by default. `EARENDEL_TOOLSET=small` (or `"toolset": "small"` in developer-settings.json) offers a smaller set of tools and keeps the rest on request. `EARENDEL_THINKING_BUDGET=<tokens>` (or `"thinking_budget": <tokens>`) caps the reasoning of every job and chat turn that thinks; llama-server's sampler closes the reasoning and the model answers in the same call. See [the thinking budget](../host/crates/engine/src/thinking_budget.rs). `EARENDEL_ENV_REPORT=1` (or `"env_report": true`, the Capabilities page's «Environment problem reports») offers `report_environment`, whose reports are listed among the delivery's facts; `EARENDEL_TURN_CLOCK=1` (or `"turn_clock": true`, «Show turn and time to the model») appends «turn N of 80 · elapsed Ss» to the newest tool result of every turn after the first. A variable that says on or off wins over the file. See [env_report.rs](../host/crates/job/src/env_report.rs).

The job can run on a slow model without a job-wide wall-clock limit. Individual commands and verification cases can still have their own limits. A finished job reports its files, checks and errors. A person decides whether the result meets the request. See [what a delivery establishes](acceptance-checks.md).

## Workspace, history and review

- The [native workspace](../packaging/WorkspaceViews.swift) and [agents panel](../packaging/AgentsPanel.swift) display host state. Session status and developer progress come from the [session service](../host/crates/host/src/developer_sessions.rs).
- Each project can keep an action journal under `.earendel/journal/`. Review and undo concern recorded changes to project files. A command in an open terminal can affect files or services beyond that project. [Journal implementation](../host/crates/job/src/journal.rs)
- [Session search](../host/crates/host/src/session_search.rs) indexes chat text and job journals in a separate SQLite FTS5 database. It reads the chat database and updates index entries when their sources change. [Lessons](../host/crates/host/src/lessons.rs) can supply relevant prior project experience to later jobs.
- The [capabilities service](../host/crates/host/src/capabilities.rs) distinguishes active, disabled and unavailable operations and can give the reason a prerequisite is missing.
- The engine's [cloud gate](../host/crates/engine/src/cloud/) handles enabled providers and spending policy. Cloud inference is restricted to authorized Earendel requests. A project's cloud consent and a chat's model selection are separate settings. [Project consent](../host/crates/host/src/cloud_projects.rs)

## Measurement

[Arc Bench](../bench/README.md) runs independent task verifiers. [Portable verification](portable-verification.md) exercises synthetic backend cases. [Runtime diagnostics](runtime-diagnostics.md) record observations. Each answers a different question about the system.

## Inside a project

The [journal](../host/crates/job/src/journal.rs) records a baseline, tool intents and results, command output, checks, file changes and an end record. Source snapshots and content hashes let the host reconstruct differences. A partially written final record can be detected when the journal is read. A tool call with a recorded intent and no result is evidence of interruption. Review concerns the changes for which the host has records and retained contents. The [journal tests](../host/crates/job/src/journal_tests.rs) exercise recording and recovery.

For a delegated build, Arc gives the builder a task, a file scope and a check. The builder works on its own project copy. The host runs the part's check there and checks for intervening changes before merging. A failed or conflicting part can leave non-conflicting work identified for Arc to finish. Independent parts can run concurrently within the available engine slots and memory. Builders are bounded by turns, available context and cancellation. A fixed wall-clock cutoff does not end them just because the model is slow. [Builder implementation](../host/crates/job/src/developer_builder.rs)

With learning enabled, the host can record the facts of a native chat job and later corrections or confirmations from the person. Related jobs can receive a short selection of earlier lessons. Memory settings expose saved lessons for inspection and removal. Relevance uses runtime, domain and similarity; optional embeddings require an additional model. Bench jobs without a chat ID stay outside this feedback path. [Lessons](../host/crates/host/src/lessons.rs)

## Local interfaces

| Interface | What it returns or accepts |
| --- | --- |
| [Session search](../host/crates/host/src/session_search.rs) | The sidebar can search indexed messages and job journals. The chat has an MCP endpoint with session search and a tool for proposing a memory entry. |
| [Project progress](../host/crates/host/src/developer_sessions.rs) | Sessions, live job progress and retained project information for the native workspace. |
| [Web search](../host/crates/host/src/web_search.rs) | The chat can submit a query and receive links, titles and snippets. A local web-page endpoint retrieves readable page content. Remote search providers need a network connection. |
| [Media](../host/crates/host/src/media_route.rs) | Uploaded media can be read through a host service. It restricts reads to the upload directory and dispatches by supported file type. |
| [External clients](external-clients.md) | MCP tools on stdio or loopback HTTP, and an ACP adapter that proposes staged project changes to an editor. |
