# Earendel — operating manual for any AI working on this project

Earendel is a local, offline-first agent harness for macOS. Its assistant, **Arc**, runs open-weight
models through the bundled llama.cpp server on the Mac. The engine exposes an Ollama-compatible API.
The project website is https://earendel.io. For public descriptions, distinguish memory plans from hardware actually tested. Its host (task module, developer job, tools, the
build and tests run at finish) is the Rust binary `earendel-host` built from `host/`. Earendel is Rust: since
2026-10-30 there is no Python rollback host, and since 2026-11-29 its frozen sources and their tests
are out of the repository (their tests of shipped behaviour were first ported to Rust). The only Python in the app is the
chat's (Open WebUI and the plug-in sources pinned into it); the repository also keeps build-time and
developer scripts. Every `.py` left in `scripts/` is listed with its reason in [docs/rust-migration/python-inventory.md](docs/rust-migration/python-inventory.md). Not in Rust,
so not available: the Docker backend (off by default before). Subagents (`delegate`, builder parts)
run in the Rust host. The switch runbook ([docs/releases/rust-switch-runbook.md](docs/releases/rust-switch-runbook.md))
is history. Since 2026-11-25 the host does not judge whether a delivery is right (no acceptance
contract, checker, model review or «verificato» label): it delivers the facts of what ran, and the
person decides and iterates in the chat (founder decision, ROADMAP «Founder decisions»).

The one-year goal (by 2027-10) is a companion that completes software, systems/kernel,
neural-network and hardware-interface tasks **offline**, with results verified by real builds, tests and simulators.

This manual exists so that every session — by Claude, Codex or any other AI — leaves
Earendel measurably better **without asking the founder to decide in between**. The
founder states direction and judges outputs; ROADMAP.md, docs/LEARNINGS.md and the Arc
Bench results decide everything in between.

## 1. Start of every session (in this order)

1. `git status`, `git branch --show-current`, `git log --oneline -5`. Trunk is `main`.
   Work on a short branch `ai/<task-id>-<slug>` from `main`; never on a branch another
   live session owns (check `git worktree list`).
2. Read [ROADMAP.md](ROADMAP.md), section **Now**.
3. Read [docs/LEARNINGS.md](docs/LEARNINGS.md) completely and the last three entries of
   [docs/PROGRESS.md](docs/PROGRESS.md). They hold what earlier sessions paid to learn.
4. Check for concurrent work: `ps -axo pid,etime,command | grep -E "bench/run|developer_evaluation|review_evaluation"`
   and `curl -s "http://127.0.0.1:$(cat "$HOME/Library/Application Support/Earendel/engine-port")/api/ps"`. Another session's inference run means: do
   non-inference work, or wait for it in the background — never run two model jobs at once,
   because timings and memory become meaningless.
5. Run `scripts/check.sh` (Python, Node and the Rust host). If it is red on `main`, making it
   green is your task. The Rust host is verified by its own tests, targeted tests and live use of
   the app; it is never compared with the removed Python host (founder decision 2026-10-30).

## 2. Choosing what to do (never idle)

- Take the first task in **Now** whose status is `todo` or `in_progress` and that is not
  `blocked` and not owned by a live session.
- If every task in the active milestone is done, compare the milestone's exit criteria
  with `bench/results.jsonl`. Met → mark the milestone done, activate the next one, and
  first refine its prompt in [docs/prompts/](docs/prompts/). Not met → add a task aimed at
  the largest cluster of failures in the latest bench run, and do it.
- `blocked` means only the founder can unblock it (see §5). Record the blocker in
  ROADMAP "Authorizations needed", then continue with the next task. A blocked task never
  ends a session.
- A task too large for one session: split it in ROADMAP, finish one part completely.

## 3. The improvement ratchet

Every session must end with at least one of these, committed:

- a capability added, with tests (product or harness);
- an Arc Bench task added with its hidden verifier, or a bench score improved;
- a failure root-caused: a LEARNINGS entry plus a regression test (and the fix when in scope).

Changes reach `main` only if `scripts/check.sh` is green and the affected bench subset does
not score lower than the last recorded run for the same model. If it regresses, fix or
revert before merging. This is what makes the system improve on its own instead of drifting.

## 4. Verification rules (non-negotiable)

- **Read the actual error before forming a hypothesis.** Bundled engine: `~/Library/Application Support/Earendel/engine.log`; for the llama.cpp subprocess use `engine/llama-server.log` in the same support folder; for standalone Ollama comparisons use `~/.ollama/logs/server.log`;
  developer jobs: their evidence/plan/invalid files. In October 2026 a whole month was lost
  because an engine crash was retried twelve times without anyone reading its message.
- **Verify in the real world.** A result counts only when the delivered artifact was used
  the way a person would use it, in a controlled real environment, and its behaviour matched
  a known truth: the app launched on the real screen showing a known pattern and displayed
  the right answer; the CLI processed real files; the driver talked to a simulated device
  over a real protocol; the network learned on held-out data. Levels are defined in
  [bench/README.md](bench/README.md#verification-levels); a PASS needs L3 whenever there is
  something to run. Tests written by the model under test (L1) are never proof on their own,
  and neither are model prose or review verdicts.
- **Test the whole path with unseen requests.** Bench cases enter the developer job directly;
  they never test how a chat message is interpreted. Before calling a release done, send at
  least five new, differently worded requests through the native app's chat, as a person would,
  and check each one reaches the right path and shows progress. A request already used to tune
  any rule does not count as unseen.
- Never weaken, skip or delete tests or verifiers to make something pass. Hidden bench
  verifiers are never shown to the model being measured.
- Never write a bench task's specific content into system prompts, tool descriptions or
  host instructions. That turns the measurement into a rehearsal.
- **Do not open `bench/gate/`** unless you are running the human test gate on a release
  candidate. Those sealed requests decide when the founder is told the product is ready; a session
  that has read them must not tune prompts, tools, routing or the reviewer afterwards.
  The folder is not in the public repository: it exists only on the founder's Mac.
- Record failures as failures, with their cause. A partial result is reported as partial.

## 5. Decision authority

**You decide**, without asking: architecture and refactors; adopting open-source components
(license compatible with AGPL-3.0: MIT, Apache-2.0, BSD, GPL-compatible), preferring mature
projects over writing from scratch; prompts; tests; bench tasks; which installed or free
open-weight model to use; downloading open-source tools and open-weight models from official
sources at a pinned version with checksums recorded; local builds; signed and notarized
release builds; cleaning artifacts your own sessions created.

**Stop only for these** (write them in ROADMAP "Authorizations needed", continue elsewhere):

- spending money (paid APIs, Tinker runs, hardware) beyond a budget line the founder wrote
  in ROADMAP "Authorizations";
- creating accounts, handling credentials or keys;
- deleting or overwriting anything you did not create: user data, other projects' Docker or
  Ollama resources, other sessions' work. Move your own disposables to the Trash; never
  empty the Trash;
- anything visible outside this Mac: pushing, publishing, sending messages;
- installing a release into /Applications — the founder copies it and judges it.

## 6. How to work

- Small steps, frequent commits. Conventional commits (`feat:`, `fix:`, `docs:`, `test:`,
  `refactor:`, `chore:`), ending with the attribution line your harness requires.
- Bugs: write the failing test first, then fix.
- Prefer open source (founder decision 2026-10-16). Pin versions, keep license files.
- Local models are slow (Medium, Inkling 2 Mini, ≈ 24 tokens/s; Heavy, Qwen4 35B-A3B, ≈ 57): keep their prompts short and generic,
  derive every time limit from measured speed, and put task knowledge in tools and
  documentation the model can look up rather than in ever-longer system prompts.
- After two distinct failed attempts with the same approach: write what you learned to
  LEARNINGS, then change approach or task. Do not loop.
- Long runs (bench, downloads, builds): run them in the background with a log file and keep
  working on something that does not need the result.

## 7. End of every session

1. ROADMAP **Now**: task status, evidence links, and the next task stated explicitly.
2. [docs/PROGRESS.md](docs/PROGRESS.md): one entry in English, at most ten lines — date,
   task, what changed, the measured result, what comes next.
3. [docs/LEARNINGS.md](docs/LEARNINGS.md): add anything durable you learned (a cause, a
   limit, a trick, a dead end), with date and evidence.
4. CHANGELOG.md under `Unreleased` for real changes.
5. `scripts/check.sh` green; bench subset results appended to `bench/results.jsonl`.
6. Merge to `main` when green and not regressing; delete your merged branch.
7. Move your own disposable artifacts (scratch builds, temporary extractions) to the Trash.
8. Update the Earendel entry ("Last session", "Next priority") in the Formray registry
   `../.claude/docs/PROJECTS.md` when you work from the Formray tree.

## 8. Map

| Path | What it is |
|---|---|
| [ROADMAP.md](ROADMAP.md) | Goal, north-star metric, milestones with exit criteria, **Now**, authorizations, decisions |
| [docs/LEARNINGS.md](docs/LEARNINGS.md) | Durable project memory: causes, limits, dead ends |
| [docs/PROGRESS.md](docs/PROGRESS.md) | Session log |
| [docs/architecture.md](docs/architecture.md) | How Earendel works: components, ports, the developer job |
| [docs/prompts/](docs/prompts/) | Session prompts: `continue.md` plus one per milestone |
| [bench/](bench/) | Arc Bench: tasks, hidden verifiers, results |
| `host/` | Rust host (cargo workspace): `earendel-host` serves 47321, `earendel-migrate` runs data migrations; tests via `cargo test --workspace` (in `check.sh`) |
| `scripts/` | Setup and build/release scripts, the chat's plug-in sources (`write_file_tool.py`, `context_budget.py` and what they import), the chat bundle's files, build and developer tools (list and reasons: `docs/rust-migration/python-inventory.md`) |
| [docs/rust-migration/](docs/rust-migration/) | How the host was ported (history): state, syncs, test classes, the parity evidence of the switch |
| [docs/releases/rust-switch-runbook.md](docs/releases/rust-switch-runbook.md) | History: the 0.3.0 switch procedure; the Python rollback it describes is gone |
| `packaging/` | Native macOS app (Swift) and web loader |
| `tests/` | Test suite (`scripts/check.sh` runs all of it); `tests/rust_port/` keeps the Rust test runner (`cargo_tests.py`), the Rust bench entry (`bench/run_rust.py`), the sandbox goldens a Rust test reads and two harness files a Rust test asserts on |
| [docs/releases/](docs/releases/) | Release notes per version |

## 9. Runtime facts

- Founder decisions that shape every job: the host does not judge whether a delivery is right; it
  shows the facts of what ran (2026-11-25), and the person decides and iterates in the chat.
  Light, Medium and Heavy are three distinct slots the person chooses: name the model in each, never
  the slot alone. On the 64 GB Mac one model (or two, only when the RAM allows) must suffice, and one
  alone must be correct and fast (`memory_mode` «one»); the shipped defaults are in the engine's
  role files, not here.

- The job's terminal is the Mac's own (founder, 2026-11-30): the person's shell, PATH and network; the
  model installs with `npm install`, `pip install` in its venv, `cargo add`, and run_check runs the project's
  own `npm test`, pytest or `cargo test`. Protected and Ask are fenced levels a person turns on in Settings;
  they alone keep the local package copy, `install_package`, the host-made venv and leased ports. The app,
  the bench runner and every job test that names no level run at the open level (`DEFAULT_LEVEL`); the
  sandbox crate's own tests and the chat's sandbox keep Strict as their default.
- Earendel starts its own llama.cpp server on loopback, trying ports from 11434 upward. `python3 -B scripts/engine_address.py` prints the resolved URL. Read the engine API port from `~/Library/Application Support/Earendel/engine-port`; task module `47321` (`earendel-host`, Rust, the only host);
  Open WebUI `47322` (run by the host from the app bundle, SQLite and Chroma in Application Support;
  no Docker, [docs/chat.md](docs/chat.md)). An install from before 0.3.1 may still have Docker
  containers and volumes with real user data (Postgres, Qdrant, SearXNG): never touch them; only the
  one-time upgrade (`earendel-setup docker-chats`) reads Postgres and turns off `earendel-open-webui`.
- Models (founder, 2026-11-29: capability first, speed never decides; output/ragionamento-2026-11-29/TABELLA.md),
  all GGUF Q8_0 (MLX builds crash or stall on M1/M2, see LEARNINGS): Light Gemma 4 E4B + MTP at 32K (6.0 GB,
  routes 65/68 with thinking off), Medium Inkling 2 Mini (MoE, 38.8 GB at 256K, ≈24 tokens/s, levels none…max,
  jobs at «medium»), Heavy Qwen4 35B-A3B + MTP (MoE, 41.4 GB at 256K by llama-server's dry run, 57 tokens/s, levels
  off/low/high/xhigh; both founder 2026-12-05). Alternatives in the catalog: Qwen3.8 27B (dense, 38.0 GB, 10-12 tokens/s), Qwen3.6 35B-A3B, Gemma 4 26B-A4B (the fast choices),
  Gemma 4 12B. Each model's capability rank and measured costs are data in `catalog.rs`; the engine
  (`Catalog::for_budget`) makes the working model the highest-ranked one whose own cost (with its projector) fits
  the budget with ≥ 64K. The budget is what macOS declares the GPU may hold (Metal `recommendedMaxWorkingSetSize`)
  less the router's 2 GiB margin: 53.52 GB on the 64 GiB M2 Max; other sizes are a 3/4-of-RAM fixture (founder,
  2026-12-11: no 256K floor, memory adapts to the Mac). A model's cost is the router's measure plus its projector and
  MTP head, and its host part where a real load showed it (per-model catalog data with source; the router leaves
  them out; Gemma 4 E4B is 10.0 GB in all). 16 GB Gemma 4 E4B, 24-36 GB Gemma 4 12B alone, 48 GB Inkling 2 Mini at
  128K alone, 64 GB Qwen4 35B-A3B at 256K alone, Gemma 4 E4B beside it from 96 GB. The level the person chooses always loads and stays until
  another is chosen: Light leaves first, then the window steps down to 64K and the chat says so; below 64K the load
  is refused with the GB missing. Settings › Models shows each model's most on this Mac and its window now. No time cap cuts a slow
  model's job (founder, 2026-11-29). Caller names stay `qwen3.5:9b`, `qwen3.8:27b` and
  `qwen3.6:35b-coding`. Embedding `qwen3-embedding:4b`; vision `qwen3-vl:8b`.
- Development Mac: MacBook Pro M2 Max, 64 GB, macOS 27. Signing identity
  `Developer ID Application: Giuseppe Albrizio (G82L8GHKMW)`, notary profile `aegis-notary`.
- Release: `bash scripts/build-mac-app.sh` then `bash scripts/notarize-mac-app.sh <dist-dir>`
  (use `EARENDEL_DIST_DIR` for a fresh output directory). Export `EARENDEL_NOTARY_PROFILE` with the
  profile named above. Set `EARENDEL_SIGNING_IDENTITY` when more than one Developer ID Application
  identity is available. The build compiles the Rust host with
  `cargo build --release --locked` (or takes it from `EARENDEL_HOST_BIN_DIR`) and signs
  `earendel-host` and `earendel-migrate` with hardened runtime.
- Checks need Rust (`cargo`), Python ≥ 3.11 and Node ≥ 22; `check.sh` fails if `cargo` is missing.
  Gates are the Rust tests, the targeted tests and live use of the app (founder decision 2026-10-30).
