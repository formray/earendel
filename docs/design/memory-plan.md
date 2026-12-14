# Memory plan: the host decides what stays loaded

Status: implemented in `host/crates/engine/src/plan.rs` (the budget and the resident set) and
`policy.rs` (every decision), 2026-11-02. Idea from DwarfStar (ds4,
`output/dwarfstar-studio/RAPPORTO.md` §1); no code copied.

## Problem

On final27d (2026-11-02) swap was 19 of 20.5 GB with Heavy loaded, and engine.log shows the
Light/Heavy cycle of LEARNINGS 2026-10-29: «qwen3.6-35b-coding unloaded to make room for qwen3.5-9b
(11.1 GB; 8.4 GB available, 25.4 GB loaded)», then the reverse. The facade's `make_room` asked macOS
how much memory was free. When the Mac swapped because of other apps, the reading said no, and the
two models the chat and the jobs need unloaded each other. The router evicted by itself too:
`--models-max 3` sends the least recently used model away when a fourth one is asked for.

## Footprint

What a model takes (GB, 10^9) is llama-server b11960's own measure at 262144 tokens per slot, q8_0 KV
(`catalog::memory_gb`, LEARNINGS 2026-10-31): Light 11.09, Medium 26.56, Vision 26.73, Heavy
25.35 + 3.61 per extra slot, embedding 3.77 at 4096. It already contains weights, KV and compute
buffers. A file from «Usa per» uses its own measure (`entry_memory_gb`). On disk the weights are Light 5.63 (+0.92
projector), Medium 16.81, Heavy 21.72, Vision 5.03, embedding 2.50.

## Budget (since 2026-12-11: the Mac's own ceiling)

Founder, 2026-12-11: no 256K floor; memory adapts to the Mac it runs on. `budget = Metal's
recommendedMaxWorkingSetSize − the router's margin (2048 MiB)` (`plan::budget_within`, `engine::metal`).
macOS declares how much the GPU may hold; the router's margin is left so the router never evicts by
itself (the 2026-11-02 cycle). `memory_reserve_gb` in `model-engine.json` still overrides: RAM less it,
never above that budget. Where Metal cannot be read, a FIXTURE of 3/4 of the RAM (published llama.cpp
logs show about 70-75 %); only the 64 GiB M2 Max with macOS 27 is measured.

| Mac | ceiling | budget | source |
|---|---|---|---|
| 64 GiB | 55.66 | 53.52 | measured (M2 Max, macOS 27, 81 %) |
| 16 / 24 / 32 / 36 / 48 GiB | 3/4 of RAM | 10.74 / 17.18 / 23.62 / 26.84 / 36.51 | fixture |
| 96 / 128 / 192 GiB | 3/4 of RAM | 75.16 / 100.93 / 152.47 | fixture |

Replaced: the fixed share kept for macOS and the apps (40 %, then 32.5 % with an 8 GB floor). Each
model change moved that line; on 2026-12-11 Qwen4 35B-A3B at 256K with its projector no longer fitted
64 GB by 0.9 GB. What the share protected against, swap with apps open, is judged at each load by
what macOS has free then (below).

A model's cost is llama-server's own dry measure of the main model (`GET /models`,
`memory.max.devices[MTL0]`) plus its picture projector, which that measure leaves out (Qwen4 +0.90,
Inkling 2 Mini +1.51) and its MTP head, which that measure leaves out too (+0.007 GB with `model-draft` for
Qwen4's 2.0 GB head). Both are per-model data in the catalog (`PartCost`: GB, measured or estimate, source and
date). Qwen4's head is measured in a real load (2.85 GB at 256K); every other head is an estimate (its file
× 1.42, Qwen4's ratio), and engine.log names each estimate at start. A model's host part (the router's «Host»
line, outside MTL0) is counted where a real load put it in wired memory: Gemma 4 E4B's per-layer table (3.71 GB
by the router) was, Qwen4's 12.06 GB one was not. Light: 6.0 + 0.72 + 0.15 + 3.13 = 10.0, its real load
(2026-12-11: counted at 6.87, Light beside Qwen4 made the Mac swap 7.5 GB on a picture read). A real cost is
read as the rise of macOS wired memory once the model has answered: right after a load the weights may not be
resident yet.

## Resident set

The working level is the most capable model whose own cost fits the budget with at least
`JOB_MIN_CTX` (64K) (`Catalog::for_budget`); the 5 GB planning margin no longer decides it. Light is
resident beside it when both fit the budget. Per Mac (64 GiB measured, the rest fixtures):

| Mac | resident |
|---|---|
| 16 GB | Light alone (10.0) |
| 24 GB | Gemma 4 12B alone (17.12) |
| 32 / 36 GB | Gemma 4 12B alone + embedding (Light beside it would be 27.12) |
| 48 GB | Inkling 2 Mini at 128K alone |
| 64 GB | Qwen4 35B-A3B at 256K alone, one slot, + embedding (45.13 + 3.77 = 48.90 of 53.52) |
| 96 GB and up | Light + Qwen4 35B-A3B at 256K |

Only 64 GB is measured; the other sizes use the 3/4 fixture, and Gemma 4 12B's and 26B's costs are the router's
measure with estimated heads, not real loads.
| 96 / 128 / 192 GB | Light + Qwen4 35B-A3B at 256K, three slots, embedding (192: Medium too) |

On 64 GB and up Qwen4 35B-A3B and Inkling 2 Mini (Q8_0, 256K, with projector) always fit alone, at
both the measured and the fixture ceiling (`tests/plan.rs`, `qwen4_and_inkling_always_fit_alone_from_64_gb`).

The history of the earlier rule (Light, then Heavy, then the embedding) follows.

Coordinator's choice (2026-11-02, option B): the embedding model is resident only when it fits
after Light and Heavy; otherwise it loads on request. Embedding before Heavy (always warm) would cost
Heavy its second slot on 64 GiB (11.09 + 3.77 + 25.35 = 40.21); it is one line in `Plan::new`.
On the CPU (the default placement) the facade counts it at 0 GB on the GPU budget, as before: its
2.50 GB of weights are file-backed and pageable without swap. The rest, KV and compute buffers, is
≈1.3 GB (3.77 measured on the GPU less the weights): **da misurare dal vivo** (RSS of its
llama-server child minus its file-backed pages, `footprint` or `vmmap --summary`). If it is larger,
count it in `memory_of` for CPU placement. On the GPU it counts 3.77 and waits when it does not fit.
While swap grows it is judged by its whole size on the CPU too (`Model::cpu_gb`, 3.77 with the
margin against the strict figure), and a document's pieces wait for the growth to pass, one at a
time with growing pauses, for at most two swap windows (final28b: each piece refused on the spot,
«servono 0,0 GB», dozens of engine.log lines within seconds).

## The decisions: one rule (since 2026-11-02, `policy.rs`)

Every decision is a pure function of a view (the models: GB, loaded, busy, resident, kept; what
macOS reads; swap's growth) in `host/crates/engine/src/policy.rs`. The facade only builds the view and
carries the decision out. `tests/memory_sim.rs` runs the same functions over recorded memory
timelines and checks eight invariants on every step (below).

**A load fits** when the model (with Light still to load beside a resident) plus the 5 GB margin
is within the reading plus what idle models that may leave free and the loaded models stay within the
budget; or, while swap is steady, it takes the place of idle models at least as large. The reading is the larger of the strict figure (free + file-backed + purgeable pages
less the loaded weights) and macOS's own estimate (`memory_pressure`'s free percentage) while swap is
steady, the strict figure alone while swap grows (final27r: the strict figure said 3.8 GB with macOS at
53 % free and swap still, under eight compilers of other sessions, and Heavy waited). Each figure is
the lowest room outside the engine of the last two minutes (`ROOM_WINDOW`, sampled by the reaper every
tick; each reading recorded with what the engine's models held then, and not recorded within 20 s of
a change of them, `ENGINE_SETTLE`), less what the engine holds now: room that appears for a moment
outside the engine is not room (final27s: during «Riavvia ora» the old app, host and Open WebUI had
quit, the reaper loaded Light into their memory, the new copies took it back, swap +5.9 GB), and what
the engine frees itself counts at once (final27u: a job unloaded Light and Heavy to bring Heavy back
with two slots, and Heavy waited 2 min 15 s on the readings taken before). Swap growing (> 0.5 GB in
the last minute) leaves only the strict figure: it stops a load that figure cannot hold with the
margin, and a model on the CPU whose own size it cannot hold, but not one that fits in it (final27v: swap had grown 0.9 GB before a
job, from nothing the job loaded, and Heavy waited with 36.4 GB free for its 34.0). The same rule holds for every model, Light included: Light is no longer a floor that loads whatever macOS
reads (final27f: 7.6 GB available, swap +6 GB).

**Who may leave**, only when idle and only as many as needed (none when the load would not fit
anyway): models outside the plan, always (a kept one of 20 GB or more only for a larger model);
residents but Light for the person's explicit choice (a preload, or a chat naming Medium); Light for
Heavy when the two do not fit together and Heavy fits alone (Heavy first, final27h).

Since 2026-12-11 the level the person chose is always the one that loads, and Light is the first to
leave its room to it (`Policy::fit_light_last`, two passes). First the other idle models leave,
smallest first. Light leaves only when the level still does not fit beside it. Then the window steps
down at once to the largest measured one that fits (`fit_window`, floor `JOB_MIN_CTX`), and the chat
says so (`Window::note`). Nothing waits, and nothing that left swaps back. Light does not leave for the person's
Medium while swap grows, and the reaper's turn never sends a loaded Light away. When not even the
floor fits, the load is refused with the GB missing («Arc Medium non carica Qwen3.8 27B: mancano 2,5 GB
…»); a loaded level answers meanwhile.

Founder, 2026-12-11 («A, si carica»): «Qwen4 e Inkling devono entrare sempre» wins over «mai swap». While swap is
steady, a load is judged by the larger of the strict figure and macOS's own estimate (`Reading::room`). So with the
person's apps open, Qwen4 or Inkling loads at its planned window when only macOS's figure holds it. macOS then moves
idle apps to swap, never the model. On the 64 GB Mac this cost 1-3 GB of swap per Qwen4 load. The refusal with the
GB missing is for when macOS's figure is short too. While swap is growing, the strict figure alone still decides
(the swap guard, kept). Swap counts as growing when it rose more than 0.5 GB within the last 60 s
(`SWAP_GROWTH_GB`, `swap_window`). The person's level is then refused at once, with the cause and the GB missing
(«Arc Heavy non carica Qwen4 35B-A3B: lo swap sta crescendo (+1,2 GB nell'ultimo minuto) e mancano …»), and no
wait is promised. A loaded level answers meanwhile with that note. Until 2026-12-11 the sentence was «aspetta che
il Mac liberi memoria … si carica da solo appena c'è spazio», with no limit. The plan's reaper still loads a resident
later once swap has been steady for its window; no request waits for that. Test: `qwen4_and_inkling_load_on_macos_figure_when_the_strict_one_is_short_and_refuse_only_when_both_are`.

The level the person chats with (`choose` in facade.rs: their own message, not a job's turn or the
host's internal calls) is kept forever, whatever keep_alive the chat sends, until they choose another
level; the one before then gets the default keep unless the plan keeps it (founder, 2026-12-11).

**Who answers** a request for a model that does not fit: a loaded chat model (Heavy, Light, Medium;
for images one with a projector), else a resident that fits, with a note that opens the answer;
otherwise 503 with the reason. Nothing waits for memory. Light's own requests (the classifier) while
it yields go, without a note, to the chat model loaded in its place, Heavy or the person's Medium, so
they never send that model away.

**Residents later**: the reaper (`Policy::tick`, only while no request runs) loads Light back beside
a loaded Heavy after it has yielded for 5 minutes and fits, else the first kept resident that fits,
Light first. At a start where Light and Heavy do not fit together but Heavy fits alone, Light yields
before it loads. A resident that waits says «aspetta che il Mac liberi memoria» for 10 minutes
(`WAIT_MAX`); then the note says the resident model answers «finché non si libera memoria».

**Notes** print the decision's own numbers: GB needed and GB left (the smaller of the budget's room
and the reading's less the margin), so needed > left whenever memory refused; while swap grows the
note says so too («lo swap è cresciuto di N GB»). engine.log prints the same sentence.

**Heavy's slots** at a load (`policy::heavy_slots`, used by the facade's `planned_slots` and the
simulator): as many as fit in the settled strict figure beside Light still to load and the margin, and
one while swap grows (final27v: Heavy loaded with two slots right after swap grew, and ran a job under
held pressure for 11 minutes).

**Held pressure** («warn» or worse for 30 s, `relieve_pressure`) unloads an idle Heavy with two slots
to come back with one. A busy Heavy is not cut: it unloads the moment its running requests end, and
requests for it that arrive meanwhile wait for that, then load it with one slot (final27v: a job kept
it busy, and the step-down came after 695 s).

Unchanged and outside the policy: a developer job holding Light out under pressure (`job_open`), the
documents model on the GPU only when it fits (`place_documents_model`), «Libera memoria».

### Invariants the simulator checks

Timelines: idle Mac, the founder's apps (≈23 GB beside Light by the strict figure, 44.6 by macOS's),
the same apps with macOS's figure tight, apps growing during a job, Docker at start (25.9 GB
available), compile load (final27r: strict 3.8 GB, macOS 36.4, swap steady), two app restarts with the old
copy's memory free for a moment (final27s), swap full but steady,
swap growing, memory going up and down, a job that unloads Light and Heavy to bring Heavy back with
two slots (final27u), the same job after swap grew 0.9 GB with 36.4 GB free by the strict figure
(final27v). The simulator takes macOS's figure as memory that can be used
without swap; only live use can confirm that. Requests:
chats on each level, the classifier, a job with chats during it, a document, an image, a cloud chat,
Verifica, held pressure.

1. No load grows swap; while swap grows, a load leaves the margin by the strict figure alone, a
   model on the CPU by its own size.
2. No model serving a running request is unloaded.
3. Light and the working level swap roles at most once per change of memory or of the level the
   person chose (since 2026-12-11: a choice of Medium moves Light once more); Light's calls never send
   away the chat model the person is using.
4. Every note's numbers are the decision's and say why.
5. Every request is answered in its step; a resident's note stops saying «aspetta» after `WAIT_MAX`.
6. The person's explicit choice loads whenever it fits once the idle models left, Light last (since
   2026-12-11; Light stayed before).
7. Heavy, asked by a request, never waits when the memory outside the engine has been the same for
   `ROOM_WINDOW` and Heavy fits once the idle models leave (final27u); while swap grows, by the strict
   figure (final27v).
8. Heavy loads with a second slot only while swap is steady and the strict figure leaves the margin
   beside it (final27v).

Each invariant was checked against a mutation of the policy back to an old behaviour (Light always
loads, growth ignored, waits forever, busy models evicted, the explicit choice unable to unload, the
note printing the budget, Light reloaded under Medium, Light returning without Heavy, swap growth
stopping every load, two slots while swap grows): each breaks it. The step-down of a busy Heavy is
the facade's (`held_pressure_steps_a_busy_heavy_down_as_soon_as_its_running_request_ends`).

## Router flags and host decisions

| Today | With the plan |
|---|---|
| `--models-max 3`: the router evicts the LRU model at the fourth | `--models-max 0` (no count limit): only the host unloads |
| `--models-memory-margin 2048` | unchanged; since 2026-12-11 the budget is Metal's ceiling less this margin, so the guard is never reached |
| keep_alive per request (`facade.rs`) | unchanged; Light and Heavy are kept forever, so the reaper never takes them |
| Heavy's slots from 55 % of RAM, then the reading at load | the plan's slots are the cap; the reading at load may still lower them (`heavy_slots_available`) |
| `make_room` reading-based for every model | one rule for every model: the reading and the budget (`policy::fit`) |

## mlock for Light

llama-server b11960 has `--load-mode mmap+mlock`. A spare router (port 47399, no weights loaded)
accepted `load-mode = mmap+mlock` in a model's preset section and passed it to the child. Light
gets it by default (`mlock_light: false` turns it off). macOS's memlock limit is unlimited. When a
Light load fails, the engine writes the preset again without mlock and retries once. This keeps
Light's 5.6 GB of weights out of swap, the cause of the 14 s first answer. It also takes those
5.6 GB from what macOS can page. Not measured live yet.

## What must be verified live

First: with macOS's figure deciding, Light and Heavy both load beside the founder's apps and under
compile load; watch swap and held pressure for a session (final27h: pressure held at «warn» with both
loaded at two slots). If swap grows after such loads, the stop prevents the next load but does not
undo this one: then lower the share of macOS's figure that counts.

Swap growth over a session with the founder's apps (Light yields, Heavy alone, no swap growth at
start); the classifier on Heavy (target ≈2 s); a Medium chat replacing the idle Heavy and Heavy back
after Medium's keep_alive with no Light reload in between; Docker on at start: Light answers with the
note, «finché non si libera memoria» after 10 minutes, Heavy loads by itself once Docker stops; a
document attached with swap growing waits for it to settle, and loads at once when the strict figure
holds the documents model's 3.77 GB with the margin;
`vmmap`/`footprint` of Light's process shows the weights wired.
