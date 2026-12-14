# The host's steering in the developer job: inventory and switches (2026-12-09)

Branch `claude/rules-audit-switches-5e52e7` (0.5.0-rc.1 line), ported to `ai/rules-audit-switches-rc14` on
0.6.0-rc.14 (53ffd057d); §10 lists what rc.14 added. What the Rust host adds to a developer job on top of
the request and the tools: notes appended to tool results, refusals, stops, reminders and sentences
in the opening (system prompt). Each item has where it lives (paths under `host/crates/job/src/`
unless said otherwise; line numbers at commit 40cbc4719), what it does, when and why it was added
(`git log -S` on its text or constant) and its family. On the rc.14 branch the same code sits a few lines
lower or higher; search for the quoted text.

Six families, each with one switch on the Capacità page («Regole del lavoro»), default **on** (today's
behaviour). Off means that family's steering is not sent and does not act; nothing else changes.

| Family | Settings label | `developer-settings.json` key | `EARENDEL_RULES_OFF` name |
|---|---|---|---|
| Host notes (advice) | «Note del host» | `rule_host_notes` | `host_notes` |
| Edit refusals | «Rifiuto delle riscritture» | `rule_edit_refusals` | `edit_refusals` |
| Plan reminders | «Promemoria del piano» | `rule_plan_reminders` | `plan_reminders` |
| Stop rules | «Regole di arresto» | `rule_stop_rules` | `stop_rules` |
| Sentences born from single cases | «Frasi nate da casi singoli» | `rule_opening_cases` | `opening_cases` |
| One rework after delivery | «Una correzione dopo la consegna» | `rule_rework` | `rework` |

A family is off when the file has `"rule_<name>": false`; absent or `true` is on. The environment
variable `EARENDEL_RULES_OFF` (`all`, `none`, or a comma list of the names above) wins over the file
and hides the switches on the page; it is how the bench (whose runner does not read the settings
file) runs an arm. Code: `harness_rules.rs` (families, opening removals, the `write_file` text),
`developer_job.rs` (`ClassAttrs.rules`, `Job::rule`), host `developer_settings.rs::rules_at`,
`task_loop/runtime_env.rs::configure_job`, `capabilities.rs`. Tests: `tests/harness_rules_off.rs`
(one per family plus the environment value), `harness_rules.rs` unit tests (every opening removal is
found at every terminal level, with and without web and with the small toolset), host
`capabilities::tests::the_rule_switches_write_what_the_job_reads`.

## 1. Host notes (family `host_notes`)

Advice appended as `[host]` notes or extra fields on a tool result. Off: none of these is sent.

| Where | What it says / does | Added | Case |
|---|---|---|---|
| `tool_loop.rs:1057-1060` | «N turns are left …» at 10 and 3 turns left | 4081ab0a6, 2026-10-23 | native test 0.2.6: a correct badge-hours script kept being polished (32 commands, 14 rewrites) until the turn limit, never delivered |
| `tool_loop.rs:1478-1479` | quiet note: every check passed and the last turn changed no file, «call finish now» | 44d583dae, 2026-11-30 | board-games job kept re-running passing checks |
| `tool_loop.rs:1499-1500` | «Your last N turns changed nothing …» warning two turns before the no-progress stop (needs Stop rules on too) | 144cb8f72, 2026-11-26 | collaudo-f72833bb e4/e5 |
| `tool_loop/guarded_calls.rs:248` | restored-check advice: you restored a version already checked, the result is cached | 63ed68f97, 2026-12-02 (from Codex, c433f0c20) | commit gives no case; cached results surfaced when a project version returns |
| `tool_loop/guarded_calls.rs:393` | `same_failure`: «Same failure as your run in turn N …» | 992f3fd90, 2026-11-25 | the 915 s server job: node_test failing with identical output |
| `tool_loop/guarded_calls.rs:439` | `reflect` every 3rd failing check in a row: «Stop editing for one turn: list 3 to 5 causes …» | 82250ab75, 2026-10-20 (port dd7aa6318, 2026-10-25) | no single case: copied from OpenHands' troubleshooting rule |
| `tool_loop/guarded_calls.rs:459` | undo `note`: «The project files are now exactly as they were in turn N …» | 37afd4307, 2026-10-20 | 13 of 15 runs looped on the same edits |

## 2. Edit refusals (family `edit_refusals`)

| Where | What | Added | Case |
|---|---|---|---|
| `tool_loop/tool_policy.rs:10` `EDIT_REQUIRED_LINES = 40` and `tool_loop/rework.rs:122` `rewrite_refusal` | a `write_file` that rewrites a file the project had before (or any file after rework) of 40+ lines is refused at first (`edit_required`); one gate for the late refusal and `refuse_rewrite_early` | f6d4811b0, 2026-11-24 | tempi-lavori: a whole-file rewrite cycle took 82 min |
| `tool_loop/tool_policy.rs:16` `LONG_REWRITE_REFUSALS = 3` | after 3 refusals the rewrite goes through | 83e6e93d7, 2026-11-26 | twelve refusals in a row on one file |
| `tool_loop/project_files.rs:36` `file_of_the_shown_run` | refuses once to delete the file the delivered example run needs | e6db3ef9b, 2026-11-26 | collaudo-unica: sample.txt deleted, its command delivered |
| opening `<how_to_work>` 3, lines 47-51 of `jobs_texts/tools_tool_instruction.txt` | «A file the project had before this job … is refused at first …» | f6d4811b0 | as above |
| `write_file` tool description | the refusal sentence; off: «Create a file, or rewrite a whole file. For a few lines of an existing file, apply_edit is shorter.» (`harness_rules.rs::WRITE_FILE_FREE`) | f6d4811b0 | as above |

## 3. Plan reminders (family `plan_reminders`)

| Where | What | Added | Case |
|---|---|---|---|
| `tool_loop/render.rs:110` `PLAN_REMINDER_CALLS = 3`, `tool_loop/guarded_calls.rs:98` `remind_plan` | `plan_reminder` field on a result after 3 calls without `update_plan` | ea56b4cce, 2026-11-27 | six todo steps never updated: the chat showed «Plan · 0 of 6 done» while tests passed |
| `tool_loop/dispatch.rs:443` | `update_plan` note «Mark the step you start now as doing» (the «Only one step can be doing» correction always stays: it says what the host changed) | ea56b4cce | as above |
| opening item 0, line 34 | «0. Plan first: call update_plan …» | 82250ab75, 2026-10-20 | no single case: copied from Claude Code's plan tool |

## 4. Stop rules (family `stop_rules`)

| Where | What | Added | Case |
|---|---|---|---|
| `tool_loop/guarded_calls.rs:287` repeat guard (`calls_seen`) | a call identical to one already answered on the same files returns `repeated_call` instead of running | 37afd4307, 2026-10-20 | 13 of 15 runs looped |
| `tool_loop/tool_policy.rs:313` `NO_PROGRESS_TURNS = 8`, `tool_loop.rs:1491` | 8 turns in a row that change nothing (refused or repeated) end the job and deliver the files | 144cb8f72, 2026-11-26 | collaudo-f72833bb e4/e5 |
| `tool_loop/tool_policy.rs:317` `QUIET_TURNS_AFTER_PASS = 4`, `tool_loop.rs:1462` | after green checks, 4 quiet turns that change no file deliver the work | 44d583dae, 2026-11-30 | board-games job |
| opening item 6, lines 66-67 | «Never repeat a call whose result you already have …» | 37afd4307 | as above |

## 5. Sentences born from single cases (family `opening_cases`)

Opening sentences each written after one job went wrong. Off: removed (item 6 is renumbered 5).

| Where (`tools_tool_instruction.txt`) | Sentence | Added | Case |
|---|---|---|---|
| item 5, lines 55-64 | run every example, compare character by character; a realistic sample with other headers, `;`, decimal commas; local time | 37afd4307 / 35309e354, 2026-10-20 (0.2.4) | 0.2.3 native test: headers read literally; a clock shown in UTC |
| `<quality>` line 75 | «"Learns from data" means parameters fitted on data …» | cea16443b, 2026-10-20 (0.2.3) | 0.2.2 native test: a «learns from data» request became a moving average |
| `<quality>` lines 83-84 | identifiers and codes stay text: leading zeros | a2e13fcd4, 2026-12-04 | the commit names no job (non verificato which run lost the zeros) |
| `<finishing>` lines 100-103 | «Passing runs are enough: … call finish in that turn …» | dffe08901, 2026-11-30 | live test 2026-11-30 item 7: a JPEG-renaming script took 34.1 min and 26 calls for a 9 KB main.py |

## 6. One rework after delivery (family `rework`)

| Where | What | Added | Case |
|---|---|---|---|
| `tool_loop/tool_policy.rs:595` `REWORKS_PER_JOB = 1`, `tool_loop/rework.rs:61` `rework_allowed` | when the host's mandatory build/tests fail at finish, the job goes back to the model once | d6ecce4b1, 2026-11-24 | live spinning top: done at 10.5 min, delivered at 57 (three good finishes refused) |

Off means **zero** reworks: the delivery carries the failing facts and the person iterates in the
chat (founder decision 2026-11-25). It does not mean unlimited reworks.

## 7. Guards that stay out of the switches (safety and correctness)

Not switchable: turning them off could harm the person's Mac or files, hang a job, or lose the
model's turn without a word.

- `developer_tools.rs:18` `MAX_TURNS = 80` and the job deadline.
- Degenerate stream: `model_repeating` and `engine_silent` (`core/src/ollama_stream.rs:33`, handled at
  `tool_loop.rs:1145-1155`); three identical engine failures end the job.
- `developer_tools.rs:229` `NO_TOOL_STREAK_LIMIT = 3`; the cut-off streak of 3.
- `tool_loop/tool_policy.rs:255` `SOURCE_REFUSALS = 3`; sandbox, path and read-only checks
  (`source_readonly`, `restricted_file`, `read_only_host_support`).
- `run_only` and `RUN_ONLY_NOTE` (`developer_tools.rs:864`, sent at `tool_loop.rs:1027`): a request
  that only asks to run something must not change files.
- Notes that report what happened to the model's own turn (it would otherwise not know its turn was
  dropped): timeout `tool_loop.rs:1108`, repeating/engine silent `:1148-1150`, thinking budget `:1169`,
  host failure `:1207`, cut off `:1321` and `:1443`, «No tool was called» `:1369`.
- The person's corrections during the job: `tool_loop/progress.rs:172` sends «The person wrote in the chat while
  you work: «…»» on the next tool result. (`progress.rs:180` `host_note` and `:187` `append_host_note` are the
  wrapper and its helper that every note above goes through: they put `[host] <note>` at the end of the last tool
  result, so the prompt prefix stays stable.)
- Helpers (`delegate`, builder parts) run their tool calls through the parent job (`call_tool_for_helper`), so the
  switches reach them; their own 10-turn loop keeps its «2 turns are left … call report» line
  (`developer_subagent.rs:423`), part of the helper's report contract, not switched.

Not switched and not guards, listed for completeness (facts, not steering): `MEDIA_NOTE`
(`tool_policy.rs:274`) and the `<verification>` blocks in `conversation.rs`, `stray_note`,
`program_after_edit`, `diagnostics`, `listen_note`, `still_open`, the terminal's `host_note` fields in
`commands.rs` (what the sandbox or the registry answered). `second_implementation` is no longer a
refusal on `main`.

## 8. Settings that were environment-only

| Variable | Now | Settings |
|---|---|---|
| `EARENDEL_BRIEF` | file key `"brief": true`; env wins | switch «Brief prima del lavoro», default off |
| `EARENDEL_TOOLSET=small` | file key `"toolset": "small"` (already read); env wins | switch «Strumenti ridotti», default off |
| `EARENDEL_RULES_OFF` | new, see above | the six switches |
| `EARENDEL_MAX_CALLS_PER_TURN`, `EARENDEL_ACTOR_THINK_TOKENS`, `EARENDEL_JOB_THINK_LEVEL` | unchanged: env plus file key | not switches (numbers or levels, not on/off) |
| `EARENDEL_THINKING_BUDGET` | engine; file key `thinking_budget` | not a switch |

`EARENDEL_PHASE_REASONING` is not on `main`. `EARENDEL_AGENT_OFF` is the chat agent's, not the job's.

## 9. Measurement (A/B)

**Non misurato (2026-12-09).** The coordinator held every long model run until 0.6 rc.13 is delivered, and
another session holds the engine for its own runs. Ready to run, in alternating single passes, each under the
shared GPU lock and only with `/api/ps` and the process list free:

```bash
# the runner, built once and copied, so both arms run the same binary (CARGO_TARGET_DIR is on the external SSD,
# so run_rust's default host/target/release path does not exist: name the binary)
export CARGO_TARGET_DIR="/Volumes/M2 990 PRO/Earendel-targets/rules-audit"
(cd host && cargo build --release -p earendel-job --bin earendel-job-runner -p earendel-data --bin earendel-migrate)
export EARENDEL_JOB_RUNNER="$CARGO_TARGET_DIR/release/earendel-job-runner"
python3 bench/quick/run.py --model qwen3.6:35b-coding --expect-quant Q8_0 --label rules-on
EARENDEL_RULES_OFF=all python3 bench/quick/run.py --model qwen3.6:35b-coding --expect-quant Q8_0 --label rules-off
```

The shared turn file the coordinator named for tonight's model runs is
`~/Library/Application Support/Claude/side-session-notes/local_67a0b25e-a1aa-4b91-bec2-a2d504b5d3b1/gpu-lock.txt`
(take it with `set -o noclobber`); `/api/ps` and the process list also catch sessions that do not use it. The
migration runner must sit beside the job runner (`earendel-migrate`, same folder): verify before the first pass.

three passes per arm (k = 3, 12 tasks, about 2-4 h per arm at Qwen4's measured 1.2-4.9 min a task), then
`compare.py rules-on rules-off` with the bench-k3 paired comparison. If all-off scores no lower in L3 and is faster
or uses fewer tokens, measure each family off alone; if it scores lower, find the family responsible. No default
changes before that.

## 10. Added on the 0.6 line (rc.14), not switched

Read in the diff from the 0.5.0-rc.1 base to 53ffd057d. None is a rule born from one case: they report what a tool
did or how to call it, so they stay out of the families, like the reports in §7.

| Where (rc.14) | What | Why not switched |
|---|---|---|
| `tool_loop/commands.rs:632` | «It is listening on port … waiting for visitors, so the host moved it to the background…» | Reports what the host did with a server command; without it the model does not know its command still runs. |
| `tool_loop/commands.rs:365`, `tool_loop/observation.rs:34` (`OPEN_WEB_PORT`) | check_web can open `http://127.0.0.1:PORT/` of the background server | How to call a tool (usage), not advice. |
| `tool_loop/tool_arguments.rs:94` | «`key` is …; … is not. Send the call again…» | Error report of a rejected argument. |
| `tool_loop/conversation.rs:174`, `:177` | ARC.md and the project's AGENTS.md / CLAUDE.md in the opening | Founder decision of 2026-12-08: every job reads them. |
