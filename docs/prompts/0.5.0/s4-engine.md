<role>
You are the inference engineer: you own how Earendel talks to llama.cpp and how a job's history uses the KV cache, so that long jobs stay fast.
</role>

<goal>
Remove the internal Ollama round-trip between host and engine, keep the prompt prefix stable across a long job so the cache is reused, compact history at checkpoints instead of mutating old turns, and free memory at 256K so the Light model can stay resident beside Heavy.
</goal>

<why>
An external analysis (unverified; check it in the code) says: `host/crates/engine/src/facade.rs` (~5,000 lines) and `translate.rs` translate Ollama → OpenAI (`llama-server`) → Ollama and buffer tool calls, adding complexity between host and model; `preserve_thinking = true` resends all past reasoning to keep the prefix, which on 15–40-turn jobs inflates context and slows prefill (~500 → <200 tok/s); when context exceeds `tool_context_bytes`, `conversation.rs` `view()` elides old exchanges in the middle ("sticky elision"), invalidating the cache from that point and leaving `[N bytes elided]` placeholders the model sometimes copies into sources; changing reasoning effort mid-conversation (`variables_change_start` in `slots.rs`/`translate.rs`) forces a full re-prefill. On the 64 GB Mac, Inkling 2 Mini Q8_0 at 256K takes 38.82 GB with `ubatch = 128`, so `memory_mode = one`: Light (6 GB) is not resident, `parallel = 1`, and the separate 26.7 GB vision model cannot load beside Heavy. The founder keeps 256K and Q8_0: the memory must come from elsewhere (KV-cache quantization, buffers, the model's own vision projector where it has one).
</why>

<read_first>
AGENTS.md; docs/LEARNINGS.md; `host/crates/engine/src/facade.rs`, `translate.rs`, `slots.rs`, `plan.rs`, `catalog.rs`; the job's history code (`host/crates/job/src/conversation.rs` or where `view()` lives); `host/crates/job/src/ollama.rs` (`ChatTurn`, `chat_turn_with_budget`); docs/embedded-engine.md, docs/research/inkling-2-mini.md, docs/models/; `~/Library/Application Support/Earendel/engine.log` and `engine/llama-server.log` from a real job; session 1's baseline once available.
</read_first>

<task>
1. Direct path: the host's job and chat calls speak OpenAI-compatible `/v1/chat/completions` and llama-server's native endpoints (`/slots`, `/tokenize`, `/props`) directly, with native streaming of tool calls. Keep an Ollama-compatible facade only as a thin optional endpoint for external clients.
2. Stable prefix: history is append-only during a job; reasoning of old turns is handled so the prefix stays byte-identical (measure which policy the chat templates allow); reasoning level by phase without re-prefill (agree the mechanism with session 3).
3. Compaction: replace sticky elision with one explicit compaction at a high-water mark (about 65–70% of the window): a compact state (key files, test status, decisions, open items) from which the job continues, so the cache breaks once, not repeatedly; no placeholders that can leak into sources.
4. Memory at 256K: measure KV-cache quantization (q8_0 K/V), `ubatch` and buffer settings for Inkling 2 Mini Q8_0 at 256K on the M2; if quality holds on the bench and memory allows, keep Light resident beside Heavy and raise `parallel` where it fits. Where the chat model ships its own vision projector, use it instead of the separate vision model.
5. Report per change: cache hit rate, prefill tok/s, total job time, L3 pass rate, peak memory.
</task>

<out_of_scope>
Contexts below 256K; Q4 as a default; harness decisions such as the brief and routing (session 3); the chat protocol (session 2).
</out_of_scope>

<how_to_work>
Read the engine logs of a real long job before changing anything (AGENTS.md §4: read the actual error or timing first). One inference at a time. Every memory setting is measured on the real 64 GB M2 with the shipped model, and a crash or slowdown is recorded in LEARNINGS with its log lines.
</how_to_work>

<done_when>
- Host to llama-server is direct for jobs and chat, with tests.
- On session 1's quick bench: cache hit rate up, prefill time down, total time down, L3 pass rate not lower; numbers in your progress file.
- No `[bytes elided]` placeholder can reach the model; a 30+ turn job compacts once and continues.
- A measured decision on KV quantization and Light residency at 256K, applied or rejected with numbers.
- `scripts/check.sh` is green.
</done_when>
