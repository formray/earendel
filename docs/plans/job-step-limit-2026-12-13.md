# A long job ends at its step limit with nothing delivered (2026-12-13)

Subject: defects 2, 3 and 5 of [rc20-live-game-job-2026-12-12.md](rc20-live-game-job-2026-12-12.md), seen again on
2026-12-13 with `max_turns` 200. Evidence read for this file (read only):

- the job's journal, copy `/Volumes/M2 990 PRO/Earendel-game-video-2026-12-13/evidence/20261213T012031027Z-41b4f3b5.jsonl`
  (1245 records; three.js game, Qwen4 35B-A3B Q8, reasoning High, open terminal level, 01:20–04:13 UTC, 173 min);
- `~/Library/Application Support/Earendel/engine.log` (lines 986–1025 are this job) and
  `~/Library/Application Support/Earendel/engine/llama-server.log` (llama-server started 2026-12-12 16:47 UTC; its
  timestamps are minutes since start: 611.xx ≈ 02:58 UTC);
- the code at `main` a4496ed72, branch `claude/job-limit-delivery-57066d`.

Nothing here is proven live: no build with these changes has run a real job.

## The facts, checked against the journal

| # | Fact | Checked |
|---|------|---------|
| 1 | Files of the game existed by turn 40 (01:20 → 02:37, 1 h 17 min); turns 41–200 were verification and fixes. | yes: 140 `file` records, the 14 sources written by turn 16; turn 41 starts 02:37:00 |
| 2 | 58 `command_status` calls; 53 turns did nothing else, 33 of them returned empty output; those 53 turns took 36 min of wall time. Two `sleep 90` / `sleep 60` lines. | yes |
| 3 | Eight `scripts/probe*.mjs` written, run and deleted, `scripts/shots.mjs` edited 18 times. The request says «Do not write a program that plays the whole game by itself, and do not wait with long sleeps». | yes |
| 4 | Turns 68, 79, 106, 115, 144 read the whole prompt (`cached_tokens` 0): 257, 297, 391, 357, 510 s. Turn 156 reused 6,153 of 70,010. | yes; see below: 68 and 156 have another cause than 79/106/115/144 |
| 5 | Turn 191 note «10 turns left — applying the hack fairness easing, then final verification»; no `finish` call in 200 turns. | yes |
| 6 | Final record `end failed turn_limit`; 14 checks at 04:13:37.762–.779 with `ok:false`, `exit_code:null`, zero time; the job's background command (`node scripts/shots.mjs smoke && …`, call 192.1) killed with -9 at 04:13:37.878, after the checks. | yes |

## Causes, tied to code

### Fact 6 (and the bare failure): a host bug — B1 and B2 are one cause

- At the step limit the loop calls `finish_at_limit` (`host/crates/job/src/tool_loop.rs:1546`) **before** anything stops the job's
  background commands; they are stopped only after `run_turns` returns (`tool_loop.rs:845`). The model's own `finish`
  stops them first (`tool_loop/dispatch.rs:515`, «The final checks need the sandbox»), the limit pass did not.
- So every final check found the workspace running a command and answered `workspace_busy` (sandbox one-run-at-a-time
  rule, `Shared.running`). At a limit failing checks are not a rework (`rework_declined … why: at_limit`), but a later step
  of `finish` ended with `workspace_busy`; `finish_at_limit` treats a `ValueError` as «no delivery»
  (`tool_loop/finish.rs:670`), returns `None`, and the loop returns `stop_result(TurnLimit)`: `failed / turn_limit`.
  The raising step, pinned from the code: a check answers `workspace_busy` as a row, not an error (`builder_tests.rs:344`);
  the error comes from the export of the delivery, `deliver()` → `h.workspace.export_zip()` (`tool_loop/finish.rs:497`)
  → `export_project_zip`, which refuses while the workspace is busy (`sandbox/src/artifacts.rs:552-554`). The sandbox's
  `WorkspaceError` is a `ValueError` subclass (`jobs_host.rs:33`), so the catch at `finish.rs:668` turned it into «no
  delivery».
- Reproduced in a test with a real sandbox and a real `sleep 60` in the background: the test's history ends with
  `limit_finish ok:false stage:workspace_busy`. The live journal shows the same sequence (checks at 04:13:37.762–.779 with
  no exit code, the command killed at .878, `end failed turn_limit`); the job's own history rows were not available.
- What `developer_checker.rs:287` intends: `limit_headline` is the first sentence of a delivery made at a limit
  («Mi sono fermato al limite dei turni …: ti consegno i file come sono, con quello che è stato eseguito»), and
  `finish_at_limit` exists to deliver at every limit (collaudo-02b1e52a n1, test
  `a_job_at_its_turn_limit_delivers_the_files_with_the_facts`). The chat path follows the result: a failed result with
  reason `turn_limit` gets the stopped sentence (`host/crates/host/src/chat_v1/runner.rs:1428` `stopped_sentence` →
  `developer_runtime.rs:2386`, «ha usato tutti i passi che un lavoro può fare»); a delivered result carries
  `acceptance.limit`, which the card reads (`runner.rs:1700` `limit_of`) beside the limit headline. It received a failed
  result, so it showed the failure card and the check rows with their reason.
- Refutation tried: (a) «failing checks alone make it fail» — no, the existing test delivers with a failing check;
  (b) «the chat drops a good delivery» — no, the journal's `end` record is already `failed`.
- **Fixed** (4643c1c44, then cb3c940a6 for every limit): `finish_at_limit` stops the job's background commands and the
  windows `use_app` opened first (`stop_background`, `tool_loop/commands.rs:327`, which waits up to 10 s for them to end),
  as the model's own `finish` does. 4643c1c44 had left out `checks_passed_quiet`; its test showed the same loss there
  (`limit_finish ok:false stage:workspace_busy` at step 7, delivered only at step 12 under another limit), so cb3c940a6
  covers it too. Tests (earendel-job), each red before its fix and green after:
  `a_job_at_its_turn_limit_ends_its_background_command_before_the_final_checks`,
  `quiet_turns_after_green_checks_end_the_background_command_before_delivering`.
- The card's «N commands ended with an error» counts the delivery's facts made by the model with a non-zero exit code
  (`chat-ui/src/ui/JobCard.tsx:412`, from `runner.rs:1652`). A background command the host stopped is `cancelled` and is
  never written as such a fact (`note_background_result`, `tool_loop/commands.rs:275`), so the command B2 now stops at
  a limit is not counted. Why rc.20 round 2 counted «sleep 50» was not examined.
- Other ways the limit pass can still end «failed» with files in the folder, from the code at cb3c940a6 (the
  `TimeoutError` case already falls back to `deliver_unchecked`; a Stop is a `CancelledError`, not caught there):

  | # | Where | When | Same bug? |
  |---|-------|------|-----------|
  | 1 | `export_project_zip` `workspace_busy` (`artifacts.rs:553`), busy = a run or an owned API session (`sandbox/src/workspace.rs:1012-1014`) | (a) a stopped command still alive after the 10 s wait (`commands.rs:340`); (b) an owned API server of a developer session serving the same project (`host/src/developer_api.rs:350`) | (a) same bug, residue: not observed, not tested; the sandbox kills the run's process group with SIGKILL and sweeps its marked processes (`sandbox/src/exec.rs:914-937`), so a run outliving 10 s is unlikely. (b) a holder outside the job; whether it can coincide with a job was not checked. Not changed. |
  | 2 | `export_project_zip` `archive_limit` (`artifacts.rs:571`) | the project, without `node_modules`, `build`, `target`, `.earendel` (`sandbox/src/paths.rs:3-10`), exceeds 64 MiB (`MAX_ARCHIVE_BYTES`) | different case. The rc.20 game folder (`Projects/chat/goal-build-78b565`, the only one with `scripts/shots.mjs`) holds 16 such files, 0.7 MB: it fits (the export's walk skips those folders at the open level, `sandbox/src/files.rs:244-251, 262-269`; sizes by `du`/`stat`, the export itself not run). Not changed. |
  | 3 | `export_project_zip` `artifact_changed` (`artifacts.rs:591`) | a file changes during the export | after the stop nothing of the job runs; not observed. Not changed. |
  | 4 | a named file: `offline_html::package` (`finish.rs:483`); a Rust window app: `package_app` (`finish.rs:446`) | the page cannot be packed, the app cannot be packaged | different case. Not changed. |
  | 5 | `finish()` `host_prerequisite` (`finish.rs:216`) | every failing check is a Mac prerequisite (`developer_tools.rs:1145`: a missing tool, `web_check_unavailable`, …) | by design, the same at the model's own finish («the model cannot fix the Mac»). Not changed. |
  | 6 | `deliver()` stop results: `source_preservation_required` (`finish.rs:458`), `migration_not_verified` (`:468`), `missing_static_file` (`:478`) | a read-only request whose sources a command changed; a migration not run on the final sources; the file the request named is not in the folder | by design for the first two. The third is a choice: at a limit the other files could go out instead. Described only. |

  Boundary of this table: it walks the export and the explicit stop results. The check half of the pass (`run_one_check` →
  `check`, `stray_note`, `real_input_check`, `read_recipe` (a `DataError` is a `ValueError` too), `changed_files`,
  `delivered_facts`) was not walked raise by raise; a check normally answers with a row and a reason, as `workspace_busy` did.

### Fact 4, turns 79, 106, 115, 144: a host bug in the engine's slot cache — B3

- `view_image` asks the job's own model (`tool_loop/readers.rs:53`), a separate request with its own prompt
  («tools changed» in engine.log): on Qwen4's single slot (`--parallel 1`, `--cache-ram 0`) it evicts the job's prompt.
  The engine saves the job's slot before the look and restores the job's file after it (`slots.rs`, `take_with`).
- `save_unsaved` (`host/crates/engine/src/slots.rs:497`) skips the save when the file is younger than the idle time
  (`recent`, 10 min) or holds nearly as many tokens (`worth_saving`: the slot must have 2,048 tokens or a tenth more than
  the file). Both assume the chat only grows.
- At turn 68 the job's view was compacted (below): the same chat key, message 2 rewritten, 178K → 72K tokens. The file
  on disk held the pre-compaction chat (174,849 tokens). From then on the slot never had a tenth more than that, so
  it was never saved (engine.log: no `save` line after line 1009), and after each look the engine restored the
  pre-compaction file: «the slot held 174849 tokens, 178 messages, 2 shared; message 2 (user) changed», 0 reused
  (engine.log 1014–1024; llama-server.log 611.19 `restored … bbd82fe8….bin`, then reading from token 0). The first-user
  checkpoint inside the shared start had been dropped (8 checkpoints kept, `erasing old context checkpoint`), so nothing
  was reusable. Cost: 297 + 391 + 357 + 510 s ≈ 26 min.
- Before turn 68 the same path cost only the gap since the last save: turns 22, 29, 40, 61 read 5,351, 21,911, 1,828 and
  15,942 tokens again after a look (18, 70, 6, 42 s), because the `recent` rule kept a file up to 10 min old.
- Not llama.cpp: the server did what it was told (restore a stale file). The cause is Earendel's save rule.
- **Attempted, not safe to ship as it is** (78117cbec, then 402d98ded): a file the slot's chat no longer continues is saved
  over whatever its size or age. Test `a_chat_rewritten_shorter_than_its_file_is_saved_before_another_chat_takes_the_slot`
  (earendel-engine): red before, green after.
- Side effect found in the rc.21 review (2026-12-13): «continues» is false in ordinary chats too, not only after a
  compaction, because Earendel's own chat changes the end of what it sent on the next turn:
  - the person's newest message carries a tail (language reminder, personality line, `@` references, a photo's
    reading) that the next turn no longer carries (`host/crates/host/src/chat_v1/context.rs:614-632, 838-842`);
  - an answer that calls a tool ends its last engine call with the tool round (`chat_v1/runner.rs:513, 579`); the next
    turn, rebuilt from the chat's messages, has no tool rounds.
  Something else takes the only slot between turns as a rule: the routing classifier runs on the chosen model
  (`host/src/chat_agent.rs:719-727`), besides other chats, jobs and picture looks.
- Measured with tests (earendel-engine, `fake_slots`, 6 turns with another request between them; saves of the chat's file):

  | Chat | before 78117cbec | 78117cbec | 402d98ded (last message may differ) | candidate below |
  |------|-----------------:|----------:|------------------------------------:|----------------:|
  | grows, no tail | 1 | 1 | 1 | 1 |
  | grows, with the tail | 1 | 5 | 1 | 1 |
  | answers with a tool round | 1 | 5 | 5 | 1 |
  | compacted view (rc.20) | 0 | 1 | 1 | 1 |

  So 402d98ded fixed the tail and still saves a tool-using chat at every switch. Two attempts at the same fix have
  failed; per the brief, no third one is committed. Cost of one extra save, from engine.log on Qwen4 Q8: chats of
  7–17K tokens 0.5–0.78 GB, 0.19–0.84 s; 100,725 tokens 2.28 GB, 2.7 s; 143,247 tokens 2.97 GB, 4.9 s.
- Candidate, verified by the same tests but not committed: save over the file only when the chat does not continue it
  **and** holds fewer tokens than the file (`rewritten = !continues && on_disk.is_some_and(|saved| tokens < saved)`; the
  old rules otherwise). All 31 slot tests pass with it. What it misses: (a) a rewrite that leaves the chat at least as
  long as its file (a compaction when the file is older and smaller) still waits for the old rules, at most the idle time;
  (b) a turn that dropped a tool output larger than all the growth since the save is saved once more than before.
- The candidate as a diff on 402d98ded (`host/crates/engine/src/slots.rs`, `save_unsaved`):

  ```diff
  -            .is_none_or(|f| shared(&f.held.marks, &marks) + 1 >= f.held.marks.len());
  -        if continues && (recent || !worth_saving(tokens, on_disk)) {
  +            .is_none_or(|f| shared(&f.held.marks, &marks) == f.held.marks.len());
  +        let rewritten = !continues && on_disk.is_some_and(|saved| tokens < saved);
  +        if !rewritten && (recent || !worth_saving(tokens, on_disk)) {
  ```

- Other cases, from the code: an edited earlier message or the fold of repeated answers once a chat is over its budget
  (`chat_tools/src/context.rs:99-121`) rewrites the chat once; a regenerate repeats the file's messages and is not
  affected; a change of the system message or of the first question is another key and another file.
- In the current engine.log, 7 of 125 miss lines say a message changed: 6 are this job, 1 a Light chat (20K tokens).
  Its restore lines for chat files are too few (6, all of another chat with the same start) to measure this in use.

#- What can ship (commits on `claude/job-limit-delivery-57066d`): the job fix is 4643c1c44 + cb3c940a6 (with their
  tests). The slot change is 78117cbec + 402d98ded, and 618b8097d is its test that is red at the tip on purpose (green
  without the slot change and with the candidate). As the tip stands, the slot change must not ship. Without it, the
  second CHANGELOG bullet (c73a8efc6, «the engine saves the shorter conversation before a picture look») and the
  LEARNINGS lines on the slot fix's test go too; with the candidate, they stay.

## Fact 4, turns 68 and 156: by design, not a bug

- The view is compacted once a turn filled `COMPACT_AT` = 0.68 of the context (`developer_tools.rs:212`;
  `tool_loop/conversation.rs:311-350`): 0.68 × 262,144 = 178,258; turn 67 used 178,153 + 1,480. The folded view starts
  differently from message 2 on, so llama-server reads it again (turn 68: 72,629 tokens, 257 s; turn 156: 63,857, 215 s).
  Turn 156 did not pass the token mark (29 + 175,402 + 495 = 175,926 < 178,258), so by the code its compaction came
  from the view's byte budget (`view()`: 144 KiB × 262,144 / 65,536 = 576 KiB); the view's bytes are not in the journal,
  not verified. This is the cost the compaction design accepts; only its frequency could change (`COMPACT_TO` = 0.4).
  Not touched.

### Fact 2: `command_status` returns at once — host design, model behaviour on top

- `command_status` waits for the end only for a foreground command the host moved to the background
  (`tool_loop/commands.rs:426`, `run.moved.is_some()`); for a command the model started with `background="true"` it returns
  at once with what was printed since the last read (often nothing). Its tool description says only «what it printed since
  your last call» (`developer_tools.rs:515`).
- Each look is a model turn and counts as a step (`for turn in 1..=max_turns`, `tool_loop.rs:1081`): 53 steps, 36 min.
- Model behaviour: the model chose background runs, polled with one turn per look and, twice, slept 60–90 s in the
  foreground first. Not a bug; see choices C1 and C2.

### Fact 3: model behaviour

- The request forbids a self-playing program and long sleeps; the model wrote eight probe scripts and a screenshot
  script it edited 18 times. Nothing in the host asks for that. Per AGENTS.md §4 no bench- or request-specific text goes
  into prompts. Recorded as model behaviour (Qwen4 35B-A3B at High).

### Fact 5: what the model is told about steps left

- With the host-notes switch on (default), a note at 10 and at 3 turns left (`tool_loop.rs:1093`): «N turns are left. If
  the program already does what the request asks on its examples, call finish now; otherwise fix only the most
  important remaining problem, then call finish.» The turn clock (turn N of M on every result) is a switch, off by
  default (`host/crates/host/src/capabilities.rs:164`); whether it was on in this app was not verified (the job's tool
  results are not in the journal).
- The model read the note at turn 191 and kept editing. Not a bug.
- The limit itself: `max_turns` default 80, range 20–200 in Settings (`host/crates/host/src/arc_settings.rs:34`);
  Giuseppe had set 200.

## Choices for the founder (not implemented)

Each would change behaviour, so each would be a Settings switch whose default is today's behaviour.

- **C1. `command_status` waits for new output or the end** (up to `command_wait_s`, as it already does for moved
  commands), instead of returning at once. Cost: a small change in `read_background` (drop the `moved` condition, keep
  the Stop check); a server that never ends costs the wait per look. Saves turns like the 33 empty looks here.
  Recommendation: **yes**, the largest saving for the least change; measure on one long job.
- **C2. A look at a background command does not count as a step.** Cost: the step counter would no longer equal model
  turns, and a model that only polls would never reach the limit (a time cap is excluded by the founder's rule), so it
  needs C1 or a cap on free looks. Recommendation: **no**, C1 removes most of the waste without a second counter.
- **C3. Tell the steps left earlier, or offer only `finish` on the last turns.** The note exists at 10 and 3; the model
  ignored it. Offering only `finish` (and read tools) in the last 2–3 turns forces a delivery the model writes itself.
  Cost: a tool-list change in the last turns (the tool list is part of the cached prompt: one extra reread there).
  Recommendation: **try it as a switch**; with B1 fixed the delivery at the limit happens anyway, so its value is only
  the model's own summary.
- **C4. Lift the step limit.** The founder's rule removes time caps for slow models; the step cap is what ended this
  job. With B1/B2 fixed, reaching it now delivers the work with the facts instead of losing it. Without any cap, a model
  that loops (probe scripts) runs until the person stops it. Recommendation: **keep the cap** (the person already sets
  it up to 200) now that the limit delivers; decide after a live job with B1/B2.
- **C5. Fewer rereads after a look** (beyond B3): run the look on the model's second slot when RAM allows, or keep the
  `recent` rule from leaving 15–22K tokens to reread (turns 29 and 61). Cost: memory, or more slot writes (2.4–5.6 s and
  ~3 GB each). Recommendation: measure after B3 before deciding.

## Not verified

- No live job has run with the fixes; the installed rc.20 is unchanged.
- Whether the turn clock was on in the app during this job.
- The residual cases of the table under fact 6: a command alive past the 10 s wait, an owned API session at a job's
  limit (not tested).
- The slot rule in use: the tests use a stand-in llama-server; no real chat or job ran with 78117cbec, 402d98ded or the
  candidate.
- Why the earlier rc.20 card said «1 command ended with an error» for a passing command (defect 5, first part): not
  examined here.
