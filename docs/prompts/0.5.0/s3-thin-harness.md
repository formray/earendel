<role>
You are the engineer who makes Arc reach useful work sooner by moving decisions from host heuristics to the model, without lowering what jobs deliver.
</role>

<goal>
Cut the time from a person's request to the first useful action and the turns wasted on host friction: planning happens inside the job's own conversation, pre-routing becomes a simple choice, editing tolerates small mismatches, refusals stop punishing capable models, and the toolset is tried smaller. Every change is kept only if session 1's quick bench shows it faster without a lower L3 pass rate.
</goal>

<why>
Measured tonight on RC7: the separate brief call (`make_brief` in `developer_brief.rs`, a strict-JSON call before the tool loop with its own system prompt, so it does not warm the loop's KV cache) cost about 4 minutes before the first line of code, and in builds b14–b15 it never finished (31 minutes of reasoning at Inkling's lowest level; fixed in b16 by a 4,096-token thinking allowance). An external analysis (unverified; check it in the code) adds: `chat_agent.rs` (~3,000 lines) and `developer_intent.rs` (~2,700 lines) classify requests with bilingual regexes before the model sees them, and most live failures in late November were a wrongly imposed contract or route (a music tool forced into a Python CLI, Lua packed into a Python project, "draw a chart" forced to HTML); inside the loop, rules such as refusing `write_file` rewrites over 40 lines, `second_implementation`, `MAX_CALLS_PER_TURN = 4` and several `finish` gates were patches for weaker Q4 models and now cost turns; `apply_edit` accepts only exact matches and a 26B model retried it 9 times at ~40 s each.
</why>

<read_first>
AGENTS.md; docs/LEARNINGS.md (all of it: many rules here were paid for); `host/crates/job/src/developer_brief.rs`, `texts/brief_instruction.txt`, `jobs_bridge.rs` (`BRIEF_THINK_TOKENS`, `planning_reasoning`); `tool_loop.rs` and `tool_loop/` (`rework.rs`, `finish.rs`, `tool_policy.rs`); `jobs_texts/tools_tool_instruction.txt` and the tool table; `host/crates/host/src/chat_agent.rs`; `host/crates/core/src/developer_intent.rs`, `developer_contract.rs`; docs/technology-choice-2026-12-02.md if present; session 1's progress file and bench (`docs/0.5.0/`) once available.
</read_first>

<task>
1. Planning inside the job: remove the separate brief call as a mandatory step; the actor plans in its first turn (its `update_plan`), in the same conversation, so the cache is warm from the first token. Keep what the brief protected (the original request always wins; questions only when truly blocking, through `ask_person`).
2. Pre-routing: reduce it to the decision the model cannot make alone (answer in chat vs. work with the project's files); stop pre-assigning language, delivery format and mandatory checks before the model has read the request. Keep the founder decision that the host does not judge deliveries.
3. Reasoning by phase: give mechanical turns (reading a file, rerunning a test, calling `finish`) less reasoning than planning turns, in a way that does not invalidate the KV cache (coordinate with session 4, which owns the engine translation; agree the mechanism in your progress files).
4. Editing: a tolerant edit (line-anchored or whitespace-tolerant, with a clear failure message that shows the current text) instead of exact-only `apply_edit`.
5. Refusals: remove or relax rules that exist only for weaker models (rewrite refusal, per-turn call limits, `finish` gates that duplicate the host's mandatory build and tests); undo and the journal protect the person instead.
6. Toolset experiment: a smaller set (read with line numbers, edit, write, search, shell with background runs, web search/fetch, view image, ask the person) offered behind a setting; measure it against the current set.
For each step: failing test first where behaviour changes, then the change, then the quick bench subset.
</task>

<out_of_scope>
The engine, translation and KV-cache mechanics (session 4); the workspace (session 5); the chat UI (session 2 and later); context below 256K; any host judgement of deliveries.
</out_of_scope>

<how_to_work>
Never write a bench task's content into prompts, tool descriptions or host instructions (AGENTS.md §4). Test whole paths with unseen requests through the app as a person would, at least five differently worded ones, before calling a step done. When a measurement contradicts the analysis, believe the measurement and record it in LEARNINGS.
</how_to_work>

<done_when>
- Each kept change has a test and a bench comparison against session 1's baseline in your progress file: time to first write and total time lower, L3 pass rate not lower.
- Rejected changes are recorded with their numbers.
- Five unseen chat requests reach the right path and deliver, on the M2.
- `scripts/check.sh` is green.
</done_when>
