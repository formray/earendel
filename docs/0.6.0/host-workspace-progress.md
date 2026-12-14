# Host work for the workspace panels (0.6.0) — progress

Session: host engineer for the workspace (Files, Changes, Terminal panels of session 6c).
Branch `claude/060-host-workspace`, cut from session 2's `claude/050-chat-protocol-cb9432` and rebased on
it as it advances. Gap list it answers: `docs/0.6.0/panels-progress.md` on 6c's branch, «Host gaps» G1,
G3, G4. Contract: [docs/0.5.0/chat-protocol.md](../0.5.0/chat-protocol.md).

## Status

| Gap | What | Contract | State |
|---|---|---|---|
| G1 | Project files: info, tree with filter, file read, raw content with `Range`, save with `If-Match` | 1.7.0, §4.4 | done, tested (`host/crates/chat/tests/workspace_files.rs`, unit tests in `workspace/files.rs`) |
| G4 | Job detail: each command and its saved output on request; `GET /jobs?project=` | 1.8.0, §4.5 | done, tested (`chat/tests/job_commands.rs` with a fake reader; the real reader `host/src/chat_v1/journal.rs` and `journal::chat_commands` / `command_output` against real journals) |
| G3a | Terminal at the open level: the conversation's folder as cwd, the Swift environment rules, login shell and venv line, `?conversation=`, interrupt; a fenced level refused | 1.9.0, §4.3 | done, tested (`chat/tests/terminal_workspace.rs`, unit tests in `workspace/shell.rs`) |
| G2 | Review, undo (one job, or back to an earlier one, `skip_changed`) and redo of a chat's job | 1.45.6, §4.8 (written as 1.21.0) | done, tested (`chat/tests/job_undo.rs` with a fake reader; `host/tests/chat_job_undo.rs`: two real jobs of the job runner in `chat/demo`, review, undo through, redo, refusals) |
| G3b | Terminal at a fenced level («Protected», «Ask»): the shell inside the project's sandbox | 1.11.0, §4.3 | done, tested (`host/src/chat_v1/fence.rs`: real zsh, real PTY, real sandbox, escape attempts; routing with a fake fence in `chat/tests/terminal_workspace.rs`) |
| M1 | `GET /models`: each Arc level named by the model it holds now (`label`, `name`, `quant`) and that model's own reasoning levels from the engine's table | 1.25.0, §3.8 | done, tested (`host/src/chat_v1.rs` tests); live on an isolated host fed with the real engine's `/earendel/downloads` and `/earendel/reasoning` |
| V1 | Voice: `POST /voice/transcribe`, `GET /system` → `voice` from the engine's voice manifest, `POST /voice/log`; the Capabilities page's dictation and voice call on the same manifest | 1.26.0, §4 | done, tested (`chat/tests/voice.rs`, `host/src/chat_v1/speech.rs`, `capabilities.rs`); live on an isolated host with the app's real manifest and a scripted engine. **Not verified with the real whisper**: the engine runs the gate bench; one request (a WAV made with `say`) at the next window |
| B6 | Automatic archiving without a window: chats untouched for `EarendelAutoArchiveDays` days go to the archive (not pinned, not with a turn, job or card running or waiting, not read since the last sweep); at start, every 10 minutes and when the days are chosen | 1.26.1, §4.2 | done, tested (`chat/tests/archive.rs`, mutation-checked). **Needs 6a**: the window marks a chat read (`PATCH last_read_at`) on open and on focus, not only when something new arrived (today `shouldMarkRead`, ConversationView.tsx:188-197); until then «the one on screen» rests on reading it bumping `updated_at` |
| B5 | Repository scan: `GET /workspace/repositories`, the walk of today's Settings over `EarendelRepoRoots` (3 folders down, hidden, links and excludes skipped, at most 200 with `truncated`) | 1.27.0, §4.2 | done, tested (`chat/tests/repositories.rs`, mutation-checked: depth, links, excludes' case); also at the host's `GET /earendel/workspace/repositories` for 6b's page (`task_loop/workspace.rs`), live: 200 with the chat's token, 403 without |
| T1 | Table output guard (0.5.0): the answer's last step as pure functions, `earendel_chat_tools::outlet::outlet` (port of earendel_tabular.guarded_answer, unverified, weekday_note and the outlet of context_budget.py 1460-1500: connector notes, the guard, the weekday note, the calculator's value) | no contract change | done, tested (`chat_tools/tests/outlet.rs`: the Python cases of FigureGuard, RowGuard, OutletKeepsTheAnswer, MeansFromVerifiedFigures, TableTurnIsNotACalculation and the weekday lines, mutation-checked). **Needs S2**: the call at the end of the v1 turn (`TableTurn::of(&chosen)` from the inlet, the conversation's `query_table` calls, the text part replaced and the tool parts kept) |

## Decisions

- **Routes under the conversation.** The folder is the conversation's last job's (`Job.project_dir`, as the
  host recorded it), the same rule as session 2's `@` picker; a client names only paths inside it. The
  tree is `/project/tree` because 1.5.0 already owns `/project/files` (a flat list for the picker).
- **Path safety.** Relative paths without `.`, `..`, empty pieces or NUL; every folder opened from the
  project folder's descriptor with `O_NOFOLLOW | O_DIRECTORY`, files no-follow with one hard link. The
  sandbox's walk (`fsops::Root`) is not reused for reads: it refuses names a person's file may have (`:`,
  long names) and reports every failure on the way as one error, where the panel must tell «missing»
  from «a link». The write reuses its atomic replace (`fsops::atomic_in`, made `pub`).
- **Saves never overwrite blindly**: `If-Match` with the stamp (inode, size, mtime) or `If-None-Match: *`,
  otherwise `428`. A job of the conversation running makes the folder read-only (`423`), as the Swift
  editor refused a save while Arc worked.
- **Raw content** is served as the attachments are (`CSP: sandbox`, `nosniff`) and read by range, at most
  8 MiB per answer, never the whole of a large file.

- **Commands, not steps.** 6c proposed `/jobs/{id}/steps/{seq}/output`, but `JobStep.seq` and the
  journal's stream number are different counters: the panel's «Arc's commands» came from the journal
  (WorkspaceLocal.swift), so the route is `/jobs/{id}/commands` with an `output_id`
  (`<journal job id>.<stream>`), and only an output of the job's own commands is served. The journal is
  found by its `job_start.chat_id`, the job's chat key (`chat_v1::gate::key`). The journal format stays in
  `earendel_job::journal` (`chat_commands`, `command_output`, `parse_timestamp`); the chat crate gets a
  `JobJournal` hook, wired in `chat_v1::service()`.

- **Terminal levels.** The level is Arc's `terminal_level`, read at each start through
  `Terminal::of_setting`: «Ask» is «Protected» for a terminal (the person typing is the one it would
  ask) and «Strict» is no setting. A fenced terminal opens only in a conversation's project folder
  (`409 no_project`) and never unfenced (`503` when the fence cannot be made).
- **The fence is the job's.** `Workspace::fenced_shell` (sandbox crate, `fenced_shell.rs`) uses the
  same assembly as a protected command, extracted from `command_steps` into
  `Workspace::protected_fence` (program links, PATH, git and cargo settings, policy), plus the run's
  environment and leased ports; the PTY's own device is the only addition. The fence lives until the
  shell exits, then sweeps what it left running and removes its private folders. A job's command in
  the same project spares the terminal's processes (its sweep spares every run `live` holds there). Preparing it takes
  0.4–0.9 s per terminal (a Workspace on the project, the sandbox probe cached). SSE + `POST` (not a WebSocket): resume by `Last-Event-ID` already exists, same session and
  origin rules, no new dependency; the PTY is libc `openpty`.
- **The work folder and the terminal's variables** are still the Swift app's settings
  (`EarendelWorkFolder`, `EarendelTerminalEnv`): a client sends them as `cwd` and `env`, and the host
  applies the rules (reserved names, `EARENDEL_*`).

- **G2 goes through the `/earendel/projects` controller.** The v1 routes call `review_last_job`,
  `restore_job` and `redo_job` with the job's project `chat/<name>` (S2's `chat_root`: the folder must
  be one the chat's jobs made, the caller the local person), so previews stop and the same journal
  runs. The folder is taken from `Job.project_dir` only when it lies directly in `<projects>/chat`.
  Ids: journal ids become the chat's job ids through each journal's `job_start.chat_id`
  (`gate::key`); an undo's `job_id` is the oldest job undone, as `/earendel` and `UndoJob.swift`
  answer. An unknown job is `404 job_not_found`, never the route-missing `not_found`.
- **Busy, for v1 jobs, is the chat's own job table** (a running job in the same folder: `423`, as G1's
  save): v1 jobs do not take the task loop's admission lock, so `busy(cl)` would not see them. A v1
  job that starts during the undo is not held back (the check and the undo are not one step); the
  controller's own lock serialises undos with previews and other undos.
- **One journal per v1 job.** `chat_v1::runner` runs `job_runner::run` once per job (a correction goes
  to the same run's inbox), so a chat job id names one journal; the hook takes the newest journal
  with that key. The controller runs on the chat's handler as it is (no `block_on` in it or in the
  preview resources): an undo holds that handler for as long as the restore takes.

## Verification

- `cargo test -p earendel-chat` green on every commit (targeted; no release build). The full check.sh
  runs once on the integrated 0.6.0 build at the gate (coordinator, 2026-12-04), not per branch.
- 77ce7c51f, debug, niced, scratch HOME: earendel-chat and earendel-host all green; earendel-sandbox all
  green but the five tests that build Rust, which find no rustc under a scratch HOME (discovery looks in
  `$HOME/.cargo/bin`); those five pass with the real HOME.
- 6e031d45e, debug, nice, scratch HOME (`HOME=<scratch> cargo test -p earendel-host --no-fail-fast`): 1010
  passed and 2 failed, both environmental: `developer_api::tests::d10_m2_sandboxed_api_cannot_bind_its_port_on_other_addresses`
  and `test_allocation_failure_cleanup_and_first_recovery` answer `api_startup_failed` because Node is not
  found under a scratch HOME. With the real HOME they pass:
  `cd host && nice -n 10 cargo test -p earendel-host --lib developer_api::tests` (3 passed).
- Path safety checked by mutation: removing the `..` check, the link check or `O_NOFOLLOW` makes
  `no_path_leaves_the_project_folder` and the tree test fail.

## Log

- 2026-12-04: G1 committed (contract 1.7.0), merged by session 2 (eef71fa1f).
- 2026-12-04: G4 committed (contract 1.8.0), merged by session 2.
- 2026-12-04: G3a committed (contract 1.9.0), b1b84102e.
- 2026-12-04: G3b committed (contract 1.10.0, renumbered 1.11.0 after session 2 took 1.10.0), 684d1a612. Mutation-checked: without `sandbox-exec` the
  outside write succeeds and the test fails; without the sweep the background command survives.
- 2026-12-04: review fixes: the fence's environment kept whole (leased ports, offline packages), and a
  job's command no longer sweeps the terminal's processes (reproduced 3/3 before the fix, 0/5 after).
- 2026-12-04: targeted tests on 77ce7c51f reported to the coordinator for the 0.6.0 integration.
- 2026-12-04: M1 committed (contract 1.22.0), 952df00c0.
- 2026-12-04: V1 committed (contract 1.24.0, after session 2 took 1.23.0), 2275cbebf; the Capabilities
  page's voice rows moved off Open WebUI's folder onto the engine's manifest. Real whisper not tried:
  the engine is busy with S4's bench, then the gate bench.
- 2026-12-04: rebased on session 2's 7f3232528 (1.24.0): M1 renumbered 1.25.0 (ed5511f88), V1 1.26.0
  (f6529e4e1); the appearance keys were session 2's (7f3232528), this session's copy dropped.
- 2026-12-04: B6 committed (contract 1.26.1). Mutation-checked: without the read window, the turn
  filter or the card check, `archive.rs` fails.
- 2026-12-04: B5 committed (contract 1.27.0).
- 2026-12-04: the repository list also at `/earendel/workspace/repositories` (6b's page calls the host client), same sign-in as the other `/earendel` routes.
- 2026-12-04: T1, the table output guard, in `chat_tools::outlet`; signature sent to session 2 for the wiring. A «€» written after a figure counts as its currency only when nothing else follows it in the next 12 characters (`€\b` in SYMBOL_NEAR never matches before a full stop or a space), today as in the port: kept, reported to the coordinator.
- 2026-12-04: session 6c used 1.7–1.10 live on a debug build of 77ce7c51f: files, save with If-Match,
  409 then keep-mine, terminal by conversation, interrupt, the protected level and 409 no_project all
  worked. It found Arc's commands empty for every job of the new chat: `job_runner::run` opened no
  journal. Fixed (journal for a chat's job, closed with `end`), regression test in `job_runner`.
  `Conversation.project` staying null is by design (the client's field; the panel's folder is the last
  job's, `GET …/project`).
- 2026-12-04: 6c rechecked 5ab55c4e7: the journal was written but held no `command` rows (the job's
  workspace was not the `Journaled` wrapper). Fixed; the regression test now runs a command through a
  scripted engine and reads it back with its output.
- 2026-12-04: 6c confirmed on a debug build of 4d4fc48a6: a new job's commands list `python3 hello.py` (exit 0) and its output reads back.
- 2026-12-04: coordinator's note (b): an isolated host wrote `arc-settings.json` and `developer-settings.json` under `$HOME`. One support-folder resolver (`resident_model::io::support_dir`) now serves settings, Capacità and skill learning. Regression tests: `host/tests/support_dir_isolated.rs` and `core/tests/support_dir_isolated.rs`. The paths still under `$HOME` are listed in LEARNINGS.
- 2026-12-04: follow-up, the coordinator's priority: memory, lessons, connectors, the chat's sandboxes, session search, Open WebUI's data, project access, the Projects fallbacks, diagnostics and the web-search key now use the same resolver. The regression test checks each resolver and writes through them.
- 2026-12-04: G2 (contract 1.21.0): review, undo and redo of a chat's job on the `/earendel/projects`
  controller. Mutation-checked: without the id translation the host test fails (the review names the
  journal's id).
- 2026-12-04: G2 live, isolated debug host of d42529d85 on 47383 with a scripted engine (no model): two
  chat jobs, review, undo through both and both redos checked by API; then 6c in the panel (client
  ee293ffde, ca9cbbb2c, 6b63ed158): undo of one job, of two jobs, redo, a stale dialog refused with
  `not_last_job` in words, `job_not_found` worded. Open: no event follows an undo or redo, so another
  window's Changes sees it only on its next read.
