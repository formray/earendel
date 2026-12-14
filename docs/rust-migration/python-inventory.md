# Python left in the app (2026-10-30)

Earendel is Rust: there is no Python rollback host. Branch `ai/drop-python-host` removed the frozen
Python host from the bundle, the `EARENDEL_HOST=python` switch and its launcher code. This file lists
every `.py` the final7 bundle (`Contents/Resources`, 54 files) shipped, who used it at run time on
the Rust path, and what happened to it. Since `ai/python-rest` the only Python the app runs is the
chat's.

Classes: **a** frozen host only; **b** still called by the Rust app (by mac-setup.sh, Swift or the
host); **c** chat side (Open WebUI is Python, so these stay); **d** a helper seeded into the
person's projects.

## Inventory

| File | Class | Who used it on the Rust path | Now |
|---|---|---|---|
| task_loop.py | a | mac-setup.sh `EARENDEL_HOST=python`; its name marked the scripts folder (`app.rs`, `scripts_dir`) and its bytes made the host's revision | removed; the marker is `write_file_tool.py`, the revision is `earendel-host revision` |
| literal_input.py, heavy_model.py, chat_agent.py, chat_commands.py | a | only the revision hash | removed (Rust: `literal_input.rs`, `heavy_model.rs`, `chat_agent.rs`, `chat_commands.rs`) |
| chat_context.py | a | the revision hash; imported by pin-chat-models.py | removed (Rust: `chat_context.rs`) |
| rea_contract.py, rea_adapter.py, rea_job.py | a | the revision hash (`rea_job.rs` embeds the repository copies at compile time) | removed |
| prepare-rea-tools.py | a | nothing | removed |
| developer_brief, _data, _workspace, _jobs, _context, _python_diagnostics, _review, _review_v2, _tools, _settings, _runtime, _projects, _preview, _sessions, _api (.py) | a | only the revision hash | removed (Rust ports in `host/crates`) |
| developer_subagent.py | a | nothing (subagents run in Rust, `host/crates/job/src/developer_subagent.rs`) | removed |
| developer_docker.py | a | nothing (Python-only backend, off by default) | removed; the Docker backend is not available |
| developer_acceptance, _checker, _variants, _memory, _skills, _skill_learning (.py), skill_usage.py | a | nothing at run time (`developer_skill_learning.py` still writes `bench_shingles.json` at build time) | removed from the bundle |
| installer_io.py | a | nothing (the installers it served were removed earlier) | removed |
| resident_model.py | b | mac-setup.sh `ensure_resident` (`python3 resident_model.py hold`); `turns.rs` noted the chat model only when the file existed | ported: `earendel-host resident hold`, started by `earendel-setup mac-setup spawn-resident`; the note no longer depends on the file |
| prepare_models.py | b | mac-setup.sh with the Ollama engine | ported: `earendel-setup prepare-models` under both engines |
| pin-chat-models.py | b | mac-setup.sh `pin_chat_models` | ported: `earendel-setup pin-chat-models` |
| setup-runner.py, setup_diagnostics.py | b | Swift `runPreparation` (`python3 setup-runner.py mac-setup.sh`) | ported: `earendel-setup setup-runner` (same output protocol) |
| runtime_diagnostics.py | b | Swift `exportRuntimeArchive` | ported: `earendel-host diagnostics export --destination D` |
| portable_verification.py | b | Swift verification window, Export | ported: `earendel-host verification export --run-id ID --destination D` |
| backup-state.py, backup-extract.py | b | `backup.sh`, `restore.sh`, `backup-common.sh` (the Docker stack's backup, run by hand; the window's backup is `earendel-setup backup`) | ported (branch `ai/python-rest`): `earendel-setup backup-state`, `backup-extract`, `check-backup`; removed from the bundle |
| write_file_tool.py, see_image_filter.py, context_budget.py, reasoning.py, calculator.py, rea_intent.py, developer_intent.py, frontend_prototype.py, file_contract.py | c | pinned into Open WebUI as its tool and filters by the host (`pins.rs`) and by `earendel-setup pin-chat-models`; they import each other at top level | kept |
| earendel_bridge.py | c | pinned into Open WebUI by `earendel-setup pin-chat-models` as an action on no model (`ensure_bridge`); the new chat's host calls it to run Open WebUI's own document search and built-in tools (contract 1.37.0) | kept while Open WebUI keeps those sections |
| developer-support/leggi_dati.py | d | copied into the person's projects for Arc's programs | kept |

Outside this list, the chat bundle keeps `open-webui/serve.py` and `earendel_tabular.py` in its
`site-packages`, and the Python runtime (`python/`) for them and for Arc's programs.

## The rest, ported for final9 (branch `ai/python-rest`)

| What | Where | Now |
|---|---|---|
| Detached host start (RUSTLAUNCH heredoc) | mac-setup.sh `ensure_task_loop` | `earendel-setup mac-setup spawn-detached LOG PIDFILE earendel-host`; the shell passes `EARENDEL_PYTHON` (`command -v python3`) and `EARENDEL_PYTHON_VERSION` (printed by the toolchain check) |
| Detached engine start (ENGINELAUNCH heredoc) | mac-setup.sh `ensure_engine` | `earendel-setup mac-setup spawn-detached LOG - earendel-engine serve` |
| Docker stack backup and restore: backup-state.py, backup-extract.py, check-backup.py and five heredocs | backup.sh, restore.sh, check-backup.sh, backup-common.sh | removed on 2026-11-29 with the Docker path, scripts and subcommands alike; the window's backup (`earendel-setup backup`, native_backup.rs) keeps the safe extraction of backup-extract.py (`backup::extract`) |
| Toolchain check (`sys.version_info >= (3, 10)`) | mac-setup.sh start | stays: it checks the interpreter the chat and Arc's programs use, and prints its version |


`tests/test_bundle_modules.py` is the ratchet: it fixes the Python the bundle ships (the chat side
only) and the `python3` lines left in mac-setup.sh (the interpreter on PATH, the toolchain check and
its location), and refuses any inline Python program there.

## The repository after the cleanup (2026-11-29, branch `claude/python-fuori-430d69`)

The frozen host's sources (40 modules in `scripts/`), the Python tests whose subject was only that
code, the Python job's evaluations and the Python-vs-Rust differentials in `tests/rust_port/` left
the repository; the private backup of the old history keeps them. The `.py` files left in `scripts/`
and why each stays (`tests/test_bundle_modules.py` fixes this list):

| Files | Why they stay |
|---|---|
| write_file_tool, see_image_filter, context_budget, calculator, frontend_prototype, developer_intent, rea_intent, file_contract, reasoning | the chat plug-ins (class c above), copied by `build-mac-app.sh` |
| earendel_tabular, earendel_media, earendel_project_reply, open_webui_serve, patch_open_webui | the chat bundle (`bundle-open-webui.sh`) |
| bundle_bytecode, bench_shingles | build steps: the bundle's bytecode; `bench_shingles.json` (the same hashes the old `developer_skill_learning.py bench-shingles` printed) |
| i18n_strings, provider_logo_layout, pin_unity_mcp_server, prepare_toolchains, build-brand, build-brand-final, check-model-library, engine-residency-probe, list-mcp-tools, measure-connector-tokens, measure-local | developer tools (localisation check, logo layout, pins, toolchain pack, brand, measurements) |
| public-candidate/build.py | Release-only Git history rewrite and independent privacy checks, invoked by `make-public-candidate.sh`. |
| engine_address | the engine's address for the developer tools above, bench tools and tests (one setting with one default, the same rule as host/crates/address) |
| offline-packages/*.py, developer-support/leggi_dati.py | the offline mirror's build and the projects' helper |

Later the same day (branch `claude/python-ultimi-fa9231`) the last nine frozen-host modules left:

| File | What used it | Now |
|---|---|---|
| developer_checker, developer_acceptance | `bench/run.py` `delivery_label` (for `labelled_verified`) | the three-line rule lives in `bench/run.py`; the Rust job dropped acceptance on 2026-11-25 |
| runtime_diagnostics, chat_context | `reasoning.progress_of`, which only the Python host called | `progress_of` removed from the plug-in; the export is `runtime_diagnostics.rs`, whose tests now also cover what only the Python tests checked (privacy, corrupt records, failure isolation, validation filter, Ollama sample) |
| rea_job | `include_bytes!` in `rea_job.rs`, hashed into `host_sources_sha256` | the job hashes `rea_job.rs`, `rea_contract.rs` and `rea_intent.py` |
| rea_contract | `tests/test_rea_contract.py` (51 tests), the only detailed tests of `rea_contract.rs` | the 51 tests are Rust integration tests (`host/crates/core/tests/rea_contract_*.rs`), all passing with the same expected values |
| developer_workspace, developer_data, developer_memory | five Python test modules (`test_developer_workspace`, `test_developer_data`, `test_developer_data_workspace`, `test_developer_check_identity`, `test_sandbox_test_ports`), which exercised only the Python once the differentials left | the tests no Rust test held were ported (`host/crates/sandbox/tests/ported_*.rs`, `host/crates/data/tests/ported_data_workspace.rs`); modules and tests removed; `check.sh` no longer has a root-run module; the five program texts `host/crates/sandbox/tests/test_ports.rs` read from the Python test are fixtures in `host/crates/sandbox/tests/fixtures/test_ports/` |

No module of the frozen Python host is left in the repository.

`bench/run.py` lost its own Python job path (`run_job`, `run_chat_job`, `--docker`, `--no-contract`):
alone it stops with a message naming `tests/rust_port/bench/run_rust.py`, which runs the Rust job.
`bench/tools/earendel_bridge.py`, `bench/tools/claude_actor.py` and `bench/routing/evaluate.py` drove
the Python job or chat agent and were removed; `bench/tools/mac128_campaign.sh` keeps its speed and
bench steps, the bench now through `run_rust.py`.
