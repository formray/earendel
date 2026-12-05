# Job context: what the developer job's tool loop does with a long transcript

Status: 2026-11-02, after the DwarfStar (ds4) study, idea 5 (`output/dwarfstar-studio/RAPPORTO.md` §5).
Code: `host/crates/job/src/tool_loop.rs` (`view`, `render_state`, `run_turns`),
`host/crates/job/src/developer_tools.rs` (budgets).

## What the loop does today

Updated 2026-12-04 (0.5.0 session 4): one compaction replaced sticky elision, the drop and the hard pass.
Code: `host/crates/job/src/tool_loop/conversation.rs` (`view`), `tool_loop/render.rs` (`compact_state`).

- **Transcript.** `opening` (system + request) plus one *exchange* per turn: the assistant message with
  its tool calls and one tool message per call, stored once, never shortened afterwards.
- **View budget in bytes.** `TOOL_CONTEXT_BYTES` 144 KiB per 65,536 tokens of context. Every model now
  runs at 262,144 tokens (`MODEL_NUM_CTX`, 2026-10-29), so the view may grow to **576 KiB**.
- **High-water mark in tokens.** After each actor turn the loop keeps its prompt + cached + output
  tokens (`dt::turn_context_tokens`). Past 68 % of the model's context (`COMPACT_AT`), or over the byte
  budget, the next view compacts.
- **Compaction.** The oldest exchanges fold into one host message built from host state, without a
  model call: files written in the job, the last runs with their exit codes, the current plan, the
  person's corrections in order, the model's last note. Folding goes on until the view is within 40 %
  (`COMPACT_TO`) of the byte budget and, past the token mark, within 40 % of the context (the view's
  bytes scaled by the tokens just measured), so the next turn is under the mark. The newest exchange is
  never folded. Between compactions the view only grows, so the engine's cache holds; a compaction
  re-reads once from the end of the opening.
- **Failure.** Still over budget with only the newest exchange left: `project_context_too_large`.
- No `[N bytes elided]` call or `[earlier result shortened]` result is built any more; `write_file`
  still refuses that marker as file content (`placeholder_content`).
- **Per-tool caps.** `read_file` 32 KiB (`READ_LIMIT_BYTES`, setting `read_limit_kb`) with
  `truncated`; documents in pages (`READ_CHARS`); web pages in parts with `next_from`; command and
  check output as head + tail excerpts of 16,384 bytes per stream (`OUTPUT_EXCERPT_BYTES`; a failed run centred on its error), failures focused
  (`FAILURE_FOCUS_BYTES` 6,144); step diffs 3,000 bytes. **No cap on the tool message as a whole**:
  a tool without its own cap (connector, delegate, rea, observe_app, check_web) goes into the
  transcript at any size.
- **Output per turn.** 16,384 tokens (`ACTOR_OUTPUT_TOKENS`), thinking budget 16 KiB.

## What past jobs measured

Sources (read only): 397 `history.json`/`evidence.json` files with per-turn `context_bytes` in
`output/` and `~/Library/Application Support/Earendel/Projects/*/.earendel-jobs/`; 5,449 tool messages
in 110 `transcript.json`; 227 journals (they keep only result summaries, ≤ 263 bytes, so they say
nothing about sizes).

| Measure | Value |
|---|---|
| Largest view of a job, median / p90 / max (all 397) | 38,751 / 138,698 / 147,447 bytes |
| Largest view, jobs since 2026-10-29 (576 KiB budget, 7 jobs) | median 72,368, max 146,852 bytes |
| Largest prompt the engine read (`prompt_eval_count`, 4,792 turns over 20 KB) | 56,632 tokens (p99 49,078) |
| Bytes per prompt token, min / p10 / median | 2.41 / 2.86 / 3.27 |
| Tool message size, median / p99 / max | 180 / 20,932 / 34,034 bytes (max is a `read_file`) |
| Jobs ended by `project_context_too_large` | 1 (2026-10-16, `u04-tools-heavy`, old 64 KiB view, 35 turns) |
| Most turns in one job | 80 (the turn limit) |

The 147 KB maxima are jobs from before 2026-10-29 that sat at the old 144 KiB budget and elided.
The peak prompt, 56,632 tokens, is **22 %** of 262,144.

## ds4-agent's mechanisms against these numbers

| ds4 | Here | Decision |
|---|---|---|
| Soft compaction at 85 % of context or < 8,192 free tokens, with a model-written summary and a verbatim tail | Sticky elision at 576 KiB ≈ 180K tokens at the median 3.27 bytes/token (≈ 69 % of context), elided messages keep the facts the host needs | **Not adopted.** Real jobs peak at 22 % of context and never reach either threshold; a summary turn costs minutes of Heavy time and can lose facts (ds4 validates it with two manual runs). Revisit if a job's prompt passes 150K tokens. |
| Hard compaction when a tool result does not fit: compact, retry once | The view fails with `project_context_too_large` once the 6 newest exchanges alone exceed the budget (6 × 4 calls × 32 KiB reads = 768 KiB can) | **Adopted, without a model call**: before failing, elide and then drop the newer exchanges too, always keeping the newest whole. |
| Tool output capped at 128 KiB | Per-tool caps only | **Adopted**: every tool message is cut to 128 KiB (head + tail with the omitted byte count), a safety net under the per-tool caps. Real results never came near it (max 34 KB). |
| `read` in bounded chunks with `more` | `read_file` 32 KiB with `truncated`, documents in pages, web pages with `next_from` | Already present. |
| System-prompt reminder appended every 50,000 tokens | Opening never rewritten; the drop note carries the plan | **Not adopted**: no job has gone past 57K tokens, so a reminder would fire in almost none, and adding one later is cheap. |
| Summary prompt that forbids tools; the loop cuts a tool call | No summary turn | Not needed without a summary turn. |

## What changes

1. `developer_tools::TOOL_RESULT_MAX_BYTES` = 128 KiB and `capped_tool_result`: a tool message over it
   keeps its head and tail and says how many bytes were omitted and to read again in smaller parts.
2. `view()` hard pass: after the soft pass and the drop, if the view is still over budget, the newer
   exchanges are elided and then dropped, oldest first, the newest exchange kept whole; only if the
   newest exchange alone does not fit does the job end with `project_context_too_large`.

Both keep the prefix rule: earlier messages are only replaced by their elided form or dropped,
in batches, never rewritten.

## Risk to watch

At the lowest measured density (2.41 bytes/token) a full 576 KiB view is ≈ 245K tokens, and with the
16,384-token output budget that is ≈ 261K of 262,144. No job has come close (peak 57K), but a job that
reads many dense files could. Measure `prompt_eval_count` on the first job whose view passes 400 KB.
