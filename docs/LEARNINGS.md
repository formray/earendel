# Learnings — durable project memory

Read all of this before working. Append new entries at the top of their section with date
and evidence. Correct an entry that turns out wrong instead of adding a contradicting one.

## 2026-12-12 — A model's own tests are not a look at the screen: a game job passed its tests while unplayable

- Qwen4 35B-A3B (High, rc.20) built an 8-bit canvas game whose 21 Node tests passed while the real screen was almost
  black, the player and pedestrians not visible and the menu over the logo; its tests teleported the player. Asked to
  look at real screenshots, the same model made a readable three.js game; checked with real key presses, one of its
  three missions was close to unwinnable and could not be retried. Evidence: docs/plans/rc20-live-game-job-2026-12-12.md.
- Asked to prove a fix by playing with real keys, it spent about 45 of its remaining minutes rewriting its own play
  script (8 runs, each with a `sleep` of 60–180 s); at step 65 of 80 it had not delivered, and the round was stopped by
  hand at step 68 at the founder's request. A job that must
  verify a game needs a ready way to play it, not a script the model writes from nothing each time.
- An OCR helper can sit idle inside Vision (ANE semaphore wait) on a warm call; its limit is sized for the cold
  compile (301 s), so one stuck image costs five minutes of a job.

## 2026-12-11 — llama-server's memory measure counts the main model only; macOS says what the GPU may hold

- The router's dry measure (`GET /models`, `memory.max.devices[MTL0]`, b12977) is `common_measure_memory` over the
  main model alone. It does not count the picture projector: Qwen4 measured 41.370 GB with and without `mmproj`,
  Inkling 2 Mini 39.055 with and without. It does not count the MTP head either: Qwen4 measured 41.377 with
  `model-draft` against 41.370 without, though the head's file is 2.0 GB. A real load put the head at 2,720 MiB.
  Add the projector and the head to the catalog's costs yourself (per model, `PartCost`, with source); never take the
  router's figure as the whole footprint.
- Metal's `recommendedMaxWorkingSetSize` is the ceiling macOS gives the GPU: 55,662,788,608 bytes on the 64 GiB
  M2 Max with macOS 27 (81 %). The router reports the same as MTL0 `total`, but the engine needs it before the
  router starts. Read it directly (`engine::metal`). A fixed share of RAM moved every time a model changed: the
  32.5 % reserve stopped holding Qwen4 at 256K once its projector was counted.
- A model's real memory is the rise of macOS wired memory once it has run, not right after its load: with Gemma 4
  E4B and Qwen4 35B-A3B loaded, wired stayed 15.6 GB until the first picture, then 60.7; on another start Qwen4
  alone was at 51.2 right after its load and a 194-token prewarm (45.1 GB over the 6.0 before). When the weights
  become resident varies; read wired after the model has answered (2026-12-11, rc20-dynamic-memory).
  llama-server's router measure (`memory.max.devices[MTL0]`) leaves out the projector, the
  MTP head and the «Host» part; the Host part may or may not end up wired, per model: Gemma 4 E4B's 3.71 GB
  per-layer table did (10.0 GB real against 6.87 counted, and the 64 GB plan with it swapped 7.5 GB), Qwen4's 12.06
  GB did not (44.5-45.1 real against 45.13). Inkling 2 Mini: 40.27 real against 40.56. Measure each model alone, loaded
  and after a picture, before trusting its cost.
- With the founder's apps open (many sessions, Chrome, a VM, a simulator), the strict figure was 33.4-43.1 GB.
  By that figure alone, not even Qwen4's 64K window (43.87 with the headroom) would load. macOS's own figure said
  57-59 GB, and each Qwen4 load moved 1.2-3.0 GB of idle apps to swap. Closed by the founder on 2026-12-11:
  «Qwen4 e Inkling devono entrare sempre» wins over «mai swap». The load goes ahead on macOS's figure, idle apps
  go to swap, never the model (ROADMAP «Founder decisions»; test in load_window.rs).
- Only the 64 GiB M2 Max is measured (Metal 55.66 GB). Every other Mac size in the plan, the tests and the
  CHANGELOG uses a FIXTURE of 3/4 of the RAM and is not measured; check it on a real Mac of that size before
  promising it (coordinator, 2026-12-11).
- «Light leaves first» cannot be one call to `fit`: `fit` sends the smallest idle model first, and Light is the
  smallest, so it left even when the level fitted once the others left. Two passes are needed: the others first,
  then Light (`Policy::fit_light_last`). Light must also not leave on the reaper's turn, and not for an explicit
  Medium while swap grows. Otherwise invariant 1 (no load grows swap) breaks, because Light's room counts as freed
  against a strict figure floored at 0.

## 2026-12-11 — A model's own picture projector: what it costs and what a reading must not send (claude/rc20-native-vision)
- llama-server's router dry measure does not count `mmproj`: the same total with and without it. The projector's cost
  is llama.cpp's «[mtmd] estimated worst-case memory usage» at load (`-lv 4`): Gemma 4 E4B 0.72 GB, Qwen4 35B-A3B
  0.90 GB, Inkling 2 Mini 1.51 GB with flash attention off (0.47 GB with it). Planning from the file size alone is
  wrong by up to 4×. Table and per-model figures: docs/plans/rc20-native-vision.md.
- With the projector counted, Qwen4 at 256K no longer fits the 64 GB budget of the fixed reserve (0.90 GB short).
  Not settled here: the founder moved the memory rule to a second phase (dynamic, from the machine); the per-tier
  tests that pin 256K stay red until then.
- A reading on the loaded model must send no `keep_alive` and no `num_ctx` of its own: a duration with no job open
  replaces the engine's forever-keep, and another window reloads the model. The job's own look uses the job's window
  and keep_alive, so it reuses the loaded model and its cache.
- The engine answers 200 with its «not yet» sentence when a level's projector is not on disk. Without a check on
  `/api/tags` (`earendel_vision`), the chat kept that sentence as the photo's reading for every later turn.
- With the photo sent straight to the model (rule b) the host has no reading, so the table guard (gate A8) cannot
  tell the photo's figures from invented table figures: a turn whose model sees a photo has no table note on figures.
- A photo on the Ollama `images` field must be counted at the image reserve: counted as its base64 text it overflowed
  Arc Light's 32K window (live rc.20, 2026-12-11, «request longer than the context» for a 19 KB picture).
- An isolated test copy connects to any engine already serving 11434 instead of starting its own: check the port is
  free before launching (rc.20 walk, 2026-12-11).
- A cold OCR is macOS Vision compiling its text model for the Neural Engine: three bundles of about 22 s each, written
  to ~/Library/Caches/earendel-media/com.apple.e5rt.e5bundlecache/<macOS build>/. It costs 45 to 67 s once per home
  and macOS build, and again whenever macOS drops those bundles (this Mac's own were rewritten on 2026-12-11 though
  made on 12-07; why, not established); 0.14 to 0.45 s afterwards. A copied helper at another path stays warm.
  view_image now asks the model while it runs, which saves only the look (≈ 4 s): 49.5 → 46.2 s cold (2026-12-11).
  The host warms it once at start in the background: the first view_image two minutes after launch took 4.9 s.
- A look on the job's own model must not carry the job's answer tag: the engine would record it as the job's answer.

## 2026-12-11 — An output cap on an always-thinking model returns nothing: jobs could not see pictures

- Qwen3-VL 8B (our `qwen3-vl:8b` file) has no thinking switch (`thinking.rs`, Control::Fixed): `think: false` is
  ignored and it thinks for 600-800 tokens about a screenshot before answering. The job's `view_image` sent
  `num_predict: 600` (since the Rust port) and a video keyframe 200: the model stopped inside its thinking
  (`done_reason: length`, empty content), the JSON parse failed, and the job read `vision_unavailable`.
- Night trial rc.19 (8-bit game): 74 s for that failure (Qwen4 unloaded, vision loaded, Qwen4 reloaded), then the job
  model wrote «Il titolo è renderizzato correttamente» without having seen it. Reproduced on the same 01.png; without
  the cap: 772 tokens, `stop`, 22 s, the right text and `matches: true`. The chat's image path never sent a cap.
- Rule of thumb: never cap a model whose thinking cannot be turned off; a cap there is not a length limit, it is
  a switch that turns the answer off. Read `done_reason` and `thinking` before calling a model «unavailable».

## 2026-12-11 — A copy without setup sends its jobs to the person's engine, and its window looks like theirs

- An isolated copy launched with `EARENDEL_SHELL_SKIP_SETUP=1` while the person's own app runs has no engine of its
  own: its host reaches the engine on 11434, the person's. A job sent from the copy's window ran on the person's
  engine and changed their `engine.log`, `llama-server.log` and `engine/slots` (the isolated-launch diff named them).
- The copy's window opened on the person's screen, identical to theirs: the founder typed a real request into it
  believing it was his rc.18. Before opening a copy while the person uses the app, tell them a second window will
  appear, and which it is; for a walk with no model, prefer the host alone in a browser tab (entry above).

## 2026-12-10 — Learned skills never reached Arc: four breaks in one chain (claude/skill-learning-on)
- `promote()` was the only way into `promoted/` (the folder Arc reads) and nothing outside tests called it: every draft
  stopped in `candidates/` waiting for a bench run. Now a validated draft from a job the person confirmed goes straight
  to `promoted/` in the drain (`learn()`); `/learn` source drafts still go to `candidates/`.
- The native chat kept the job for learning under the turn's id while lessons.rs confirmed it under the chat job's id:
  `person_outcome` never found it. Both now use the chat job id (`runner.rs` `learn_skill`).
- `learn_skill` returned early when the job had no brief; native-chat jobs have none since 0.5.0, so none was kept.
- Nothing started the drain when the person confirmed: it ran only at the next job's end. `person_spoke` now starts it
  when `skills_queued > 0`.
- Evidence: isolated copy of rc.18 with this host, its chat page driven from the browser pane (not the app window), fake engine on 47663: «Make a hello page…» then «Perfect, thanks.»
  → `promoted/small-web-pages.md` in 15 s, the chat line under the latest ended answer, and the next job's first
  request carried the guide (on) or did not (off, `skipped: disabled`). The fake engine starts a project for every
  message, so «Perfect, thanks.» ran a second job; with a real model it gets a chat reply instead (not tried).
## 2026-12-10 — macOS permission dialogs: who asks, and why a test copy is not in the lists
- `scripts/build-mac-app.sh` builds the Swift app (com.formray.earendel); the app Giuseppe runs is the Tauri shell
  (com.formray.earendel.shell, `shell/build-app.sh` with `EARENDEL_SHELL_RESOURCES_FROM=<Swift build>`). A live
  check of a shell change needs the second build: the first live job of the day ran the Swift app.
- The host is a helper detached from the app (ppid 1), but tccd credits its requests to the app (AUTHREQ_ATTRIBUTION
  responsible = the app). For Screen Recording, tccd answers «does not allow prompting; returning denied» and
  «Notifying for access»: that is how it hands the request to `universalAccessAuthWarn`, which shows the alert. It is
  not a refusal. The alert process ran at 16:33 for the host's request and at 18:17 for the app's own.
- A test copy in /private/tmp, signed ad hoc with its own bundle id, is unknown to LaunchServices: the alert process
  logs «Failed to find application for bundle_id …isolated-launch-…», and System Settings lists no entry for it, so
  a person cannot turn it on there. The installed app in /Applications is known to LaunchServices.
- Kept: the app raises the dialogs itself, on every job that needs use_app while a permission is missing (the host
  leaves `cua-driver/ask-permissions`), and Settings › Capacità asks again and opens the pane. The commit that made
  this (a0087061b) says the host «cannot» raise the dialog: not proven, see above.

## 2026-12-10 — Live test copies: weights folder, host port, stderr and window titles
- A test copy started with an empty support folder runs setup, and setup downloads Heavy (Qwen4 35B-A3B Q8, ~41 GB)
  into that folder unless its `model-engine.json` names the person's `models_dir` (here an external disk). The disk
  had 74 GB free; the copy was stopped at 3 % and `isolated-launch.sh` gained `ISOLATED_MODELS_DIR`.
- A copy launched through `open` with `EARENDEL_SHELL_PORT=47431` (in the Earendel process's environment, checked
  with `ps eww`) still had its host listening on 47321, the person's port; `isolated-launch.sh` waited for 47431 and
  failed. Not diagnosed. Until it is, a copy started through `open` is given 47321 on purpose and the person's own
  Earendel stays closed while it runs.
- A command's history row kept stdout only: `python3 -m unittest` reports on stderr, so its row showed nothing. Rows
  now keep `stderr_tail` (last 12 lines).
- Without Screen Recording, macOS hides other apps' window titles: `use_app launch` listed the tkinter window with an
  empty title and the card read «window “”».
- First live job with the self-check switch on (Qwen4 35B-A3B Q8, «a tip calculator… with a window», no word about
  trying it): 90 s, 8 unit tests, then on its own `use_app launch` → read → close; with no permission it said so in
  its summary and the card listed the missing permissions. Evidence: scratchpad live/job2/snapshot.json.

## 2026-12-10 — cua-driver: 0.21 → 0.73 changed how controls are named, and its permission check prompts by default
- Probed with no network (sandbox-exec deny remote ip) on a 30-line AppKit window, 0.21.0 vs 0.73.7 vs
  0.74.2-nightly.20261209 (0.74.x exists only as a nightly): 0.73/0.74 have the same 63 MCP tools and behave the same.
- 0.73's `get_window_state` has no `structuredContent.elements`: a control's token is `<snapshot_id>:<row>` from the
  Markdown tree (`- [1] AXButton "Add one"`), and every new read makes older tokens stale («element_token is stale»).
  Code that keeps tokens across reads must read again; `use_app` re-reads once for a label, never guesses a number.
- `check_permissions` raises macOS's dialogs unless called with `prompt: false`; in embedded mode it reports the HOST
  app's grants. `--host-bundle-id` is only a label in its output.
- 0.21's `list_windows` gave an off-screen 500×500 helper window first; 0.73 does not. 0.73 does not open closed menus
  (the menu bar shows titles only), so the Apple menu's Recent Items are no longer read; `invoke_menu` runs a path.
- Without the sandbox, the driver checked GitHub for updates at its first start (seen 2026-12-10 in an early probe).
  `CUA_DRIVER_RS_UPDATE_CHECK=0` plus the no-network profile stop it; telemetry needs `CUA_DRIVER_RS_TELEMETRY_ENABLED=0`.
- A process started from a terminal or from Claude's shell inherits that app's TCC grants (macOS attributes it to the
  responsible app): a test copy launched by `isolated-launch.sh` does not prove Earendel's own permission prompts.

## 2026-12-09 — Inkling 2 Mini at its default level spends ~400 tokens on a 2-3 sentence chat answer (rc.13 walk)
- Measured on rc.13 (8374fd931), Inkling picked in the chat, the host's path (47431, new chat): «B-tree vs binary search
  tree, two sentences» 395 output tokens, «perché il cielo al tramonto diventa rosso, tre righe» 399; straight to Open
  WebUI: a one-line translation 436, «mutex vs semaphore» 493, «capitale della Mongolia» 539. The visible answers are
  2-3 sentences (well under 100 tokens): the rest is reasoning at the default level. At 9.5-10 tokens/s that is 47-69 s
  per short answer, plus Inkling's router (88-111 tokens, 7.2-9.9 s warm). Not changed: the level is the person's pick
  (founder 2026-11-29: capability first). Compare against this when the default level or the chat's level changes.
- A develop job's saved message keeps «Preparing the local project.» until the end: by design, not a bug. The live line
  goes as `chat:completion` events (`developer_runtime.rs` `post_live`), which Open WebUI's `get_event_emitter` only
  forwards to the page's socket (it saves status, message, replace, embeds, files, source); `declare_message` writes the
  outcome at the end (seen live: «Done. It is a project in Python…» and project.zip, 16 min 56 s). A client without the
  socket (a script, the check) sees only the placeholder. A page reloaded in mid-job is not left on the placeholder until
  the next step: the live view re-renders and re-posts every second with its timer (`live.rs` `flush`, `started_at` set
  when the turn is made, so a queued job ticks too). Measured in the same job's open-webui.log: 1047 events for the
  message in 17 min, median gap 1.0 s, largest 1.3 s. (An earlier line here said «nothing re-sends it»: wrong, written
  before reading `flush`.) Not proven by host code: that the reloaded page applies those events to its saved reply.

## 2026-12-09 — An external models folder needs a remembered list, or an unplugged disk starts a 28 GB download
- With models on an external disk, «not on disk» has two meanings: never downloaded, or on a disk that is unplugged.
  The engine's background downloads and the levels' «Download and set up» treat a missing level as one to fetch, so
  without a memory of what lives outside, unplugging the disk would download Inkling 2 Mini again onto the Mac's disk.
  `external_models` in model-engine.json names the levels kept outside (written when a download goes there or when the
  engine finds one there); such a level with its folder missing is «disconnected» and `pull_tracked` refuses it.
- The catalog's alternatives share their level's caller name (`qwen3.8:27b` is Inkling 2 Mini and Qwen3.8 27B), so the
  list is filled from the levels in use only, never from the alternatives.
- `Catalog::for_budget` still ranks by capability and memory only: skipping a model whose disk is unplugged would make
  the next-best one the working model, and the background would download it onto the Mac's disk. The level stays and
  reads «not available: disk not connected» until the disk is back.
- A file copied to the external folder by hand has no `.sha256` marker, so it does not count; the engine hashes it once
  (Store::adopt_external, on its own thread: 27.8 GB at SSD speed) and writes the marker only when the hash is the
  catalog's. The start's checksum check never deletes a file on the external folder (it only leaves it unused).
- Live, an isolated copy on the M2 990 PRO (2026-12-09 00:47-01:05): Inkling's 27.8 GB were hashed and adopted in
  under a minute, Arc Medium answered «17 times 3 is 51.» loading from the M2, the folder gone read «disconnected» and
  came back without a restart. A chat to the unplugged level first said «model not found», then «queued for download»
  (a stand-in or the 503 named a download that never comes): `waiting_text` and `model()` now say «disk not connected».
- Speed from the M2 under memory pressure is not a measurement: 0.5-0.7 tokens/s (expected ≈ 24) with 0.1 GB free,
  swap 16 of 17 GB and the compressor at 7.8 GB from other sessions' builds; file-backed pages were 11.9 GB, less than
  the 27.8 GB of weights, so llama.cpp's mmap read them again from the disk (iostat: the M2 at 200-275 MB/s while it
  generated, partly another session's shasum). Measure an external model only on a quiet Mac.
- The whole models folder can be moved to the disk too (`models_dir`, the real app since 2026-12-09). Unplugged, it
  read «not on this Mac» and the background tried to download into it. «Unplugged» is told from «new» by the parent:
  a chosen folder missing with its parent missing too (or a volume's root, `/Volumes/<disk>`) is a disk not connected;
  a missing folder whose parent is there is created by its first download, as before. Only `models_dir` from the
  settings counts: `EARENDEL_MODELS_DIR` (tests, bench) and the default `<support>/models` are never «not connected».
- Regressions: tests/store.rs `a_model_kept_on_an_unplugged_disk_is_disconnected_not_missing`,
  `a_chosen_models_folder_on_an_unplugged_disk_is_disconnected_not_missing`; tests/facade.rs
  `a_level_kept_on_an_unplugged_disk_is_disconnected_and_never_downloaded_inside`,
  `a_models_folder_on_an_unplugged_disk_is_disconnected_and_never_downloaded`.
## 2026-12-09 — Quick check «medium» times out in the router, not in the answer (Inkling 2 Mini, llama.cpp b12977)
- run12 (isolated copy, memory mode auto on 64 GB): the case loads Inkling 2 Mini cold from the external disk in 13.5 s;
  in «one model» mode the classifier runs on the loaded level, so the router's compact call (JSON schema, num_predict 64,
  thinking budget 0) went to Inkling. task-loop.log: «classifier tokens: prompt 169, cached 0, output 832; output ns
  54333051000», then no «route … by» line; the case hit its 65 s limit at 69 s with no answer turn started.
- 832 = 64 + Inkling's off_floor 768 (`thinking.rs`, the reasoning it may still write at «none»; `translate.rs` adds it
  for a selected router call). Inkling used all of it and wrote no JSON.
- Likely cause, found in the code (a unit test, no model): rc.13's 3d5537312 put `thinking_budget_tokens: 0` in the
  router's options for Gemma 4 E4B, and the engine passed it to Inkling's sampler as well. Inkling 2 Mini at sampler
  budget 0 was measured on b12649 to run to the output cap with no answer (the comment in `translate.rs` `common`), which
  is what run12 shows.
- Removing the zero was not enough (run13, live, the router's real prompt): with no budget Inkling reasoned 772 tokens
  (78 s) before the JSON; at 1 it ran to the cap; at 64 it answered in 88-111 tokens with the right route. The engine now
  sends 64 on Inkling's compact route (`EFFORT_ROUTE_THINKING`); run14: classifier output 90, «medium» passed.
  Lesson: a short test prompt hid it (110 tokens with no budget): measure the router with its real system prompt.
- The check's preload (an empty request before the case) did not load anything in run13/run14: the engine deferred
  Gemma («it yields its room to Heavy») and failed Inkling's level switch («model limit reached», Qwen3-VL still in).
- An earlier reading («the answer's reasoning») was wrong: the reply was never written. Read the classifier line first.
- Side effect in the same run: «qwen3.8-27b: the template could not be probed (os error 35)». The probe (`slots.rs`
  `render`, POST /apply-template, 10 s timeout) ran while the router was still loading Inkling; the router cancelled the
  wait at exactly 10.0 s and the read ended in EAGAIN (35 on macOS). Not the disk. The failed probe is remembered for
  the session (`early_variables`), so that model's slot cache treats reasoning on and off as one; it does not change
  reasoning itself.

## 2026-12-09 — The «only a JSON» limit is a routing choice: a switch keeps format answers in the chat
- The router's line «file: create or edit a downloadable document; give its format» sends requests that name a format to
  file even when they ask for an answer. Measured live (isolated copy, rc.13 app + host of ai/rc14-file-text-formats),
  switch off: Gemma 4 E4B routed quick check «extraction» to file (fails), «…YAML…» (Italian) to develop (a project job
  started), JSON and a table to chat; Inkling 2 Mini routed the YAML to file (it saved api-config.yaml instead of
  answering), JSON and table to chat.
- `format_answers_in_chat` (arc-settings.json, Settings › Chat › Personality, off by default) adds «an answer to read in the
  chat is chat, even in a format such as JSON, YAML or a table» and «when the person asks for a file». On: quick check
  15/15 («extraction» route chat, 26 tokens); the three format requests stayed in chat with both models; explicit file
  requests still made files (quick check harmless-tool, pdf, csv; «Save a file called rivers.json…», «Crea un file
  config.yaml…»). Router cost unchanged: Gemma 25-42 tokens, Inkling 88-105 tokens, 7-9 s warm.
- Measure without other load: «medium» timed out once with the switch on while a `cargo test --release --workspace` ran
  and swap was 16/17 GB (Inkling's router: the same 90 tokens in 45.5 s instead of 12.7 s); re-run without load, it passed.
- Open: once, Inkling answering the JSON request in the chat path generated past 4980 tokens (8 tokens/s) and did not end;
  the same request straight to the engine took 227 tokens, and a second chat attempt 646. Neither the host's
  `/earendel/stop` (0 turns) nor Open WebUI's task stop (no task) reached it: only restarting the engine did. Cause not
  read yet (llama-server log kept in the session's scratchpad, task 91).

## 2026-12-09 — A file turn answered in words shows nothing: the chat filter drops its text (quick check «extraction», known limit)
- Quick check run12 (isolated copy, tools pinned, 13/15 passed): «extraction» routes to «file» (the router's model call, not a
  keyword), Light answers with the right fenced JSON (26 tokens, llama-server tasks 45 and 60, the same reply both times) and
  calls no tool; the host reads an empty reply at step 1 and step 2 and sends the file-failure notice.
- Cause: `scripts/context_budget.py` `Filter.stream()` pops `content`, `reasoning` and `reasoning_content` from every streamed
  delta of a file-contract turn (`ece6fcdd5`, 2026-09-24: hide claims such as «Salvato sul Desktop.»; test
  `test_stream_hides_claim_but_preserves_tool_call`). The engine itself returns the text (direct `/api/chat` and
  `/v1/chat/completions`, streaming and not, with write_file offered).
- So a host rule that publishes a file turn's words never acts in the app: 2e4d23b52 did that, passed its unit test, and was
  reverted (d71651214). A unit test that feeds the host a visible reply on a file turn tests a state the app cannot reach.
- Not fixed: narrowing the strip brings the false claims back, and re-running the turn as chat turns a real failed file into
  prose. Both need a decision; until then a request the router sends to «file» that wants an answer in a format stays failed.

## 2026-12-08 — An isolated copy's Open WebUI took the person's port 47322 (rc.12 walk)
- A test copy launched with `shell/dev-checks/isolated-launch.sh` (own bundle id, HOME, support folder, host port 47521)
  still started its Open WebUI on 47322; the real host then answered GET /jobs «Quit python3 (pid …) to free chat port
  47322, then reopen Earendel.» and the founder's app could run no job until the copy quit.
- Cause: the launcher. The shell gives the host a test's own Open WebUI port only with `EARENDEL_TEST_ISOLATION` and
  `EARENDEL_SHELL_CHAT_PORT` (core `host_env` `chat_port`, tested), and the launcher set neither. The launcher now does
  (port + 1 by default), refuses 47322 and a busy port, and fails if a port is still held after the quit.
- An isolation check that compares files is not enough: list every port a copy listens on, too.

## 2026-12-08 — WebKit goes back on Backspace, and the 0.6 window's history starts on the setup page (rc.12 walk)
- Founder's rc.12: chat open, click on an empty area, Backspace → the window showed the setup page («Arc Heavy ready …
  Starting…») for good; View › Reload and File › New session reloaded setup, only quitting helped.
- Cause: WKPreferences' private `_backspaceKeyNavigationEnabled` is YES by default (macOS 27.0.1, read on a fresh
  WKPreferences). With no editable element focused, WebKit's default key handler goes back (⇧Backspace forward). The
  main window loads `earendel://` setup first and then `navigate`s to the chat, so «back» is the setup page, and
  `open_chat` runs once (`chat_opened`), so nothing loads the chat again. An off-screen WKWebView harness (two http
  pages of different origins, a real NSEvent keyDown 51) went back with the default and stayed with the switch set
  *after* creation on `configuration.preferences` (the copy shares the view's preferences); text in a focused input
  was still deleted.
- Second path, no switch for it: WebKit's own right-click menu on a page's background offers «Back» (and «Reload»);
  chat-ui has no page-wide `contextmenu` handler, so the chat's background shows it.
- Fix: the main window and Open WebUI's window turn the switch off once built (`no_backspace_back`); and
  `setup_page_loaded` reloads the chat (services' reload, fresh ticket) once the chat was opened, whatever took the
  window back. The Browser panel keeps WebKit's defaults. A WKPreferences made in a `cargo test` thread gets the test
  binary killed (SIGKILL): WebKit objects stay on the main thread, so the switch is proved live, the wiring by tests.
- Any window that loads one page and then `navigate`s to another keeps the first in its history: Backspace, the
  context menu and `history.back()` can all return to it.

## 2026-12-07 — An untracked timer outlives its component and throws after the test file's window is gone (6a)
- rc.6 check.sh on 558307972: chat-ui red with 1156/1156 tests passed and one unhandled error, «ReferenceError: window
  is not defined» at react-dom resolveUpdatePriority ← requestUpdateLane ← setAt ← `Timeout._onTimeout`
  src/ui/Composer.tsx:482, the field's `onBlur={() => setTimeout(() => (setAt(null), setTrig(null)), 150)}`; Vitest
  pinned it on ChatVariables.test.tsx, the file that rendered the composer last. It did not come back in 5 runs of that
  file and 3 full runs: only under check.sh's load (cargo tests beside it) did the 150 ms fall after the file's jsdom
  teardown. Read the stack's `_onTimeout` frame first: it named the line the file name did not.
- Fix: keep the timer in a ref, clear it on unmount (c752a4d46). Its test reproduces the teardown deterministically with
  fake timers: unmount, `delete globalThis.window`, `vi.runAllTimers()` must not throw; it threw before the fix. Flush the
  mount's own timers first (jsdom queues a `selectionchange` that also throws without a window).
- Every `setTimeout` a component starts from a handler needs a cleanup on unmount, even when the update it makes would be
  a no-op on an unmounted root: the call itself reads `window`.

## 2026-12-06 — A background job ignores SIGINT, and every terminal below it inherits that (6a)
- rc.5 chain c922103de: check.sh went red on two terminal tests (Rust `an_interrupt_stops_what_runs_in_the_foreground`,
  Python `test_terminal_shell_tree_and_tabs`): ^C never stopped `sleep`. Both pass alone in a shell.
- Cause: release-chain.sh ran check.sh as `( … ) &` in a non-interactive script. Such a job starts with SIGINT and
  SIGQUIT ignored, bash cannot reset a signal ignored on entry, and the ignore passes through exec to the test's
  host, its terminal's shell and `sleep`. Reproduced with `bash -c 'trap "" INT; cargo test …'`.
- Fix: the host's terminal child sets the job-control signals to their defaults before exec, as Terminal.app does
  (chat/src/terminal.rs; the test now ignores SIGINT first). The chain starts check.sh through
  `perl -e '$SIG{INT}=$SIG{QUIT}="DEFAULT"; exec @ARGV'`, which also covers the 0.5 Swift panel's terminal test.
- Rule: a test that sends a signal needs the signal's default disposition. Never start such tests from `cmd &` in a script without resetting it.

## Engine and models

- **2026-12-06 — In llama-server b12977 a recurrent model gets context checkpoints only while a prompt is read; a small patch adds them during generation.** `create_checkpoint` (tools/server/server-context.cpp) is called only from the prompt loop, and only near the prompt's end or at a user message, at least `--checkpoint-min-step` (8192) apart. The restore (`server-slot-sched.cpp`) takes the latest checkpoint whose `pos_max` is within the common prefix, so any checkpoint in the slot's list is usable. At the start of a generation step, before drafting and before the sampled token joins the batch, the target memory holds exactly `slot.prompt` (after a partial MTP draft the server restores its speculative checkpoint and cuts `prompt.tokens` to it). So one call there, `create_checkpoint(slot, 0, pos_min, pos_max)` every N generated tokens, is enough. Option `--checkpoint-gen-step N`, off by default, 49 lines on tag b12977. Built Release Metal in the session-2 scratchpad (`optA/`) and not yet measured. The plan (`optA/MEASURE.md`): RAM per checkpoint at 256K and turn-2 time on replays of e7e91c21, 3 runs per setting, off vs N = 1024/512/256. What to expect: the saving ends at the first non-canonical split of the previous generation, so it is partial when the split comes early (≈1,500 tokens into e7e91c21's turn 1). Adopting it means building llama.cpp from source instead of the official tarball.
- **2026-12-06 — On Qwen4 each job turn reads its previous generation again, because the model samples splits the tokenizer does not make.** Job e7e91c21 (rc.4, b12977): turn 2 reused 6,463 of 23,895 prompt tokens and turn 3 re-read 4,580 tokens against a turn-2 output of 4,469, so the whole previous generation is lost on every turn. The slot file's tokens are the canonical tokenization of the re-sent text, and the prefix breaks at token ≈7,958 (f_keep 0.344), inside turn 1's thinking, at «entita: [],(rng state)}». A teacher-forced probe on the same tokens settles it. At 7951 the model's top is the canonical « [],» (p 0.91). At 7952 the canonical «(» is not in its top 8 (its top is « rng» 0.67), while «(rng» as one token is (0.02). So the model wrote «(rng» as one token, and the tokenizer splits the same text into «(» + «rng». Qwen4 has recurrent layers, so llama-server can roll back only to a context checkpoint, and it makes those only while reading a prompt, never while generating. The last usable checkpoint is therefore the end of the previous prompt. Nothing is wrong on Earendel's side: the job sends the thinking back verbatim (`reasoning_content`), the template renders it unchanged, and a 771-token probe with no unusual split reused 100 %. Cost measured on the same engine: prompt reading ≈ 480 tokens/s, so about 9 s per turn and about 36 s on turn 2 of that job. The fixes are outside a small change: checkpoints during generation (a llama.cpp patch), or sending prompts as the sampled token ids. Probe scripts: the session-2 scratchpad's `prefix-probe/`.

- **2026-12-05 — Every value the engine sends a template comes from the family table, probes included.** The slot cache's template probe (`variables_in_start`) built its own «off» and tried `reasoning_effort` «none» before «off» for every model; Qwen4-35B-A3B's template raises on «none», so llama-server.log showed «Unexpected reasoning effort none» at every load of rc.3 (the probe then fell back to «off», so nothing broke, but the log read as a fault). The fix and the earlier Qwen4 setup fault (35df7a16f) have one cause: a second place writing thinking variables by hand. The facade now tells the cache the family's own «off» (`thinking::apply(control, false)`); the fixed order stays only for a model no request has named yet. Regressions: `a_qwen4_probe_never_carries_none` (slots), `the_template_probe_of_a_qwen4_file_never_sends_none` (facade). A request's own off for `Control::Unknown | Both` still sends «none» with `enable_thinking` false (a template not read, or one reading both): left as is, since no shipped family takes that path.

- **2026-12-05 — Qwen4 writes its reasoning level as the prompt's first line, so a level change re-reads the whole chat.** `/apply-template` on Qwen4-35B-A3B renders `<|im_start|>system\nReasoning effort is set to high.` (or `off.`) before every other message. Automatico chooses per message (`reasoning::choose`: a lookup off, a question on), so on candidate 7b26d9fb8 a 35K-token document chat read its whole prompt again on the follow-up (`.marks` of the two turns: same `tools`, `vars` `enable_thinking` false → true; engine.log «0 of 34722 prompt tokens reused»), ≈ 75 s instead of a few. The miss line's «tools changed» compared with the small request that held the slot in between, not with the chat's saved file: read the two `.marks` files. Inkling and Qwen3.8 also render the switch first, so 0.4.0 likely paid the same; a regression is not established.

- **2026-12-05 — The chat's file indexing is one queue, and beside Qwen4 it runs on the CPU.** On 7b26d9fb8 a 199 KB text (160 chunks) took ≈ 7 min to embed (qwen3-embedding-4b, `n-gpu-layers 0`, 4 threads, placed on the CPU because Qwen4 leaves no GPU margin), and every file uploaded meanwhile waited behind it: A5's one-chunk Word file went from upload to «processed» in 38 s instead of 2 s. A timing case run after a long file measures the queue, not the case: wait until every «generating embeddings» in open-webui.log has its «added … to collection» (gate/pending_index.py of that day). Answers no longer wait for the index when the text fits the prompt (7b26d9fb8).

- **2026-12-05 — Read a template's thinking rules through the server, not from the template alone.** Qwen4-35B-A3B's template raises on `enable_thinking` true with `reasoning_effort` off, so «off» was written as the effort alone. llama-server b12977 passes `enable_thinking` true when the caller does not, so every request asking for no thinking (the routing call, Light's setup check) raised, and setup stopped at «Arc Light did not load» on candidate 3b85678da, the first build where Qwen4 also routes. Unit tests and S1's jobs (all with thinking on) could not see it. Check a new family's off, on and every level with llama-server's own `/apply-template`, then launch the app and watch setup to the chat before handing a build over. Fix: 35df7a16f (Qwen4 off is `enable_thinking` false).

- **2026-12-04 — A request the engine refused for itself must not go out again unchanged.** S1's quick bench (sys-wordfreq-threads-rust, Inkling 2 Mini Q8_0): a write_file with raw line breaks in its arguments was kept in the history, and llama-server refused every later request (HTTP 500, «Failed to parse tool call arguments as JSON»). `generation()` waited for the engine and resent the identical request once per turn; three failed turns ended the job: six refusals, half exact repeats. The arguments are now repaired in the translator (S4, 225657117); the job no longer retries a 4xx (but 408/429) or a 500 whose words say it could not read the request (`refused_for_the_request`). Regression: `a_request_the_engine_refused_for_itself_is_not_sent_again_unchanged`.

- **2026-12-04 — A malformed tool call in the history fails every later request.** In the Inkling Q8 quick-bench baseline, llama.cpp returned HTTP 500 («Failed to parse tool call arguments as JSON … U+000A must be escaped») for a history holding an earlier `write_file` whose arguments had raw line breaks; the job resent it six times and ended `local_model_failed`. Retrying an unchanged request cannot help; the arguments must be stored or resent as valid JSON. Evidence: quick-bench run 20261204T0157-inkling-q8, calls.jsonl seq 216. [Progress](0.5.0/measure-progress.md)

- **2026-12-03 — Inkling 2 Mini has no Metal-runnable Q4_K_M.** unsloth's UD-Q4_K_M (rev 8078d149) keeps the 40 expert tensors (78 % of parameters) in NVFP4, read from its GGUF header; b12649 runs NVFP4 on the CPU (0.24 tok/s, docs/research/inkling-2-mini.md). Its Q4 test option is ggml-org's IQ4_NL (experts IQ4_NL, rest Q8_0). Read a quant's tensor types before downloading it. `facade::quantization` read `IQ4_NL` as empty; regression in `download_status_lists_every_model_for_the_bar`.

- **2026-12-03 — The bench runner is not the app.** Before 0.5.0 the runner opened no action journal (tool and write times invisible); helpers (`delegate`) are on in the app and off in the runner unless `--delegate`; the app calls `EngineJob::open` and offers `view_image` with the vision model. Limits, Inkling's thinking level and slots are the same. A speed measure states which differences it kept (`bench/quick/run.py` passes `--delegate`). [Progress](0.5.0/measure-progress.md)

- **2026-12-03 — Inkling's job time is decode, mostly thinking.** Quick-bench smoke (sys-hexdump-rust, Q8_0, 256K): 40 min wall, 88 % decode at 17.8 tok/s, ≈74 % of the output thinking; prefill 12 % with a 96 % cache hit; tools 8 s. Speed work targets output length before prefill. [Progress](0.5.0/measure-progress.md)

- **2026-12-04 — Finish checks must look at what the job changed, not the whole repository.** Two live jobs on a Django 5.1.4 copy (6,829 files, S5): the change was right and its own test command passed, but finish compiled every .py (Django keeps `tests/test_runner_apps/tagged/tests_syntax_error.py` on purpose) and ran unittest discover over tests/ (Django runs its tests through `tests/runtests.py`); both ended as rework_declined. A file's syntax is its text, so an unchanged file reads as before; the suite is held only when it passed at the start (`existing_tests`). Regression: `finish_checks_on_an_existing_project_look_at_what_the_job_changed`. The delivery notes (foreign_script, ascii_words) had the same fault, listing hundreds of Django files: they now read `changed_sources` (`delivery_notes_on_an_existing_project_name_only_what_the_job_changed`). Still open: `measure_existing_tests` runs every test_*.py of such a repository at the start (up to 300 s).
- **2026-12-03 — A successful receipt can belong to the wrong file.** The Registro request mentioned a CSV input and was routed to a document tool. Distinct writes then returned the first attachment. Exercise routing, receipt identity, archive membership and extracted behavior together. [Qualification](releases/qualification-0.4.0.md#multi-file-delivery-reliability)

- **2026-12-03 — Exercise Apple’s Python inside project admission.** Running the launcher in Terminal succeeded on the M4 Max. Under the first project profile it tried to spawn xcodebuild and returned 71. Resolving the selected interpreter before admission passed all four profiles on both Macs. Regression: `open_admission_with_apple_developer_python`.

- **2026-12-03 — First-run role and file receipts.** On RC4 build 6 the M4 Max listed Heavy while setup was still downloading it. The ready-role check must use the model status as well as its presence in the list. In a separate Heavy chat both write attempts had completed tool calls, but only one output carried a successful file receipt. Count the resulting attachments from those receipts and keep all attempts in the trace. [Qualification](releases/qualification-0.4.0.md)

- **2026-12-02 — Reproduce the full follow-up contract.** The active job's request hash matched the previous Python request joined to the current Lua request. Testing only the Lua sentence missed the earlier request's effect on both the planner and attachment selection. The regression covers the bilingual follow-up boundary, the latest requested filename and a later turn that requests no download.

- **2026-12-02 — Recognize the requested result before interpreting its qualifiers.** A desired copy of a named file bypassed handover because the router required every word of the source description to match before recognizing the transfer. The signed RC2 offered cloud consent. HTTP replay on the same saved branch returned the 8,585-byte Rust source in both actor modes. The regression `a_desired_copy_selects_an_existing_source_independently_of_its_language` covers other file types, conditional delivery and explicit edits.

- **2026-12-02 — Model availability and attachment availability have different evidence.** With an empty engine catalog the same saved ZIP returned HTTP 409 before the host read its receipt. The attachment was readable through the authenticated file endpoint. The regression `unavailable_heavy_can_only_redeliver_the_current_owners_saved_attachment` exercises the missing-model gate with the saved owner, message branch, file ID and byte readback.

- **2026-12-02 — Hold actor actions constant when testing a mixed-language job.** On the same saved Python project, the signed host admitted the Lua helper as Python or Lua depending on the request. Replaying identical write and finish calls isolated the host decision. The first handoff uploaded five files and the second uploaded only the requested script. Inspect the runtime, actual finish command and downloaded members together. [Controlled replay](releases/qualification-0.4.0.md#signed-host-on-the-frozen-f8f3f2ab6-candidate)

- **2026-12-02 — Confirm both conversation IDs before timing two actors.** The notarized app showed a fresh composer and a GPT selection while two distinct root messages were persisted in the same conversation. Capture the focused chat, response ID, project folder and first inference event for each actor. A tab title or two different workspace folders alone cannot establish parallel execution. [Mac trial](releases/qualification-0.4.0.md)

- **2026-12-02 — Bind the project folder before admitting a cloud turn.** The 333-byte Signal Memory request in trial 011bd52b selected GPT, then acquired a new folder and appeared under Qwen. Consent on an earlier folder could not authorize that destination. The composer and admission must use the same account, reply ID, model and folder.

- **2026-12-02 — Use the model tokenizer to resolve uncertain local chat sizes.** A byte estimate rejected an intact conversation before it reached a local endpoint that could count its tokens. Defer only for a single registered local model with preflight support. The inlet regression covers ambiguous and external backends. The facade regression exercises an unavailable tokenizer.

- **2026-12-02 — An HTTP 429 can precede a local answer after the cloud endpoint has received the conversation.** Track dispatch at the inference request, separately from model selection, sign-in and catalog reads. A later tool round can also replace the engine record under the same message ID. Replays: `hybrid_dispatch_context_and_per_message_evidence` and `test_composer_thinking_models.cjs`.

- **2026-12-02 — On disk and admitted for inference are distinct.** In job 20261202T080638810Z-a9dc2775, Heavy was installed while Light answered the brief and three actor requests. The strict stream reader expected Heavy and rejected every frame before recording a byte. Resolve the engine’s memory decision before constructing the job and record that same model in the turn. The HTTP regression `a_project_adopts_the_memory_stand_in_before_opening_its_stream` covers the stream, a late pressure change and recovery.

- **2026-12-02 — Test the requested output through first finish.** A browser game had already written its only requested HTML file when the Python fallback required a source file. The model added a launcher and the host exported both files as a ZIP. Creation and handover used separate descriptions of a named file and disagreed about “one self-contained file”. The regression `an_explicit_file_handover_uses_its_own_check_and_delivers_only_its_bytes` follows a Python-routed request through mandatory checks and compares the attachment bytes.

- **2026-12-01 — Test the payload the model receives after compaction.** The stored chat retained repeated JSON and inline literals that the outgoing filter shortened even below the Light budget. A running job retained each correction in its full history after its bounded view dropped the associated tool exchange. The regression cases assert literal data at the chat inlet and the presence, order and uniqueness of corrections after exchanges are omitted. See `tests/test_stability.py` and `tool_loop::progress::tests::corrections_survive_dropped_exchanges_in_order`.

- **2026-12-01 — Reading the context and generating the next action have different costs.** In the first flight game trial, the second Inkling turn reused 8,656 tokens, read 20 tokens in 0.61 s, then generated 43,431 tokens in 2,862.54 s before issuing an environment check that took 0.113 s. A growing stream counter provides no estimate of completed artifacts. Preserve the offered tool names before the model starts and compare them with the actions it actually takes. In the English retry, changing both the request and reasoning level produced a file in 445 s. Those two changes prevent attribution to either one alone. Local evidence is in `output/video-demo/raw/ep-volo-3d-take-01` and `ep-volo-3d-take-04`.

- **2026-12-01 — A sampler budget of zero can hide the entire response on Inkling even with native effort Off.** On Inkling 2 Mini Q8_0 digest `d57542f8aea5`, b12649, the same native direct-page messages and seed 42 were run four times in the order omitted, zero, zero, omitted. The zero runs used all 1,368 available tokens and emitted no content. With the synthetic sampler field omitted both produced a working page in 927 tokens (63.63 s and 50.39 s). In Chromium the vector length was 13. Both successful outputs added document wrappers even though the user supplied literal source. The direct prompt and the literal-source boundary are separate fixes. Results and payloads are in `output/job-tools-live-2026-12-01/sampler-ab/`. This test identifies an inference failure mode, not the cause of every slow job.

- **2026-12-01 — Cloud dispatch can change the answering model after Open WebUI creates the local placeholder.** Attach identity to the assistant message ID on the successful provider path. A rejected cloud request can still be answered locally. The cloud engine and composer regression tests cover both outcomes.

- **2026-11-29 — A GGUF companion can advertise the architecture of a complete model.** Measuring the separate Qwen MTP head crashed llama.cpp twice when Settings enumerated installed files. The head contained only the prediction block. Identify companion tensors during discovery and before starting a memory probe. Evidence: `ffea0add` and the two crash reports indexed in `output/prova-dal-vivo-2026-11-29/RISULTATI.md`.

- **2026-11-29 — Planning and loading need separate memory margins.** At 43.78 GB free the 43.82 GB planning requirement kept Inkling waiting about ten minutes. Six observed loads supported 2 GB of headroom under stable conditions. The engine keeps 5 GB while swap grows and can reduce context to a smaller measured window. Evidence: `2f5d3207`, `da13bc48` and the startup recheck in `output/prova-dal-vivo-2026-11-29/RISULTATI.md`.

- **2026-11-29 — Compare models through the same job loop.** Only Qwen3.8 27B ran the developer loop in the model comparison, and all three attempts hit the 12-minute trial limit during generation. The other candidates answered once without tools or repair. Across repeated one-shot sets, four or five of eight outcomes changed. Compare matched tasks, reasoning settings and repeated attempts before ranking job capability. Evidence: `output/ragionamento-2026-11-29/TABELLA.md`, J1–J3 and its repeat analysis.

- **2026-11-28 — `channels=0` in voice.log is normal; the call keeps one microphone stream for all turns.**
  WebKit never fills `channelCount` (turns that worked logged it too). Open WebUI's CallOverlay asks for the
  microphone once (`startRecording` only while `audioStream` is null) and reuses that stream, so anything that
  stops it mid-call leaves «Listening…» on a dead track. loader.js stopped it when the new chat's first question
  moved «/» to «/c/<id>» (H-030's rule took it for another chat); that move now keeps it.

- **2026-11-28 — Open WebUI's «follow the answer» is recomputed from every scroll event; a job's chat never
  gets the title event.** Second guided test, defect 12. `Chat.svelte` sets `autoScroll` on each scroll of
  `#messages-container` (within 5 px of the bottom), so a scroll the page makes itself (smooth scroll in flight,
  a block re-rendering, content shrinking for a frame) turns following off with no person involved. Following
  is now decided by the person's input only (loader.js «Stays at the bottom»). The chat header is set only by
  the `chat:title` event, which Open WebUI sends after its own completion: a job's chat had the title in the
  database and the tab, «New Chat» in the header; admission now sends that event. Open WebUI's Svelte sources
  are in the bundle's `.js.map` files (`sourcesContent`), the quickest way to read how the page behaves.

- **2026-11-28 — A voice server is not a model load; an AppKit view lives in one place.** From the second guided
  test on `dist-fix-prova-cb6b2612`: with Medium loaded and swap growing, reading aloud asked for its ~1 GB plus the
  models' 5 GB margin by the strict figure alone (0.0 GB) and was refused; Open WebUI keeps only the status and the
  chat showed «External: 503». The strict-only rule guards 20–30 GB loads from swap storms; a voice server counts
  the larger of the strict and macOS figures with a 1 GB margin (`voice::voice_room`, `VOICE_MARGIN_GB`), and the
  page words a failed voice request itself (loader.js «Voice errors in words»). Separately, Fornitori's ChatGPT card
  took the account row's button as its action (`setAction` re-parents the view) and, once connected, left it
  nowhere: «Reconnect» was said and not shown. A view given to two places needs two views.

- **2026-11-27 — Voice in the first alpha: WebKit now records WebM; Open WebUI drops a voice without
  `defaultVoice`; Read aloud fell silent after the microphone.** From the founder's guided test
  (2026-11-27, rows 3-7):
  - WebKit on macOS 27 records `audio/webm; codecs=opus` (a 190 KB recording: stereo Opus, 3441 packets of
    2.5 ms, Segment and Clusters of unknown size). The 415 «Formato audio non supportato» was the engine's own
    sniff (`voice::container`), not Open WebUI's pydub bypass, which stays. `afconvert` reads no WebM and could
    not write Ogg here, but decodes Opus in CAF: the packets are moved unchanged into `desc`/`pakt`/`data`
    (`voice::webm_to_caf`); no kuki needed. Test: `a_webm_opus_recording_reaches_the_transcriber_as_16k_mono_wav`.
  - Open WebUI 0.11.4 uses the person's `ui.audio.tts.voice` only while `ui.audio.tts.defaultVoice` equals the
    admin's `audio.tts.voice` (ResponseMessage.svelte `getVoiceId`): a voice written without it is ignored.
  - Open WebUI's Read aloud and its autoplay are the same code (autoplay clicks the button). In a WKWebView,
    its AudioQueue plays every sentence of WAV labelled `audio/mpeg`, cached or not: the label is not why the
    button was silent. In the logs the only sentence heard came before the first microphone use (Apple's voice
    processing, voice.log 10:51:31); every silent press came after. Not proven; `voice.log` now has `out` lines.
  - Open WebUI's AudioQueue ends the reading when a sentence finishes before the next one is synthesized
    (`empty-queue` sets `speaking = false`, later sentences are dropped): seen in the WKWebView replay.
- **2026-11-27 — Whole-chat writes must share the admission lock; a Stop drops a job before its journal ends.**
  From the guided test (rows 13 and 16): a job's admission reads the chat, sets up the project for seconds,
  then saves the whole chat with the job's message under `host.admission`; a correction saved the whole chat
  in between without the lock, and one write erased the other (the job's message gone, its delivery with
  nowhere to land, «Loading…» for good). Any read-modify-write of a saved chat must take that lock. Test:
  `a_correction_during_the_jobs_admission_keeps_the_jobs_message`. A Stop cancels the job's future before
  `finish_job` writes `end`; the job list reads journals, so it showed «Running». `journal::close_dropped`.
  - A `TitlebarDragArea` laid over a window's top took the clicks of controls under it (Settings' ✕).
  - `output/ear-102` and `ear-104` are untracked since 2026-11-27 but tests still read them: in a fresh
    worktree `tests.test_developer_context_feedback` errors until they are linked from the main checkout.
  - In a WKWebView with `mediaTypesRequiringUserActionForPlayback = []` an AudioContext created by the page's
    own script is `running` without a gesture (ChatBrowserCheck).

- **2026-11-24 — «Available» memory is not memory free without swap; and a job must not reload Heavy.**
  (motore-difetti, merged on `ai/lavori-veloci`.) Heavy's slots were sized on macOS's «available» figure, which
  counts inactive app memory that is freed only by swapping: build 8 loaded Heavy with 2–3 slots that did not fit,
  and swap reached 19.9 of 20 GB. Slots now fit in free, file-backed and purgeable pages minus loaded weights
  (3e0516aa). In «one», every job opening unloaded and reloaded Heavy «with the room Light left», a full 40 GB
  read per job; it no longer does, and Light never loads in «one» (6aad5373). A short chat question about what a
  line of code prints got 128 tokens of reasoning and a wrong answer; code recognised by its shape now reasons at
  the high level (1a3f6387).

- **2026-11-24 — A thinking switch in the template variables throws the prompt cache away, and the sampler
  budget is no safe replacement.** Inkling 2 Mini's template writes «Thinking effort level» as a system message
  before the first user message; Qwen3.8 27B's drops its «Reasoning effort is set to xhigh» line from the first
  system message when `enable_thinking` is false. The developer job turns reasoning off for one «act now» turn
  after a turn overran its budget, then on again: each switch re-read the whole prompt (bare runner, Inkling Q8:
  7,567 and 10,469 tokens, `cache_n` 0, 63–67 s each) although message prefixes were identical. Read the template
  (GGUF `tokenizer.chat_template`) before blaming the cache. First fix attempt (531e4ae4, reverted): same template
  variables and `thinking_budget_tokens` 0 in the sampler. Live it broke every no-reasoning call of Inkling 2 Mini
  Q8_0 on llama.cpp b12649: budgets 0, 8 and 16 ran to the output cap with no answer, 1 and 64 worked
  (`output/lavori-veloci-live/think-probe-inkling.txt`), so the acceptance contract came back empty and the review
  exhausted its budget. The «0 bytes of reasoning» seen in the bare runner came from requests that also carried
  `reasoning_effort: "none"`. Probe a mechanism on each model family before relying on it. Still open: no
  reliable way to turn reasoning off without changing the prompt's start; per-turn reuse is now journaled
  (`model` records, `cached_tokens` null when not reported). In the same live run the cache was reused between
  turns (up to 31,278 tokens) except after a `view_image` call, which swaps the vision model in under
  `memory_mode` «one». Proposal (not yet probed on Qwen, GPU busy): choose the way to turn reasoning off per
  model family in the catalog. Inkling 2 keeps the template's `reasoning_effort: "none"` (the only reliable
  one measured); Qwen 3.5–3.8, whose `enable_thinking: false` rewrites the first system message, would use the
  sampler budget instead, but only after the same probe (budgets 0, 1, 8, 64; with and without a JSON schema)
  passes on that family; otherwise the job avoids switching reasoning inside one conversation.

- **2026-11-24 — Record the dependencies supplied by the host when comparing offline 3D work.** In the [Thinking Machines demo at 0:23](https://thinkingmachines.ai/_astro/planebench-demo3.FdsHOEHH.mp4#t=23), the agent copies an existing Three.js installation into the project. The [published simulator](https://thinkingmachines.ai/art/inkling-2-mini/flight-simulator/) imports that local ES module. Our first spinning tops used pinned classic scripts from CDNs. Record first authored HTML, exported HTML, and browser verification separately. A missing library and an undefined application function require different fixes.

- **2026-11-24 — A template that renders the reasoning switch early needs its own slot cache per switch.** Defect 5:
  with Inkling 2 Mini and Qwen3.8 27B a job turn without reasoning, and the turn after it with reasoning again,
  each read the whole prompt again (7,567 and 10,469 tokens). Stopping reasoning in the sampler, which keeps
  the template variables the same, does not work on every model: `thinking_budget_tokens` 0, 8 and 16 never
  answered on Inkling (`output/lavori-veloci-live/think-probe-inkling.txt`). The engine now asks llama-server
  (`/apply-template`, once per load) whether a probe chat with reasoning on and off differs before its last
  question. If it does, the template variables become part of the chat's key and its first mark: the turn
  without reasoning is another chat, the one with reasoning is saved before it and restored when reasoning
  comes back, so only the new tail is read. A late switch (Qwen3.6) or a failed probe changes nothing. The first
  turn without reasoning still reads everything; avoiding that needs a way to stop reasoning without changing
  the variables that works on every model.

- **2026-11-24 — In «one» the reading, not the resident, kept the asked level out; and a stand-in answered under the
  asked name.** The trottola (`output/lavori-veloci-live/qwen38-trottola-engine.log`, lines 7-34): budget 45 GB,
  Qwen3.6 35B resident with 3 slots (32.6 GB), the job named Qwen3.8 27B Q8 (38.0 GB). «Arc Medium does not fit …
  beside the models that stay loaded (needs 38.0, 37.9 of the 45.0 left)» reads like the resident blocked it, but
  37.9 = macOS's 10.3 + Heavy's 32.6 − the 5 GB margin: Heavy was already counted as leaving, and the 27B was 0.1
  GB short (37.2 at one slot: 17.2 + 25.4 − 5). When the `left` number is below the budget, check which term of
  `fit` bound before blaming the plan. What was wrong in the engine: every answer carried the name asked, so the
  job's journal recorded `model: qwen3.8:27b` for Qwen3.6's turns 1-8; a kept level never left for a smaller
  level asked in «one» (Medium would answer as Heavy); the stand-in kept its 3 slots. Now a stand-in's answer names
  itself, in «one» an idle level leaves for the level asked, and a stand-in with more slots leaves once idle and
  comes back with one. Not fixed here: the job reads `model` from its own request (`host/crates/job`, another
  session's), and in «one» a job that names two levels reloads 38 + 25 GB at every switch (lines 54-80).
  Tests: `with_one_model_the_asked_level_replaces_an_idle_kept_level`, `with_one_model_an_idle_resident_level_leaves_for_the_asked_one`,
  `an_answer_from_a_stand_in_names_the_model_that_answered`, `with_one_model_a_stand_in_level_does_not_keep_its_slots`.
- **2026-11-24 — A «Usa per» file must be sized by its own numbers everywhere; a slot file belongs to the
  model that wrote it.** Two defects of the first live «one» (Inkling 2 Mini Q8_0 as Heavy). (1) engine.log at
  both starts: «preload deferred: … it needs 48.5 GB including the margin, macOS has 46.2 free». Heavy's slot
  count is chosen before each load from Arc's own Heavy sizes (`memory_gb(Role::Heavy, n)`: 2 slots = 29.0 GB fit
  in 41.2), then the policy judged the file at that count (38.8 + 4.7 = 43.5 GB > 41.2): a wait no reading could
  end; Heavy only loaded through the role swap after Light, and in «one» Light loaded at all. 46.2 is the budget
  plus the 5 GB margin, the same at every start: a figure that never changes in a «waiting for memory» line is a
  rule, not the Mac. (2) Every «Unable to restore slot» (engine.log lines 5379, 5380, 5483, 5485, 5608) restored a
  file saved by the other architecture under the same router id (`qwen3.6-35b-coding`: Qwen3.6 ↔ Inkling across
  restarts); Inkling IQ4_NL anchors restored fine into Inkling Q8_0. llama-server says only «No available space in
  KV cache or invalid slot save file», and its own log of that night had already rotated (six files kept). The
  marks now record the load (file or manifest, ctx, KV type) and other loads are skipped — stricter than needed
  (same-architecture reuse is given up). Live A/B on test ports (`output/motore-difetti/`): final29's engine loaded
  Inkling with 22 GB read but deferred with 40-41 GB read (more room → two slots → never fits), then restored a
  Qwen anchor into Inkling with HTTP 400; this branch's engine loaded with one slot and tried no file. Tests: `a_heavy_file_loads_at_the_start_with_the_slots_its_own_size_allows`,
  `a_file_is_restored_only_into_the_load_of_the_model_that_saved_it`. Branch `ai/motore-difetti-memoria-slot`.

- **2026-11-24 — Q4 can make a reasoning model loop; Q8 fixed it, and MTP buys speed but costs the margin.**
  Inkling 2 Mini at 256K, 8 one-shot Arc Bench tasks, hidden verifiers: IQ4_NL hit the 24,576-token cap without
  code on 4/8; Q8_0 passed 7/8 with 0 caps on the first attempt (1 cap in 10 runs overall). Qwen3.6 35B Q8 with
  MTP reached the fastest correct solution of eleven families on the same decoder task (155 s of generation), but
  MTP raised its 256K footprint from 40.15 to 41.18 GB against a 41.2 GB budget. Lesson: measure quality per
  quantization, not per model; measure memory with MTP included. Evidence: `output/memoria-modelli/RAPPORTO.md`
  (branch `ai/memoria-modelli`).

- **2026-11-23 — A new model's memory and speed are llama-server's to measure, not ours to estimate;
  and a quant's name does not say what Metal runs.** Inkling 2 Mini (looped MoE) on llama.cpp b12649:
  Unsloth's «UD-Q4_K_M» keeps all 40 expert tensors (20.4B of 26B parameters) in NVFP4, which the Metal
  backend refuses (`ggml_metal_supports_mul_mat_op`), so they ran on the CPU with 90 graph splits:
  0.24 tok/s generating (llama-bench). ggml-org's IQ4_NL runs on Metal: 26 tok/s, 190 tok/s reading
  23K. Its memory at 256K is 49.1 GB by the router's dry measure, 27.3 of them compute buffers that grow
  with ubatch × context (6.8 GB at ubatch 128); `role_files::check`'s shape formula could not even read
  its per-layer KV head array, and would have guessed about 23 GB. Fix: «Usa per» and the file
  inspection ask llama-server itself (`role_files::check_measured`, ~9 s, the largest context that fits
  the level's room, bounded by the level's `ctx` setting). Read tensor types before downloading
  (`output/inkling-2-mini/evidence/tools/gguf_types.py`). Also: Inkling's template reads
  `reasoning_effort`, not `enable_thinking`; the engine now passes both. Tests:
  `role_files::a_measured_file_gets_the_largest_context_that_fits`,
  `translate::think_reaches_templates_that_read_reasoning_effort`. Evidence: docs/research/inkling-2-mini.md.

- **2026-11-23 — Speed measured while other sessions build is not a measure.** Light b11960 gave 26 tok/s
  at load 124–168 (cargo and clang of three sessions) and 46 tok/s at load 5. Wait for load < 8 for two
  minutes with no cargo/rustc/clang, and write the load beside each figure.

- **2026-11-03 — Swap grew ~4 GB per live suite because llama-server kept chats in RAM outside the
  plan.** final28b–28l «Memory: no swap growth» +3.0/+5.1/+4.0/+4.0/+4.2 GB, mostly after the long
  document and the CSV. 21:53, final28l still running: `vmmap --summary` of Heavy's llama-server showed
  `Malloc Large` 7.6 GiB virtual, 6.5 GiB swapped (11 GB footprint beside 20.9 GB of mapped weights),
  Light's 0.5 GiB. The plan counts Heavy at 25.35 GB (router's measure: weights, KV, compute). The rest
  is b11960's RAM prompt cache (`--cache-ram`, default 8192 MiB per server: a slot's state is copied
  there when another task takes the slot, server-context.cpp `prompt_save`) and context checkpoints
  (`--ctx-checkpoints`, default 32 per slot, 62.8 MiB each for Heavy: «appended 31 context
  checkpoint(s) (1947.211 MiB)» in llama-server.log). slots.rs already saves the slot to disk at that
  same moment, so the preset sets `cache-ram = 0` and `ctx-checkpoints = 8` (0.5 GB for Heavy, inside
  the 5 GB margin). Not the cause, checked: a second Heavy during restart (engine.log shows one stop
  before each start), slot restore size (≤ 0.7 GB of KV plus checkpoints, now bounded). Still swap,
  and not ours to change: each load zeroes its full 262k KV (planned memory) beside Docker's VM and
  the other sessions, with swap at 22 GB before any run. Test:
  `store::preset_turns_off_llama_server_s_ram_prompt_cache_and_bounds_the_checkpoints`. To verify
  live: Heavy's `Malloc Large` stays under 1 GiB, and the suite's swap row.

- **2026-11-03 — Every memory decision must read memory by the same rule; and aiohttp drops an error's
  body.** final28e, 12:55–13:00: voice chunks during a job were all refused, «voice: transcription not
  started (1.5 GB needed, 0.0 GB available)», with 62 % of memory free: `facade::audio` passed the strict
  figure alone (`available_now`), which the chat models stopped trusting alone in final27r. Fix:
  `policy::Reading::room` is the one rule (macOS's figure while swap is steady, the strict one while it
  grows), used by `policy::fit` and by `voice::acquire`, which also waits up to `room_wait` (15 s)
  instead of refusing on the spot. The toast «External: 503, message='Service Unavailable', url=…»
  came from Open WebUI's `_transcribe_openai`: aiohttp's `raise_for_status()` releases the response,
  so the handler's later `r.json()` failed and the engine's sentence was lost; the patch reads the
  body first. Chosen over a reserved voice budget: the budget is the GPU's, the voice runs on the CPU,
  and the refusal came from the reading, not the budget. Tests: voice
  `with_swap_steady_the_voice_counts_macos_s_own_figure`,
  `a_chunk_waits_briefly_for_room_and_the_transcriber_starts_once_it_is_there`,
  `while_swap_grows_the_voice_waits_on_the_strict_figure_and_says_why`; Python
  `test_the_engine_s_refusal_reaches_the_person_instead_of_aiohttp_s_status_line`.

- **2026-11-03 — A refusal answered on the spot becomes a loop when the caller sends many requests.**
  final28b, 07:01: Open WebUI sent a long document's pieces to `/api/embed` together; with swap grown
  1.3 GB each one was refused at once and logged («qwen3-embedding-4b not loaded: … servono 0,0 GB, ne
  restano 0,0»), dozens of lines within seconds, until the minute's growth passed. Two causes: the
  documents model on the CPU counted 0 GB in the policy's view (`memory_of` gives 0 on the CPU, for the
  budget), so the swap stop could not judge it; and the memory decision came before the one-at-a-time
  lock. Fix: `policy::Model::cpu_gb` (its size in memory on the CPU, judged against the strict figure
  while swap grows), and `embed` decides under the lock, waiting with pauses of 0.25 s to 8 s for at
  most two swap windows; pieces queued behind one that gave up are refused with it, quietly. Chosen over
  exempting the small model: with the strict figure at 0.0 GB even 3.8 GB goes to swap, and the
  indexing only needs to wait for the minute's growth to pass. Tests: facade
  `a_document_s_pieces_wait_for_swap_to_settle_instead_of_being_refused_in_a_loop`,
  `while_swap_grows_the_documents_model_on_the_cpu_is_judged_by_its_size`; `memory_sim` invariant 1.

- **2026-11-03 — Swap's growth is a trend, not a veto; and a busy Heavy must step down between requests.**
  final27v, 02:40–03:28, a job of 47 min with turns of 90–160 s: (1) «lo swap è cresciuto di 0,9 GB di
  recente (servono 34,0 GB …, macOS ne ha liberi 36,4)» repeated, although nothing the job loaded had
  grown it and the strict figure held Heavy; (2) once the growth left the minute, Heavy loaded with two
  slots («2 slots for this load (39.0 GB …)») because the slot choice read the figure of that instant and
  ignored swap; (3) «memory pressure held 695 s»: the step-down unloaded only an idle Heavy, and the
  job's turns kept it busy. Fix: swap growth now leaves only the strict figure and stops what it cannot
  hold (`policy::fit`); `policy::heavy_slots` gives one slot while swap grows, from the settled strict
  figure; under held pressure a busy Heavy unloads the moment its running requests end and requests
  arriving meanwhile wait for it (`step_down_when_idle`). Tests: `memory_sim` invariants 1, 7 and 8 with
  `swap_grown_earlier_does_not_hold_a_job_and_heavy_takes_one_slot`; facade
  `swap_grown_earlier_does_not_hold_heavy_and_it_loads_with_one_slot` (prints the live refusal and then
  two slots under each mutation) and `held_pressure_steps_a_busy_heavy_down_as_soon_as_its_running_request_ends`.
  The step-down still waits for the running turns (up to a turn, 90–160 s here): llama-server cannot
  drop a slot without a reload, and a running answer is never cut.

- **2026-11-03 — A window over macOS's readings must not remember the engine's own models.** final27u,
  02:01: a job opened with Heavy at one slot; `job_open` unloaded Light and Heavy (36.5 GB) so Heavy
  loads again with two, then refused Heavy for 2 min 15 s («servono 34,0 GB compreso il margine,
  macOS ne ha liberi 7,6 … 8,9 … 10,3») and loaded it with «46.2 GB left» once the readings taken while
  both were loaded left the two-minute window; the job's real work took 13 s. Fix: `policy::Settle`
  records each reading with what the engine's models held then and returns the lowest room outside
  the engine less what it holds now; readings within 20 s (`ENGINE_SETTLE`) of a change of the engine's
  own memory are not recorded. So the engine's unloads count at once and a restart's moment of room
  still does not. Tests: `memory_sim` invariant 7 (Heavy never waits when, outside memory settled, it
  fits once idle models leave; five scenarios broke it), `facade::the_engine_s_own_unloads_count_at_once_and_heavy_loads_for_the_job`
  (prints the live line without the fix). The «0.0 GB read» beside «19.2 by macOS» after Heavy loads is
  the strict figure clamped at zero: free + file-backed + purgeable less the loaded weight files went
  below zero, so the weights of a just-loaded model are apparently not counted as file-backed pages.
  It decides nothing while swap is steady (macOS's figure is the larger); a `vm_stat` before and
  after one load would settle whether the subtraction double counts.

- **2026-11-03 — final27t's +2.3 GB of swap during «rename-delete» and «settings» was not a model load.**
  00:43–00:48: engine.log has no line after 00:42 (slot saves, restores, prewarm and «loaded again» all
  log); the only llama-server children started at 00:40:43 and 00:40:47 (Heavy, Light); the only model
  request was a developer job at 00:47:33 on the resident Heavy, failed in 1.9 s with no output
  (RuntimeDiagnostics/events.jsonl); Open WebUI made no embedding or retrieval call (its one upload,
  00:47:35, was `process=false`). Not excluded: an already-loaded model's KV pages touched as context
  grows (a 16 670-token slot was saved at 00:42) — that needs RSS of the llama-server children sampled
  over time. A load on the request path left no line; now it does («… loads for a request»).

- **2026-11-03 — A restart frees memory for a moment; a reading taken then is not room.** Live suite
  on final27s, «English and back»: swap 14.8 -> 21.5 GB (+5.9) across two «Riavvia ora» in 43 s, while
  app/host/hold counts stayed 1/1/1. The engine did not restart (engine.log has one final27s start). With
  Heavy alone resident and Light yielding for more than five minutes, the reaper logged «qwen3.5-9b back
  beside Heavy (16.1 GB with the margin fit in 20.9 left)» and loaded Light: the old app, host and
  Open WebUI had quit and their new copies had not yet taken their memory back. Fix: every decision uses
  the lowest reading of the last two minutes (`policy::Settle`, sampled by the reaper each tick); swap
  growth stays the current one. Tests: `memory_sim::a_restart_s_moment_of_free_memory_loads_nothing`,
  `facade::room_free_for_a_moment_during_a_restart_loads_nothing` (both fail without the window).
  Not done: engine.log has no timestamps, so the Light load could be tied to the restart only by
  the order of lines and the swap table; a timestamp per line would make that direct.

- **2026-11-02 — The strict reading kept Heavy out with half the Mac free.** final27r, 23:3x: «Arc
  Heavy aspetta … (servono 30,4 GB compreso il margine, macOS ne ha liberi 3,8)», only Light loaded,
  while `memory_pressure` said 53 % free and swap held still (16.78 → 16.77 GB) under eight compilers of
  other sessions. The strict figure (free + file-backed + purgeable less the loaded weights) ignores what
  macOS reclaims without swap. Decision (coordinator): every load takes the larger of the strict figure
  and macOS's own while swap is steady; swap growing stops every load. Tests:
  `memory_sim::compile_load_with_macos_half_free_and_swap_steady_lets_heavy_load`,
  `facade::heavy_loads_on_macos_own_figure_while_swap_is_steady`. Risk to watch live: a load inside
  macOS's figure that then grows swap is stopped only for the next load.

- **2026-11-02 — Memory rules patched one live round at a time contradicted each other; a simulator
  of the Mac finds that in milliseconds.** Four live rounds on 2026-11-02 each fixed the last symptom
  (free-pages reading, reclaimable pages, Heavy first, explicit Medium), and each rule lived in its
  own function reading the router and macOS at its own moment. A deterministic simulator (RAM 68.72,
  other apps, compressor, swap; timelines from the entries below) running the decisions as pure
  functions found at once what the live rounds had not: Light, the «floor», loaded into swap beside
  Heavy; a Medium preload skipped the check; make_room unloaded idle models for a load that still
  did not fit; a growth-refused note printed «servono 26,6, ne restano 30,4»; and two cycles the
  live runs had only hinted at: Light's classifier call reloading Light under the person's Medium,
  then Heavy sending it away; Light «returning» with Heavy not loaded, then sent away again. Lesson:
  memory decisions are one pure policy (`policy.rs`) with one rule for every load, and a new rule
  enters only with a simulator scenario; an invariant counts only after a mutation of the policy
  breaks it (the swap-role counter missed a cycle until checked that way). Tests:
  `memory_sim` (7 scenarios, 6 invariants), `facade::light_never_loads_into_swap_beside_heavy_its_requests_go_to_heavy`,
  `facade::a_preload_of_medium_that_does_not_fit_is_refused_and_nothing_loads`,
  `facade::when_swap_growth_refuses_medium_the_note_says_so`. Not measured live yet: everything in
  docs/design/memory-plan.md «What must be verified live».

- **2026-11-02 — A note must print the numbers that decided, and an explicit choice needs the same
  reading as a small start.** final27p, 22:18: Arc Medium chosen in the chat was answered by Heavy with
  «servono 26,6 GB, ne restano 41,2 dei 41,2». The budget allowed Medium once the idle Heavy left, but
  the reading rule refused it: Heavy had loaded with one slot (25.4 GB), so the strict reading (file
  pages less Heavy's weights, about 6 GB) plus 25.4 fell a few tenths short of 26.6 + the 5 GB margin.
  The note printed the budget's figure, not the reading's, so it contradicted itself. Now an explicit
  entry counts the larger of the strict reading and macOS's own estimate while swap is not growing (as
  Verifica does), and the note prints the smaller of the budget's room and the reading less the
  margin. Evidence: engine.log lines «1 slots for this load (31.3 GB read)» and «26.6 GB, 41.2 GB left of 41.2».

- **2026-11-02 — A model only the person can pick is an explicit choice, in a chat as in a preload.**
  final27o, Verifica 14/15: the «medium» case failed (deterministic_mismatch, 4.6 s) because the
  chat that named qwen3.8:27b was answered by Heavy with the stand-in note (engine.log: «qwen3.8-27b
  does not fit beside the resident models (26.6 GB, 15.9 GB left of 41.2): qwen3.6-35b-coding
  answers»). Only a preload counted as explicit, yet nothing but the person (the chat's selector,
  Verifica, an MCP `model` argument) asks for Medium. A chat naming a non-resident chat model now
  enters like a preload. Only with a plan: without one every model is non-resident, and the first try
  let a Light chat send the kept Heavy away (caught by
  `a_job_s_timed_keep_does_not_end_heavy_s_keep_forever`).

- **2026-11-02 — Swap's level is not a stop; its growth is.** final27m, 21:10: Verifica refused
  with «libera adesso 0,0 GB, ne servono 2,1; lo swap è quasi pieno» while Heavy answered. macOS
  said about 65 % free, and swap was 15.5 of 16.4 GB used and steady (old swap). With swap almost
  full the engine's reading switches to the strict figure (free + file-backed + purgeable pages, less
  the loaded weights). With Heavy's 21.7 GB of weights taken from about 27 GB of file pages, that
  figure falls to a few GB or zero. That is right for loading a 25 GB model, not for a 2 GB start.
  macOS grows its swap files when it needs to, so a full swap file is old history. What predicts
  trouble is swap growing now. Small admissions take the larger of the engine's reading and macOS's
  estimate, and stop only on growth (`memory::room_for`, `swap_growth_gb`). Evidence: vm_stat at
  21:20 (file-backed 26.8 GB, level 72 %), engine.log.

- **2026-11-02 — A new engine rule must be checked against every caller that tests its old
  invariant.** c4cffcd9 let Light yield its room to Heavy; final27i then stopped at «Passo 3 di 5,
  Modelli: interrotto», «Arc Light si è caricato ma il motore non lo tiene in memoria», because the
  setup's model step requires Light in `/api/ps` (prepare_models.rs), and no chat started. The engine
  now says it (`light_yields` in `GET /earendel/slots`) and the setup accepts Heavy resident with Light
  yielding as ready, saying why on the start screen. Other callers checked: the host's words-only
  route during a job (`keyword_route_only`) and the classifier primer after a job keep working (a
  request for Light goes to Heavy); the resident hold only softens what is loaded. Not changed:
  Onboarding.swift asks the engine only when Light is in `/api/ps`, so with Light yielding the
  onboarding question is skipped. Test:
  `prepare_models::tests::test_embedded_engine_is_ready_with_heavy_resident_while_light_yields_its_room`.

- **2026-11-02 — Light and Heavy do not both fit on the founder's Mac with his apps: Heavy first.**
  Two attempts measured free memory better and failed for the same reason. (1) 3908fc11: Heavy
  waits until it fits beside Light in what macOS has free → on final27g Heavy never loaded (free +
  inactive 22.1 GB with swap almost full). (2) 6ded55a5: file pages count as reclaimable, swap growth
  is the stop signal → on final27h no swap growth (19.16 GB before and after), Heavy loaded, then
  «memory pressure held 30 s: … unloaded, back with one slot», and at 18:14 it waited again
  («servono 30,4 GB compreso il margine, macOS ne ha liberi 19,9»). Measured with only Light loaded:
  wired 20.2 GB (Light ≈11.1, so ≈9 GB system/GPU), anonymous 17.7 GB (Chrome, Slack, Claude, node,
  NordPass…), compressor 3.4, file-backed 26.0, free 0.5: about 23 GB left beside Light for Heavy's
  25.4 plus margin. No way of counting changes that. Lesson: when the cause is a real shortage,
  change the policy, not the measure (AGENTS §6: after two attempts, change approach). Coordinator's
  decision: Heavy, the default chat model, has priority. When Heavy does not fit beside Light but fits
  alone, an idle Light is unloaded once (logged «roles swapped»), its requests, the classifier's
  included, go to Heavy unchanged, and Light comes back by itself after 5 minutes once it fits beside
  Heavy with the margin and swap is not growing. Tests:
  `facade::when_light_and_heavy_do_not_both_fit_heavy_stays_and_light_s_requests_go_to_it`,
  `facade::light_comes_back_beside_heavy_once_there_is_room_and_only_once`. Not measured: how long the
  classifier takes on Heavy (target about 2 s).

- **2026-11-02 — free + inactive is too strict with swap full: file pages are reclaimable.** final27g,
  only Light loaded: vm_stat free 0.1 GB, active 21.7, inactive 21.6, wired 20.4, compressor 4.0;
  `memory_pressure` 64 % free; swap 18.5 of 20.5 GB. The engine's swap-almost-full rule (final26)
  used free + inactive + speculative + purgeable (22.1 GB), so Heavy (30.4 GB with the margin) waited
  for good. File-backed pages (`vm_stat` «File-backed pages») are dropped, never swapped, on either
  list; the figure is now free + file-backed + purgeable, less the loaded models' own weight files,
  and the stop signal is swap growing (> 0.5 GB in 60 s). The note and the log had disagreed
  (30,4/22,1 vs 41,4/32,1) because they were two moments, before and after Light loaded; both now
  print one sentence built once. A router call added to the memory reading waited 90 s for a router
  that was not there (voice test, 180 s): read the router once with a short timeout, never through
  the retrying path. Tests: `settings::with_swap_almost_full_file_backed_pages_count_as_reclaimable`,
  `facade::a_waiting_heavy_does_not_load_while_swap_is_growing_and_loads_once_it_holds`.

- **2026-11-02 — The fixed budget let both residents through a Mac that did not have the room.**
  final27f start (Docker off): «qwen3.6-35b-coding loads beside the resident models by the plan (25.4
  GB; 25.9 GB available)», then Light «(11.1 GB; 7.6 GB available, 25.4 GB loaded)»; swap 12.4 ->
  18.4 GB in 34 s, `vm_stat` wired 45.4 GB (≈9 GB outside the models), memory_pressure free 13 %. The
  plan's 41.2 GB is a ceiling, not a promise: residents other than Light now load only when they fit
  beside Light and the 5 GB margin in what macOS has available at load; until then Light answers for
  Heavy and says so, and `rewarm` loads Heavy later. Test:
  `facade::heavy_waits_while_light_and_heavy_do_not_fit_in_the_memory_macos_has_and_loads_once_they_do`.
  Open: with ≈9 GB wired by others and swap already at 12 GB, Heavy may wait for a long time; a
  developer job asking for Heavy then runs on Light (to watch live).

- **2026-11-02 — Light and Heavy unloaded each other because macOS's reading decided for residents.**
  final27d engine.log: «qwen3.6-35b-coding unloaded to make room for qwen3.5-9b (11.1 GB; 8.4 GB
  available, 25.4 GB loaded)», then «qwen3.5-9b unloaded to make room for qwen3.6-35b-coding (25.4
  GB; 19.1 GB available, 11.1 GB loaded)», four times in the session; 36.4 GB of models is within the
  41.2 GB budget. The reading was low because of everything else: with 10.4 GB of llama-server RSS,
  swap stood at 18.0 of 19.5 GB (2026-11-02 16:30, `sysctl vm.swapusage`, `ps`). Unloading a model
  the next request needs moves the cost to that request (14 s first answer). Fix (memory plan,
  docs/design/memory-plan.md, idea from DwarfStar): residents are planned within the fixed budget
  and never make room; the reading only guards models outside the plan and Heavy's slots at load.
  `--models-max 3` also let the router evict the least recently used model at the fourth; it is 0
  now. llama-server b11960 takes `load-mode = mmap+mlock` per model in the router preset (checked
  on a spare router: the child gets `--load-mode mmap+mlock`; an invalid value is not checked by the
  router, only by the child at load). macOS memlock limit: unlimited. Tests:
  `facade::light_and_heavy_never_unload_each_other_even_when_macos_reads_little_memory`,
  `plan::on_64_gb_light_and_heavy_with_two_slots_are_resident_and_the_documents_model_is_not`.
  Not measured live yet: swap over a session, Light's first answer after a job, mlock's effect.

- **2026-11-01 — Voice: what decided the configuration.** Measured on the M2 Max with FLEURS Italian
  (docs/voice-comparison.md, docs/research/voice/results-2026-11-01/):
  - whisper.cpp large-v3-turbo q5_0 on the CPU alone takes 6 s for a 14 s sentence; with the Core ML
    encoder on the Neural Engine, 0.6 s at the same WER (1.9 %), without the GPU. q8_0 is no more
    accurate. The Core ML encoder (1.2 GB) compiles for about 100 s on a Mac's first load.
  - Kokoro int8 is 2.5x slower than fp32 on this CPU (ONNX Runtime 1.28.2); ONNX Runtime's Core ML
    provider aborts on Kokoro (dynamic `TopK` shape with zero elements).
  - sherpa-onnx v2.0 removed espeak-ng: Kokoro and Piper read Italian with the English lexicon.
    v1.13.8 is the last release that speaks Italian.
  - WebKit records AAC in MP4 and Open WebUI's voice conversation names it `recording.wav`: sniff the
    bytes, never trust the name. Without ffmpeg, Open WebUI's pydub path fails: set
    `BYPASS_PYDUB_PREPROCESSING`. WebKit plays WAV served as `audio/mpeg`.
  - Arc's name comes back as "Archie" from whisper with every spelling tried ("Ark", "Arch", "Àrc").
    whisper's prompt fixes it only as a sentence ("Ciao Arc. Arc è l'assistente di Earendel."), not
    as a list of names.
  - whisper alone writes "Thank you." for 3 s of silence, and a prompt leaks into noise ("Scuola Arc.").
    Silero VAD (`--vad`) gives empty text for both; always run whisper with it.

- **2026-10-30 — Heavy holds three 256K slots in 32 GB; parallel generation is 1.7x faster.** Measured
  with the app's llama-server (b11960), q8_0 KV, MTP, 262144 per slot, app closed: RSS 25.0 / 28.8 / 32.2 GB
  for 1 / 2 / 3 slots (3.6 GB per extra slot: the hybrid model keeps a KV cache only in its attention layers),
  no swap growth. Generation 69.9 tok/s alone, 49.2 aggregate with two at once, 58.4 with three. Medium
  (dense) gains little: 12.7 alone, 7.9 aggregate for two. The engine gives Heavy as many slots as fit under
  55 % of RAM (catalog::slots_for_memory: 3 on 64 GB). A first run was invalid: another app's Heavy was
  resident and every request failed with Metal "Insufficient Memory"; read llama-server's log before
  believing a 500. Evidence: scratchpad slots-measure/results.jsonl, summarised in the coordinator's notes.

- **2026-10-30 — 256K everywhere was undone at every start by one stale default.** In the native chat
  `chat_context` wrote the models' `num_ctx` on its SQLite path from `CHAT_NUM_CTX`, whose default was
  still 32768, while pin-chat-models had set 262144: each app start put 32768 back. A different
  `num_ctx` makes the engine load Heavy again (entry of 2026-10-29 below), and a reload also loses the
  slot's prefix cache (entry above), so the cost shows as slow first words, not as an error. Fix: every
  default and fallback is `MINIMUM_NUM_CTX` (262144), in Python and Rust together, pinned by tests; the
  plan/review byte budget is derived from the window (`CONTEXT_BYTES = 262144 - 4096 - 1024`). Suites
  whose fixtures exercise overflow keep a 27648 mechanics budget, patched per module, and
  `tests/test_context_budget_256k.py` pins the production value. Lesson: when a limit is raised, grep
  every default, fallback and accepted-value list for the old number, not only the main constant.
- **2026-10-30 — The default runtime needs neither Docker nor the Ollama app.** Checked in the
  final4 bundle (c98d9d7e): no binary names Ollama.app; Docker appears only on the
  `EARENDEL_CHAT=docker` paths; the Ollama engine only if `model-engine.json` selects it, and setup
  never installs either. Default path: native chat plus the embedded llama.cpp engine.

- **2026-10-30 — A second question in a chat with a long document started over.** Three links, all
  read in code (Open WebUI 0.11.4, llama.cpp b11960, the Heavy GGUF's own template):
  (a) the frontend sends the chat's files again (`Chat.svelte` `sendMessageSocket`), the full text
  is fetched again (`RAG_FULL_CONTEXT`) and, with `RAG_SYSTEM_CONTEXT` off (`env.py:372`), goes into
  the **last** user message (`middleware.py` `apply_source_context_to_messages`); the first question
  is loaded from the database without it, so the document moved and the prompt diverged at the first
  user message: 76K tokens reread at every turn. (b) Open WebUI does send the first answer's thinking
  (`get_reasoning_format` → `thinking`), translate.rs maps it to `reasoning_content`, and the Qwen
  template drops it for every assistant turn before the last user message unless `preserve_thinking`
  is true. (c) llama-server reuses the slot's prefix (`cache_prompt`, checkpoints at user-message
  starts and near the prompt end for hybrid models), but only up to the first differing token; and
  Open WebUI's title/tag/follow-up tasks ran on Heavy's only slot (`TASK_MODEL` empty = the chat's
  model). Rendering the template (jinja2) for turn 1 + its answer and for turn 2: shared prefix
  338/429 characters without `preserve_thinking`, 429/429 with it. Not yet measured in the app.
- **2026-10-30 — Open WebUI's speech input is broken in the bundle by PyAV 19, and saved settings beat
  the environment.** (Superseded 2026-11-01: speech no longer goes through faster-whisper; the engine
  serves `/v1/audio/*`. The saved-settings lesson still holds.)
  - Transcribing a `say` recording offline with the bundled faster-whisper 1.2.1 and the pinned "base"
    model failed with `TypeError: open() got an unexpected keyword argument 'metadata_errors'`.
    PyAV 19 removed that argument; faster-whisper's main branch already passes it only below 19.
  - Proposed fix: pin `av==18.1.0` in packaging/open-webui/requirements.txt. Not verified here: running
    the downloaded wheel was refused in this environment. Until it is verified, chat_server.rs hides
    the microphone whenever the bundled `av-*.dist-info` is 19 or later.
  - Open WebUI reads a value saved in its `config` table before the environment. Changing an
    environment variable does not change an existing chat, so the host writes the few pinned
    settings into `webui.db` before starting it (`chat_server::pin_saved_settings`).
  - The `config.value` column is declared `JSON`, which gives SQLite NUMERIC affinity: `'5'` is stored
    as the integer 5. Open WebUI writes it the same way and reads it back, so this is correct and
    must not be "fixed".
  338/429 characters without `preserve_thinking`, 429/429 with it. Measured the same night on the
  embedded engine (b11960, Heavy, registro-condominio.txt = 73,926 tokens, CPU load from other builds):
  old form, 2nd question rereads 75,293 tokens (cache 20), first word at 309.7 s; new form 807 tokens
  (cache 73,922), first token 12.4 s, but first word 77.7 s: ~750 thinking tokens at ~16 tok/s. The
  idle slot also survived another chat in between via `cache-ram` (4 tokens processed, 73,922 cached).
  Thinking options on two follow-ups (lookup, count): unbounded 27 s / no answer within 3000 tokens;
  `thinking_budget_tokens` 128: 7.8-8.2 s; think off: 0.5 s. Lookup right in all three, the count
  (truth 13) wrong in all (14): counting needs a tool, not more thinking. Chosen: 128-token budget for
  follow-ups on an attached document (context_budget.cap_follow_up_thinking). rc1's Bassani/Coperture
  Lariane answers came from registro-assemblee.txt, a different file; registro-condominio.txt says
  Venturi (from 1 April 2024, 2,340 euro + VAT) and Edilcoperture Sala (48,600 euro).

- **2026-10-29 — In the app, every chat message swaps Heavy and Light.** rc1 trial in the real window
  (S4 rows 26–44): the first word took 25–62 s even for one-line answers. `~/.ollama/logs/server.log`
  shows, for each message, "predicted to exceed available memory, evicting": Light (9.2 GiB, the
  router) evicts Heavy (30.5 GiB at 262144), then Heavy evicts Light, usually reloaded with mmap
  disabled (`load_mode = none`, a full read from disk). The limit is `system_free` (≈26 GB with the
  Docker VM and the apps running), not the GPU (45 GB free). It already happened at 32768 (14:16,
  21.5 + 9.2 GiB). A project also loaded Heavy at 65536 (20:47, 21:10), so some part of the job still
  asks for less than the chat. The chat's own limits also count silence only: a 212 KB attachment
  (≈76K tokens, 2.8 bytes per token) was still being read at 52K tokens when the 120 s analysis limit
  stopped it; the limit now adds the attachments' reading time at 80 tokens/s (`reasoning::read_s`).
  Tried and reverted the same evening: Heavy chatting at 131072 (≈25 GiB predicted, room for Light's
  9.2 GiB). Founder decision: "256k è il minimo per ogni servizio", now a test
  (`chat_context::no_configured_context_is_below_256k`); co-residence of Heavy 256K and Light goes to
  the embedded llama.cpp engine. Also rejected: routing with Heavy itself (97/104 on h1, c1, a1, r1 against Light's 104/104; its misses
  read attachments with cat, head or PyPDF2).

- **2026-10-29 — Heavy at 262144, and what a larger context costs in time.** Heavy loads at n_ctx 262144
  on the M2 Max (KV 5,120 MiB + 512 MiB MTP, all on the GPU, 12.6 s, no swap growth; needle found at
  ~19K and ~107K tokens, session C). Prompt reading slows with depth: 19,135 tokens at 501 tokens/s,
  107,565 tokens at 197 tokens/s (`~/.ollama/logs/server.log`, "prompt eval time"). The turn limits
  were derived from output speed only, so a 576 KiB view read cold (≈150K tokens) would have hit them:
  turns now get `prefill_allowance_s` for the part of the view above 144 KiB. Ollama does not reload a
  model for a request asking a *smaller* window (bench 15:04–17:06: one load at 65536 although spec and
  review ask 32768), but does for a larger one (17:06: the 65536 Heavy still loaded, a 262144 request
  loaded it again): so the chat, the warm-up and the job all ask Heavy for 262144. Evidence: `developer_tools::MODEL_NUM_CTX`, `chat_context::HEAVY_CHAT`, their tests.
- **2026-10-29 — llama.cpp's router rewrites preset names after a colon; Ollama's local qwen3-vl has no
  projector file.** `common/preset.cpp` `canonical_tag` (b11960) upper-cases the tag after the last `:`
  of a preset section (`qwen3.5:9b` → `qwen3.5:9B`, `qwen3.6:35b-coding` → `qwen3.6:CODING`), so router
  ids must have no colon (`Entry::router_id`). The local `qwen3-vl:8b` (manifest `901cae73…`) keeps 459
  `v.*` vision tensors inside the weights; llama.cpp needs a separate `--mmproj`, which the registry's
  current manifest (`9cf69da2…`) has. Light, Medium and Heavy ship projectors. KV at 262144 f16 from the
  GGUF attention shape: Heavy 5 GiB, Light 8, Medium 16, vision 36. Also: Homebrew's framework Python
  re-execs itself, so `ps -o args=` never shows the path it was started with — identify a child by pid
  plus `lstart`, not by its command line. Evidence: docs/research/embedded-engine.md; real router run
  with the generated preset (no model loaded), `/models` args.

- **2026-10-26 — Medium's limit is time, not the tools.** With the environment fixes, Medium lost two
  of four bench tasks to the 60-minute deadline, one with a program the hidden verifier passes
  (ml-kmeans, 41 turns) and one after its brief alone timed out at 240 s (csv, 13 turns); Heavy ran
  the same tasks in 15-55 minutes. Any Medium measurement must report deadline losses separately.
  Evidence: `output/bench/2026-10-26/*-qwen3.8_27b-tool`.

- **2026-10-25 — "Loaded" is a moment; another Ollama client can evict a model 50 ms later.**
  Startup at 21:35 on 2026-10-24 failed with "Arc Light non risulta pronto" (diagnostic zip
  `Earendel-diagnostica-20261024-213457-3df2ecb7`). `~/.ollama/logs/server.log`: Light's preload
  answered 200 at 21:35:17.33; at 21:35:17.388 a bench's queued Heavy request (num_ctx 65536,
  22.8 GiB predicted) evicted it, and startup's `/api/ps` read at 21:35:17.39 found only Heavy. A
  successful preload proves the weights load on this Mac; Ollama reloads Light on the next request.
  Startup now treats that as ready and says who holds the memory; only a failed preload (Ollama's
  reason shown) or an unreachable Ollama fails. Test against a fake Ollama that answers chunked.

- **2026-10-19 — Heavy GGUF is stable; MLX is faster only at long context.** Same prompts on the
  M2 Max (`bench/tools/engine_speed.py`): short prompts are equal (GGUF generation 42–71 vs MLX
  65–69 tok/s), but at ≈20k tokens GGUF evaluates prompts at 270–350 vs 605–770 tok/s and
  generates 18–24 vs 54–62 tok/s, fully in GPU memory. 120 minutes of real Heavy jobs on GGUF
  (actor and reviewer v2): 555 calls, no engine error. Heavy now installs as GGUF
  (`prepare_models.SOURCES`). Evidence: `docs/research/m1-7-heavy-engine/`.
- **2026-10-19 — A bench loop must not refuse itself.** `bench/run.py` refuses to start while a
  process whose command line contains `bench/run.py` runs, and while scripts/bench/tests are
  uncommitted. A shell loop launched with the runner's name in its own command line, or with an
  uncommitted draft in the tree, spun through hundreds of refused rounds in seconds. Launch long
  loops as `bash <script file>`, commit first, and stop a loop after a few fast refusals.

- **2026-10-18 — Goose ignores the server's context; 83k-token prompts crash Heavy MLX.**
  On Heavy U05 Goose sent `/v1/chat/completions` prompts of 83,506 tokens to a server with
  `OLLAMA_CONTEXT_LENGTH=32768` (Goose does not read `num_ctx`; it grows its history until
  its own limit). Three times the MLX runner died with `panic: mlx: [METAL] Command buffer
  execution failed: Impacting Interactivity (0000000e:kIOGPUCommandBufferCallbackErrorImpactingInteractivity)`
  while processing such a prompt: macOS kills a GPU job that runs too long. Evidence:
  `output/ear-104/review-v2-runs/engine-failure-20261018.txt`. Fix in `developer_agents.py`: agents are told 32k (`GOOSE_CONTEXT_LIMIT`, OpenCode
  `limit.context`, Codex `model_context_window`) and the proxy refuses bodies over 128 KiB
  (`413 context_size`). Earendel's own tool loop keeps its context under 64 KiB and never hit it.
- **2026-10-18 — `cache: offset N exceeds N-1 stored keys` now also on Heavy MLX, Ollama
  0.40.6.** `panic: cache: offset 7049 exceeds 7048 stored keys` during Earendel's own reviewer
  `/api/chat` call (6.5k-token prompt with a prefix-cache hit), after the three Metal panics
  above, on Ollama 0.40.6 (the run started on 0.40.5). Earlier this panic was seen only on
  Light MLX. The job ended `local_model_failed`. Heavy MLX is not stable enough for long job
  sequences until M1.7 finds a GGUF alternative. Evidence: `output/ear-104/review-v2-runs/engine-failure-20261018.txt`.

- **2026-10-16 — Ollama MLX runner breaks on M1/M2 for Light/Medium.** Ollama 0.40.3 MLX
  (nvfp4 safetensors) panicked mid-stream: `Maximum threads per threadgroup is 896 but
  requested 960 … sdpa_vector_2pass` (qwen3.8:27b) and `cache: offset N exceeds N-1 stored
  keys` (qwen3.5:9b). Ollama answers HTTP 200 and then sends an `{"error": …}` frame.
  0.40.4+ fixes the first ([ollama/ollama#18956](https://github.com/ollama/ollama/pull/18956)),
  but on 0.40.5 Light MLX still stalled for 10 minutes. Fix: GGUF `q4_K_M` weights under the
  pinned names (`prepare_models.SOURCES`). Heavy `qwen3.6:35b-coding` (MLX MoE) ran a long
  probe without errors.
- **2026-10-16 — Measured speeds on the M2 Max 64 GB:** Medium GGUF ≈ 8–10 tokens/s
  (≈ 3 tokens/s with long context on MLX), prompt eval ≈ 50–170 tokens/s; Heavy MLX MoE
  ≈ 74–92 tokens/s. One complete 9 KB Rust file takes Medium 5–7 minutes. Every time limit
  must be derived from these numbers.
- **2026-10-16 — Heavy can run away.** In the single-JSON loop Heavy lost 3 of 12 rounds to
  50–58 KB of unusable output (`model_output_too_large`). Small tool calls avoid it.
- **2026-10-16 — Docker Desktop returns freed disk space lazily;** the stopped container
  `discman-qdrant-1` holds another project's data — never prune it (founder: ask that project's
  owner first).

- **2026-10-30 — Open WebUI drops the model's system prompt from the call after a tool result.**
  - `middleware.py` sends that call with `bypass_system_prompt=True`, so a system prompt kept in the model's
    params (Arc's "Sei Arc…", which stood before the document's RAG context) was missing from it. The two
    calls of one turn diverged at token 2003 (slot files of the live run, detokenized with `/detokenize`), and
    the engine kept them as two caches. Live: R8a read the 16K-token document again after the tool (25 s);
    R8b restored the other chain on each call (979 + 1562 tokens recomputed, 19.7 s to the first word).
  - Fix: the context filter puts Arc's instructions and the date first in the request's own system message;
    the models carry no system prompt. Measured on Light, same document: the call after the tool recomputed
    13,342 tokens (28.8 s to first output) before, 34 tokens (0.19 s) after; one slot file per chat instead of two.
  - Anything that must reach every call of a turn goes in the request, never in the model's params.
  - A date line kept in the system message must not carry the time: it would change the prefix every minute.
    Without it the model said the year was 2024; with it, the right date. The time comes from Open WebUI's
    time tool.

- **2026-10-30 — Light routes chat follow-ups as well without thinking, but not project corrections.**
  bench/routing/followups-f1 (32 follow-ups with their history, Light, 2 repeats): thinking 96.9 %,
  median 4.0 s, p90 8.3 s; without 93.8 %, median 1.7 s, p90 2.8 s. The only extra error was "non
  funziona con i file in latin-1, sistemalo" after a delivered project, answered in the chat (both
  repeats). The host now routes without thinking only follow-ups in a chat without a project
  (`chat_agent::router_thinks`); on the same rows that gives 96.9 %. Skipping the router on
  follow-ups was ruled out: the chat cannot start a project, and f18-f23 ask for one mid-chat.

- **2026-10-30 — Heavy can loop in its reasoning after deciding the answer; chat turns need a thinking budget.**
  - Live final7: "oggi che data abbiamo?" thought 6,024 tokens and expired at 120 s; a web answer reasoned
    2,209 tokens (40 s) before its first word. Chat turns had no budget: every request thinks
    (reasoning.choose) and the engine's default is 12,288.
  - Reproduced on Heavy with the chat's real system message and Open WebUI's builtin tools (24 questions
    from bench/routing): reasoning median 837 tokens, p90 1,423, max 2,058 on answered turns. One simple
    question ("Correggi gli errori…") decided its answer at ~800 tokens, then repeated "Wait, I'll just
    write / Okay, let's just write" to 7,000. The date question was right 6/6 (100–500 tokens): the loop is
    intermittent, not about the date.
  - context_budget.CHAT_THINKING = 1536 caps every chat turn that thinks (follow-ups on a read document
    keep 128). Failed or expired turns now keep their reasoning in RuntimeDiagnostics/failed-reasoning.
- **2026-10-30 — A chat command's `inputs` can name the attachment it reads.** Light recreated
  scontrini-ottobre.csv from its three preview lines; such inputs are never written, but they disabled the
  rescue to the chat. Commands that fail on ";" or decimal-comma tables now rerun on a plain copy, then
  fall back to an answer from the files.

## Harness and agent loop

- **2026-12-03 — Removing a host rule: list what it protected, and put each switch on its own (0.5.0 s3).**
  The separate brief had five consumers (the request's reading, blocking questions, host builders, the
  `understood` line, the plan card); each has a replacement or never fired on the 64 GB Mac, so the app
  turns it off and `EARENDEL_BRIEF=1` brings it back. Rules for weaker models (4 actions per turn, the
  refused second program) were relaxed behind `EARENDEL_MAX_CALLS_PER_TURN` and a delivery note. The early
  rewrite refusal was NOT lowered to 1: tests encode the measured football build (82 min of whole-file
  rewrites). A tolerant apply_edit matches only whole lines differing in whitespace, indentation or
  typographic quotes, found once; never a similarity ratio. A per-turn reasoning budget is the only
  cache-safe reasoning knob, but it caps nothing while actor turns run with reasoning off: not pursued.
  None of these is claimed faster until the quick bench A/Bs each switch. See
  `docs/0.5.0/s3-thin-harness-progress.md`.

- **2026-12-02 — A null runtime from the router can still force a language and interface.** In job 20261202T132040148Z-2bbd411e the next two host stages supplied a Python launcher and CLI-only verification before the actor wrote anything. Compare the rendered brief, actor opening and checks on an empty workspace, then repeat after the actor writes its own files. [Trace and replay](research/technology-choice-2026-12-02.md).

- **2026-12-02 — An inferred runtime can add an unrelated repair after the requested program already works.** The Lua totals job wrote a valid script, README and sample, then spent another 48 seconds after the first finish asked for Python source. The downloaded Lua program returned the exact expected TSV on previously unseen input. Runtime selection, the generated source and the actual terminal command each supply different evidence. Keep incoming files distinct from new implementations when choosing a finish check. Project job 20261202T121339937Z-58d64933.

- **2026-12-02 — Cargo exit status and executable export have separate limits.** Firefly job `20261202T111403779Z-f95c688b`, journal rows 345–347, recorded a build with no exit code and nine passing tests. The host tried to read the completed debug executable under the 64 MiB archive limit. Stream 36 removed 8,742 files (8.1 GiB). The subsequent cold build exposed a separate launcher issue: invoking the resolved Cargo binary bypassed rustup’s project selection, and dependency-local pins selected rustc 1.83.0 and 1.85.1 in streams 37 and 40. Regressions: `cargo_build_keeps_an_oversized_executable_local_and_exports_the_project` and `open_cargo_checks_keep_the_project_rustup_launchers`.

- **2026-12-02 — Reading a project slug can invoke a live getter.** Admission accepts a reference from an overridden `project_request`. Reads before branch lookup, slug selection and reopening can return different values or fail after writes to the turn. Keep them at their call sites. Once a resumed contract has been rebuilt locally it can instead be moved through reopening. See the six-site comparison in `docs/refactor/BASELINE.md`.

- **2026-12-02 — Test allocation and elapsed time independently on attachment paths.** Borrowing the input pairs reduced cumulative allocation by 2,103,670 bytes in a four-file harness. A workspace that copied every write measured 1,660 → 1,670 µs; the compiled job measured 1,524 → 1,489 µs. The upstream byte encoder removed over one million allocations per MiB. Keep the two workloads and the measurements separate. [Paired measurement conditions](refactor/BASELINE.md).


- **2026-12-01 — Bind a refusal fixture to the policy that produced it.** Both network approval and destructive-command approval return `command_denied`. On the original Rust host and on the refactor the network branch gives its own English network-specific explanation. Copying the destructive-command template into that test produced the same failure on both builds. `57edf97ac` pins the network reply at the tool entry point.

- **2026-12-01 — Track the consumers of former parity helpers.** R0 removed six binaries on its original branch. Integration kept the sandbox helper for two Rust integration suites. Current counts and consumers are in the [R1 measurements](refactor/BASELINE.md#reader-refusals--2026-12-01).

- **2026-11-30 — Measure time before the first file.** A GIF job spent 881 of 892 seconds in model calls. A compulsory brief adds work even when a change names the only project file. The one-file edit path now omits it. The stopwatch repeat began with a file read and still took ten minutes. Evidence: `ce95c3b0`, `cbc1e88f` and the GIF journal and G6a in the 30 November trial.
- **2026-11-30 — Opening the delivered project is a separate execution path.** A Python project with a local interpreter needs that interpreter in both the terminal and its usage instructions. An exported page needs its local libraries, and a failure to copy them belongs in its job history. A command can write generated output in `build/` even where the source-editing tool refuses that directory. Evidence: `94dc9e04`, `8c4323b4`, `0fc5c378`.
- **2026-11-30 — Preserve the artifact and its usage separately from the transcript.** A successful probe can be a test invocation. Quoting it as the launch command loses the user's arguments. A reached service supplies stronger evidence for an address, and a page's Open action needs the actual publication receipt. Project edits still need their review link and a project that also produces a picture still needs its sources. Evidence: `7cc6c0d0`, `f8f84ab4`, `45594c65`, `b8e3d69d`.
- **2026-11-30 — A workspace panel needs the selected chat's identity.** Counts taken from all jobs made unrelated work appear in the current chat. Bind job starts and panel counts to their chat, refresh them when the menu opens, and read step text without the code toolbar. Five session tabs and their selection were restored on the `f711d93c` recheck. Evidence: `385d2eef`, `c9994614`, `57b3c117`, `dc42a59e`, `c9385614`.
- **2026-11-30 — Separate a request's file type from its subject.** A notebook or an app icon can mention a page without requesting HTML. A named format and a change that leaves bytes identical both carry evidence the delivery can report. For a PDF contents page, titles and page numbers must come from the rendered document. Evidence: `7e2acbef`, `d3e224b0`, `3e763d4b`, `65868d74`.

- **2026-11-29 — A passing test count can hide an unused package mirror.** The check script isolates HOME. The offline install test returns early when no mirror is visible. With real wheels it failed because the test selected Python 3.15 while the job used 3.12. Supply the mirror and job interpreter and verify the package was installed when qualifying that path. Evidence: `scripts/check.sh`, `6a959bc2` and `round1.json` in the 2026-11-29 audit.

- **2026-11-29 — npm certificate lookup depends on the Node distribution.** Homebrew Node read its OpenSSL certificate store from a path the job terminal could not read. Repeated TLS failures made an Express install take 14 minutes. The bundled Node distribution used other roots. The regression exercises actual registry installs with the tool order of the isolated check. Evidence: `f2151067` and the J7 journal in `output/prova-dal-vivo-2026-11-29/RISULTATI.md`.

- **2026-11-25 — A job looped on its own test because each run failed the same way after a different edit.**
  Collaudo final build, server job «/somma» (915 s, journal `20261125T045930752Z-24a0add6`, 45 turns): the model
  wrote `tests/test.js`, which waited 5 s per test for a line the server prints on stdout while reading stderr,
  so all 10 tests ended at their own 5 s wait («Timeout avvio server»). `node_test` ran three times (turns 8, 10,
  13, 50 s each, exit 1, `timed_out: false`) with output identical apart from its numbers; between runs the
  model edited the test file, so the repeat guard (same call, same files) never fired. Time: models 706 s,
  commands 163 s; the three identical runs 150 s; calls refused after a full generation (two
  `edit_required`, one `edit_source_missing`, two `repeated_call`) cost 222 s of turns, and each `repeated_call`
  returned only `{ok, exit_code}`. Guard: a failed run_check/run_command whose output, with durations, line and column numbers, ports and
  addresses blanked (`failure_signature`; a computed value is kept, so 211 → 213 is a change), equals the last failed run of the same call says which turn failed that way, plus
  what did not come when the output shows a wait (`waited_note`); a `repeated_call` returns the earlier
  output. It recovers about the 150 s of identical runs, not the long rewriting turns. Also seen: the
  server's own `listen EPERM` on a port outside `EARENDEL_TEST_PORTS`. Tests:
  `a_check_that_fails_the_same_way_after_an_edit_says_so_and_what_timed_out`,
  `two_recorded_runs_that_differ_only_in_their_times_have_one_failure_signature`,
  `a_repeated_call_shows_the_earlier_output_instead_of_running_again` (recorded outputs in `job/src/fixtures/`).

- **2026-11-25 — The learned-skill path waits for a host verdict; lessons wait for the person.**
  `developer_skill_learning::verified` needs an `acceptance` or `real_input` row with `ok: true` (rows that
  only some jobs write, e.g. a program run on the person's file); not checked whether any job still reaches it
  after f6920b7a. Lessons and recipes (`lessons.rs`) use the person's reaction instead.
  Open WebUI's thumbs are stored in `webui.db`'s `feedback` table (`type 'rating'`, `data.rating` ±1,
  `data.comment`, `meta.chat_id`/`meta.message_id`, seconds), nothing pushes them to the host, so the
  host reads them when the person next writes or opens the page. A job's context lines (`Host::today`)
  reach the opening, the builder subagents and the acceptance spec: the `<learned>` block goes there
  with no change to the job crate. Words alone classify most replies, but only as whole words: as
  substrings «funzionalità» confirmed a job and «debug» corrected one. A long message with a «non» is
  more often a new request than a complaint, so the generic negation rule applies to short replies
  only. Word overlap between two requests of one runtime is mostly its nouns («script», «python»): they
  are left out before comparing (`lessons.rs`, tests `lessons_tests.rs`). Not tried live yet: the writer
  call and the embedding (opt-in, `EARENDEL_LESSON_EMBED=1`).

- **2026-11-24 — Real-app testing of the end-of-job rule found host defects, not model ones.** collaudo-app on
  builds 6–14, Qwen3.6 35B Q4 and Q8 + MTP: correct programs went out unverified or failed because of the
  host. Examples:
  - acceptance ran the instruction's own placeholder (`python3 <file>.py`) and guessed names (`node script.js` for a `main.js`);
  - the checker took a delivered `spese.csv` for the program's output, ran in its run folder and deleted it before the run;
  - the data helper read a missing file's name as a one-column CSV;
  - a one-character answer («—») could not be quoted against the per-step trace;
  - a review that cited nothing turned a 3/3 browser pass into «con riserve»;
  - the model judge disliked a correct tie and the model stripped its output to please it;
  - an HTTP server was checked as a page (`no_page`).

  Lesson: when a delivery is «non verificato», read the checker's contract and inputs in the journal before
  blaming the model (they are journaled now); test each host check through the real sandbox, not only with
  fakes. Fixes 55421664, 5d75ef3c, 900562d0, 94bb574d, 14ef57c5, 8d3b8e60.

- **2026-11-24 — The host must never send work back for its own guess.** The live spinning top (Qwen3.8 27B Q8_0
  job, journal `20261124T180850681Z-a6c09041`) was done at 10.5 min and delivered at 57: the acceptance
  contract, written before the page existed, clicked a control it had invented («topo», in Italian against
  its instruction), and the host refused three good finishes for it; each refusal brought a whole-file
  rewrite at 5 tokens/s. tempi-lavori found the same pattern in 102 journals (identical refusals 87 min,
  non-applicable checks 34 min, rewrites 82 min, refusals with no recorded reason 32 min). Rule now (one gate,
  `rework_allowed`): rework only for a defect the host observed and the model can act on, once, never with a
  detail already given, within the time to the first finish, answered with an edit; anything else is
  delivered «non verificato» with the reason. Second lesson: with the display off or the screen locked, WebKit
  runs no animation frame and clamps hidden timers to a few a second; the helper now drives the page's
  frames with its own tick. Fixes 7e1bf513, ad4ad9f9, 726edd5e, c10726a2.

- **2026-11-24 — The host's browser never ran an animation frame, so every animated page passed.** `web_check`
  opened WebKit in a window never on a screen and never dequeued AppKit events: `requestAnimationFrame` ran
  0 times (measured), so the spinning top whose loop threw `mat4RotateZ` on its first frame, and any 3D scene,
  looked fine. Off-screen windows count as occluded too; a transparent, click-through window keeping one pixel on
  the main screen's corner, with AppKit events pumped, runs ~50 frames a second and the person sees nothing.
  Second lesson, from the flight simulator (`turbina-volo.md`): a checker that reads only the final page text
  cannot see a control that moves its value the wrong way; the page text before and after every step is
  compared now, and a page nobody used (no click, key or drag) is never «verified». Scripts injected from the
  host's content world dispatch events whose extra properties the page cannot see (`keyCode` 0): set them in
  the event's init. Fixes e88607dd, b2661bf9, 81662575.

- **2026-11-24 — Exercise the browser through the native job wrapper.** On final29 a single HTML page
  took Qwen3.6 35B coding Q4 377.1 s to deliver. The first file appeared at 83.5 s and review used 239.5 s.
  The runtime-specific brief requested a Python executable. WebKit was available in the app bundle, but
  its workspace journal advertised the browser tool and inherited a default implementation that returned
  `web_check_unavailable`. The host recorded zero of two behavioral checks and still published a verified
  event. An independent browser exercised the delivered page successfully on three known input/output
  pairs. Reproduce with `output/integrazione-29-logs/baseline-sviluppo` in the integration worktree.
  On the feature branch a regression exercises the journal with a real local page and WebKit.
  Three native iterations exposed both an exhausted multi-call review and a chat whose JSON history
  was missing the assistant row even though Open WebUI's normalized table contained it. On 8d05e182,
  both downloaded ZIPs matched the project manifests and the seven independent interactions passed.
  The repeated parking task took 145.7 s (review 5.4 s). The missing-row recovery was exercised separately
  with a real SQLite store, including reopening the chat and downloading the ZIP. See
  `output/lavori-veloci/live-candidato/CONFRONTO.md` in the feature worktree.

- **2026-11-24 — A web page can respond to controls and still depict the wrong object.**
  Qwen3.6 35B coding Q4 produced an offline HTML page that painted different pixels on drag, zoom and reset. Independent screenshots showed a thin hook in place of a recognizable turbine. A count of moving pixels and an empty browser error log were insufficient acceptance criteria. The native job also selected a Rust desktop observation gate for its HTML contract and attempted to finish 23 times. The regression for the gate uses a different static visualization. Evidence in the external benchmark directory under `chat-nativa/turbina-63a906a1`.
  

- **2026-11-24 — A single HTML page cost 47 minutes, half of them Earendel's.** Inkling 2 Mini Q8 on final29's
  test build (progetto-4f59f4c0eefc): 8 min plan, 11.5 min writing a Node generator `main.js` because the job
  contract demanded a program (node_check), 7.5 min fixes, 5 min looking for a browser (check_web absent in the
  app), over 10.5 min of review. Qwen3.6 35B had written a fake `main.js` «for the mandatory check» too. Also: the
  English verb «Build» was parsed as «compile an existing project» and blocked every write (fixed in
  `ai/lavori-veloci` 11b5c6ba); a WebKit check without actions can pass before an animation-loop error; a page
  declared standalone may still import CDN scripts. Lesson: deliver the artifact the person asked for, verify it
  by using it (click, drag, stop), and size review to the job. Evidence: `turbina-volo.md` (branch
  `ai/inkling-2-mini`), Codex handoff of 2026-11-24.

- **2026-11-23 — H-047's «the job did not get the choice» was a journal that drops the answer.** final28r,
  journals `20261104T143458791Z-0a659969` and `20261105T000101211Z-00a51310`: the `result` record of the
  `ask_person` call was `{"summary": {"ok": true}}` because `Journal::result` kept only ok, reason,
  exit_code and output. No log records the POST to `/earendel/questions`, so whether the job got the
  option could not be told either way; the check looked for the option's text in that record and could
  never pass. Fix: the summary keeps `answer` (null for «Decidi tu», cut to 500) and `written` for
  `ask_person` only. A tool whose result carries the person's input needs it in the journal, or no
  check and no later reader can see it. Test: `journal_tests::an_ask_person_result_keeps_the_persons_answer`.

- **2026-11-03 — A stop the sandbox gives one command is not the job's cancel.** final28d job «somma-web»
  (request f5a4b6b3, journal `20261103T101736370Z-94b77cdc`, seq 63-69) ended `cancelled` at 283 s with
  nobody pressing Stop. It was first blamed on a chat page reload, but the page did not reload: no `GET /` after
  11:16:57, and `GET /_app/version.json` is SvelteKit's version check, which runs every 60 s at :57. Cause:
  the background line 20.1 (`python3 main.py &; sleep 2; …`) ended while `sleep 3` (21.1) ran beside it.
  `stop_beside` (9d058c2a) kills the command beside it through an event added to that command's cancel
  events, so its report said `cancelled: true`, and `tool_loop` ends the job on any cancelled run
  (`error:CancelledError`). Fix (`runs.rs`, after `execute`): when only that event fired, the run is
  `ok: false, reason: "background_ended"`; the caller's own cancel still cancels. Rule: a stop the host
  gives for its own reasons gets its own reason; `cancelled` means only the caller's Stop.
- **2026-11-03 — A background server needs the ports of its own run, and the next command needs to reach
  them.** final28c job «somma-web» (journal `20261103T081311956Z-dfb89638`): `PORT=8080 python3 main.py &`
  in the background, then http.client to 127.0.0.1:8080 → `[Errno 1] Operation not permitted` ten times;
  the model wrote that the sandbox allows no network, not even localhost. Causes: every run leases its own
  three loopback ports (`EARENDEL_TEST_PORTS`, `ports.rs`), only those are in its policy, and no tool text
  said so; the next run was refused while the background one lasted (`begin` in `runs.rs`), and would have
  had other ports; its leftover sweep (`sweep.rs`, sandboxed Python in the workspace) would have killed the
  server too. Fix: the background command's ports are in its result and `StateHandle::background_ports`;
  one command may run beside it (`Slot::Beside`) with outbound rules for those ports only, and each run's
  sweep spares the other run's processes by their run marker. Two traps: a trailing `&` in a background
  line ends with the shell (its process group is killed), and `curl` is not among the shell programs, so a
  model tries Python's http.client. Tests: `background_runs.rs`
  `a_server_in_the_background_is_reachable_from_a_command_beside_it` (fails without the sparing sweep on the
  second request). Security review of 34dc15fb: the grant to those ports must not outlive their lease, so
  the background run stops the command beside it and waits for it before closing its ports
  (`stop_beside`; test `the_command_beside_stops_before_the_background_run_gives_its_ports_back`). A second
  review (9d058c2a): a new command could still begin beside it between the stop and the close; admission now
  closes first, in the same critical section (the ports are cleared, and a command may begin beside it only
  while its ports are listed). That window is not reachable deterministically from a test.
- **2026-11-03 — Journal stream numbers are not background command ids.** The journal numbers streams by
  command records (`streams/<n>.log`), the job numbers its background commands from 1; the background run
  had no record at all, so `streams/1.log` showed the first command, a `mkdir` refused because shell
  commands write only in build/ (by design: the model got the host note and later used write_file). The
  background run now writes its own record (`"background": true`, the starting call's `call_id`) when its
  end is read. Test: `journal_tests::a_background_command_gets_its_own_stream_under_the_call_that_started_it`.

- **2026-11-03 — A verifier's evidence rule can block correct work, and the actor then chases a ghost.**
  Live job progetto-317b11de5219 (47 min, CSV to JSON; journal + evidence): the program was right after
  6 minutes. The checker's judge quoted the output with one `"` dropped (`"Luigi,`); `judged_answers`
  required the quote verbatim, so the match became `not_matched`, blocking twice
  (`CHECKER_BLOCKS_PER_JOB` = 2). Arc read `"Luigi,` as a comma bug and spent 41 minutes (79 rounds,
  six turns lost to the thinking budget at ≈ 140 s each, Heavy at ≈ 29 tokens/s under memory pressure)
  rewriting separator sniffing; the rework broke the tests' indentation, which the review then
  caught, and the job went out reserved anyway. 162 commands were not a loop: 89 were the checker's runs
  and listings at four finishes (≈ 22 each, < 1 s in all), 30 the host's runs after each edit, 39 Arc's
  own one-line probes; no arc-tool-parity tool was used. Cause and cure: an evidence check must
  compare what a quote *says* (words and numbers in order), and evidence that fails it means "not
  compared", never "wrong", because the actor cannot fix a judge's copying. Record every problem the
  actor is told: the third check's verdict was not recoverable. Tests in `developer_checker.rs`
  (`a_match_quoted_with_a_punctuation_slip_still_counts` and neighbours).

- **2026-11-03 — A third of a developer job was answers thrown away, invisible in every metric.**
  Eight jobs of 11-02 (journal + evidence `metrics`, `docs/design/job-time.md`). Wall 5645 s:
  actor turns 32 %, review 32 %, commands and checks 0.7 %, and ≈ 1630 s (29 %) that no recorded call
  explained. The lost time lined up exactly with `thinking_fallback: review_output_limit` and failed
  contracts. A thinking attempt that reaches the output cap is discarded and asked again without
  thinking, and only the second call's metrics were kept. Four of ten traces ran out (11 000 tokens),
  one of eight judges (8000), and three of nine contracts hit the shared 8000-token cap of
  `acceptance` (finished contracts ≤ 561 tokens). One job ran out on the same trace in both reviews.
  Fix: a 24 000-byte thinking budget on thinking attempts (largest finished thinking 19 492 bytes),
  a 2500-token contract cap, no thinking for a step that already ran out in the job, and the lost
  time recorded (`thinking_lost_ms`, `elapsed_s`). Tests:
  `developer_review_v2::tests::a_runaway_thinking_attempt_stops_at_the_thinking_budget_and_its_time_is_recorded`,
  `…::the_contract_has_its_own_output_cap_fitted_to_measured_contracts`,
  `…::a_step_whose_thinking_ran_out_is_asked_without_thinking_next_time`, and the step assertion in
  `builder_tests::a_contract_that_failed_before_the_code_is_asked_again_and_run_at_finish`.
  Expected ≈ 900 s less over those eight jobs (arithmetic on recorded token counts, not yet measured
  live). Lesson: a fallback must record what its failed attempt cost. When wall time and summed
  metrics disagree, look for discarded calls first.

- **2026-11-02 — The checker read only stdout of a program that writes `main.py IN OUT`.**
  final27c, progetto-b01f7c7b14ab (Celsius→Fahrenheit CSV): `output_of` recognised an output file only
  as the contract's `output` or after `-o`/`--output`, so a program that writes the file its last
  argument names was judged on its empty stdout. Now the last argument naming a file no check gives
  (not a source) is the output, read from the program's own run folder; test
  `the_file_a_positional_argument_names_is_the_output_read`. This was not what failed that job,
  though: its contract, written before the code, gave one argument (`input_temps.csv`), the delivered
  program needs two, and all six runs printed argparse's «the following arguments are required:
  output_csv» with exit 2; same text for different inputs became `input_ignored`. A contract whose
  invocation the delivered program refuses is still open. Also: `shows_found` does not find a number
  that follows a comma (`Roma,100,212.00`), on purpose (decimal comma), so CSV fields with `,` can only
  be judged on `sees`.

- **2026-11-02 — A contract that fails once before the code left a working program «Con riserve».**
  final27, progetto-2b3e8820e107 (word counter, 659 s): the job's evidence file
  (`.earendel-jobs/<id>-evidence.json`, history[1]) says `{"phase": "contract", "ok": false, "reason":
  "review_output_limit"}`: the contract answer ran into the 8000-token cap of the `acceptance` step
  (about two minutes, 10:16–10:18). `make_contract` asks only once (`contract_asked`), so the checker
  found no contract and reported `no_contract` with 0 checks, while the coordinator's L3 run found the
  program right. The journal does not record the contract phase; the evidence file does. The
  acceptance step's disagreement «no arguments → exit 2» did not weigh: it was unvalidated and ran
  `python3 <file>.py` literally (the placeholder of `acceptance_spec_instruction.txt`), so it proved
  nothing either way. Now the checker asks once more when no contract exists, naming the delivered
  top-level programs (`delivered_programs`); test
  `a_contract_that_failed_before_the_code_is_asked_again_and_run_at_finish`. Not known: what the
  model wrote for 8000 tokens (not saved); the second ask can run away the same way.

- **2026-11-01 — `TOOL_SERVER_CONNECTIONS` reaches only a new chat database.** Open WebUI keeps its
  settings in `webui.db` (`config` table) and seeds a key from the environment only when the key is
  missing (`models/config.py: seed_defaults`, `Config.get`); afterwards the saved value wins. The founder's
  database already holds `tool_server.connections = []`, so on that install neither the connectors' MCP
  server nor the session search reach the chat from the environment: only a fresh database sees them.
  So until this fix the connectors were out of the chat on every existing install: a defect of its own,
  found by the session search. Fix (founder's coordinator, 2026-11-01): `chat_server::pin_saved_settings`
  merges Earendel's two servers into the saved `tool_server.connections` at every start, keeping the
  person's own servers and never doubling ours; nothing else in that table or the chats is written.
  Evidence: read-only `SELECT` on the founder's `webui.db`; Open WebUI source in the bundle; test
  `earendels_tool_servers_are_merged_into_the_saved_ones`.
- **2026-11-01 — A read-only SQLite reader of a WAL database still makes `-wal` and `-shm`.** Opening
  `webui.db` with `SQLITE_OPEN_READ_ONLY` while no writer has it open leaves an empty `-wal` and the
  `-shm` index beside it; the database bytes stay the same and no frame is logged. A test that compares
  the whole folder fails for this; compare the database file and the log's length instead
  (`session_search::tests::the_chat_database_is_only_read`).
- **2026-11-01 — Session search speed depends on how common the words are.** On 60 000 synthetic messages
  an FTS5 query whose words are in nearly every message ranks every row: 214 ms median in a debug build
  with a 24-word vocabulary, 103 ms with a Zipf vocabulary of 5000 words, 38 ms in release. The debug
  build compiles SQLite without optimisation; judge timings on the release build.

- **2026-10-30 — Subagents offered but never used: the brief made "use helpers" a program
  requirement.** final6 F4 asked for the parts "in parallelo a più aiutanti". The Heavy prompt,
  decoded from llama.cpp's saved KV slot (`engine/slots/*.bin`: magic, version, count, then int32
  token ids; vocabulary from the GGUF `tokenizer.ggml.tokens`), carried 16 tools including
  `delegate`; the journal shows 0 delegate calls. The brief turned the instruction into "processing
  in parallel with multiple workers", the reviewer enforced it, Arc wrote a ThreadPoolExecutor, and
  its finish summary ("tre parti eseguite in parallelo") reached the person after "Cosa ho fatto:".
  Fix 6a4d04ab: brief rule (how the work is done is never a program requirement), delegate's
  description, and an "Aiutanti:" delivery line from the job's own rows. Subagents cannot keep code
  (experiment restores every change), so they never build parts. The router capture holds only chat
  routing; the KV slot file is the only record of what a job's model was sent.

- **2026-10-30 — Open WebUI reads every CSV as comma-separated.** Its `CSVLoaderWithSummary` uses
  `csv.DictReader` with the default dialect: a ";" file with decimal commas is stored as "…;79" plus
  "None: 50", and anything reading the stored text (search_document, retrieval) sums broken numbers
  (final6 retest: 456,10 € for 458,75 €). serve.py now replaces that loader (scripts/earendel_tabular.py,
  shipped in site-packages), and search_document reads a table from the uploaded file itself, so files
  stored before the fix also answer right. Read a tool's input as stored before trusting its output.

- **2026-10-30 — The Rust host still needed the Python host's files to start.** Its revision was a
  sha256 of 39 files, among them task_loop.py and every developer_*.py. It found its folder by looking
  for task_loop.py, and it noted the chat model only if resident_model.py existed. Removing the Python
  host from the bundle would have stopped earendel-host at start (FileNotFoundError), and nothing on
  the Rust path named those files. Before removing a "dead" file, grep the code that survives for
  its name as data (hash lists, markers, `is_file` checks), not only for imports and calls.

- **2026-10-30 — A model reads the last line shown as the last line there is.** Asked for the highest
  section, Heavy answered 59: search_document returned `occurrences: 61` but only its first 60 lines,
  with a bare `truncated: true`, and the 60th was "Sezione 59" (final7 retest). A cut tool result must
  name what is missing in words, always carry both extremes (`first`, `last`) and a way to the rest
  (`offset`, `last=N`); when it fits, a compact list of every line found. Flags alone are not read.

- **2026-10-30 — The engine log was appended, not overwritten; the gap was elsewhere.** Asked to stop
  `llama-server.log` being overwritten at a restart, the file on disk (born 01:57, 5,971 lines, 64 child
  starts, per-request `n_tokens` lines) showed the supervisor appends. What did lose runs: `open-webui.log`
  kept one `.1`, replaced at each rotation, and every log grew without bound. Both writers also followed a
  link in place of the log (a test wrote through one). Now `log_rotation` keeps five runs within ~50 MB
  and opens logs with `O_NOFOLLOW`. Read the file before fixing the reported cause.
- **2026-10-30 — A whole-answer request cannot notice its caller leaving while it waits for the head.**
  Task 28804 (Heavy, `/api/chat`, `stream: false`, one image, no options) generated 78,117 tokens over
  38 minutes after its caller's 1800 s timeout: no `num_predict` meant no bound, and the facade sat in
  `read_all()` on an upstream that sends no head until the answer is done, so it never saw the caller go.
  Now: a default bound (16,384 tokens, thinking 12,288, 15 minutes) when the caller sets none, and a
  watch that closes the upstream socket the moment the caller's socket closes, started right after the
  request is sent (not after the head arrives). Largest real answer in the engine log: about 8,000 tokens.
  Then Heavy's child was stopped (about 11:47): llama-server's router kept it "loaded" and answered every
  request with `http client error: Could not establish connection` (port 54204 closed) until a restart.
  The facade owns the router, not its children, so it reads that answer: unload, load, ask once more,
  at most three reloads per model in ten minutes.

- **2026-10-30 — A route the handler serves is not reachable until the route list names it.**
  `developer_sessions::control::handle_control` answers 404 for any path missing from `ROUTES` before
  `routes()` runs, so the recipe routes added on 2026-10-29 were dead in the app while their session
  tests (which call the methods directly) passed. Test the dispatch, not only the method:
  `route_list_tests::every_handled_route_is_listed` now reads the handler's own source.
- **2026-10-30 — Scheduled work must not need a stored login.** A job is a chat completion carrying
  the person's Open WebUI token; keeping that token in the host to start routines would be credential
  handling. The host decides when a run may start and the signed-in app claims it and sends it like a
  person (unseen web view, same page scripts). Endpoints that let the app do this take a Bearer header
  only and refuse any request with Origin or a non-`none` Sec-Fetch-Site: with cookies accepted, any web
  page could have created a routine (automated review, fixed before merge).

- **2026-10-30 — What looks like a double job can be a double construction.** The live test showed two
  journals for one request, 30 ms apart. The chat sent once: `owned.rs` builds the job once to validate
  it (`admit`) and again to run it (`run_owned_body`), and `construct_job` opened the journal. Side
  effects belong to `run`, not to a constructor the host may call to validate. Evidence: the first
  journal held only job_start/request/baseline; between the two (39.292 and 39.322) the Open WebUI log
  shows the single chat save `admit` makes (39.320), in the order validate → save → run.
- **2026-10-30 — The project live view must start its clock itself.** `LiveView` refreshed only after a
  `sink`, and the first sink comes with round 1. A preparation model call (38 KB, 2.5 min, observer
  ticking every second in RuntimeDiagnostics) left the chat at "preparo gli strumenti · 0:00": the Open
  WebUI log shows no `/event` POST from 02:28:39 to 02:31:08. Read the Open WebUI access log to tell a
  frozen display from a frozen job.

- **2026-10-29 — Web search: both DuckDuckGo endpoints share one bot check, its blocks last seconds,
  and "no network" first shows up as a failed name lookup.** Real use of the host's web search
  (`docs/research/web-search/real-use-2026-10-29.md`): (1) a query shaped like a compiler error
  (`error[E0502]: …`) got HTTP 202 with the "anomaly" page from html.duckduckgo.com and
  lite.duckduckgo.com together, twice in sequence, while the same query alone a minute later gave 8
  results: the lite endpoint is no independent fallback, and a fixed 5-minute rest would have hidden
  a provider that recovers in seconds (rest is now 30 s, doubling, cleared by a success). A truly
  independent keyless engine was not found: Bing's cookieless HTML returned unrelated results,
  Startpage none without JavaScript, Mojeek a captcha; SearXNG or a person's key is the real backup.
  (2) With DNS denied (`sandbox-exec`, as with the Wi-Fi off), getaddrinfo's failure reaches Rust as
  a generic `io::Error` ("failed to lookup address information"), not a connection error, so "no
  network" was reported as "every provider failed". Test offline handling with DNS denied, not only
  connections refused. (3) A body can stall after the headers: ureq's deadline then arrives as an
  `io::Error` wrapping `ureq::Error::Timeout`. (4) Some sites (Stack Overflow) answer 403 to any
  automated reader; say so and move on, never work around a bot check.
- **2026-10-29 — Compiler checks inside the sandbox: two traps and the real costs.** (1) `swiftc` is
  a link to `swift-frontend`, which acts as the driver only under the name it was started with: the
  realpath ran the bare frontend and every check hung to the time limit. Exec `swiftc` by its Xcode
  path, unresolved. (2) A rule `(allow file-write* (subpath cache))` does not grant reads: Swift could
  not read the module cache it had just written, rebuilt it each time and took 124 s for a file with
  no imports; with `file-read* file-write*` 1.6-4 s. The Swift module cache must outlive the run
  (cold: Foundation 15 s, SwiftUI 97 s; warm about 1 s), so it lives in `$TMPDIR`; only compilers
  write it. Measured in the sandbox with a GPU bench running (load 250-750): rustc 0.1-0.8 s,
  Python `compile()` 0.2-0.8 s, C 0.2-1.0 s, C++ with the standard library 4-14 s, Swift 1.7-4 s.
  rust-analyzer and clangd were not used: they need a project model (Cargo or a compile database)
  and a long-lived server for the same diagnostics the compiler gives in one run; pyright and
  pyflakes are not on the Mac or in the bundle (Python checks are syntax only). Tests:
  `workspace_tests::test_diagnose_*`, `write_diagnostics::tests`, `job_tests::a_write_returns_*`.
- **2026-10-29 — Real build tools write next to the sources; run them on a copy.** First sandbox
  runs of project recipes (`host/crates/sandbox/tests/recipe_runs.rs`): `cargo test --offline` on a
  crate without `Cargo.lock` failed with "failed to write …/Cargo.lock: Operation not permitted"
  (the sandbox writes only `build/`); `go test` failed with "fork/exec …/.earendel-tmp/…/tmp/go-build…/hello.test:
  operation not permitted" (exec is allowed in `build/`, not in the run's TMPDIR); `python3 -m unittest
  discover -s tests -t .` failed with "Start directory is not importable" without `tests/__init__.py`.
  Fix: every recipe step runs in a fresh copy `build/recipe-src` written by the host, with
  `GOTMPDIR`, `CARGO_TARGET_DIR` and caches under `build/`, and unittest without `-t`. Then cargo,
  go and unittest pass in the unchanged sandbox policy.
- **2026-10-29 — Never open a tool's install folder under the home folder.** Recipe tools need exec of
  their own helpers (go's compiler, rustup's toolchain), so the run allows their install folder. The
  first version took "two levels above the binary", which for a rustup proxy or a `cargo install`
  tool in `~/.cargo/bin` is `~/.cargo`, credentials included (automated security review). Under
  HOME only `~/.rustup/toolchains/<name>` is accepted, and `rustdoc` is resolved next to the real
  `rustc` (`exec_roots_never_open_the_home_folder_or_cargo_home`). Compare resolved paths only:
  `check.sh` links `~/.cargo` into its fresh HOME and `/var` is itself a link, so a string test on
  HOME let the real `~/.cargo` through; that test caught it.
- **2026-10-29 — WebKit opens a link's connection before its navigation policy can cancel it.** Host
  browser (`web_check.swift`): with a content rule list blocking everything outside the page's origin
  and `decidePolicyFor` cancelling, a click on `<a href="http://127.0.0.1:OTHER/">` (or `localhost`)
  still reached a trap listener on that port (an empty TCP connection, no request line). `location.href`,
  `form.submit()`, meta refresh, `fetch`, `WebSocket`, images, iframes and `window.open` did not.
  A `ProxyConfiguration` sink did not catch it either (loopback bypasses the proxy). Fix: the page's
  own capture-phase `click`/`submit` listeners stop links and forms to another origin before WebKit
  starts them; the Rust test `nothing_leaves_the_page_origin` asserts zero connections on a trap for
  all those paths. Two more traps: content-rule `url-filter` rejects disjunctions (`^(data|blob):` fails
  to compile: one rule per scheme), and an off-screen WKWebView is a hidden page whose timers fire at
  most once a second (a 6-step check took 12 s) until `inactiveSchedulingPolicy = .none`.
- **2026-10-29 — Arc's build tools were whatever the Mac had installed.** `earendel-host` inherits
  `PATH=/usr/local/bin:/opt/homebrew/bin:…` from `mac-setup.sh`, and `workspace::tool` searched it, so
  jobs ran Homebrew's node 26.13.0 (REA pins 24.19.0), Homebrew's ffmpeg and rustup's current stable:
  a different Mac, or a `brew upgrade`, changes what Arc builds with, and a Mac without Homebrew and
  rustup builds only Python. Homebrew's ffmpeg links 19 Homebrew dylibs (`otool -L`), so it cannot be
  copied into a pack; static builds can. clang, `ld`, the SDK and swiftc come from Apple's Command Line
  Tools, which may not be redistributed: an offline kit can only carry a `.pkg` the founder downloaded.
  Fix: a pinned pack resolved before `PATH` (`toolchains.rs`, `prepare_toolchains.py`). Evidence:
  [docs/offline/dependencies.md](offline/dependencies.md).

- **2026-10-29 — Checks that run in the project folder hide programs that depend on the working
  directory.** S4 test, project `progetto-fdbb519e1aa1` (Heavy, Rust window app that saves expenses):
  the app saved `spese.dat` and its tests `build/test_*.dat`, both relative. The host ran the test
  binary with the project as working directory, so the paths resolved there; the 34 tests shared one
  `spese.dat` across the test harness's threads, each test loading what another had just saved
  (`left: 2, right: 1`), and the failures moved from run to run (6, then 1, then 0) while Arc chased
  them; the job ended at
  the turn limit after 18.8 minutes (`reason: turn_limit`). A double-clicked app starts in `/`, where
  that save fails silently (`let _ = fs::write`): the delivered app would never have kept an expense.
  Fix (Rust host, 0.3.1): the Rust test binary, `launch_gui` and `observe_app` start in a new empty
  folder inside the run's private folder (inside the workspace, so the leftover sweep still sees the
  run's processes); anything left there fails the check (`working_directory_writes`, with the
  names) or is reported by `observe_app` and refuses finish at most twice; `earendel_macos::data_dir`
  and `test_dir` give the model the right folders, documented in the support API. Python and Node
  tests still start in the project: model-written tests often start `main.py` by a relative path, and
  changing that needs a bench measurement first. Evidence (read only):
  `~/Library/Application Support/Earendel/Projects/2bd7dfd1a3d1f57f014c5ed6/.earendel-jobs/fdbb519e1aa1…-evidence.json`
  (history rows 40, 55, 64), its `main.rs`, `RuntimeDiagnostics/events.jsonl` request `a395e060…`.
- **2026-10-29 — Reading documents in jobs: what the obvious choice gets wrong.** (1) The chat's PDF
  reading is Open WebUI's loader inside its container; the job cannot reuse it, so the host parses
  documents itself (`host/crates/documents`). (2) On a Chrome-printed datasheet table, lopdf's
  `extract_text` puts every cell on its own line; pdf-extract keeps a row together ("Supply voltage
  2.7 3.3 5.5 V"). (3) `pdf_extract::extract_text_from_mem_by_pages` stops at the first page that
  fails; read pages one by one. (4) Zip sizes are declared by the file and calamine and lopdf inflate
  without a cap: count bytes actually inflated, and run the parsers in a child process killed at the
  limit, because a timed-out thread cannot be stopped (two security reviews, commits `f5f2096c`,
  `17c51cd0`). (5) The workspace's `write_output` caps a file at 1 MiB, the size of many real
  datasheets: a larger reference document is kept in memory for read_file only. (6) A reference
  document must not trigger `real_input_required`: the sandbox has no offline PDF parser, so the gate
  would push the model to parse the PDF in its program. (7) Headless Chrome exits 2 after
  `--print-to-pdf` succeeds. Tests: `host/crates/documents/src/tests.rs`, `tests/helper.rs`,
  `job_tests.rs` (documents).

- **2026-10-29 — Recovery needs explicit unknown effects, and promotion needs provenance.** In the
  Hermes deep probes, a real DB plus SIGKILL between a simulated fsynced tool effect and result commit
  preserves the canonical transcript and exposes UNKNOWN; the canonical admission queue also stops
  on an old epoch's started input. This is not arbitrary tool exactly-once. Arc's current receipt
  admits a new explicit turn after interruption, not a checkpointed loop. Separately, Arc's real
  `promote` accepts caller-supplied counts with no bench ledger: a trusted-caller API, not an autonomous
  evidence gate. Keep delivery, verification and skill validity distinct. Measured on Python 15f7138b, Rust 27b0f200, Hermes bf0203a7 (review of 2026-10-29).

- **2026-10-29 — Hermes's internal guide and the installed code disagree on loop budgets.** At
  `bf0203a7`, `agent/AGENTS.md` says 500 iterations shared with children, but `run_agent.py:241`
  sets `sys.maxsize` in the constructor and `tools/delegate_tool.py:306` gives children a fresh
  budget. The effective limit still depends on caller configuration. Do not use a guide's number
  as a measured runtime limit. The earlier Docker/subagent rejection was also superseded by the
  founder's 2026-10-26 decision (installed code read on 2026-10-29).

- **2026-10-26 — Hermes Agent's `custom` provider does not send `num_ctx` to Ollama.** With
  `provider: custom`, `base_url: …:11434/v1` and `model.ollama_num_ctx: 65536`, Ollama loaded the
  model at `predicted_num_ctx=32768`, while Hermes believed it had 65,536 tokens because of its
  `context_length` pin. Long file writes were cut (`finish_reason: length`) until Hermes gave up
  ("Response remained truncated after 4 continuation attempts"). Any agent reaching Ollama through
  the OpenAI endpoint needs the context set on the Ollama side: an alias with `PARAMETER num_ctx`.
  Check `predicted_num_ctx` in `~/.ollama/logs/server.log` before trusting a run. Also: `hermes
  -z` leaves a background gateway that keeps draining after it is killed, so wait for it to exit
  before the next run. Evidence: `output/hermes-ecosystem-2026-10-26/runs-invalid-32k/`.

- **2026-10-25 — `zsh --emulate sh -f` turns globbing off.** After `--emulate sh`, the single
  letter `-f` is sh's `noglob`, not zsh's "no startup files": every `*` in `run_command` stayed
  literal (Claude inside Earendel run 1b, `for f in build/input-variants/blank-lines/*` found
  nothing that `ls` listed). `--no-rcs` is the long form that means what was intended; `--emulate`
  must come first. Also: `sh` was not on the shell's PATH although the tool said `/bin/sh`; a link
  named `sh` to zsh emulates sh by itself. Tests: `test_shell_expands_globs_and_sh_is_the_same_shell`.
- **2026-10-25 — The brief contradicted its request for host reasons, and a model check of it must
  quote the request.** Causes found in the three runs: the schema's `maxLength` 400 cut a constraint
  mid-word; the environment text never said there is no Cargo, so acceptance lines used `cargo run`;
  the model reworded exact rules (record numbering, an extra space in a header) and picked defaults
  the request ruled out (a 4x4 grid against "two neighbours"). Now: 600 characters and cut items
  dropped, tools that do not exist dropped, quoted texts copied back from the request, and one
  structured call lists contradicting items. Replayed on the recorded briefs, that call without
  guards missed both contradictions and Heavy dropped two environment rules on a paraphrase ("the
  request does not forbid crates"); with the environment shown and the rule that its quote must be
  the request's own words, Heavy drops the record numbering 3/3 (and one harmless default), Medium
  nothing. Thinking with the JSON schema timed out or broke the output. In the bench (2026-10-26) it
  caught the 4x4-grid default, but on one sensor brief Heavy flagged 5 items, 4 of them correct, each
  against the quote of its neighbour: real contradictions flag 1 or 2, so more than 3 now drops
  nothing. Lesson: a model-made deletion needs host-checkable evidence and a bound, as reviewer quotes do.
- **2026-10-25 — A capable agent with exactly Arc's tools finds the host's untruths fast.** Claude
  inside Earendel (runs 1, 1b, 2) reported gaps that were checked against the code: real were the
  shell description, the brief, the prompt/review contradiction on loose column matching, no "no
  warnings" signal from `rust_build`, a stale `build/app` after `rust_test` (and its rerun refused as
  `repeated_call`), `observe_app` claiming "nothing else" on a screen its own capture shared with the
  app's window, no delete and no way to run a test on the old code. Not real: "the final build was
  never run" (acceptance ran on it; `execution_observed: false` describes only the static review).
  Every fix has a test in `tests/test_environment_gaps.py`.

- **2026-10-26 — Docker Desktop: a bind mount's source cannot be removed for a moment after
  `docker run --rm` returns.** The first real run of `tests/test_developer_docker.py` passed but its
  cleanup failed with `PermissionError: [Errno 13]` on `rmdir build` (the container had already
  exited and its files were gone); the next five runs were clean. The test retries the removal. Under
  load (a Heavy bench plus two `check.sh` runs) one container run took ~90 s instead of 1.7 s and
  `docker image inspect` 5.5 s: time limits on Docker runs must come from measurement, not from an
  idle Mac.
- **2026-10-26 — A new setting read by the tool loop reaches every test that runs a command.**
  `developer_docker.backend_for` reads `developer-settings.json`; had the founder turned Docker on,
  every tool-loop test would have sent its commands to a container (the 2026-10-18 lesson, again).
  `scripts/check.sh` sets `EARENDEL_DOCKER_OFF=1`, and the real Docker test finds its image by tag,
  never through the settings file.
- **2026-10-26 — A new script module must also be bundled.** `test_bundle_modules` failed after
  `developer_subagent.py` and `developer_docker.py` were imported by `developer_tools.py`: both
  lists in `scripts/build-mac-app.sh` (the copy and the bytecode list) need every new module.
- **2026-10-25 — A shell removes the refusals, and macOS `/bin/sh` cannot hold a here-document
  in a sandbox.** Project jobs refused 28 ordinary terminal commands in 32 saved jobs. With
  `run_command` through sh in the same sandbox (M1.20), Heavy wrote 113 command lines in 4 bench
  runs, 106 through the shell, with 0 refusals against 18 in the 4 runs without it; no line asked for
  a program missing from the PATH. Models use it for `2>&1 | tail`, `; echo "exit: $?"`,
  `printf … | build/app` and here-documents. macOS `/bin/sh` is bash 3.2, which writes
  here-documents to `/tmp` whatever `TMPDIR` says; with `/tmp` closed every `cat <<'EOF'` failed
  ("cannot create temp file for here document"). zsh in sh emulation takes the folder from
  `TMPPREFIX` and accepts `[[ ]]` (dash does not). Also: `ps -o comm=` shows only the name of a
  program started with `posix_spawnp`, so the leftover sweep now reads `proc_pidpath`. Passes 2/4
  vs 0/4, one run per arm (suggestive, not proven); see `docs/research/shell-run-command-2026-10/`.

- **2026-10-25 — A chat time limit must count silence, and a cut answer must stay visible.** Two
  native chat turns of 2026-10-24 ended "Questa richiesta è scaduta. Non uso una risposta parziale."
  (`RuntimeDiagnostics/events.jsonl`): `db97388294c1…` (extraction, fixed 45 s from forwarding)
  streamed text from 51 s and was replaced at 77 s; `a4d767af4bec…` (analysis, 120 s) has no
  `first_content` event at all: Heavy reasoned 7,458 tokens at 70 tokens/s (Ollama log, 17:01:53 to
  17:03:53) and never wrote visible text. Limits picked by keyword kind count model reload and prompt
  evaluation and know nothing about length. Now a plain chat reply gets its limit again each time the
  visible text grows, up to 600 s (4,800 tokens at Medium's 8 tokens/s); reasoning alone keeps the
  plain limit; at expiry the host publishes what was shown (raw, not `prose_of`'s whitespace-collapsed
  copy, an open code fence closed) under an explicit "Risposta incompleta". The poller also returned
  blind when the limit passed during its sleep; it now reads once more. Tests replay both turns
  (`tests/test_reasoning.py`). Not yet seen in the native app.
- **2026-10-25 — The shipped app has no bytecode, so every Python start compiles the host.**
  python-build-standalone "install_only_stripped" ships no `__pycache__`, and every launch path sets
  `-B` or `PYTHONDONTWRITEBYTECODE=1`, so each start of `task_loop.py` compiles the 25 host modules it
  imports (13,737 lines) plus the stdlib it needs: 0.47–0.56 s of CPU, 1.4–1.8 s wall on a loaded Mac. With a bytecode
  cache the same start costs 0.06–0.07 s of CPU (measured with `-X pycache_prefix`, 0.2.19
  interpreter). Shipping `unchecked-hash` `.pyc` files fixes it without a language change.
  Evidence: `docs/research/rust-migration/README.md` §5. **Fixed from 0.2.22** (the earlier "0.17 s"
  in CHANGELOG/PROGRESS was wrong): a real launch of the built app's `task_loop.py` costs 0.068–0.100 s
  of user CPU and 86–94 ms to the first reply, against 0.36–0.39 s and 389–402 ms on 0.2.19
  (`tools/launch.py`, n = 10). Three things to know: unchecked-hash bytecode is never checked
  against its source, so a stale `.pyc` would run old code silently (`scripts/bundle_bytecode.py`
  refuses missing, timestamp, foreign-magic and stale `.pyc` before signing); the main script is
  always compiled from source (12 ms for `task_loop.py`, fine); and `compileall -x` matches its
  regex against the whole path, so a build folder under a path containing `/test/` would have
  skipped the entire standard library without a word (the tool matches parts inside the bundle).
- **2026-10-25 — Seven host modules also run inside Open WebUI.** `pin-chat-models.py` builds the
  context-budget filter and the file tool by concatenating `developer_intent`, `rea_intent`,
  `frontend_prototype`, `file_contract`, `calculator`, `reasoning` and `context_budget` with their
  `import` lines stripped by string matching (`budget_source`, `file_tool_source`). A change to one of
  them changes code in Open WebUI's interpreter too, and a new `from x import` line in them can
  break the filter's build. Any port to another language must keep these copies or replace the
  plug-ins (rust-migration §3.2).
- **2026-10-25 — A Rust listener sets `SO_REUSEADDR`; a Python socket does not.** Measured:
  `std::net::TcpListener` reports 4, Python's `socket` 0. The test-port lease is safe only because
  wildcard binds are made without it (2026-10-20 below); a port to Rust (`std`, `tokio`) would
  silently expose leased ports to the LAN. Use `socket2` and set options explicitly.

- **2026-10-24 — Project memory belongs to the host, not to the reader of requirements.** M1.16 keeps
  `.earendel/ARC.md` per project. Following the M1.17 Claude Code habits research (memory a local model
  writes about itself is unreliable), the host writes the facts it already has at delivery and appends
  the person's follow-ups itself; Arc adds at most 300 characters. Putting the file in the host-owned
  `.earendel/` folder made isolation structural: `Workspace._sources` skips it, so it is outside
  `list_files`, `source_snapshot`, the review fingerprint and `export_zip` with no new exclusion, and
  the sandbox profile already denies writes there. It is never given to the brief or the reviewer: a
  host path the brief saw became a false requirement on 2026-10-24. Not yet measured with a model.

- **2026-10-24 — The host is 1–4 % of a developer job; the time is in the model.** Five Heavy jobs
  of the night round and the 0.2.12 run (8–26 min): actor turns plus the review are 95–99 %,
  everything else 7–27 s. Every host step measured with the real Workspace is under 0.6 s except
  `observe_app` (the requested seconds plus the observation's own setup); recorded test suites end
  in under 2.2 s, so reusing finish checks would save about a second. The only real cost was the
  leftover sweep: `lsof` over all the user's processes took 0.38 s of each sandboxed command's
  0.47 s; libproc reads the same directories in ~4 ms. Evidence: `docs/research/host-time-2026-10/`.
  Before speeding up the host, measure: a job's history records model durations, not host ones.

- **2026-10-23 — An unvalidated oracle is noise, and a keyword can still decide.** The failure
  analysis of 29 real requests (`docs/research/m1-11-failure-clusters/README.md`) found the
  acceptance oracle's disagreements wrong 8 times out of 8: chat requests state no exact examples,
  so nothing validated it, and its `expected(args, stdin)` cannot describe a file argument. Now it
  blocks only after reproducing a stated example. Same day, "me li mostri a gruppi" in a Rust
  duplicate finder matched `_RUST_VISIBLE`, and `_routed_contract` OR-ed the keyword with the
  model's route: the CLI job demanded a window observation 30 times and hit the turn limit. When
  the model routes, its `graphical` alone sets `needs_launch`. Lesson: every host gate must be
  checked for what it does when its premise is false (no examples, no window).

- **2026-10-24 — Repair over a follow-up works; the reviewer was the obstacle.** Every test until
  2026-10-24 was one-shot, and a plain correction ("non funziona, il totale non torna") started an
  empty project. With continuation fixed, Heavy repaired the wrong subscriptions script on the first
  try: it read its code, reproduced the defect on the person's file, made four targeted edits, and the
  program was right by hand. The job still failed at its 60-minute deadline: the reviewer rejected the
  correct program six times for requirements nobody asked for ("read build/in/estratto.csv", "use ; as
  delimiter"), taken from the brief, which had seen the host's copy path. Measure repair, not only
  first attempts, and keep host details out of what reviewers read.

- **2026-10-24 — A fake server must speak like the real one.** The capability check for
  non-reasoning models passed its test (fake Ollama with `Content-Length`) and failed live: Ollama
  answers `/api/show` with `Transfer-Encoding: chunked`, the raw socket read did not decode it, and
  every model looked like a reasoning model. Qwen3-Coder-Next then got `400 does not support
  thinking` on every turn and the loop burned 80 turns in seconds. Fixed: urllib reads the reply;
  the fake now replies chunked; three identical engine failures in a row stop the job. Also: a cold
  load of a 52 GB model takes ~230 s on this Mac, longer than the brief's limit.

- **2026-10-23 — Same model, Claude Code vs Earendel: the host checks are the difference.** With
  Arc's own model, Claude Code (sandboxed, headless) delivered 0/3 working programs on three
  native-round requests (a Rust tool that does not compile, declared ready; a wrong total; a file
  name written into the program), Earendel 1 working + 1 right but lost to an engine restart.
  Claude Code was 3–7× faster. Where the model's judgement decides, both fail the same way
  (identical clusters). Measured on 2026-10-23 (M1.14).

- **2026-10-23 — No file could ever be attached in the native chat.** WKWebView shows no file
  picker unless the UI delegate implements `runOpenPanelWith`; `EarendelWindow.swift` did not, so
  "Carica File" silently did nothing. Every earlier native round typed requests without
  attachments, so nobody noticed; the host-side attachment flow (M1.13) was unreachable from the
  app. Found by trying to attach a file the way a person would. Lesson: a feature counts as
  shipped only after it has been used end to end in the native app.

- **2026-10-23 — A debounced live update can land after the final message.** LiveView posts at
  most once a second; an update scheduled 0.7 s before a failed job ended arrived after the
  failure message and replaced it with "correggo e verifico", so the chat never said the job had
  stopped (diagnostics: last step 119.47 s, terminal 120.15 s). `LiveView.close()` runs when
  `job.run()` returns. Found only by looking at the native chat after a failure.

- **2026-10-23 — The person's file belongs to the job, and the host can judge only what it knows.**
  Chat attachments reached the chat's `run_command` sandbox but never a project job, so every
  check of a data program ran on input the model invented (M1.11 cluster 2). Now they are copied
  into `build/in/` (not sources: a binary or large export must not break the source listing or
  the review). The right output on the real file is unknown, so the host refuses only what is
  certainly wrong there: a crash, a timeout, or nothing printed. It reruns the actor's own last
  command on a restored copy instead of guessing the command line (the oracle's guesses were wrong
  8 times out of 8). Not yet measured with a model (tests only: `tests/test_developer_real_input.py`).

- **2026-10-23 — One data reader per runtime, held identical by a parity test, not by review.**
  `leggi_dati.js` ports `leggi_dati.py` including Python's `csv.Sniffer`, `csv.reader` state machine
  and strptime regexes; `tests/test_leggi_dati_parity.py` runs both on one table of cases (and a
  throwaway fuzz of 16,300 random inputs per seed agreed on 5 seeds). Porting found a shared bug:
  `csv.reader(io.StringIO(text))` raised on exports whose lines end with a bare `\r` (Excel for Mac
  "CSV (Macintosh)"); `newline=""` fixes it. Known JS differences: a Date in local time with
  millisecond precision, timezone offsets dropped, no ISO week dates (`2026-W43-2`). Not yet
  measured with a model.

- **2026-10-23 — Input variants: a fair comparison must allow echoed values, and `33:42` alone is
  ambiguous.** A program that prints a date as it read it changes its output under a date variant
  without being wrong, so `developer_variants.same_output` also accepts the original output with
  the variant's value substitutions applied (whole tokens only: `5,2` never matches inside
  `15,25`). Clock values without hours are mm:ss only next to h:mm:ss values or under a
  minutes/seconds header; otherwise they could be h:mm and are skipped, never guessed. Not yet
  measured with a model (tests only: `tests/test_developer_variants.py`).

- **2026-10-23 — Robustness to real files is a library, not an instruction.** Three prompt rules
  ("match columns by meaning", "run on a realistic sample") left four data scripts breaking on
  real exports. A host-provided, tested reader (`scripts/developer-support/leggi_dati.py`) seeded
  into Python data projects fixed it on the first two requests that used it. The helper itself
  needed one fix found the same way: a value column sharing a word with the date column.

- **2026-10-21 — The model copies whatever the history shows, placeholders included.** Shortened
  tool calls read "[N bytes elided]"; Heavy wrote that marker as the whole content of a script and
  then looped. Writes containing the marker are now refused with an explanation.
- **2026-10-21 — An oracle written by a model is a second opinion, not a gate.** Blocking finish on
  oracle disagreements once per source let a wrong oracle reject a correct program forever (each
  fix changes the source). It now blocks once per job, then informs.

- **2026-10-20 — The app bundle is a file list: a new module can work everywhere except in the app.**
  `developer_acceptance.py` was never copied by `build-mac-app.sh`, so every project inside the app
  died at finish with ModuleNotFoundError, and the exception (outside OSError/ValueError/TimeoutError)
  left the chat on "eseguo build e test" forever. Outside the app the same job passed. Found only by
  the native-chat test. Now `tests/test_bundle_modules.py` checks every imported module is bundled,
  and any exception ends the job and the turn with a message (`internal_error:<Type>` in the receipt).

- **2026-10-20 — SBPL cannot name an address: `(local tcp "localhost:P")` admits port P on every
  local address.** Measured with `sandbox-exec`: with that rule a sandboxed program binds P on
  127.0.0.1, [::1], 0.0.0.0, [::] and the LAN address alike, so port rules alone would expose a
  test server to the network. Leased test ports (`_TestPorts`, `EARENDEL_TEST_PORTS`) are safe only
  because the host keeps every other address on P bound (wildcards without SO_REUSEADDR, each
  `getifaddrs` address with it) and frees 127.0.0.1:P right before spawn; the child then needs
  SO_REUSEADDR (Node and `http.server` set it). The older preview/API leases guard only 127.0.0.1
  and [::1]: a program there can still bind the LAN address on its leased port (open follow-up).
  Signals: `(allow signal (target children))` lets a test stop the server it started and nothing
  else. Tests: `tests/test_sandbox_test_ports.py`.
- **2026-10-20 — The tool loop crippled the models it was measuring.** The actor ran with
  `think=False`, `temperature 0` (the Qwen cards say: never greedy, it causes endless repetition),
  a 64 KB view keeping only 2 exchanges in full, and no earlier reasoning sent back (Ollama's Qwen
  renderers read it only from the assistant `thinking` field). Reading 33 runs turn by turn: 13 of
  15 unfinished runs were exact repeat loops (one call up to 72 times, A→B→A edit toggles, no-op
  edits answered `ok:true`); built Rust programs could not be run at all; head+tail excerpts hid
  the assertion messages. Fixed in `developer_tools.py` (thinking on, Modelfile sampling, 64k
  context, 6 exchanges, repeat breaker, `build/app` with stdin, failure-focused feedback, plan,
  skills, reflection after 3 failing checks). First live requests afterwards (Heavy): a Rust log
  analyzer and a Python bank-statement report both correct on real inputs checked by hand, 17 and
  23 minutes. Lesson: audit the exact model request against the model card and read real turns
  before measuring anything (96 hours were spent measuring the crippled loop).
- **2026-10-20 — The 2 MB stream cap counted NDJSON envelopes, not output.** Each streamed token is
  ~150-200 bytes, so 14k reasoning tokens raised `model_output_too_large` and discarded a 6-minute
  turn. The tool loop now streams with a 48 MB cap (num_predict bounds the real size), and a turn
  whose reasoning hits the token cap is followed by one turn without thinking.
- **2026-10-20 — No sockets inside the check sandbox.** `node_test`, `python_test` and `run_command`
  get EPERM even for 127.0.0.1 port 0; only the preview path leases ports. Server code must be
  tested through pure handler functions; the skill `node-http-server` says so.

- **2026-10-20 — A reviewer step that answers about too little must not count as a verdict.**
  Heavy u05 (`output/bench/2026-10-19/u05-python-mlp-circle-qwen3.6_35b-coding-tool/history.json`,
  review at step 17): the trace covered 1 of 23 requirements; `merge_traces` turned the 22 untraced
  ones into not_met claims; the judge marked each real and material while its explanations described
  the code doing exactly that; the rejection was cached per source and the actor called finish 60
  times on code the hidden verifier passes. Now: a trace under half the requirements is retried once,
  untraced requirements go through the difference search and never become claims by themselves, the
  judge states `code_meets_request` after its explanation (true never rejects), and a third finish on
  the same source gets the host stop `review_no_progress`. Tests: `tests/test_review_loop_breakers.py`
  on the recorded outputs `tests/fixtures/review_loop/u05-step17-review.json`.
- **2026-10-19 — The 4 reviewer false accepts of the Medium baseline share one cause: nobody ran
  the delivered program independently of the model that wrote it.** Evidence (primary checkout):
  `output/bench/2026-10-19/<task>-qwen3.8_27b-q4_K_M-tool/` for hw-cobs-rust, hw-modbus-rtu-rust, sw-kv-http-node,
  sys-page-replacement-rust (`history.json`, `project/`, `verifier/verifier.log`). Per case:
  modbus failed the request's own CLI example (exit 2) while its tests called the inner function;
  cobs and page-replacement passed every stated example and the model's own tests but broke a
  stated rule at a boundary (254-byte block; FIFO by first reference instead of load time);
  kv-http "passed" `node_test` with exit 0 and **no output** (fixed port refused in the sandbox, the
  test file forces `process.exit(0)` after 3 s). Reviewer v2 read the code statically and trusted
  executed checks as facts. Fixes (branch `claude/ai-review-false-accepts`): a test check passes only
  with the runner's own summary of executed tests (`developer_jobs.guard_test_result`); before the
  review, `developer_acceptance` runs the program on the request's literal examples (a mismatch
  always blocks) and on cases from an independent oracle written from the request alone, trusted
  only if it reproduces every example, blocking at most once per source. Regression tests:
  `tests/test_acceptance_evidence.py` on recorded fixtures `tests/fixtures/false_accepts/`.
  `run_command` starts python with `-I`: a script's own folder is not importable, load by path.
- **2026-10-19 — Spec first must never become a new way to fail or to rehearse.** The brief
  (M1.8) is a reading aid: the original request goes first and stays authoritative for the
  developer and the reviewer, a failed or late brief lets the job continue without it, and an
  answer to the job's questions is recognised from the host's receipt, never from wording. A
  change to the job class the app builds also changes what the bench measures: keep an explicit
  switch (`--no-brief`) so runs before and after stay comparable.
  The text-keyed route memo (M1.0) must never hold a clarification route: it carries another
  turn's original request, and a later "Sì" in any chat would have picked it up. Clarifications
  are valid only in their own host-set body, bound to the receipt's parent message (security
  review 2026-10-19).

- **2026-10-19 — Flipping a default means pinning the old behaviour where tests describe it.**
  When the tool loop became the default (M1.3), the developer-runtime suite, written for the plan
  engine, would have built ToolLoopJobs on its fakes; it now pins `engine() == 'plan'`
  explicitly, and new tests cover the default. A setting that falls back to the new default on a
  damaged file needs the old value to be explicit (`{"engine": "plan"}`).

- **2026-10-19 — Allowing children in the sandbox needs a sweep, and the sweep must run before
  reading output.** M1.4 lets test profiles fork so code that calls ffmpeg is testable. A child
  that starts a new session survives `killpg`, and it keeps the run's stdout/stderr pipes open,
  so draining to EOF hung the job until the child exited (measured: a 300 s sleeper stalled the
  run). `_sweep` kills leftovers before draining, identified by three facts: inside a macOS
  sandbox (`sandbox_check(pid, NULL, 0) == 1`; the person's own processes never are), current
  directory in the workspace, program from an allowed home. `ps -o comm=` reports Homebrew
  Python as the framework's inner `Python.app` binary, not `bin/python3.x`: match by install
  directory. A first version that matched only by directory and program would also have killed
  a Python the founder runs in a terminal inside a project (security review).
- **2026-10-19 — Stream copy is frame-accurate in MP4 on ffmpeg 9.** `-ss` before `-i` with
  `-c copy` keeps frames from the previous keyframe but writes an edit list, so ffmpeg and
  QuickTime start the clip at the requested frame. A media verifier must judge decoded frames,
  not assume stream copy is wrong; the planned "broken" reference passed every check.

- **2026-10-18 — A verifier sandbox with `(allow default)` is not a jail for CLI code.** It
  denies network and writes outside the work directory, but model code can still exec
  `osascript` and have another process (Finder, Terminal) write anywhere via Apple Events.
  CLI verifiers now deny `process-exec` except the interpreter's own install
  (`sys.base_prefix`: Homebrew's `python3` stub re-execs `Python.app` inside it),
  `appleevent-send` and `mach-lookup` (u05 `verify_real.py`, regression test in
  `tests/test_bench_runner.py`). The u04 GUI verifier still uses `(allow default)` for the
  build and the app; tighten it in M1.2 (deny exec except the app, deny Apple Events).
- **2026-10-18 — `sandbox-exec` cannot be nested** (`sandbox_apply: Operation not permitted`,
  exit 71). The bench runner's children (workspace checks, verifiers) already use it, so the
  runner cannot wrap itself in a network-deny profile; `--offline` only refuses a non-loopback
  inference endpoint. A host-wide network block for M2 needs another mechanism (pf or a
  separate user).
- **2026-10-18 — `python -I` implies `-P` since 3.11:** the script's directory is no longer on
  `sys.path`, so a delivered `train.py` cannot import its sibling module. To run model code
  without user site and site-packages (stdlib-only enforcement) use `-E -s -S`.

- **2026-10-18 — A model reviewer's verdict is not reproducible, and a benchmark must run the
  committed code.** Reviewer v2 scored 16/17 with 0 false accepts on a run that had started an
  hour before its commit, mostly with an uncommitted extract step that thought. The committed
  code scored 17/21 with 2 false accepts (`output/ear-104/review-benchmark/heavy-v2-final`).
  Reviewing the same source again with identical code flipped one verdict (U04 tools-Heavy:
  accept, then reject) on Heavy MLX at temperature 0. Benchmark from a frozen snapshot of a
  commit, repeat disputed items, and never let a single static review certify a job.

- **2026-10-18 — A same-model reviewer is too slow on Medium; let Heavy review.** Medium
  reviewing its own work with reviewer v2 took 6–22 minutes per review (thinking calls hit the
  300 s cap); Heavy took 5–13 minutes with 16/17 correct verdicts, including six
  Medium-written projects. The review is a host step and may use another installed model.
- **2026-10-18 — The host check reason alone does not tell the model what to fix.** The plan
  actor on Medium U05 wrote tests at the project root for 12 rounds against `missing_tests`;
  the feedback never said that `python_test` discovers `tests/`. Correction feedback now
  states where the host looks.

- **2026-10-16 — Whole-project-in-one-JSON generation is the wrong shape for local models.**
  The old loop asked the model to re-emit complete files inside a constrained JSON plan each
  round. Medium needed 58 minutes and still failed; the tool loop (read/write/edit/run checks
  in small steps) delivered U04 correctly in 21 minutes on the first attempt.
- **2026-10-16 — Goose** (open source, Apache-2.0) delivered U04 on Heavy after reviewer
  fixes, but on Medium produced no compilable code in time. Open-source agents are tuned for
  fast models; measure before adopting.
- **2026-10-16 — Reviewer truncation caused a false PASS.** The JSON schema's `maxLength`
  cut each reviewer finding at 600 characters, just before the decisive sentence; the judge
  then dismissed the truncated claims. Put the decisive fact first, give the field room, and
  let the host discard claims it can disprove (e.g. "a passing test fails").
- **2026-10-16 — The reviewer must check requirement coverage.** The first `ok:true` build
  dropped the requested neural network and stopped updating after one second; the review
  approved it until it was told to treat a missing explicit requirement as a defect.
- **2026-10-16 — Forcing a technique makes models fake it.** "Named techniques are
  mandatory" produced sham networks (trained on one pixel, or used as a hash). Requests that
  explain *why* a technique is needed (U04) get real implementations; the reviewer should
  accept "use it for real or argue against it explicitly", never a façade.
- **2026-10-16 — The repair prompt invited arguing.** "The reviewer may be mistaken" made
  Medium spend three rounds disputing a correct finding. Requirements written in the request
  are not open to dispute.
- **2026-10-16 — Context budgets are byte-pinned in tests.** `CONTEXT_BYTES = 27648` and many
  tests assert exact margins and prompt hashes. Adding text to system prompts shifts
  compaction thresholds; prefer guidance in tools, documentation the model can look up, or the
  reviewer.

## Product behavior

- **2026-12-06 — What a menu says Auto does must be what the host does; a default shown by one side and applied by the other is lost when either side moves.** In 0.5 the page applied the model's `chat_default` itself (loader.js `fallback`: nothing chosen → send the default level). The new page shows «Uses High in chat» and sends no level, by design; the host's Automatico kept deciding per message, so under «Auto · Qwen4 · High» a short sum went out with thinking off and the answer corrected itself mid-way («7:07… no aspetta»; 6a's live loop on 5178). Seen first as `prompt_tokens: 73`, which looked like a bare prompt: it is not. The engine's `prompt_eval_count` is the tokens read fresh (`timings.prompt_n`), and a restored slot had the system prompt cached (`prompt_cached_count` holds the rest). Read the request that went out before trusting a count. Fix: the runner's `automatic_default`; regression `chat_auto_reasoning` replays the turn.

- **2026-12-04 — The table guard reads a «€» after a figure only at the end of its window.** `SYMBOL_NEAR` in today's `earendel_tabular.py` reads `€\b`. «€» is not a word character, so it never matches before a full stop, a comma or a space, and the other branch needs nothing but up to two spaces after it in the 12 characters past the figure. So «Il residuo è di 1.650.000,00 €.» passes on its figure alone, with no currency check: a USD total written with € goes through when the figure itself was queried. A «€» before the figure («€ 1.650.000,00») or with nothing after it is read. The Rust port (`chat_tools::outlet`) keeps the rule as parity (coordinator, 2026-12-04). Evidence: the Python verdicts in `the_currency_written_must_be_the_rows` (chat_tools/tests/outlet.rs).
- **2026-12-05 — A long computed spreadsheet is the wrong job for the file tool.** «Excel con il piano di ammortamento … 240 mesi» on Qwen4: the model writes every row's formulas as tokens (≈ 9,000 per attempt at ≈ 45 tokens/s). On f36f87c2a: 6 min 40 s, the rate turned into 32 by the tool (fixed, 969acd94e), wrong row references by the model. On 969acd94e: 18 min, three columns without «=», months skipping, then three more full rewrites, each refused as «the second write was not performed» after it had been generated. The develop path made a correct script in 41 s–1 min 33 s the same day. Candidate fix (not done): a file whose rows follow a rule goes to a job that writes and runs a program making it; or the xlsx format accepts one formula row filled down.

- **2026-12-05 — One apostrophe moved a script request to «command» on Qwen4.** Live on candidate f36f87c2a, «Scrivimi uno script Python che … Provalo» routed to command: Arc ran a one-off program and no script was delivered. On the routing set Qwen4 is on a knife-edge for «write a script and try it»: the same request with the typed ’ instead of ' flipped between develop and command at temperature 0. The router prompt now says a script the person asks to write is develop, even if they ask to try it (c9f784142): 276/282 against 264/278 before, `bench/routing/results/2026-12-05-qwen4-script-to-keep.txt`. When a request family sits on an edge, test its variants (apostrophes, Italian/English, «try it»), not one wording.

- **2026-12-05 — The table guard refused right answers for one derived figure; read the saved slot, not the chat.** On candidate 4d7cc3505 the live «Attached CSV: exact yearly totals» case failed 4 times in 9, at High and at Automatic alike, with «I could not query the attached table». The kit deletes its chats, and Open WebUI keeps only the guarded text. The model's own answer was still on disk: a slot file in `engine/slots/*.bin` holds the prompt and answer tokens (magic `ggsq`, version 4, then `-1, 1, n` and n int32 tokens), and llama-server's `/detokenize` turns them back into text. In every failed run the three yearly totals were exact. The answer then added how much one year differed from another («−97,94 € dal 2023 al 2024»), a figure no query or note listed, and with no query run `guarded_answer` replaces the whole answer with the refusal. A difference of two verified figures now counts as verified (`_difference`, f36f87c2a). Replayed on the three saved answers: refused before, unchanged after. Test: `DifferencesOfVerifiedFigures` in `tests/test_big_tables_chat.py`.

- **2026-12-05 — Open WebUI's `sessionStorage.selectedModels` is not the selected model.** On candidate 37050e03a the composer's reasoning menu offered only Automatico and On for Arc Heavy (Inkling 2 Mini) and for GPT-6-Sol, and re-picking the model changed nothing. The engine's table was right and loaded (10 models), and `ensure()` threw nothing. A probe copy of the bundle's `loader.js` reported from the real page, on a new chat: `selectedModels` null, `selectedModel()` "", rows auto/acceso, selector button «Arc Heavy · Inkling 2 Mini Q8». Open WebUI 0.11.4's Chat.svelte reads that key when a chat opens and removes it, and writes it back only on a send: its reactive save needs `chatIdProp !== ''`, which is never true on the home page or in a chat started there. So on a new chat the key is absent, and after a switch it names the model of the last send. The loader now reads the name on the selector's button (`button[id^=model-selector-]`), finds it in `/api/models` (Earendel's names included), and falls back to the key only when the name is unknown. With that change the same probe showed `low, medium, high, max` one second after load. The table can arrive before the names, so the loader must not repair a saved level while the shown model is unknown: against the fallback rows, a saved Medium became On, then Automatico. Test: `tests/test_composer_thinking_selected.cjs`. Still reading the key: the cloud-project draft's `selected()` in `loader.js`. Nothing caught the bug because the live inventory rows F-015…F-020 still looked for the token levels (Rapido…Profondo) removed on 2026-11-29. They now read the model's own levels from the engine's table, and on the original loader F-015 and F-020 FAIL with «fallback row On shown». Rewriting them showed three kit traps:
  - the reasoning menu's own aria-label is «Ragionamento», so «=Ragionamento» matched the AXMenu before the switch row and the press chose a level;
  - webui.db keeps chats as JSON with «è» escaped, so `webui_chat()` finds only ASCII markers;
  - the kit refuses to run while any other process named Earendel is up, including a Tauri dev shell from another worktree.

- **2026-12-03 — Chat attachment identity and model transfer state.** Two replies can carry files with the same name but different bytes. Open an editable project file only when the current chat, project-relative path and contents match. Otherwise display the original attachment in the same editor as a read-only document. Download progress has a similar identity trap: byte count can stay constant when verification starts. Compare the whole transfer state before deciding to skip a UI refresh. The editor and transfer regressions are in `ProjectPanelCheck.swift` and `SettingsCheck.swift` under `packaging/`. [RC4 evidence](releases/qualification-0.4.0.md)

- **2026-12-01 — Identical download bytes can hide a second developer job.** On private build `5dafd579d`, “Just give me the file again.” returned the same 821,181 bytes after 139 seconds, under a new file ID. Its job journal recorded four model turns and two browser checks. The receipt and original card were present. The hand-over vocabulary rejected the repeat modifier. A regression must check the attachment ID, calls to the classifier, job dispatch and the project journal alongside the bytes.

- **2026-12-01 — An existing attachment and its visible Download control have different lifetimes.** Multiple answers may reference the same uploaded file. Bind Download to the current rendered attachment. On `981d533bd` the host finished at 422 ms and the button became visible between 0.665 and 3.128 s. Verify the newest message, open the downloaded bytes and compare project and journal snapshots.
- **2026-12-01 — Measure delivery and content independently.** A searchable HTML guide opened and matched the project's bytes, yet missed both requested count and size and gave inappropriate food advice. Record the observed interactions, quantitative requirements and substantive errors. [Trial](releases/0.3.1-alpha.md)

- **2026-12-01 — Try the first start from an empty Mac, and send a job before the working model is there.** On `18812dee` a project sent before Arc Heavy had downloaded failed in 4.8 s with «try another model», and 2.1 GB of voice the person had not chosen and the package copy downloaded before the working model. Neither shows on a Mac that already has the models. Fixed in `4124207e` and `7ddd91af`; on `20024a37` the same request ran on Arc Light and said so. Evidence: `output/prova-dal-vivo-2026-11-30/RISULTATI.md`, rows Z7, Y1, Y3.

- **2026-11-29 — A title-bar overlay must only hit-test the views below it.** AppKit forwards cursor updates through the sibling underneath. Returning a control belonging to the tabs above the strip sent the update back through the same views until the stack overflowed. The regression sends cursor updates over the buttons and empty strip. Evidence: `ef55ed6f` and the J4 window crash report indexed in `output/prova-dal-vivo-2026-11-29/RISULTATI.md`.

- **2026-11-25 — On Light the first word waited for 128 tokens of hidden reasoning, not for the model.**
  Collaudo final build (`RuntimeDiagnostics/events.jsonl`, two Light chats at 05:47): «Quante ore dovrebbe
  dormire un adulto a notte?» route 0.22 s (rule), forward 0.34 s, reasoning 0.86 → 3.86 s, first word 3.86 s;
  «Mi dai la ricetta della carbonara…?» route 1.73 s (classifier), reasoning 2.48 → 5.47 s. Light was resident
  and llama-server read only 4–20 new prompt tokens; it generated 229 and 241 tokens for answers of about 100
  words: «minimo» (128 tokens, then «Ora rispondo.») spent in full at ~43 tok/s, 3.0 s in both. The «1.2–3.5 s
  of model start» in the collaudo summary was this reasoning. Of the 26 chat turns in that file, every one that
  reasoned waited for it before its first word (Heavy 2.1–34 s, Medium 21–85 s). Fix: when the person has not
  chosen a level, a short plain or brief question (no code, maths or several steps) in a chat without
  attachments, images or a delivered project does not reason («spento»); with those it keeps «minimo».
  Estimated, not measured (no run after the change): Light first word ≈ 0.9 s on a rule-routed plain question,
  ≈ 2.5 s when the classifier routes it. Qwen3.5 and Qwen3.6 switch reasoning at the end of the template, so
  «spento» keeps their cache. Qwen3.8 27B and Inkling render it early (2026-11-24 entries): their first plain
  turn on a start reads the chat prompt again (~7K tokens; Medium read 1,066 tokens in 6.6 s, port 60549 in
  `llama-server.log.3`, so up to ~45 s once), then the per-switch cache serves it; to measure live. Not changed:
  a one-sentence question without a question word («Mi dai…?») still goes to the classifier. A rule taking any
  such question that asks for no work passed bench/routing with no case on a wrong path, yet sent «un gioco
  snake in rust, ci pensi tu?» to the chat (an existing test caught it), and with the make words excluded it
  still let «uno snake in Rust, ci pensi tu?» through (read from the rule): the bench gate has no
  make-request phrased as a question without a make word, so it cannot vouch for such a rule. Light's reloads
  after each job (14 llama-server processes in an hour) are the engine's memory policy, untouched here. Tests:
  `the_adaptive_thinking_level_follows_the_question`, `an_automatic_thinking_level_is_chosen_from_the_message`.

- **2026-11-25 — A judge of expected results cost more than it caught: facts only, the person decides.**
  On the night of 24–25 Nov (collaudo-app, builds 18–20) 2 of 10 deliveries came out «verificato» while 7 were
  right and 3 partly right. The checks were wrong on their own as often as the programs: «Ricomincia» looked for
  before the victory that shows it (memory game, `progetto-5fc01322c015` seq 41), «topo», `test_string`, values the
  contract computed itself dropped or wrong, and review minutes that ended out of budget. The founder removed the
  verdict (ROADMAP «Founder decisions», 2026-11-25). What stays useful is observed and unambiguous: it compiles,
  the project's tests pass, the page runs without a JS error, and what the model ran with its exit code and output.
  Lesson: a host check earns a gate only when its failure is a fact (an error message), never a reading of what the
  output should be.
- **2026-11-25 — A page check the model cannot write is a check that never runs.** On build 23 the
  football's `{"action":"press","text":"Space"}` was refused three times (every step needed a target)
  and the tool schema offered only click/type/press: the model never saw its game run, and a score
  rising on its own went out. Accept the names models write and say what changed over time (fd11fed1).
- **2026-11-25 — A request to make something must not depend on the classifier.** On builds 21–22
  «preparami un gioco…» went to chat through the keyword shortcut (no work verb it knew, 311 ms) and
  «Scrivi uno script…» through the classifier (4.3 s): code to copy and «Il file si chiama …» with no
  file. A rule now settles «verb of making + a thing that is made» before the classifier, and a
  correction in a chat with a project reopens it (31ca3525); nouns that are also not software need a
  guard («programma di allenamento», «pagina di diario», 59301516).
- **2026-11-25 — «Safe cargo» passed its tests and failed in the app.** The tests called the cargo
  profile directly; the model on build 22 typed `cargo build` in run_command (exit 127: not a program
  the sandbox starts), wrote src/main.rs that rust_build did not look for, and moved main.rs to the
  root. Test the path the model takes, not only the profile (540446f9).
- **2026-11-25 — pip cannot create a venv in the job sandbox yet.** `python3 -m venv build/venv`
  fails at ensurepip even with no PIP_* variables (Workspace::run_shell); the wheelhouse is not the
  cause. Left out of the night's build; the inner pip error must be read first.
- **2026-11-25 — Helpers share the job's tool dispatcher: a rule for Arc must not catch the parts.**
  The «edit, don't rewrite an existing file» rule first lived in `call_tool`, which builder parts and
  subagents also call; their rewrites of the files they were given were refused and two builder tests
  failed. Arc's calls go through `call_tool`, helpers through `call_tool_for_helper` (6619dcd8).
- **2026-11-25 — Deleting a module's dead code: let the compiler find it, and keep a backup.** Making a
  module's items private and deleting what `cargo build` reports unused removed 3,157 → about 360 lines
  of the checker in minutes; a `pub(crate)` the pattern missed left half a function behind in
  developer_acceptance, caught at once by the build and redone from the backup (73a0bd7d). The frozen
  Python bridge (`bridge.rs` arms) kept dead code alive: remove those arms first.
- **2026-11-25 — The sandbox's refusal moved a program's data into build/.** (collaudo-app, build 20, to-do list.)
  The model first wrote tasks.json next to main.py; the job sandbox refused the write (`PermissionError …
  tasks.json.tmp`, journal seq 42), so it changed the program's default to build/tasks.json, which in a person's
  fresh folder crashed with FileNotFoundError. The refusal note now says a program's own data stays where the
  person runs it and how to try it from build/try (cbaecad6).

- **2026-11-03 — Under swap only the rules route fast; one question per message was too narrow.**
  final28d (b7684292 in, swap 21.5 → 25.4 GB): «Nel documento allegato cronaca-….txt: …? …? …?
  Rispondi in tre righe.» (247 characters, 120 KB .txt) took 14.3 s with `route_source: model`
  (request 89cf6741). In the same run a short chat took 2.1 s on the quick call, and a CSV question took
  83 ms by rule. Reasoning from the code: `asks_about_documents` took only one question
  (`question_form`), so the rules passed and the classifier ran. With the quick «chat» on a .txt the
  call stands alone (b7684292), so 14.3 s means either the quick call chose something else and the
  thinking call followed, or a quick call stalled under swap. `EARENDEL_ROUTER_CAPTURE` was not set:
  not verified which one. The rules now take several questions plus sentences that only shape or read
  the answer (`questions_only`), so neither call runs. Evidence:
  `several_questions_on_an_attached_document_route_by_rule`.

- **2026-11-03 — The thinking call on attachments was kept for three commands it did not fix.**
  `quick_choice_stands` asked again with thinking on every turn with an attachment because without it
  3 commands on attachments stayed in the chat (bench/routing 2026-11-02: k06, k14, k18). The same
  run's quick-then-think results have all three in the chat too (5.7-8.8 s each): the thinking call
  did not rescue them, it only cost 10-14 s on every document question (final28c: 12,966 and
  15,112 ms on a 120 KB text). Since then k06 is settled by the table rule. The quick «chat» now
  stands on text documents (not tables, logs, images or code) when the message has no work word and
  no other sign of work; k14 keeps both calls by its verb, k18 by its `.log`. Bench on b7684292
  (final28c, swap 23 GB): a1 8/8, r1 12/14, c1 29/30, f1 31/32, h1 52/52, h1-en 51/52, medians lower
  in every set. The four wrong (r02, r10, f22, h14) are the same on the pre-change router 4535a854
  (2/2) and two have no attachment: drift since 2026-11-02, not this change. `live_routing_sets`
  resolves a relative `EARENDEL_LIVE_ROUTING` from `host/crates/host`: give it an absolute path.

- **2026-11-03 — A slow route on an attachment is the thinking call, not the attachment's size.**
  final28c, Light loaded: on a 120 KB (~28k-token) attached text, `route_source: model` took 12,966
  and 15,112 ms; a short chat 1,822 ms. The suspected cause, the document in the classifier's prompt,
  is refuted by `a_classifier_request_never_carries_the_attached_document`: the requests built for
  that turn, in Open WebUI's shape (text in the file item, retrieved text in the system message, a
  long earlier answer), are 4,532-6,274 bytes against 4,165 for the same words without the file:
  `conversation` keeps user and assistant turns cut to 1,500 characters, the file's name and three
  preview lines. The 13-15 s is the second, thinking call that `quick_choice_stands` (chat_agent.rs)
  demands whenever a turn has an attachment (bench/routing 2026-11-02: without it 3 commands on
  attachments stayed in the chat); "10-14 s on Light" is the cost recorded there. Removing it needs a
  bench/routing run, not a guess. The one unbounded path was text pasted into the message: 126,026
  bytes went to the classifier; it now reads the first 2,000 and last 1,000 characters (7,081 bytes).
  The rules still scan the whole pasted text: about 20 s in a debug test build, not measured in release.

- **2026-11-03 — Without autoGainControl the page must set the voice's level itself; and give Apple's
  voice processing time to start.** Live final28e (12:38–12:40): three calls, no transcription. The GPU
  process log (`log show … 'process CONTAINS "WebKit"'`, grep `CoreAudioCaptureSource::(start|end)`)
  shows each call's processed stream ended after 1.5–2.5 s while «AUVoiceProcessor initialized» came
  2.2 s after its start (12:38:51.727 → 53.978): the dead-stream rule fired before the processing could
  deliver a sample. The plain capture then ran 35 s (12:39:05 → 12:39:40) on «com_uaudio_driver_UAD2AudioEngine»
  (input streams of 34 and 36 channels, WebKit takes the first two) and still nothing was sent. With
  `autoGainControl: false` nothing lifts a preamp at low gain, and both the page's gate (−60 dBFS) and
  Open WebUI's detector (−55 dB per frequency bin) were set for a processed level. Fix: 3.5 s before a
  stream is dead, a −80 dBFS floor and a gain to about −26 dBFS without processing, plain at once after one
  dead processed stream. Nothing outside the page could tell silent from quiet from gated, so the page now
  writes its numbers to Application Support/Earendel/voice.log (VoiceLog.swift): read it first.

- **2026-11-03 — WebKit's voice processing can hand the page digital silence; ask again without it.**
  Live final28c: Open WebUI's voice call showed «In ascolto…» and never answered. No transcription
  request in any open-webui.log, whisper-server never started (engine.log), TCC «Allowed», the
  audio-input entitlement signed. The WebKit GPU process (`log show --predicate 'processID == <GPU pid>'`)
  captured the default input, a Universal Audio Thunderbolt interface with 34 inputs, through Apple's
  voice processing (`echoCancellation: true` → AUVoiceProcessor, «GetDataSourceForDevice … num sources
  = 0», «AUHAL stream format error»), and its own report said `RTAID … node=ulout rms:[-119.78]` every
  10 s of the call: the page got zeros, Open WebUI's sound test (any bin over −55 dB) never fired, nothing
  was recorded. Fix in loader.js: a stream below −100 dBFS for 1.5 s is asked for again with
  echoCancellation, noiseSuppression and autoGainControl off (no real microphone is that quiet), a gate
  gives zeros between words so Open WebUI's 2 s silence rule works over noise, and without the
  processing the microphone is closed while Arc speaks. Checked in a real WKWebView with a synthetic
  microphone (tests: tests/test_voice_call.cjs). Also learned there: WebKit's
  `createMediaElementSource` gave zeros for a playing blob WAV on an http page, so Arc's voice is never
  routed through Web Audio (its loudness comes from decoding the same blob); WebKit slows timers in a
  covered window to about 1 Hz, so a rule that counts ticks instead of elapsed time stretches tenfold;
  an AnalyserNode's frequency data is smoothed between calls, so read it every frame or it keeps
  showing old sound. Not checked: which of the interface's inputs the plain capture takes.

- **2026-11-03 — With Light yielded, the classifier runs on Heavy's chat slot: route by the words.**
  On final28b (long-document scenario), `route_source: model` took 12,962 and 12,081 ms. engine.log
  shows Heavy, not Light, reading the classifier prompts: 5,338 tokens with «0 reused … slot held 967»,
  then 1,954 tokens with «slot held 34443 tokens … other chat». The cause is engine `policy.rs`
  `admit`: once Light yields (Heavy first), «its requests go … to the chat model loaded in its place».
  On top, `chat_agent::quick_choice_stands` always adds a thinking call when there are attachments.
  The rules missed the turns only because they accept one clear question of ≤280 characters, and the
  scenario asks three. The host now checks `/api/ps`: when Light is away and a chat model is loaded, a
  turn without work words (`asks_for_work`) and without signs of other work goes to the chat with no
  model call. The keyword rules alone are not enough: `keyword_opinion` says «chat» for «Scrivimi un
  programma Python…». Not verified: what the 5,338 classifier tokens held (no router capture).
  Regression test: `a_chat_question_never_takes_the_chat_slot_of_the_model_standing_in_for_the_router`.

- **2026-11-03 — Open WebUI's stream filters see the body after the files step: judge the request in the inlet.**
  final27y 04:26 (events `3e961321…`): routed chat by rule in 0.15 s, yet «terminato senza scrivere» twice.
  llama-server showed Heavy writing 104 and then 82 tokens (tasks 18 and 60), so the words were lost
  after the engine: `context_budget.Filter.stream` drops content whenever `requested_file(__body__)` holds,
  and Open WebUI passes `__body__` = form_data with `files` popped and the question wrapped in sources,
  so `route_of`'s text hash missed the host's chat route and the keyword rule read «Dammi» + «.csv» (the
  attached file's name) as a file request. The plain question had worked because it had no action verb
  and no name.ext. Rules: a decision about the request is taken in the inlet on the body as sent and read
  back from `__metadata__`; names of attached files are never format words. The earlier hypothesis that
  the model stopped while the CSV was still being embedded (entry below) was wrong for this turn: the
  model wrote; the filter erased. Test: `test_a_question_naming_the_attached_table_keeps_its_streamed_answer`.

- **2026-11-03 — Naming the attached file is not asking for a file; an empty close before any tool deserves one more try.**
  final27w 03:39 (events `9e56e90a…`): «Dal file allegato utenze-r093e.csv: quanto ho speso in totale per ogni
  anno? Dammi i tre totali.» had `keyword_route: file` and the table rule refused it on «file»/«allegato»,
  so the classifier took 15.88 s; the same question without the lead-in had gone by rule in 0.08 s
  (final27v). Words that point at the attachment must be told apart from words that ask for a file to
  keep. Taking «allegato» out also showed that it had been the only thing keeping «Mi serve un programma
  in Node che calcoli la media…» (bench a1/a02) off the table rule: the rule now refuses program words
  itself. Then Heavy read 1,954 tokens, wrote 4 and stopped (llama-server task 111), while Open WebUI was
  still embedding the CSV (03:39:26 → 03:40:19, 53 s). Why it wrote 4 tokens is **not proven**. The host
  now asks once more in the same message. Two identical empty replies save the same snapshot, so after
  the resend an unchanged empty close counts after 10 s plus the reading time.
  Tests: `a_total_over_a_csv_that_the_message_names_is_settled_by_the_rules`,
  `test_a_reply_closed_empty_before_any_tool_is_asked_once_more`, `test_a_reply_closed_empty_twice_ends_and_says_so`.

- **2026-11-02 — Live testing while the founder uses the Mac: what works in the background.**

final27's live test ran behind Giuseppe's own windows (his rule: never his mouse or keyboard). Works with
Earendel not frontmost: accessibility actions (AXPress on menu items, buttons, checkboxes, radio buttons,
pop-up menus and their items; AXValue on native fields; AXFocused), key events posted to the app's pid
(CGEvent.postToPid: ⌘N, ⌃Tab, ⌘+, Return, Esc, typed Unicode text into the focused field), reading
everything back from the AX tree and `defaults read`, `screencapture -l <window id>` for native views.
Does not work: Open WebUI's pop-up menus («Altro»/+, the menus under an answer) open only on a real
pointer event; the web view does not paint while occluded (a window capture shows it blank); windows a
menu item opens (Verifica, Progetti, Quick Entry, the undo sheets) are not ordered in while the app is
inactive; ⌘X/⌘C in the web composer did not reach the pasteboard; AXShowMenu is unsupported on the
sidebar rows. Two traps: `pbcopy` without a UTF-8 locale pasted «perché» as «perch√©»; a ⌘W sent with
another app in front closes that app's window — send keys to the pid, never through System Events
keystroke. Evidence: output/final27-esiti.md (2026-11-02).
Learned later the same day: Open WebUI's model selector and its items do respond to AXPress («Modello
scelto: …», «Scegli il modello …»), so models can be switched without a pointer; after an app restart
started with `open -g`, Unicode text posted to the pid enters the composer again, but after
«Riavvia ora» or `open -a` it did not (it fired Open WebUI's shortcuts instead: search, settings), so
check the field's AXValue after typing; the accessibility tree splits a line around an inline chip
(source citations, «Vedi fonte: …») and wraps alert text, which twice looked like a defect: confirm
with a screenshot before reporting. Measure speed in ABBA order: on the M2 Max the same run lost ≈20 %
within ten minutes from heat.

- **2026-11-02 — Heavy's MTP draft: no measurable gain or loss on the M2 Max; thermal drift is larger
  than the difference, so measure in ABBA order.** DwarfStar study idea 7. Bundled llama-server
  b11960, Earendel closed, q8_0 KV, thinking off, 400 tokens at temperature 0.6. A first run at ctx
  32768 (no draft first, then n-max 1, 2, 3) suggested 51 vs 40 tok/s against the draft, and was
  committed (fd39745b) then reverted: the runs came in rising-heat order. At the app's own setting
  (ctx 2 × 262144, 2 slots), two rounds of three runs each: median prose / code tok/s, n-max 2 41.7 /
  42.5, no draft 39.3 / 43.8; the second round was ≈20 % slower for both (heat). n-max 3 was clearly
  slower (≈22 tok/s at ctx 32768, accepted 222/528). Kept n-max 2. Prefill (idea 3), 7,552 tokens:
  Heavy 1,057 tok/s at ubatch 512, 1,117 at 1024, 1,132 at 2048 (+0.5 GB RSS); Light 525 / 511: batch
  stays 512; the 81 tok/s Heavy prefill on final27d was swap. Logs: scratchpad ubatch/ of session
  8aa8eb65.


- **2026-11-02 — A reply Open WebUI has closed with no text is finished, not slow.** Live final27c,
  `utenze-2023-2025.csv` (1.7 KB, `context: full`, so the CSV reached the model whole): Heavy made
  three calls ending ≈44 s in (llama-server.log), two native Open WebUI tools ran (events.jsonl `tool
  other` at 34.4/38.4 s), then no model call for 100 s and `terminal timed_out` at 150 s with no
  `first_content`. `wait_message` (task_loop/recall.rs) returned only for a visible answer, an error
  or the limit, and `reasoning::resolution` answers `wait` while there is no prose, so a reply closed
  (`done: true`) with nothing visible and no tool pending waited out its whole limit. Now it ends at
  once with `reasoning::ended_empty` («Arc ha terminato senza scrivere una risposta, dopo aver usato
  N strumenti…»), and an expiry after tools says how many ran. Not verified: what the third call
  wrote; the saved reply was overwritten by the timeout notice. Lesson: "done" is a fact to act on.

- **2026-11-02 — «Return a JSON» is an answer, not a file; and a failed file must say why.** Verifica
  Earendel on final27, case `extraction` («Restituisci soltanto un oggetto JSON…»): Light chose
  `create_file` (format json); the file model wrote the JSON in its reply, never called write_file (no
  upload in open-webui.log, 11:41:34-41), the one recovery round did the same, and the turn ended
  `terminal failed` with no reason in events.jsonl. Two fixes: a file chosen for a request to answer in
  a text format with no file asked for (no file/save/export/download/attachment word, no document
  format) is answered in the chat (`chat_agent::rescue_answer_format`, `rescued: answer_format`;
  bench/routing f07, f16 stay files); every refusal of `file_proof` (task_loop/recall.rs) is written as
  `file_reason` on the artifact event (`no_receipt` here). Lesson: a classifier word like "JSON" names
  a format, not a destination; and a verifier that returns None without a reason hides the cause.

- **2026-11-01 — A floating menu inside Open WebUI's composer must be its own layer on <body>.** The
  Ragionamento menu lived inside the composer: it took the composer's transparency and stacking and
  drew under Open WebUI's suggestions (final25). On <body>, `position: fixed`, its own opaque surface
  and the top z-index, it is above everything; `fixed` inside a transformed ancestor would not even be
  relative to the window. Place it from the composer's box, not the button's, so it never covers the
  field you write in.
- **2026-11-01 — Heights yield to the window like widths.** The bottom terminal's height is `.column`
  (495); the tall pages over the chat (Routine needs 677 pt) give way at the bottom too, and the columns
  above the terminal keep 420 pt because the sidebar's places, search and footer need 408.

- **2026-11-01 — Rich content in Open WebUI's chat: standard Markdown from the host, drawing in
  loader.js.** For the diff cards the host writes plain ```diff blocks (Open WebUI 0.11.4 wraps a code
  block and its code in `language-<lang>` and a Copy bar) and loader.js puts a card before each, hiding
  the block: Open WebUI's re-rendering stays untouched, any other client still sees a highlighted diff,
  and no patch of the bundle is needed. Draw from text with `textContent`, never `innerHTML`: a diff is
  the text of files Arc wrote. Node tests that slice loader.js "to the end" must stop at the next
  section, or a new section breaks them.

- **2026-11-01 — A button laid over a label can squeeze it to nothing.** The status bar's project name
  was there on final22 but 4 pt wide: the transparent button over it hugs its own (empty) width at 250,
  the label resists compression at 250, and the tie went to the button. An overlay button gets hugging
  and compression 1. WindowChromeCheck now measures the name's width.
- **2026-11-01 — A label shows every line of its text; one-line titles need the text made one line.**
  `NSTextField(labelWithString:)` with `.byTruncatingTail` still draws a title's line breaks as lines:
  a routine monitor's title filled the sidebar on final22. Titles go through `oneLine` (whitespace runs,
  line and paragraph separators to one space, 300 characters) and the labels are single-line mode.

- **2026-11-01 — Required column widths and page edges set the window's minimum; a saved frame is
  restored as it is.** Live on final22 the work window reopened at 1646 pt on a 1280 pt screen and
  would not go below 1459. Three causes: the sidebar's and the panel's widths were required constants;
  the pages over the chat (Artefatti 636 pt, Routine 632, Connettori 386 at their narrowest) were pinned
  to both chat edges, so their minimum became the chat's; and AppKit restores an autosaved frame even
  when it no longer fits the screen. Now the columns' widths are `.column` (495), a page's right edge
  `.giveWay` (494), the restored frame goes through `fitWindowFrame`, and when the narrowest columns do
  not fit the panel steps aside. `WindowLimitsCheck.swift` builds the whole window offscreen and
  squeezes it: 1816 pt needed before the fix, at most the 760 pt minimum after.
- **2026-11-01 — A window grows for any width its content holds at priority 500 or more.** Live on
  final20: dragging a column edge grew the work window to 1646 pt, past the screen. AppKit keeps a
  window's size only against constraints below `windowSizeStayPut` (500); "preferred" widths at
  `defaultHigh` (750) — the embedded Arc page's 4000, the terminal tabs, the pages' 720–760 lists —
  and hidden views that keep their constraints became minimums once the panel made the chat narrow.
  Offscreen windows do not grow, so a check must measure instead: squeeze the view to 0 at 501 and
  read its width (`ProjectPanelCheck.squeezed`). Wishes now use `.wish` (490); titles truncate.

- **2026-11-01 — Two checks can share one sentence; the requirement card must group them.** Live
  (screenshot 32): "Il programma mostra chi ha la quota scaduta rispetto alla data fornita." twice. The
  acceptance contract tests one behaviour on different data and the model writes the same `sees` for
  each; `workspace::requirements` drew one row per check. Rows are now grouped by sentence (case and
  spacing ignored), failed if any check failed. Keep the checks: different data is what catches a
  program that ignores its input (`input_ignored`). Test: `checks_with_the_same_sentence_are_one_requirement`.
- **2026-11-01 — Thinking levels are capped by the 120 s silence limit, not by taste.** The composer's
  levels are times to the first word at Heavy's slowest measured chat reasoning (~16 tok/s with a long
  document): 128/384/768/1536 tokens for 8/24/48/96 s. A level above 1536 would pass the analysis
  limit (120 s of silence, `reasoning::limit_s`) on a long document. Medium (8-12.7 tok/s) can already
  pass it at 1536 (120-192 s): not yet seen live. A higher level needs the silence limit derived from
  the level first.

- **2026-11-01 — Open WebUI's chat list leaves pinned chats out; a native list must ask for them.**
  `GET /api/v1/chats/?page=1` has `include_pinned=False` by default and its `ChatTitleIdResponse` has
  no `pinned` field, so a list built only from it loses a chat the moment it is pinned. The host
  already merges `GET /api/v1/chats/pinned` (`workspace.rs::chats`); keep it when touching the list.
  Archived chats are left out too: `GET /api/v1/chats/archived?page=1` (same shape, 60 per page) and
  `POST /api/v1/chats/{id}/archive` (a toggle, like `/pin`). Evidence: Open WebUI's `routers/chats.py`
  in the bundled build, read 2026-11-01.
- **2026-11-01 — A terminal in the app: three traps.** (1) In the `forkpty` child only `chdir`,
  `execve` and `_exit` may run (the app is threaded; anything that allocates can deadlock): argv and
  envp are built before the fork (`ShellSession`, checked by `test_project_panel.py`). (2) zsh's
  PROMPT_SP prints `%`, spaces up to the last column, then CR: without xterm's deferred wrap every
  prompt starts with an empty line. (3) A tty echoes the typed command, so a test that waits for a
  marker must have the shell compute it (`echo AFTER-$((2+3))`), or the echo satisfies the wait.

- **2026-10-30 — A target is a requirement only when code can meet it.** Live test: "impara a capire
  cosa lancerò fino a vincere nel 99%" was briefed as "puntando a un tasso di successo del 99%";
  against a player who plays at random no strategy wins more than about a third of the time. The
  brief now has `targets` (asked, feasible, why, measure); a target no code can guarantee is said in
  "Ecco cosa preparo" and again with the result, with the criterion the checks use instead. The
  rule is generic (chance, the person's choices, data the program does not control).

- **2026-10-30 — The router misses were missing capabilities, not wording.** Router capture of
  owui-native's live test (`EARENDEL_ROUTER_CAPTURE`, 9 calls, a16b040e): row 43 ("se gli passo
  5, 6, 10 e 7 che cosa stampa?") had no action that could run the delivered program on data typed in
  the message (a command runs one program on existing files; nothing could create the input), so
  Light rewrote the program in `/tmp` (rc1) or answered by mental arithmetic (a16b040e). Fix:
  `run_command` takes `inputs`, small text files created in `in/` first. Row 42: the preview's first
  lines reached the router (`data;km;minuti`, `4,2`) and the command still used `csv.DictReader`
  with commas; on the chat path Open WebUI's CSV reading split `4,2` into `4` and `2` (9 km instead of
  9.4). Fix: the chat gets the exact text of small text attachments, and a command that only reads a
  file under 4 KB is answered in the chat. The delivered-program note also listed
  `__pycache__/*.pyc`. The chat loop after the answer came from Open WebUI's 256 tool calls per answer
  (`CHAT_RESPONSE_MAX_TOOL_CALL_ITERATIONS`, now 6). The `inputs` field changes the router's tool:
  measure the routing sets before release (no GPU when it was written).

- **2026-10-29 — Anything written before the code guesses names; resolve it against what was
  delivered.** rc1 trial row 37: the acceptance contract (written from the request alone, by design)
  ran `python3 rename_photos.py`; Arc delivered `main.py`, so the checker saw "can't open file" and the
  delivery said "con riserve" for a working script. The same error is in seven job evidences since
  28/10 (`.earendel-jobs/*-evidence.json`, phase `checker`). The checker now runs `main` with the same
  suffix, or the only top-level source, when the named script does not exist
  (`developer_checker::delivered_command`). The same root as the command path's `KeyError: 'data'`
  (rows 33, 42, V4): a command written from a file name guesses the separator and the columns; the
  router's note now carries the first three lines of a text attachment (`attachment_preview`).
- **2026-10-29 — The router's misses in the real app did not reproduce outside it.** Rows 39 and 43
  (correction and "cosa stampa?" in a project chat) went to `command` in the app; the same saved
  chat (read from Postgres, assistant turns with their `<details>` blocks) replayed through
  `first_action` on Light gave develop 3/3 and chat 3/3. Row 38 (a new chat opening with
  "progetto-<id>:") went to chat 12 times out of 12, also with a note saying the id names a
  delivered project (four wordings): notes do not move Light there, so that note was not kept.
  Before changing the router for these, capture the exact messages the host sends
  (`EARENDEL_ROUTER_CAPTURE=<file>`, a debugging launch with `open --env`). Meanwhile the host acts on
  what is certain: a command the sandbox would refuse is never run (a project chat's change goes to
  the project, a question to the chat), and a message naming one existing project id selects it
  like the Progetto switch.
- **2026-10-29 — Backslash escapes are formulas in the chat.** `plain_output` escaped `[` as `\[`;
  Open WebUI renders `\[ … \]` (and `$…$`) as math, so `['data;km;minuti', None]` showed in italics
  (row 42). Brackets and dollars are HTML entities now.

- **2026-10-28 — "Verificato" meant "no review concern", not "someone saw it work".** A native chat
  delivery whose output never changed with its input was labelled "Progetto verificato": the receipt
  said `verified_build`, reviewer v2 saw no problem, `acceptance_verified` and `execution_observed`
  were false, and the only executed proof was Arc's own tests (L1). `delivery_headline` wrote the word
  whenever the review raised no concern; acceptance by example only runs when a request states exact
  examples, which chat requests almost never do. Fix (both hosts, 0.3.1): an acceptance contract from
  the request alone before code, an independent checker that runs the artifact as a person would, and
  domain-free sanity checks (non-empty output; different inputs with different expected results never
  give one output; a small input change must still run; one output for three inputs = input ignored).
  The host writes the label from that verdict only (`developer_checker.labelled_verified`). Lesson: a
  word the person reads as a guarantee must be tied to an observation of the delivered artifact, and
  the input-sensitivity check needs no oracle at all. Tests: `tests/test_acceptance_checker.py`,
  `developer_checker::tests`; design `docs/acceptance-checks.md`. Not yet measured with a model.
- **2026-10-29 — The router did not know the chat can read attachments.** S4 rows 12-13: a PDF and
  a drawn PNG went to `run_command` (PyPDF2 missing; ffprobe/PIL failed) while a screenshot went to
  the chat and was read correctly. Replayed on Light with the exact texts: PDF, drawing and CSV 3/3
  `run_command`, screenshot 3/3 `reply`; the difference was only wording ("quante forme" reads as
  counting, which the prompt listed under run_command with "extracting, inspecting"). The prompt never
  said the reply path reads attached documents and sees images. One sentence in the reply line and one
  in the run_command tool fixed it: new held-out set `bench/routing/attachments-r1.json` (written
  before the change) 7/14 → 14/14; a1 8/8, c1 30/30, h1 52/52 unchanged. A capability the model
  is not told about is a capability it will route around.
- **2026-10-29 — run_command writes its command without seeing the file.** In the isolated native
  run of the 0.3.1 fixes, "il mese con la bolletta più cara e il totale" on a `;`-separated CSV with
  the column `importo_euro` failed with `KeyError: 'importo'`: Light writes the one-shot command from
  the file's name alone and guessed the header. S4 row 11 passed only because the guess matched. The
  project job already gets the first lines of attached files (M1.13); the command path does not.
  Showing them must be measured on the routing sets first (the attachment note once pulled Light
  into long reasoning, 2026-10-24). Evidence: the run's notes in `docs/PROGRESS.md` 2026-10-29.
- **2026-10-29 — An allow-list of words around an expression refuses ordinary requests.** S4 row 7
  "quanto fa 17 per 23 più 144 diviso 12? fammi vedere i passaggi" got "Non ho un calcolo
  verificato": `_is_request` accepts only wrapper words, so "fammi vedere i passaggi" made the one
  valid expression not count, and "quanto fa" then forced an unverified calculation. Now a
  calculation word plus exactly one verified expression is the calculation (a date like 2026-12-25 is
  not), and several operations are shown as steps. The Open WebUI filter carries its own copy of
  `calculator.py`/`reasoning.py`, so a fix in the Rust host alone would have been overwritten by the
  filter's "non verificato" (outlet replaces the answer): change both and run the differentials.
  The turn key `shown` is already the streamed text; a new key needs a grep first.
- **2026-10-29 — `EARENDEL_ROOT` is the code, not the data.** `backup.sh` read
  `$EARENDEL_ROOT/data/open-webui`; from the repository that is not where the app's chat keeps its
  files (the support folder, mounted into the container), and with the support folder as root the
  `VERSION` file is missing, so the app's own copy menu failed too. The data's location is a fact of
  the running container (`docker inspect` mount of `/app/backend/data`). Verified from the repo with a
  scratch HOME: 61 chats, 70 uploads, equal to the live 70. Also: `gpg` cannot start its agent under
  a HOME whose path is too long (socket name); set `GNUPGHOME` when testing with a scratch HOME.
- **2026-10-29 — Which project a correction changes is a host receipt, not the router's memory.**
  S4 rows 23–25 (rc4, also on the Python engine): three corrections in the app each made a new
  `progetto-*` with a `main.py` written from scratch, losing what worked (the 4/4 measure, km/l, €/km,
  anomalies) and leaving the delivered project untouched. Read from the saved chats (one SELECT) and
  the job records: row 25 had the row-20 question "che numero stampa adesso?" (routed `command`)
  between delivery and correction; row 24 a timed-out turn, and its first request was no longer in
  `.earendel-routes.json` (17 entries left); row 23 started a new chat with the bare id that "Copia
  nome per la chat" gives, which only "progetto chiamato X" selected. `ancestor_project` and
  `continued_project` stopped at the first user turn that was not a development request, and the
  admission consulted the receipt only for "modifica/aggiungi…" openers. Rows 21–22 worked because
  their chats had nothing in between. Now only an explicit cancellation ends a project; a develop
  message that does not ask for a new program continues the project of the nearest receipt, with
  `continues` and the language of its sources. Row 20 had the same root: the command sandbox only
  knew the chat's attachments, so "lo script che mi hai sistemato" ran `in/media.py` (6.67, not 8.0);
  the delivered sources are now copied to `progetto/` and named in the agent's note. Progetti locali
  listed only imported folders (`import.json`); Arc projects are listed too. Evidence: `.earendel-jobs/`
  of `74feeeec2876`, `d55a44f9fb3c`, `494a572495f2` (no `memory` phase) against `2fe73d83021b`,
  `11600359daa0` (`memory: correction`). Lesson: a rule that walks a chat must say what it does with
  the turns a person puts in between.

- **2026-10-27 — On macOS, killpg answers EPERM when nothing in the group can be signalled.**
  `test_shell_commands_through_the_tool_loop` and `test_generated_python_cannot_read_canonical_database_or_receipt`
  failed under load with `process_unavailable` / `sandbox_probe_failed`. Not shared state between
  check.sh runs: a host bug. `Workspace._execute` kills the run's group after the program exits and
  caught only `ProcessLookupError` (ESRCH); Darwin returns EPERM instead while the group outlives its
  last reaped member (`proc_listpgrppids` listed no member in 5/5 cases) and, deterministically, while
  it holds only zombies. The PermissionError became `process_unavailable`: a finished command lost its
  output and exit code (an Arc job saw a failure), the sandbox probe failed, and the sweep was skipped.
  Fix: `_kill_group` treats EPERM like ESRCH (members all descend from the host's own child, same
  user); regression tests build a real zombie-only group and force EPERM on a real run. Evidence
  (all under `nice -n 19`): shell test under 12 busy cores 9/30 failed before, 0/30 after; 6 concurrent
  copies 1/30 before, 0/30 after; data test, 6 concurrent under 48 busy loops (load ~130-170) 5/60
  before, 0/60 after; every failure's traceback was `os.killpg` → `PermissionError` after exit. The
  Rust host already accepts EPERM for an empty group (sandbox `exec.rs`, D10) but still retries 250 ms
  and answers `process_unavailable` when a zombie is listed.

- **2026-10-24 — The router must be told the chat already has a project.** In the 0.2.13 native
  round a correction of a delivered script ("Funziona, ma i mesi sono in inglese…") with its CSV
  still attached went to chat and timed out. `RuntimeDiagnostics/events.jsonl` showed
  `route_source=unavailable`; the Ollama log showed Light thinking for its full 600-token cap.
  Replayed on the real conversation (from Open WebUI's `chat.history`), Light thought "I haven't
  actually created the script", picked `run_command` and wrote the script into its arguments
  until the cap: 3/3 truncated, and only with the attachment note (without it, 3/3 correct). The
  routing bench holds only first messages, so it never saw this. Fix: `chat_agent.project_note`
  adds "[Il progetto python di questa chat è già scritto, verificato e consegnato.]" when the
  nearest routed earlier message started a project. Measured: correction 8/8 to the project;
  two questions and "convert the csv to Excel" keep their path. Naming `start_project` in the
  note was faster on corrections (11 s) but made Light deliberate past the cap on "how do I
  launch it" (28–31 s, truncated); the neutral wording does not. Still open: the chat fallback
  itself timed out (77 s) because Light's load had evicted Heavy (7 GB system memory free).
- **2026-10-25 — The brief works better in English.** Same 4 Italian quick tasks, Heavy, same code per
  pair: English brief passed sensor frames and word frequency, the Italian brief passed neither
  (k-means failed both; the CSV pair mixed two code versions and is excluded). One run per arm: an
  indication, consistent with the Italian brief inventing a rule the English one did not. The brief
  is now written in English; its `summary` and open questions stay in the person's language and are
  what the chat shows ("Ho capito così: …").
- **2026-10-25 — The acceptance step refused correct programs until they ran out of turns.** The
  brief-language bench (4 Italian quick tasks × Italian/English brief, Heavy) failed 8/8 at the
  80-turn limit, 6 of them with code the hidden verifier passed. Every run's finish was refused by
  acceptance-by-execution, never by the program: an example naming a data file ran with the data on
  stdin and no file (k-means, 20 refusals); the usage name "app" or "wordfreq" was taken as the
  command (command_not_allowed, 42 refusals); a folder became the placeholder `<cartella>`; binary
  input became hex text. Now the named file is written under build/ with the data, a lone usage
  name is the built program, an example the host cannot run or that holds a placeholder is
  information only, and the spec leaves out folder and binary examples. The language comparison
  told nothing (both arms hit the same wall); it is rerun on the fixed host.
  The rerun showed two more: Arc's own `points.csv` in the project stood in for the example's data
  (now the example's data always wins), and a literal example cannot judge a random algorithm
  (cluster numbers 1,1,0,0 for 0,0,1,1; the verifier, comparing groupings, passed it). Acceptance
  now refuses at most three finishes per job, like the review, then delivery carries its concern.
  Principle: no single host gate may spend the whole turn budget.
- **2026-10-25 — The router does not need English.** Held-out set h1 translated to English
  (`bench/routing/heldout-h1-en.json`): Light 52/52 in Italian and 52/52 in English, same median time
  (7.2 s). The brief is a different question: on one real request the Italian brief invented a rule
  the English one did not; measure briefs in English on the bench before changing them.
- **2026-10-25 — Lines cannot tell a new layout from lost content; words can.** 0.2.19's check compared
  whole lines: the guest-list correction asked for a new layout, every line changed, Arc called
  finish again ("all removed as asked") and the confirmed names were gone. 0.2.20 compares words
  and values too (`gone`/`new`): on the real outputs every confirmed name was "gone" and every
  person who said no "new". With it the correction kept the names (0.2.20 run, 30 min).
- **2026-10-25 — The brief invented a rule and the review enforced it.** 0.2.20's correction then put
  the people who said no under "Non risposto": the brief (Italian) added "Qualsiasi altro valore è
  considerato 'non risposto'", the reviewer's extraction copied it from the brief, and the review
  rejected Arc's correct `rifiutato` twice until it complied. Replayed on the exact request: brief
  in Italian 2/2 adds the rule, an explicit rule against it makes it worse, the brief in English
  0/1; extraction with the brief 1/1, without 0/1. Requirements now come from the request alone
  (`extract_messages`); the brief stays a reading aid for trace and judge. English briefs are the
  next measurement (one case is not evidence).
- **2026-10-25 — Replays need the exact text the person sent.** macOS turned typed quotes into “ ”;
  a replay with straight quotes did not reproduce the brief's invented rule, the exact text did.
  Rebuild requests from Open WebUI's saved chat (`chat.history`) and match `request_sha256`.
- **2026-10-24 — A repair can break what was right, and the review does not see it.** Guest-list
  correction on 0.2.18 continued the right project (read files, `apply_edit`, 11 turns) and fixed
  the counts, but the rewritten output now called people who said no "non risposto" and dropped
  the confirmed names the correction asked to keep. The review passed it. The host holds the
  previous run's output on the person's file (ARC.md); comparing it with the new run is the
  missing check.
- **2026-10-24 — The native app sends only the current message.** Earlier turns exist only in the
  saved chat. `developer_runtime.active_context` fetched them only after keyword openers (ok,
  correggi, aggiungi…), so a model-routed correction in other words ("I conti tornano, ma…")
  started an empty project; the engine runner never showed it because it passes `messages`.
  Every develop-routed message now reads its saved branch, and the router's project note reads
  the saved history. Test continuation through the app's body shape, not the runner's.
- **2026-10-24 — Quitting the app does not restart the task module.** Routes lived in its memory
  and survived a quit, hiding that a Mac restart would lose them. They are now saved (hashes and
  decisions only) in `Projects/.earendel-routes.json`; verified by stopping the task module:
  the correction continued the same project. `developer_intent` must stay pure (a test pins its
  imports), so the file I/O lives in `chat_agent`.
- **2026-10-24 — A path the program will read is not where the project goes.** Any absolute path
  refused a routed project with the generic help ("Io lo userei su cartelle come questa: /…").
  Placements ("in /Users/…", "nella cartella /tmp/…") are still refused; other host paths are
  replaced by "una cartella della persona" in the job's request.
- **2026-10-24 — The attachment note must not name a tool.** In 0.2.14 the first message of a
  request ("Ti allego la lista degli invitati… mi scrivi un programmino in Node…") fell to chat the
  same way: the note `[Allegati disponibili per run_command: …]` pulled Light into long reasoning
  and 600 tokens without a call (2/2 replays). `[File allegati: …]`: 2/2 correct in 7–8 s. The
  routing bench had 23 attachment cases, none asking for a program on the file; new set
  `bench/routing/attachments-a1.json` (8, written before any run): 7/8 → 8/8, `commands-c1`
  30/30 both ways. Reasoning that still fills the cap is retried once without it (3–4 s;
  fixed 2 of 3 truncated inputs, the third stays chat as before). The chat fallback meanwhile
  let Heavy reason for 2 minutes before timing out (7458 tokens, none of them visible text; corrected 2026-10-25).

- **2026-10-19 — Running a tool on files is not a project.** "Convert this video" sent to
  `start_project` costs 20–40 minutes of build and review for seconds of ffmpeg. The chat agent
  has a fourth tool, `run_command`, in a per-chat sandbox (`chat_commands.py`); `start_project`
  says "write a program and keep it" versus "run a tool once on my files". The agent must be told
  the attachments' sandbox names (`[Allegati disponibili per run_command: in/…]`), computed by the
  same function that copies them, or its commands name files that do not exist.
  The host reading `out/` is not sandboxed: a command can leave symlinks or hard links there, or
  replace `in/`/`out/` with a link, so outputs are opened with `O_NOFOLLOW` through a handle on
  `out/`, must be regular files with one link, and names go through `safe_name` before any
  multipart header (security review 2026-10-19).

- **2026-10-18 — A router in front of the chat still guesses; let the chat model act with
  tools.** Keywords scored 74 % on 105 requests (`bench/routing/`); a Light classifier in front
  was the founder-rejected next step. The chosen model now takes the first action with Ollama
  tool calling (`chat_agent.py`): `start_project`, `create_file` or `reply`. Lessons from the
  measurement: (1) Ollama emits a tool call only when complete, so `num_predict` must leave room
  for the arguments: with 200 tokens, long requests ended `done_reason: length` with no output;
  (2) "call a tool before writing text" made Heavy start projects for "how do I make tea"; with
  text as the default Light answered project edits in chat instead: an explicit `reply` tool made
  the choice symmetric and fixed both directions better than rewording; (3) thinking before the
  first action helps Light (tuning 28 to 32 of 33, about 10 s) but Heavy's reasoning outruns the
  output cap. Tune only on a separate file (`bench/routing/tuning.json`) and measure on a
  held-out set written before the run.
- **2026-10-18 — Regex routing fails on ordinary phrasing; do not patch it phrase by phrase.**
  "…dei defenders che non permettoo la modifica" matched the exclusion `non (\w+ ){0,3}modific…`,
  so a clear development request was treated as "do not modify", went to the file-action path,
  and Heavy generated for 90 s with no visible progress before "no file created". A keyword fix
  for that phrase would just move the failure to the next one. Decision: explicit project mode
  plus model-based routing (ROADMAP M1.0).

- **2026-10-18 — Refuted: the SDK's screen capture does not miss the app's own window.** An
  earlier entry blamed `CGDisplayCreateImage` for U04 reporting 4 colours on a 5-colour screen,
  and M1.6 was opened to move the SDK to ScreenCaptureKit. Measured in the exact U04 setting
  (stripe pattern behind, test app in front, sampling itself with `ScreenSampler`), the SDK's
  in-app capture saw its own window at 8.7 % of the pixels where ScreenCaptureKit measured 8.5 %
  (`output/bench/2026-10-18/m1.6-capture-experiment/`). The U04 failure is the model's, and
  not the initialisation first blamed in audit line 24: instrumented on the real screen, a
  neuron does win the window's 6.9 %, but it is a ring neighbour of dark-blue winners, pulled at
  half rate by every dark-blue pixel (24 % of the screen) while the rate stays ≈ 0.45 for
  minutes (decay 0.99 per sample), so it sits within 24 of dark blue and is merged. A tenth-rate
  neighbour pull, a rate that settles, and a scrambled pixel order make the same app pass
  (ml-kohonen-screen-colors-v2 reference). A simulation on shuffled pixels hid the effect: row
  order matters. The ScreenCaptureKit rewrite
  (hand-built completion blocks, ≈ 200 ms per capture) worked but measured no better, so it
  was reverted; the code is kept in that evidence folder.

- **2026-10-16 — Intent detection by regex misses real phrasing.** "mettere sul desktop" and a
  visible Rust app without "avvia/esegui" were classified as non-graphical, no build, no
  Desktop. Every user phrasing that fails becomes a test in `tests/test_developer_intent.py`.
- **2026-10-16 — Screen capture without crates:** `CGDisplayCreateImage` works on macOS 27
  and includes the calling app's own window (re-measured 2026-10-18); one capture costs
  130–370 ms, so `ScreenSampler` captures on a background thread. Each generated app needs its
  own Screen Recording permission and a relaunch after granting it.
- **2026-10-16 — Generated apps are ad-hoc signed** in `build/Progetto.app`;
  `Workspace.copy_app_to` copies the sealed bundle to the Desktop under a free name.

## Process

- **2026-12-07 — No llama.cpp of our own for Qwen4's per-turn cache rebuild; wait for upstream.** With Qwen4 (a recurrent/hybrid model) llama-server b12977 re-reads the previous turn's generated text on every job turn, about 9 s per turn. It saves context checkpoints only while reading a prompt, and a generated token put back into the text can split into different tokens, so the cache stops matching. Option A (a 49-line patch adding checkpoints every N generated tokens, described in `a5c3c0676`, a commit not on main) was never measured and fixes only the first half: the saving ends at the first re-split, ≈1,500 tokens into the test job's turn 1. Keeping it means building and re-patching llama.cpp at every update. Decision by Giuseppe: option A stays parked, no own llama.cpp build. The hybrid/recurrent checkpoint problem is known upstream: issue ggml-org/llama.cpp#24055 (open since 2026-06) and PR #25592 (open, unmerged on 2026-12-07); a PR for checkpoints during generation was not found (search by «checkpoint» only). When a fix lands upstream, update the official build and measure turn-2 time on Qwen4. A public comment or PR upstream only with Giuseppe's OK.

- **2026-12-06 — An app launched from Claude Code uses Claude Code's microphone access, with no prompt.** macOS (tccd)
  attributes a TCC request to the responsible process: an isolated test copy started from Claude Code's shell is
  allowed the microphone because Claude Code is (`AUTHREQ_ATTRIBUTION responsible=com.anthropic.claude-code`,
  `authValue=2`). «It would ask first» is no safeguard: a test that must not record has to contain no capture code.
  Replacing `navigator.mediaDevices.getUserMedia` on the instance in WKWebView did not take effect, and the real
  capture ran for about 13 s (S7, rc.5 d5; nothing kept, see `docs/0.6.0/parity/walk-rc5-shell-s7.md` Incident).
  An AX press is also no user gesture for an `AudioContext`, while a key posted to the process is.

- **2026-12-06 — A global key reaches only the HID tap; the panel's AX tree comes ~3 s after it opens.** Checking
  Quick Entry on an isolated copy without the screen (S7, rc.5 11.5): a key posted to the copy's pid
  (`CGEvent.postToPid`) never fires a Carbon hot key, because macOS matches hot keys before an app gets the
  event. One ⌃⌥Space posted at `.cghidEventTap` does, and goes nowhere else when the log says the copy
  registered it («control+option+49 registered (status 0)»). Any other key posted there goes to the app in
  front, so post only the hot key there. On the panel's first opening its web page is in the
  accessibility tree after about 3 s; a read at 2.5 s found no button and looked like a bug (d3, d4).
  The panel page on `tauri://localhost` is a secure context with `navigator.mediaDevices` and
  `MediaRecorder` (a scratch build printed them into the button's label), so the microphone can work
  there as in the chat. Evidence: `docs/0.6.0/parity/walk-rc5-shell-s7.md` row 11.5.

- **2026-12-04 — WebKit can hold an SSE event until the next one arrives, on the served page too.** In the
  web chat (`chat-ui/`, session 6a) a Stop from a chat's row left the row spinning. The host had sent
  `conversation.updated` and, 30 ms later, `turn.finished` on the app stream. curl, listening at the same
  time, got both at once. WebKit's `fetch` reader on the page the host serves itself got the second only
  6.5 s later, together with the next event. This happened in 4 of 8 runs; two lone events 25 ms apart did
  not trigger it. Through Vite's dev proxy the same thing had held an answer's edit. A first entry here
  called that dev-only, which was wrong: it also happens on the served page, and the app's web view is
  WebKit. A stream whose last event decides what the page shows needs a regular write after it (an SSE
  comment every few seconds); a live check in WebKit passes only when nothing else follows the event under
  test. Evidence: `scratchpad/webkit/sidebar2.mjs` of session 6a, with curl's arrival times beside the
  page's. Fixed by the host (session 2, contract 1.15.2): both streams write `: keep-alive` about 250 ms
  after each event, then every 2 s. With it the same WebKit check passed in 8 runs of 8, the row's spinner
  gone at the first reading 0.5 s after the stop.
- **2026-12-05 — A public release ZIP must leave the voice weights out, and the public repo moves by one audited commit.** The 0.5.0-rc.1 build with the voice weights inside zipped to 2.92 GB, over GitHub's 2 GiB limit per release asset; built with `EARENDEL_VOICE_WEIGHTS=download` (as rc.7) it is 868.7 MB, and the app downloads the voice (about 2 GB, SHA-256 checked) on first use. Public `formray/earendel` main is not the candidate's history (rc.2–rc.7 were added on top of it), so the release was one commit whose tree is the verified candidate's main tree, child of the public head, pushed as a fast-forward. The candidate policy still requires `claude/refactor-tappa-0-fece5d`, which no longer exists locally: it was recreated only in the scratch source clone (at bbb7b1574, already in main). earendel.io is `site/` on the private `codex/site-*` branches, deployed with the Vercel CLI to project `earendel` (team formray); that deploy needs the founder's permission in this harness.
- **2026-12-05 — Notarize a build before you launch it; the running app writes into its own bundle.** Candidate f36f87c2a was launched from its dist folder for live tests, then notarized: Apple accepted it, but the script's local `codesign --verify --deep --strict` failed, because a chat command at the open level had made a venv with the bundled Python, and ensurepip wrote `__pycache__` into the signed app. Fix: the build now compiles ensurepip and the rest of the stdlib (`scripts/bundle_bytecode.py` skips only tests and site-packages, c9f784142). Order for every candidate: build, notarize, verify, then launch a copy or the notarized bundle.

- **2026-12-05 — For speed, measure the model's own settings before engineering the harness.** Jobs never sent a reasoning level, so Inkling 2 Mini ran at its template default (high). At «low» it passed 5 of 5 quick-bench jobs in 32.8 min against 118.7 at the default (timesheet 4.5 vs 22.1, hexdump 7.1 vs 19.3, rate-limit 4.9 vs 23.2, kmeans 5.7 vs 25.4, page-replacement 10.7 vs 28.7; one run each, S3 `docs/0.5.0/s3-ab`). Three months of speed work (harness, engine path, APFS copies, thinking caps) never tried the level. Before a speed project, list what each request sends to the model (level, thinking on/off, context, sampling) and measure each knob on three real jobs. Jobs now default to «medium» on models with levels (founder decision, `host/crates/core/src/thinking.rs`).

- **2026-12-01 — Run the acceptance pass on the build that ships.** The runner and the hand checks ran on `18812dee`; the shipping `20024a37` changed the first start, and only its first start was tried. There a fix meant to label a stand-in's answer with its own model (`4b253bf2`) still showed «Arc Heavy» on an answer Arc Light wrote, and the slide fix gave five slides. A pass on the previous build says nothing about the code that changed after it. Evidence: `output/prova-dal-vivo-2026-11-30/RISULTATI.md`, rows R188 and Y3, Y8.

- **2026-12-01 — A clean start must clear the preferences daemon too.** On the second first start from an empty Mac the introduction did not show: `onboarding-seen` was written at once and four empty session tabs came back, although the app's folders had been moved away. The record says only that the state survived somewhere outside the moved folders, in web storage or preferences; which of the two was not established, and `cfprefsd` is not named in the record. macOS's `cfprefsd` keeps preferences in memory, so a moved plist comes back until `cfprefsd` is restarted or the domain is removed with `defaults delete`: clear both before the next clean start. Evidence: `output/prova-dal-vivo-2026-11-30/RISULTATI.md`, row Y2.

- **2026-12-01 — Keep third-party licence texts in the repository.** A release build from an empty cache stopped because ONNX Runtime's pinned licence address answered 404. A licence fetched at build time can disappear; the text now lives in `scripts/licenses/`. Evidence: `20024a37`.

- **2026-11-30 — An automatic acceptance runner finds what hand testing misses, if it sends what the page sends.** After two days of hand tests the runner found a contact card file routed as a web page (`07212b15`) and a one-page invoice printed on four pages because the file tool made every `---` a page break (`8f6a15f7`). Its own faults hid results until fixed: the chat accepts only a websocket with the app window's Origin (`45a08092`, `b662283d`), and the runner sends turns without the page's tools, so a CSV made in the chat failed only in the runner. Evidence: `output/prova-dal-vivo-2026-11-30/RISULTATI.md`, sections on `13ab2771` and `9e001bfa`.

- **2026-11-30 — Check a UI cleanup on a running job, not only on a finished answer.** Hiding the host's status line from the quiet chat (`63b2e872`) looked right on finished answers, but a job's first minutes then showed an empty message; the founder saw one at 1 min 16 s. The fix put a live line with a clock in the running answer (`6a228cbb`, `140b3e6b`). Look at frames of a running job before calling a conversation change done.

- **2026-11-29 — Test parallel fixes on their integrated tree.** The workspace branch merged at `687fcd1b` shared base `20636e3f` with its first parent, before the intervening sandbox and job-loop merges. Compare each branch with the current first parent, then exercise shared callers on the assembled sources. For example, the Swift catalog helper subsequently had to move so every check program that loads cloud models could compile (`3bdc9aa3`).

- **2026-11-01 — Compiling a downloaded open-source package needs the founder's own permission in
  this harness.** SwiftTerm (MIT, allowed by the brief at a pinned version) was cloned at v1.9.0 for
  the project panel's terminal, but building it was refused by the session's permission classifier
  ("code from external"): a coordinator's brief does not count as the founder's approval. The
  terminal shipped on a small in-house xterm subset (`TerminalScreen.swift`) behind one view, so
  SwiftTerm can replace it once Giuseppe allows the build. Ask before planning around a download.

- **2026-10-30 — A Rust-only tool change breaks the tool-text differential only after a merge.**
  Integrating 0.3.1, `jobs/texts_diff.py` reported 3 differences (TOOLS, NO_SHELL_TOOLS,
  TOOL_ARGUMENTS): document-reading added `page` to `read_file` and web-verify added `check_web`,
  both in Rust only (the Python host is frozen), and neither branch's check.sh had run the
  differentials. The expected texts now add each Rust-only extension explicitly, byte for byte and
  in Rust's order (dict order is part of the bytes). A feature that changes what the model reads in
  Rust must extend texts_diff in the same commit. Same night: a Swift type-check test with its own
  fixed file list broke when the window gained files; it now reads the list from build-mac-app.sh.
- **2026-10-29 — "Container running" is not "container serving".** Live test of the chat without
  Docker: Docker Desktop restarted `earendel-open-webui` (restart: unless-stopped) while the native
  chat held 127.0.0.1:47322; Docker started it without the published port. `mac-setup.sh`
  `docker_chat_running` looked only at `docker ps`, chose docker mode, restarted the host without the
  native chat, and the next sign-in failed. Check what serves the port (`docker port`), not the
  container state. Regression: `tests/test_host_selection.py` `DockerChatDetection`.

- **2026-10-29 — Setup scripts reached Docker through hidden `docker exec` calls; running them
  against a test chat wrote the real Postgres.** Moving the chat out of Docker, `pin-chat-models.py`
  run against a scratch Open WebUI on a test port still ran four SQL batches through
  `docker exec earendel-postgres psql` (`enable_memory`, `prefer_full_file_context`,
  `retire_saved_model`, and `chat_context.apply_chat_context`): the founder's database got the same
  idempotent values every app start writes. Only with Docker absent did `FileNotFoundError: docker`
  show the fourth one. Rule: a script that talks to "the chat" must take its database from the same
  place as its URL; here `EARENDEL_CHAT_DB` selects SQLite (`tests/test_chat_sqlite.py` patch
  `subprocess.run` to fail). Before pointing a setup script at a test instance, grep it for
  `docker`, `psql` and container names. Still Docker-only: `backup.sh`/`restore.sh`, the window's
  backup menu, the Rust ports in `earendel-setup` and `chat_context.rs` (not on the live path).
- **2026-10-29 — Temporary folder names from the clock collide between parallel tests on macOS.**
  `chat_server` tests named folders `pid-nanos`; macOS's `SystemTime` ticks in microseconds, so two
  tests started together shared one folder and the first to finish deleted it under the other
  (`fs::write` NotFound, or a supervisor waiting 20 s for a start). 2-3 failures in 10 parallel runs,
  0 alone. A per-process counter in the name: 0 in 20 runs. Any test helper naming by time needs it.
- **2026-10-29 — A parent watchdog must treat "already orphaned" as gone.** `open_webui_serve.py`
  stops when `os.getppid()` changes. Its test (a parent that exits at once) failed: the child read
  its parent after the parent had died, got 1 (launchd) and waited for 1 to change, forever. A host
  killed during the child's first second would have left the chat running. Fix: a parent of 1 means
  gone. Evidence: `tests/test_supply_chain.py` `ChatLauncher.test_it_stops_when_the_host_is_gone`.
- **2026-10-29 — Start check.sh in the background with the harness, never with `&` from zsh.** zsh
  lowers background jobs' priority (BG_NICE, +5); with `nice -n 19` on top the niceness is already
  at the ceiling, and `tests/test_curriculum_tasks.py`'s `preexec_fn=os.nice(10)` then fails 32
  tests with "Exception occurred in preexec_fn". The same commit was green when started normally.
  Evidence: web-search session, check runs on `8b380add` (red with `&`, green without).
- **2026-10-29 — A child test's first line shares a line with libtest's own.** A SIGKILL probe that
  re-runs the test binary on one `#[ignore]` test (`--exact … --ignored --nocapture`) reads the
  child's stdout: libtest prints `test name ... ` without a newline before the child's first
  `println`, so a parent waiting for a line that starts with `READY` never sees it and waits for the
  child's whole sleep (60 s, then the kill assertion fails). Match the marker anywhere in the line.
  Evidence: `host/crates/job/src/journal_tests.rs` `kill_after`.

- **2026-10-29 — Bridge tests cannot see a method the native host does not dispatch.** rust/progress-inline
  passed check.sh, its differentials (16,840 cases) and the Rust unit tests, yet on the built
  `earendel-host` every delivered project ended `internal_error:AttributeError`: the delivery called
  `live.note(...)` and `live.answer_blocks()`, which the test bridge's LiveView dispatched and the
  native `runtime_env.call_live` did not. Only a scripted job against the built binary showed it
  (`tests/rust_port/app/checker_check.py`, `example_value_check.py`, `leak_check.py`). Run those on the
  binary after any change to the runtime's delivery or live view, before calling a branch done.

- **2026-10-25 — A thread-local must follow work moved to another thread.** The Rust bridge tags
  each Python callback with the request id held in a thread-local; `with_big_stack` runs the
  ollama transport, developer_context and developer_review on a new 1 GiB-stack thread, where the
  id was unset. Every callback from there went out untagged, Python's reader dropped it, and the
  call hung at 0 % CPU (`sample` of the bridge showed `PyObject::send` waiting; no TCP connection
  to the test's fake Ollama). It went unnoticed because per-module runs of those tests predate the
  concurrent bridge. Found only by the first combined run (`tests/rust_port/run_all.py`); fixed
  in `earendel_core::rpc` (`510aac53`). Run combined suites after changing shared plumbing.
  The same run found two more hangs that only CPython 3.12's collection timing exposes: an object
  dropped while the object table's lock was held (its `Drop` dropped an inner object through
  that table), and proxy `__del__` methods making blocking bridge calls on the event-loop thread
  or at exit (`642c337e`). A finalizer never waits for a lock or a reply; it queues the work.
- **2026-10-27 — Tests wrote fake events into the founder's real diagnostics; a scratch HOME plus a
  writer guard stop it.** The founder's `RuntimeDiagnostics/events.jsonl` held events from Python 3.15.1
  with the repo's VERSION (model `other`, a `duplicate` at 2026-10-26 08:51:48, newest 07:39:18 on
  2026-10-27 from R1's real-HOME check.sh). Cause: tests that drive `task_loop` without injecting a store
  fall back to `runtime_diagnostics.STORE`, i.e. `Path.home()/Library/Application Support/...`.
  A probe in the writer under a scratch HOME named them: `test_file_actions`
  (`test_replay_after_completion_does_not_forward_or_write_again`: `handle_completion` → `Trace(body)` →
  `request` + `duplicate`, the pattern in the real file), `test_text_export` (two native-turn tests,
  `complete_traced`), `test_reasoning.test_cancel_stops_the_wait` and two `test_stability` tests
  (`stop_window` → `record`). Nothing else under Application Support was written by the Python suites.
  Birth time is not evidence: the store rewrites the file atomically (`os.replace`) on a process's first
  emit and on the running app's 60 s prune, so a new inode appears every minute while the app runs, and
  `read()` keeps only the last 24 hours (cap 4 MiB): older history is dropped by design, not by tests.
  Fix: `check.sh` runs with a fresh HOME (links to `~/.cargo`, `~/.rustup`, an empty `~/.ssh`,
  `GIT_CONFIG_GLOBAL`) and `EARENDEL_TEST_ISOLATION=1`; `runtime_diagnostics.Store` refuses the
  account's real support folder (password-database home, any spelling, through links) under that
  variable or in any unittest/pytest process, like the Rust `pycompat::isolation`.
  Regression: `tests/test_runtime_diagnostics.py` `IsolationTests`.

- **2026-10-26 — A test that finds processes by name must use a name only it can produce.** R1's check.sh
  on rc2 failed once in `test_session_escape_does_not_survive_the_run` (a sandbox-escape check): a
  "survivor" was listed 0.5 s after the run. Its `pgrep` marker was `'earendel-escape-' + root.name`, and
  `root.name` is always `project`, so with concurrent check.sh runs of other sessions it found, and killed,
  another run's child before that run's sweep. Measured: three copies in parallel failed 22/30; with a
  uuid marker 0/30. The host's sweep was not at fault: under all-core load it saw and killed its own
  child in 30/30 runs, gone at the first look. With the sweep disabled the test still fails. The Rust
  port names its marker after the random temp folder, so it is not affected.

- **2026-10-25 — `test_shell_leftovers_are_swept` reads every process on the Mac.** It asserts that
  no `sleep 60` appears in the full `ps` listing, so any other session's shell loop waiting with
  `sleep 60` turns `check.sh` red with no code change (here: session C's bench-queue runner). Alone,
  after renaming the runner's waits, it passed 63/63. Wait loops in other sessions must not use
  `sleep 60`. Fixed on main in `a3a9201b`: the test now looks only for its own sleeper.
- **2026-10-25 — A wait loop must not find itself.** `while ps … | grep -q "[b]ench/run"` ran inside a
  shell whose own command line contained "bench/run", so it waited on itself from 04:27 to 08:33 and
  the brief-language bench never started (four GPU hours lost). Wait on a pid, or match the
  interpreter path (`pgrep -f "^/opt/homebrew.*bench/run.py"`), and check the first run started.
- **2026-10-25 — Timing-bound tests fail on a saturated Mac.** At load average 300–500 (other
  projects' simulators and builds, a bench, three `check.sh` runs) `test_developer_api`'s
  `test_startup_and_total_lifetime_are_bounded` ended `api_startup_timeout`: it patches the API
  lifetime to 0.5 s and a sandboxed Node start took longer. Alone it passed 12/12. Same night, at
  load ≈ 70–110, `test_developer_runtime`'s `test_source_finalization_timeout_does_not_extend_job_or_hide_failure`
  (deadline patched to 0.02 s) missed its DELETE once and passed 3/3 alone. Before blaming a change
  for a red `check.sh`, read `uptime` and rerun the failing module alone; such tests need deadlines
  that do not race the work they measure.

- **2026-10-24 — A cleanup brief must name only paths this project created.** The disk-cleanup brief
  listed "scratchpads under /private/tmp/claude-501 older than today" as Earendel's disposables;
  that folder holds every Claude session's scratchpad, of every project. Three scratchpads of another project
  (~5 GB) went to the Trash and were lost when it was emptied. Scope deletions by this project's
  path prefix and have the session ask before touching anything else.

- **2026-10-18 — Measure the host before blaming it, and re-check an audit.** One run's
  mismatch was attributed to the host SDK, written to LEARNINGS, turned into a ROADMAP task, and
  used by a later audit to mark a real model failure as `error`. Ten minutes of direct
  measurement (the same capture, inside an app, against ScreenCaptureKit) refuted it. Before a
  host-defect verdict, reproduce the defect in isolation; corrections go in as a new audit line
  (`supersedes`), never as an edit.
- **2026-10-18 — Tests must never read the founder's real app state.** Once the founder turned
  on the tool-loop menu item, `developer-settings.json` said `tools` and nine
  `test_developer_runtime` tests built a `ToolLoopJob` on a fake workspace: `scripts/check.sh`
  was red on `main` with no code change. The module now patches `developer_settings.path`
  (`c374f9f4`). Any test that reaches `resident_model.support_dir()` must patch it.
- **2026-10-18 — "Verified" skipped the front door.** M0 was declared verified on bench runs that
  call the developer job directly with known cases (U03–U05), which the intent rules had been
  tuned on. The founder's first new request in the real app was misrouted. Verification now
  includes unseen requests through the native chat (AGENTS.md §4).
- **2026-10-16 — Never retry an error you have not read.** Codex's policy of not logging error
  text hid the engine crash for a month; twelve identical retries per job taught nothing.
- **2026-10-16 — Ceremony is not progress.** The previous roadmap spent weeks on qualification
  gates around small features while the core capability (a working coding agent) never ran.
  Order work by measured capability; keep one release checklist.
- **2026-10-18 — Some docs are part of prompts.** `docs/skills/rea-static/SKILL.md` is embedded in
  the REA system prompt and its hash is pinned by tests; editing it for a documentation cleanup
  broke three REA tests. Change skill files only as a measured behaviour change.
- **2026-10-18 — `python3` is not always the same Python.** Depending on how a shell starts,
  `python3` resolves to `/usr/bin/python3` (Xcode, 3.9) instead of Homebrew 3.15; the suite then
  fails with `asyncio has no attribute timeout`. Both this session and the tool-loop session
  lost runs to it. `scripts/check.sh` picks Python ≥ 3.11 explicitly; do the same in any runner.
- **2026-10-16 — Tests:** most suites run from `tests/` (`python3 -m unittest discover -s . -p
  'test_*.py'`); `test_developer_data` and the `.cjs` Node tests run from the repository root.
  `scripts/check.sh` (M0.3) will wrap all of it.

## 2026-10-30 — The acceptance spec invents outputs; compare only what the request states

Live test on final5 (journals b5635843 and 1e849f71, `scadenza.py`): the spec model, which reads
only the request, wrote `2026-12-25` → «Mancano 0 giorni alla data specificata.» although the
request gives no output, and on the correction kept the example with an empty output. The host
compared them literally: 4 and 6 blocks, about 14 minutes, a correct program delivered "con riserve"
with the host's English failure line in the person's chat. Fix (`developer_acceptance::stated_examples`):
an example counts only when every line of its output is written in the request (quotes and spacing
aside); an empty output never counts; the oracle then stays unvalidated, information only. The checker
had three more causes, now fixed (`developer_checker`): request 10 (`contatore_file.py`) named
riepilogo.csv but a `cli` check compared stdout; run from the project folder, where only build/ is
writable, the program exited 1 without writing it; and the contract's «file_utf8.txt,2,2» was its own
wrong arithmetic ("Ciao mondo\nBenvenuto" has 3 words). 25 of 37 minutes went into chasing BOMs and
encodings. Now a program with a named output runs in build/checker-run with its sources and inputs,
the file is what is compared, and `shows` texts the request does not state are dropped (the check is
judged on its sentence). The correction's contract tested «Manca 1 giorno» on 2025-12-26, a past
date: the contract model now gets `<today>`.

## 2026-10-30 — The brief is the model's, not the person's: only its summary may be shown

final7, screenshot 21: on an Italian request the status stack's Requisiti first listed "The script must
accept a folder path…", then switched to Italian. Cause: `workspace::requirements` fell back to the
brief's requirements until the acceptance contract existed, and the brief is written in English by
design (2026-10-25 bench pairs); only its summary and questions are in the person's language. Fix:
`developer_brief::readable_by_person(request)` (the brief's language equals the request's); the stack
shows the brief's requirements and goal only then, so on an Italian request the rows wait for the
contract's Italian `sees` lines. Any new place that shows a brief field to the person must ask the same.

## 2026-10-30 — sandbox-exec cannot limit a program to one remote host

SBPL network rules name only `*` or `localhost` as the remote host (`(remote tcp "localhost:443")`),
so "GitHub's MCP server may reach api.github.com only" cannot be written in the profile. The connector
sandbox (`connectors/sandbox.rs`) therefore allows only `localhost:<proxy>` and the host runs a
CONNECT-only proxy that tunnels to the service's own hosts and refuses private addresses; the server
finds it through `HTTPS_PROXY` (Go's default transport reads it; not yet verified live with
github-mcp-server), and TLS stays end to end. Any other local
server that must reach one service should use the same pair rather than `(remote tcp "*:443")`.


## 2026-10-30 — Confirmation-card escaping: known edge cases left for later

`connectors::visible` shows only printable ASCII, base letters and digits (no combining marks,
assigned only) and printable Latin-1 as written; three review rounds tightened it (4700f104,
81872d21, 03970bc7). Frozen before final9 by the coordinator. Still shown as written, for later:
- confusable letters from other scripts (Cyrillic «а» for Latin «a», Greek «ο»): readable, but a
  name can imitate another; a mixed-script marker on the card would show it;
- fullwidth and mathematical letters and digits (U+FF21, U+1D400…): letters, drawn differently;
- very long single tokens within the 4000-character limit: shown whole, but a person may not read
  them all.

## 2026-10-30 — A wrong program can pass delivery when the checker never runs it

Live builder test b2 (Heavy, three tools): Arc wrote a codice fiscale validator with invented tables
(it refuses RSSMRA85T10A562S, whose control letter is S) and tests built on the same tables, so all
31 tests passed. The independent checker never ran it: the contract, written from the request alone,
named `python3 main.py cf …`, Arc built three separate scripts, every check ended on "can't open file"
and was read as `input_ignored`; the contract's own "valid" code had a wrong letter too (L is right).
After two blocks the finish went through "con riserve" on a reason nobody could connect to the bug,
and Arc's summary said all tests pass. Fixes (ai/checker-honesty): a missing script is
`missing_command` (blocking; Arc reads the command and the files it has); the contract gets the brief's
planned programs; check digits of codice fiscale, IBAN and ISBN-13 in the contract are the host's
(`check_digits.rs`); a builder out of thinking budget is retried once on its sources alone; a delivery
nobody saw run says so first and drops Arc's sentences that call it verified. Lesson: a model cannot
compute check digits, and "tests pass" means nothing when the same model wrote code and tests from the
same wrong belief; only a run against a truth the model did not write counts.

## 2026-10-31 — The router's memory check is Metal's working set, not the room the Mac has left

Light and Heavy with three slots loaded together swapped the 64 GB M2 Max with Docker and Claude open:
39.0 of 39.9 GB swap, ~400 MB/s swap reads, kernel_task 271 %, Heavy at 8-19 tok/s (measured by the
coordinator and owui-native, 22:15-22:26). Cause: Heavy's slots were sized on 55 % of the memory as if it
were alone, and llama-server's router (b11960) admits a model against "53083 MiB free", Metal's
recommended working set, which knows nothing of macOS, Docker's VM or the apps. Its dry measure
(`handle_measure`, a router started with `--models-memory-margin`, no weights loaded, 0.6 s per model)
gives the real needs at 262144 per slot with q8_0 KV: Light 11.09 GB, Medium 26.56, Vision 26.73,
Heavy 25.35 + 3.61 per extra slot (q4_0: + 2.26), embedding 18.35 at ctx 40960 (5.12 at 8192: its
batch equals its context). Fix: one budget for every loaded model, 60 % of the memory and at least 16 GB
left (`catalog::models_budget_gb`); Heavy's slots are what fits after Light (two on 64 GB: 40.05 of
41.2); the facade unloads the idlest idle model before one that does not fit, and reloads the kept
models (Light, Heavy) once nothing runs and they fit again: after Medium they had come back only with
the next question. The q8_0 KV cache was already the default. The embedding model is served at
4096 instead of 40960 (3.77 GB instead of 18.35): Open WebUI's chunks are at most 1000 characters,
261 tokens at most on a real 68 KB Italian report (qwen3-embedding's tokenizer). In this install setup
turns on `BYPASS_EMBEDDING_AND_RETRIEVAL` (documents go whole into the chat), so the model had not been
loaded in the last six engine logs. Still to measure on final11: swap
steady and Heavy >= 40 tok/s with two helpers working.

## 2026-10-31 — A fixed memory reserve cannot know Docker's VM: Heavy's slots follow the memory available at load

On final11 (Light + Heavy with 2 slots, 40 GB) Heavy ran at 56.2 tok/s alone and 38.3 + 30.4 with two
helpers, but swap still grew during the work (32.8 -> 35.1 GB, swap-outs up to 1.5 GB in 5 s). Docker's
VM held ~22 GB in top (8.2 resident + 14 compressed) with Docker set to 8192 MiB, far from the 8 GB the
fixed 16 GB + 40 % reserve assumed. Fix (coordinator's choice): before Heavy loads, the engine reads
what macOS has available now (`vm_stat`: free + inactive + speculative + purgeable), subtracts what kept
models still to load need and a 5 GB margin, and gives Heavy 2 slots or 1, always at 256K; the preset is
rewritten and the router reloads it (`GET /models?reload=1` re-reads `parallel` and re-measures: checked
on a spare router, 26837 MiB at 2 slots, 23526 at 1). A loaded Heavy keeps its slots until it loads again.
With 1 slot the host runs builder parts one at a time and the Agenti panel says "aiutanti in coda:
memoria del Mac occupata" (`memory_limited` in `GET /earendel/slots`). `/api/ps` now shows the measured
size with the slots in use, not the file plus an f16 KV for one slot. Two helpers at once cannot each
reach 40 tok/s on this GPU even on a quiet Mac (68.7 aggregate): the target is the aggregate.

## 2026-10-31 — Document search back on; making room follows the memory available now

Founder's decision: documents attached to a chat are always searched. Setup had turned on
`BYPASS_EMBEDDING_AND_RETRIEVAL` and full context because the embedding model took 18 GB at ctx 40960;
at 4096 it takes 3.77 GB. Setup now turns both off and switches back installs that still have them
(test `document_search_is_always_on_and_the_old_bypass_is_turned_off`). With Light + Heavy at 2 slots
(40.05 GB) the documents model would not fit the fixed 41.2 GB budget, so attaching a file would have
unloaded a chat model; when the memory macOS has available can be read, making room and reloading kept
models now follow it (need + 5 GB margin <= available + what unloading frees), the fixed budget only
when it cannot.

## 2026-11-01 — Parts split as code against tests are not parallel; expected text can be in a written file

final13 live tests: the brief listed two parts, all the code (main.py, lib/stats.py, lib/html_generator.py)
and all the tests; they depend on each other, so Arc rightly built everything alone. The instruction now
says a part is one module with its own tests and the entry point stays with Arc; the host sends a brief
whose parts hold only tests, or a module whose tests sit in another part, back once with the reason
(`parts_problem`), and takes the second answer as it is. The checker reported missing_text for a heading
that was in the HTML the command wrote with `-o`: a file named by `-o`/`--output` now counts like the
contract's output (run in its own folder, read), and other text files the program leaves there are read
too. final13 also started in 302 s: Heavy loaded first, Light then unloaded it for room, and Heavy waited
280 s because vm_stat's free + inactive (10 GB) left out an rsync's file cache that macOS's own
`kern.memorystatus_level` (25 %, 17 GB) counts.

## 2026-11-01 — The model does not choose to delegate; the host starts the helpers

On final15 Arc never called `delegate`, even for a request with four separate programs, although
`<teamwork>` and the parts note were in its prompt. Founder's decision: the orchestrator starts the
sub-agents deterministically. After the brief, pieces that pass `parts_problem` and have a check the host
can run (`part_check`: a test command, the Python tests folder, or a plain command) get one build call
each in a first turn that is the host's, not the model's; the existing path (slot cap, part checks,
merges, retries) does the rest, and Arc integrates from turn 2. The same work found a deadlock: the job
state's lock was held across `board()` when `memory_limited` (temporaries in an `if let` scrutinee live
for the whole block). Also: the engine saved Heavy's slot (2.9 GB, 1.2-1.9 s) after every answer; it now
saves only before another chat takes the slot, before an unload, or after ten idle minutes, in 6 GiB.

## 2026-11-01 — final15 live defects: reading alone over-counts, searches loop, no answer after a failure

- Documents + Light + Heavy at 2 slots stayed loaded (52.7 GB wired, swap 31.6 -> 41.0 GB in 30 s, Heavy
  4.2 tok/s) because macOS's reading alone decided: the 60 % budget is now always a ceiling too.
- Six web searches in a row, then Open WebUI's "Tool-call limit reached" and no answer: the snippets did
  not say which race was the last and the model kept searching. Arc is told to read the best page and
  answer; the engine sends a fifth tool round without tools. Qwen's chat templates raise "System message
  must be at the beginning": a note added mid-conversation must be a user message, or go into the first
  system message.
- "senza scrivere programmi" reached run_command and a failed command left the question unanswered; a
  "latest version" question was answered by the Mac's own program. Both are pre-routed now, and a failed
  command is always followed by the chat model's answer.
- The long-document second question (20.5 s to first word) ran during swap: prompts were evaluated at
  300-520 tok/s against 757 at healthy memory. Not changed; to be measured again at healthy memory.

## 2026-11-01 — final17 live defects: Heavy unloaded for the documents model, a second memory, escaped quotes

- To make room for the documents model (3.8 GB) the engine unloaded Heavy (29 GB), which came back with
  one slot: first words at 62-111 s. Parallel embedding requests for one document each ran make_room
  (nineteen "Heavy unloaded" lines). The documents model now runs on the CPU (0.2-0.4 s per query warm,
  12.9 s for the very first, cold read), outside the GPU budget; make_room is serialized and remembers
  what it just unloaded; a kept model of 20 GB or more never unloads for a smaller one.
- The "2 minutes idle" rule worked: the documents model was simply used every turn, by Open WebUI's
  own memory tools (add_memory embeds what it keeps), which also made the chat say "Ho memorizzato".
  Open WebUI's memories are off now; search_document never used the embedding (it reads the files).
- Open WebUI's page reverses its own escaping (`&#39;`), not Python's `&#x27;`.

## 2026-11-01 — A routine's question rewrote a project; existing tests were never run

- A routine's text ends with "(Routine «…» sul progetto progetto-…)"; naming an existing project forced
  project mode (start_project only), so a chat question became a job that rewrote main.py. The routine
  suffix is now context only.
- That job's delivery said "verificato" while the project's root test_main.py failed on an ImportError:
  python_test only looks in tests/. The project's own Python tests are measured before the job and run
  again at finish (3x their time + 10 s, 20 s to 5 min); the sandbox's run_command runs below the root
  and refuses an absolute path argument, so the runner finds the root by walking up to the first file.
- Four host-started builders failed on "NO TESTS RAN" or `import pytest`; the journal kept no output.
  Builders are told to write unittest tests in the check's folder, failures name the cause, and the
  journal keeps the output tail.

## 2026-11-01 — Swap with two helpers on final20: the load-time decision never looked again

final20, two helpers at work: swap 39.9 GB, Heavy 20-26 tok/s. engine.log for that session holds only the
start and seventeen "answering without tools" lines; llama-server.log shows Heavy loaded at startup with
two slots (27.6 GB measured) beside Light, the documents model on the CPU later. The budget let two slots
through at load (40.05 GB of the 41.2 fixed ceiling, and the reading had room), but nothing logged what it
read when the slots did not change, and nothing looked again after the load: Heavy's cache pages become
resident as the helpers fill their contexts, while Docker's VM and the apps grow. The engine now logs every
Heavy load's reading and watches kern.memorystatus_vm_pressure_level: at 2 (warn) or more for 30 s, an idle
Heavy with two slots is unloaded and comes back with one for the session. The same log showed a defect of
mine: the cap of four tool rounds (9a52938b) counted a developer job's tools, so seventeen job requests went
out without tools; it now counts only the chat's web searches.

## 2026-11-01 — The plan was lost only when exchanges were dropped; where a fixed block sits matters

- Reading `tool_loop.rs`: elision keeps an update_plan call (a list of steps is never shortened), but a
  string `steps` over 160 characters became "[N bytes elided]", and dropping an exchange removed the
  plan entirely. Now the call is never shortened and the drop note carries the latest plan.
- A plan block appended at the end of every view was rejected: Qwen's chat templates keep earlier
  reasoning only after the last user message (a trailing note would drop it and change the cached
  prefix every turn), and a note inside the last tool result would re-evaluate that whole result on
  the next turn. The drop note changes only when the prefix breaks anyway. From the code and the
  templates, not measured on the engine.
- Tests: `job_tests::the_plan_stays_in_the_view_after_elision_and_dropping`,
  `journal_tests::each_changing_call_sends_the_diff_between_its_blobs`.

## 2026-11-01 — MCP for Unity: stdio is not its default, telemetry goes through the server

- MCP for Unity 10.3.0 defaults to HTTP (the editor connects to a server on localhost:8080); with
  stdio the editor listens on 127.0.0.1:6400–6499 and the server finds the port in `~/.unity-mcp`.
  Earendel uses stdio: the person switches it once in Window › MCP for Unity.
- Its telemetry is on by default; the editor hands its events to the server, so a sandboxed server
  without network plus `DISABLE_TELEMETRY` closes both sides. The server still writes a customer id
  and logs under `HOME`: give it its work folder as home, and `UNITY_MCP_STATUS_DIR` for the port files.
- Its annotations are honest and strict: `find_gameobjects` is not read-only (it may trigger a
  refresh) but declared not destructive, idempotent, closed-world. Treating only `readOnlyHint` as a
  read would have put every scene lookup behind a confirmation. Deriving "read" from those other hints
  was rejected in review (a server could declare anything): Earendel keeps a per-app list of reads it
  checked in the pinned source, with the argument that turns one into a write (`read_console` clear).
- In a zsh stand-in server, `status` is a read-only special parameter: a variable named so kills the
  script, which the client sees as "the server stopped".

## 2026-11-01 — Blender's official MCP add-on: online access, port without auth, read tools that write

- Blender Lab's add-on `mcp` 1.0.3 refuses to start its server unless Blender's "Allow Online Access"
  is on (`bpy.app.online_access`), although it only opens a local port. Earendel does not flip that
  setting; the plan tells the person.
- The add-on's socket (127.0.0.1:9876) accepts code from any local program while it is started; its
  `WeakSandboxForLLM` blocks only `sys.exit` and a few operators. The protection is the confirmation of
  each non-read call, plus stopping the add-on when not in use.
- The server marks `render_viewport_to_path` read-only though it writes a file where asked: a
  connector cannot trust a server's `readOnlyHint` blindly; Earendel overrides it per app
  (`desktop::BLENDER_WRITES`).
- `blender --command extension install-file --repo user_default --enable FILE` installs and enables an
  extension and saves the preferences; never add `--factory-startup`, which would save factory
  preferences over the person's.
- `projects.blender.org` source tarballs answer scripts with a browser challenge page (HTML with a
  `.tar.gz` name); release assets download directly. Always hash what was downloaded, never trust the name.

## 2026-11-01 — Open WebUI fixes the tool list for the whole turn

- Open WebUI 0.11.4 asks an MCP server for `tools/list` once per chat request
  (`connect_mcp_server` in `process_chat_payload`, `utils/middleware.py`). A tool that a search
  "loads" in the middle of a turn cannot appear as a native tool in that turn. The deferred
  connector tools therefore pair the search with a generic call (`usa_strumento`).
- Listing every connector tool on every turn was expensive: GitHub's official server alone (46
  tools) costs 14 727 prompt tokens with Qwen's chat template. Names plus a search cost 447
  (docs/measurements/deferred-connector-tools.md).
- github-mcp-server 2.0.3 answers `initialize` and `tools/list` with a dummy token and the
  network denied, so its tool list can be measured offline.


## 2026-11-01 — no_output came from the checker's guessed command, not from the program

- Gym test on final22 (owui-native; project progetto-d52d554bb406, journal
  `20261101T104315776Z-38c8c7d3.jsonl`, contract in `.earendel-jobs/d52d…-evidence.json`). The
  checker refused a correct delivery twice as `no_output`. Arc had delivered `main.py` with the
  subcommands `iscritti|presenze|corsi|incasso`, on top of modules without `if __name__ == "__main__"`.
  The checker's contract is written from the request before any code. It had guessed `python3 iscritti.py`,
  and two checks named another module as their first argument (`presenze.py presenze.json`).
  Every run was `python3 iscritti.py …`, which imports a module, exits 0 and prints nothing.
- How to tell: an exit code of 0 with empty stdout and stderr on every check and every perturbation
  means the command never reached the program. It is not a program that ignores its input. Compare
  the checker rows' `argv` (journal `command` records) with the CLI that Arc's finish summary states.
- Cost: about 13 minutes of repair rounds per refusal. The job then hit its one-hour limit with a
  program correct on all four modules. Without the refusals it would have delivered at minute 44.
- Fix (3c3d83d9): the command keeps only the interpreter. Each check starts with its own script. A
  Python script with no `__main__` runs as `main.py <name>` when main.py has `__main__` and names it.
  Tests: `developer_checker::tests::a_module_without_an_entry_point_runs_through_the_main_that_dispatches_it`
  (the real contract) and `each_check_runs_its_own_script_and_a_script_with_an_entry_point_stays`.
- Same day, same run: the four parts ran in series because Heavy had one slot, while Light's 11 GB
  stayed loaded and served nothing. From final23 the job gets back the time its parts waited
  (d00e4ad4). The engine also keeps Light out while a job runs under memory pressure or with Heavy at
  one slot ("job opened … unloaded for the job" in engine.log). Not yet measured live.

## 2026-11-01 — Documents in the chat: a command's timeout, a slot saved into itself, a title from the fallback

- **The attached document was never indexed** (final22, open-webui.log 12:57:33). The engine sent the
  embeddings to llama-server through `router_post`, whose read timeout is 30 s, meant for short commands
  (load, unload, slots). The embedding model runs on the CPU and loads on request, so a whole document
  took longer. Open WebUI got `llama-server: Resource temporarily unavailable (os error 35)` after exactly
  30 s, twice, and answered without the document. On macOS "os error 35" is EAGAIN: a socket read that
  timed out, not a llama-server failure. Embeddings now have the answer's time limit (37fb4b0d;
  `facade::a_slow_embedding_is_not_cut_at_the_command_time_limit`). The documents model now stays
  loaded 10 minutes instead of 2, so a follow-up question finds it warm. It runs on the CPU, so it takes
  no GPU room. How long the CPU embedding takes is not yet measured live.
- **Every question on a long document saved the slot and restored the file it had just written**
  (engine.log: `save X …; restore X …`, both 65,163 tokens; 2.5–3.3 s per question). A request that
  ended without an answer (`SlotGuard` → `abandon`) dropped what the slot held but kept it marked
  "unsaved" for the same chat. The next request saw a slot holding nothing it knew, saved it as that
  chat and restored it. That slot now counts as holding the chat (37fb4b0d;
  `slots::a_chat_whose_request_ended_without_an_answer_is_not_saved_and_restored_into_itself`). To tell
  this case apart: a `save` and a `restore` of the same file in one line.
- **Pressure right after a load is the load's own.** At start, Heavy loaded with two slots, macOS went
  to "warn" while mapping 29 GB, and the 30 s pressure watch unloaded the model it had just loaded,
  twice. Pressure within 60 s of a load no longer counts (37fb4b0d).
- **Long chat titles came from Open WebUI's fallback, not from the KeyError.** Every new chat also logs
  "Error generating initial chat title", KeyError 'model'. The traceback ends at middleware.py
  `review_memory_after_turn(model=ctx['model'])`, after the title is saved: the initial title's context
  (main.py) has no model. The long title has a different cause. When Open WebUI cannot read a JSON title
  from the model's answer, it uses the whole first message. A build-time patch of the pinned 0.11.4
  (scripts/patch_open_webui.py, exact anchors, a mismatch stops the build) keeps the first line, at
  most 80 characters, and skips the memory review without a model. Earendel keeps Open WebUI's memories
  off. Tests: `tests/test_open_webui_patch.py` reproduces the KeyError on the original code. A first
  reading blamed the `message` loop variable in `background_tasks_handler`. The full traceback showed
  otherwise: read the last frame, not the first plausible line.

## 2026-11-01 — A tiny transition duration turns every later style change into a transition

Reduced motion in the chat was first `*{transition-duration:.01ms!important}`, the common trick. In
AppearanceCheck the next change of the injected sheet (text size 17 → 19 px) still read 17 px: the
default `transition-property` is `all`, so the new duration made the root font size itself
transition, and `getComputedStyle` read the start value. Evidence: the rule was in `cssRules`, other
rules applied, and removing the motion rule fixed it. Transitions are now `0s` (animations keep
`.01ms`, so their end events still fire). Regression: `tests/test_appearance.py`.

## 2026-11-01 — final25 live test: a busy server is not a dead one; a job must not stop other chats

- **"llama-server is gone" was overload.** At 59:25 (engine/llama-server.log) Open WebUI sent dozens
  of embedding requests at once. The router passed them all to the CPU instance within milliseconds,
  and some got "connection refused". The engine read that as a dead server and reloaded it once per
  failing request, three times. The router then force-killed the instance that was working (exit 1).
  How to tell: `proxying request … on port N` dozens of times in the same second, then `unload:
  stopping model instance` repeated. Embeddings now go one at a time. A refused connection gets one
  more try before any reload. A request skips the reload when another request reloaded the model after
  it arrived (5ec6314f, 44719834).
- **One slot "for the session" never came back.** Held pressure set `pressure_capped` for good.
  Opening a job unloaded Light, but `job_open` skipped Heavy while it was capped, so the three helpers
  ran one at a time. The cap now lapses after 10 minutes of normal pressure, and a job that keeps
  Light out lifts it (f28ace20).
- **A job refused every other chat.** Once routed, any non-job request was answered with 409 "Il
  progetto sta lavorando" while any job ran or held the admission lock (completion.rs). Now only the
  job's own chat is refused. A chat for Heavy beside a job goes to Light and says so (4ef14977).
- **Routing waited 96 s for a model the engine had unloaded.** A chat for Heavy is routed by Light, and
  Light is kept out during jobs (2a0d3b28). With a job running and the routing model not loaded, the
  words route the request (cfa084ea). Lesson: unloading a model to free memory moves the cost to
  whoever needs it next. Check every caller of the model before unloading it.
- **The filter overrode the host's route.** The host puts its decision in the body, keyed by the
  text's sha256. For a `chat` route the Open WebUI filter still applied its own continuation rule
  (`_FOLLOW` matches "Esegui…"), inherited the earlier project and refused the message with
  DEVELOPER_HOST_REQUIRED (f99aa153). In a project chat, a request to run mv or rm was routed to
  `chat` by the model. A chat cannot run commands, so the approval card could not appear.
- **The document's first answer came before its index.** The chat started at 20:10:22, but the
  embeddings of 180 pieces finished at 20:13:27, on the CPU. Open WebUI sent the whole document (16.6
  thousand tokens) beside an embedding that took all eight performance cores (c0696742: four threads
  now). The CPU embedding throughput is the real limit: about 17 thousand tokens in about 3 minutes.
- **Checker:** a module without `__main__`, dispatched by main.py's option (`--prenotazioni`), and a
  crash read as "input_ignored" (9a6dce0f). The contract checked one module of three, so the wrong
  breakfast count (nights instead of mornings) was never run.
- **Counting saves:** the 790 "save" lines are the whole engine.log since the morning, several
  sessions; final25's own session had 18. Count per session (from `serving Ollama's API` to `no longer
  running`) before drawing conclusions.
- **Commands in a project's chat now reach a job** (7d591774). After the model's choice, a `chat`
  route becomes `develop` when the chat's branch has a project and the message explicitly asks to run
  a command or change files. That means an execution verb with a shell program or the terminal, or a
  verb that renames, deletes or moves with a file or folder. A question never counts. Routing sets
  (bench/routing, 376 cases), measured without inference: the rule fires on 0 of 175 chat, 0 of 28
  command, 0 of 46 file and 3 of 127 develop cases. The guard test
  `the_rule_never_fires_on_a_routing_case_that_is_not_a_project` keeps it that way. The card names
  its chat (d4d76571), and the app shows it there (ai/final26-settings).
- **A check for every part of the plan** (7a8044ba). The contract is written before any code. When the
  brief plans several programs and the contract runs only some of them, the host names the missing ones
  and asks once more. It keeps the second contract only if that one runs more of the programs.
- **The documents model on the GPU when it fits** (40c0686e). Before each load the engine checks
  whether its 3.8 GB fit beside the loaded models without unloading any (budget and macOS's reading).
  If so it goes on the GPU, otherwise on the CPU with four threads. Not yet measured live: the
  indexing time on the GPU and how often it fits beside Heavy and Light.


## 2026-11-01 — Command approval: safe by list, never by exclusion

The command classifier (`earendel-sandbox/src/command_risk.rs`) went through six security reviews in
a row, and each one found a dangerous form the list of «risky» ones did not know: substitutions
inside quotes, `>&file`, options before the script, `/dev/stdin`, `sort -o`, `find -fprint`, `sed w`,
`tar` in create mode. Chasing cases never ends. Now the rule is fail-closed: only an explicit list of
programs and forms is safe (reading, `find` without actions, `python3 file.py`, `-m pytest/unittest`,
relative `node file.js`, `echo`/`printf` without redirection); every redirection to a file, every
option or program off the list is risky. This holds for every security validator: list what is
allowed, not what is forbidden. Evidence: the tests
`each_listed_program_has_a_safe_form_and_a_risky_variant` and `programs_off_the_list_are_asked`.


## 2026-11-01 — The app cannot tell which chat a finished job belongs to

Attività di Arc's «Apri la chat» opened the project's newest session, not the job's (final26, 45).
The journal's `job_start` has `request_sha256` but no `chat_id`; `/earendel/agents` names the chat
only while the job's turn is live; the receipts that do map request → chat live in
`.earendel-jobs/`, which the app must not read (tests/test_workspace_extras.py, since 18d316e5: the
host owns them). So the host must say it: `chat_id` in `job_start`. The app already reads it
(`TerminalJob.chatID`, falling back to the project's newest session for older journals).
- **The whole document every time came from our own filter** (79753532). `mark_full_file_context`
  in scripts/context_budget.py marked every attached file `context: full`. So retrieval, turned on in
  setup on 2026-10-31, was never used for chat attachments. Every question carried the whole document
  (68 KB, 16.6 thousand tokens), with or without the index. The reason, from its docstring: Open
  WebUI's retrieval first asks the chat model for search queries, one more generation. Now setup turns
  query generation off. A small file (up to 24,000 characters) goes whole. A large one is searched
  once Open WebUI's record says `completed`. While it is `pending`/`processing`, the answer comes from
  its first 16,000 characters and says so. Lesson: before tuning the engine for a slow document
  answer, count the tokens the chat actually sends and trace where they come from.


## 2026-11-01 — OpenAI's Sign in with ChatGPT: the protocol is public, the DevKit's code is not usable

The SIWC developer docs (`developers.openai.com/siwc/llms-full.txt`) give every step needed for
plan usage in a local open-source app: endpoints, parameters, scopes, token lifetimes, error codes.
The DevKit that the cookbook builds on is under a noncommercial licence (not AGPL-compatible, and it
excludes products made for a business), so Earendel implements the protocol from the docs and uses
none of its code or assets. Two things the docs do not settle: the namespace format for function
tools on this route (tools are not sent), and how an app keeps other local programs from using the
plan (the engine's port is open on loopback). `openai.com/policies/…` refuses scripted fetches;
read it in a browser. Evidence: docs/chatgpt-sign-in.md, tests `chatgpt_*` in
host/crates/engine/tests/cloud.rs.

- **A question about the whole document needs the whole document.** With three retrieved pieces, a
  summary, a count, a total per year or a comparison comes out wrong and sure of itself. Such a
  question (generic words: riassumi, quanti/quante, totale, somme, tutti/ogni, confronta, summary,
  how many…) gets the whole document when it fits half of the model's prompt (about three bytes a
  token). Otherwise the answer opens with «Ho letto solo le parti pertinenti del documento.». The
  notes the filter adds are fixed words: a file's name is the uploader's text and never reaches the
  system message (security review of 79753532).


## 2026-11-01 — A level that changes its file must drop its saved chat slots

When «Usa per» gives a level another GGUF while the engine runs, the level keeps its name and
router id. The slot cache keys its files by router id (`<id>-<key>.bin`), so a chat's KV cache
saved from the old model would be restored into the new one. The swap (facade.rs `swap_level`)
therefore unloads the model without saving its slots and deletes that id's slot files, and clears
the GGUF metadata cache. Evidence: `a_level_takes_a_gguf_only_from_earendels_settings_and_only_when_it_fits`.

## 2026-11-02 — A web answer's minute is model time, not network

Timeline of final26's two web answers (docs/measurements/2026-11-final26-web-timing.md, from the
filter's events and llama-server's log, clocks aligned on the router's proxy lines): about 92 % is
model time. The final reasoning before the first word took 45-55 s; the tools (Open WebUI runs
search_web and fetch_url one after the other) took 1-2.4 s per round. One fetched page of 8000
characters added ≈2560 tokens and 10 s of prompt. Two hidden costs: `answer_now` removes the tools,
which are part of the prompt's start, so the forced last answer reprocesses the whole prompt and
saves the slot (≈7 s); and the filter's diagnostics log a tool as completed only when the next
stream starts, so «tool done → first word» in events.jsonl includes the next prompt's processing.
Under swap a 31-token prompt took 8.5 s on Heavy. Pages are now held to 2 × 4000 characters per
answer (chat_server.rs `CHAT_PAGE_CHARS`, `CHAT_PAGES_PER_ANSWER`).

## 2026-11-02 — "Open WebUI's memories are off" was only half true: two switches, the later one won

final26: «D'ora in poi tieni a mente che come editor uso Zed» went to Open WebUI's `memory` table
(add_memory, "Ho preso nota"); the Memoria page showed nothing, yet a new chat remembered Zed. Setup
turned `ENABLE_MEMORIES` off through the admin API (`memories.enable` row) and then, a few steps
later in the same run, `enable_memory()` wrote `memories.enable = true` and every user's
`settings.memory = true` by SQL; Arc's models also had `builtinTools.memory = true`. Open WebUI 0.11.4
gives add_memory when `memories.enable`, the model's builtin category and the user's `memory`
feature are all on (utils/tools.py). The host's prefix parser also missed the request: the opening
came after a lead-in ("D'ora in poi"). Fix: one memory, Earendel's. Setup now writes all three off,
the parser skips common lead-ins, the session MCP server gives every Arc model `ricorda` (a
proposal in the asker's Memoria), and Open WebUI's old rows become proposals once (ids kept in the
profile, rows left in place). Lesson: when two steps set the same switch, test the end state of the
whole run, not each step. Evidence: `the_native_chat_is_configured_in_its_sqlite_file`,
`the_mcp_endpoint_proposes_a_memory_for_the_asker`, `open_webui_memories_become_proposals_once`.
## 2026-11-02 — macOS's memory level counts the models' own files as free

`kern.memorystatus_level` counts file-backed pages as available, and llama.cpp maps the GGUF
files: when macOS pages a loaded model out, its weights show up as "free" while the model will take
them back at its next request (final26: «Libera adesso 48,8 GB» beside «In uso dai modelli 36,4 GB»
on a 68.7 GB Mac). With swap almost full the level also overstates what can be freed (8.2 GB said,
vm_stat 3.9, swap 35 993 of 36 864 MiB). One rule now (engine `memory.rs`): with swap ≥ 90 % only
vm_stat's pages count; what is free beside the loaded models never exceeds the Mac less them
(`free_beside_models`); `room_for` decides "enough to start", used by Verifica as well, which had
its own gate (pressure level 1 and vm_stat ≥ 2 GiB) and refused while the page said 44 GB.
Evidence: engine tests `available_memory_is_vm_stat_pages_alone_when_swap_is_almost_full`,
`free_memory_beside_the_loaded_models_never_exceeds_the_mac`, verify
`verification_admits_on_the_engines_criterion_and_says_why_not`.
## 2026-11-02 — An explicit web search was an "extraction": no thinking, no search, an invented source

Live final27: «Guarda in rete … dimmelo in una riga con la fonte» was answered by Heavy in 0.4 s,
28 tokens, no `search_web` call, citing a site it never opened (events.jsonl request
`c00516c5…`; llama-server.log task 375: 41 new prompt tokens, 28 generated). Cause: the chat filter
decides `think` from `reasoning.choose`. The message has no «?» and no explain/compare verb, so it
fell to EXTRACTION (`think: false`); «cerca sul web» went to TOOL, also `think: false` (a rule from
2026-09-24, before native tools). The automatic level («minimo» from «in una riga») never mattered:
`cap_chat_thinking` caps thinking, it never turns it on. Without thinking Qwen answers at once from
memory; on final26 the same kind of request searched because a «?» made it ANALYSIS. Fix: a generic
web-request rule (a verb of looking, then in rete / sul web / online / su internet) makes the turn
ANALYSIS in both `reasoning.py` and core `reasoning.rs`, and `adaptive_thinking_level` never puts a
web request below «basso» (128 tokens plus «Ora rispondo.» end thinking before a tool round of
131-280 tokens). Chosen over a forced `tool_choice`: the engine's translation passes only `tools`,
Open WebUI's Ollama path has no `tool_choice`, and a forced call needs per-round state; thinking-on
is the path final26 measured searching. Lesson: a level that only caps cannot fix a turn whose
switch is off upstream: read where `think` is set before tuning the cap. Evidence: test_reasoning
`test_an_explicit_web_search_thinks`, core `an_explicit_web_search_thinks`,
`the_adaptive_thinking_level_follows_the_question`.
## 2026-11-02 — The first question after startup paid for the classifier's prompt

Live final27: the first question of a session had its first word at 10.3 s; 3.3 s of it was Light
reading the classifier's prompt (system message and tools, 1,171 tokens) from nothing
(llama-server.log, Light task 4: slot chosen by LRU with the 25 tokens of startup's readiness
question, `prompt processing n_tokens 1171, 3.32 s`). The next classifier call (task 49) found the
prefix in the slot and read 41 tokens: llama.cpp reuses the shared start of Light's hybrid model
across different questions, so one earlier request with the same system message and tools is
enough. Fix: at its start the host sends that prompt once to Light, with a placeholder message and
one token to generate, on a thread of its own while the chat server starts
(`chat_agent::prime_router`). It never touches Heavy, and the engine's slot cache does not save
it (below 4,096 tokens) nor restore anything over it. Evidence:
`the_router_primer_sends_the_classifier_prompt_to_light_and_generates_one_token`; still to verify
live: the host log line «classifier prompt on qwen3.5:9b: primed» and the first question's Light
task reading tens of tokens, not 1,171.

## 2026-11-02 — After a developer job Light's slot is empty again

Live final27c (14:05): the engine unloaded Light for a job («job opened: qwen3.5-9b unloaded for
the job», engine.log); the next chat question routed in 7.5 s and had its first word at 15 s
(normal: 1.2–1.5 s and 7–10 s). The startup primer cannot help: Light comes back with an empty
slot. In that run Light did not fit beside Heavy either (engine.log: «qwen3.6-35b-coding unloaded
to make room for qwen3.5-9b (11.1 GB; 8.4 GB available)»), so the question also paid Heavy's
unload and Light's load. Fix: when the host's last engine job closes, a thread waits (up to 30
min, every 5 s, `/api/ps`) for the engine to load Light again by itself and then sends the
classifier's prompt (`chat_agent::reprime_after_job`). It never loads Light itself, so an idle
Heavy is not unloaded for it, and it stops when a job opens. Under memory pressure, where Light
does not fit beside Heavy, nothing changes: the route still pays the swap. Evidence:
`after_a_job_light_is_primed_once_it_is_back_in_memory` and its two siblings; still to verify live.

## 2026-11-02 — A job's keep_alive 30m ended Heavy's keep forever

Live final27d (15:59, a new chat right after a developer job): route 6.7 s, first word 14.1 s
(normal 1.7 and 7.2 s). engine.log: «job closed: qwen3.5-9b may load again», then «qwen3.6-35b-coding
unloaded to make room for qwen3.5-9b (11.1 GB; 11.5 GB available, 25.4 GB loaded)» and «qwen3.5-9b
unloaded to make room for qwen3.6-35b-coding (25.4 GB; 23.5 GB available, 11.1 GB loaded)»; the
same pair after the final27c job. Cause: every turn of a developer job asks the engine for
`keep_alive` "30m" (`earendel_job::ollama::KEEP_ALIVE`), and the facade let the last request's keep
win, so Heavy lost its keep forever; `make_room`'s rule that a big kept model never goes for a
smaller one no longer protected it, and the classifier call on Light unloaded it. cb13b50e could not
help: it waited for the engine to load Light back, which needs 11.1 + 5 GB margin free beside Heavy;
macOS had that only at 16:02:26, three minutes later (its primer then fired on the chat's own load
of Light, 51.9 s after the job). Side effect of the same cause, from the code, not seen live: once
Heavy was no longer kept, the reaper unloaded it 30 minutes after the job (or 5 after the next chat,
the default keep) and `rewarm` never loaded it back. Fix: while a job is open a timed keep never
shortens a model kept forever (facade `InFlight::drop`; outside a job «5m» still applies, the
window-closed soften); and when the last job closes the host primes Light at once when no loaded
chat model has a timed keep (`chat_agent::router_may_prime` on `/api/ps`), so Light loads beside the
kept Heavy, else it still waits for the engine. Cost: under pressure Light then loads with less than
the 5 GB margin free (11.5 GB available for 11.1), as the first chat already did. Evidence:
`a_job_s_timed_keep_does_not_end_heavy_s_keep_forever` (fails without the fix with expires_at 30
min ahead), `light_is_primed_at_once_when_loading_it_unloads_no_chat_model`; still to verify live.
Also measured: the developer request's 13.1 s route is the designed confirmation, not a fault: the
quick classifier call (no thinking) said `develop` in 2.5 s (84 tokens), and every non-chat route is
asked again with thinking (`quick_choice_stands`): 470 tokens at 45 tokens/s, 10.5 s.

## 2026-11-02 — A routine's end floor must be taken before its chat exists

Live final27, routine «Controllo notturno dei test»: the chat turn ended at 11:28:27
(`events.jsonl`, `terminal succeeded`), the run at 11:30:09 by the 90 s quiet rule. The turn was
recorded with the routine's own chat (the host had just called `/api/tasks/chat/e427306b…/stop`
with the turn's `chat_id`, and `remember` follows that stop in `apply_decision`). What missed it was
the floor: the app reports the chat (`/earendel/routines/started`) only when the run page's address
becomes `/c/<id>`, and Open WebUI 0.11 creates a new chat inside `/api/chat/completions` (no
`chats/new` in its log), so the id exists only after the host's routing (19 s here). With the record
present and the chat matching, the only way the quiet rule could end the run is a floor that already
counted the turn: `started` came after 11:28:27 (why the address changed that late is not measured). Rule: a run's floor is read at `claim`,
before the chat exists; any end of that chat after it is the run's. Evidence:
`a_chat_turn_that_ends_before_the_app_reports_its_chat_still_ends_the_run`.

Same run: the request «run the project's tests» went to the chat, which cannot run anything and
asked for the test framework, because since final17 a routine's text never selects project mode.
Now a routine's request that asks to run something of the project (`asks_to_run_in_project`: a run
verb with tests, build, a script, a command, a file or the project) selects its project; a question
or a request that runs nothing stays in the chat. Not yet known: whether the developer job, given a
run-only request on an existing project, leaves the sources untouched (it is not `source_readonly`);
check live before trusting it with a nightly routine.

## 2026-11-02 — Open WebUI's `chat.messages` stops at the first message; the conversation is in `history`

A-058 (final27, live): the sidebar's search found no Arc answer and no second question, only titles
and first messages. `webui.db`, read-only: in «Tieni a mente…» `json_array_length(chat.messages)`
is 1 while `history.messages` has 4 (two questions, two answers); «Guarda in rete…» 1 against 2.
`session_search::chat_parts` read `chat.messages` whenever it was not empty and fell back to the
history only when it was, so every chat was indexed as its first message. `updated_at` did change
on each answer, so the incremental refresh did reread the chat; it just read the wrong field.
Rule: read a chat from `history`, the visible branch from `currentId` up the `parentId`s (a
regenerated answer left behind is not visible text), by time when there is no `currentId`;
`chat.messages` only when there is no history. The index schema went to 2, so indexes built before
are rebuilt once at the next open. Evidence: `a_chat_is_found_by_arc_s_answer_and_by_a_later_question`.

## 2026-11-02 — A class substring selector also matches Tailwind's child variants: the «+» menu hid itself

Final27c, live: the composer's «+» highlighted on click but its menu never showed; «Integrazioni»,
same `Dropdown.svelte`, opened. loader.js found the menu's items with `[class*="h-[1.6875rem]"]`,
but Open WebUI 0.11.4's `DropdownMenu.svelte` gives the menu's own box `[&>button]:h-[1.6875rem]`,
so the box matched too; it contains «Allega file», a label to hide, and got `display:none`. The
Node test passed because its fake DOM had items only. Rule: a `[class*=…]` match on a Tailwind
class can hit containers (`[&>x]:…` variants); act only on an element with no match inside it, and
build fake DOMs from the real component's markup, wrapper included. Evidence: `tests/test_input_menu.cjs`.

## 2026-11-02 — Digits in a letter class hid an ASCII-only word split

Final27d, live: «le dieci parole più frequenti» ended `succeeded`, `response_verified: true`, with
`re.findall(r"[a-zA-Z0-9]+", text.lower())` in `main.py`; on a known text «perché perché» became
«perch 2» and «È è» vanished. The finish stage `ascii_words` did not fire: `ascii_word_class`
accepted only apostrophes and dashes beside `a-z`/`A-Z`, so the `0-9` left in the class made it
look like a code pattern. Rule: digits and `_` are not letters; a class whose only letters are
ASCII splits words the ASCII way whatever digits it adds. Exempt only a whole-string check
(`fullmatch`, a class right after `^`). `\w` with `re.ASCII` and `in string.ascii_letters` are the
same split. Evidence: `digits_or_the_underscore_do_not_make_a_class_read_accents`.

## 2026-11-02 — A cloud chat waited for the local classifier, and a released claim ended its trace

Live final27d, five turns with Claude Haiku 5.5 (`events.jsonl` 1793632130-280, `cloud-egress.jsonl`):
the cloud answered in 1.0-5.5 s, but every turn was first routed by Light (`route` by `model`:
3.5, 1.1, 1.5, 1.3 and 16.8 s). The cloud choice is applied after routing (`cloud_choice` in
`complete_traced`), so the router never knew. The 16.8 s turn: its quick answer was not «chat», so
`quick_choice_stands` asked again with thinking. The same turn wrote `terminal partial` at 16.9 s,
before `forward`: «Ok, …» after a plain answer matches `project_continuation`, the developer runtime
claimed the turn with the request's trace, found no project and released it as ordinary chat, and
the release (`finish_lifecycle` → `trace_finish`) ended the trace with no outcome; the turn's real
end (24.8 s) was then never written. Fix: the task loop flags a cloud turn (`CLOUD_KEY`, from the
model name or the chat's saved choice); with no sign of other work (`shows_other_work`, the rule
route's own checks) it is chat without the classifier, otherwise one quick call, never thinking.
A claim given back to the chat drops the trace before its release. Also seen, not changed: each
cloud call sent ≈8,000 input tokens (20 KB) for a short question, ≈300 more per turn of history.
The cloud records in Open WebUI have no `builtinTools` and Open WebUI 0.11 turns every category on
when it is missing (`utils/tools.py`, `is_builtin_tool_enabled` default True): knowledge, chats,
tasks, ask_user and others beside Arc's own web, files and time. The split per tool was not
measured. Evidence: `a_cloud_turn_without_signs_of_work_is_chat_without_the_classifier`,
`a_cloud_turn_with_signs_of_work_asks_the_classifier_once_without_thinking`,
`the_router_learns_that_a_turn_goes_to_a_cloud_model`,
`a_followup_given_back_to_the_chat_leaves_the_request_trace_open`; still to verify live.

## 2026-11-02 — Job context: real jobs use a fifth of the window; ds4's model-written compaction is not needed yet

- Measured from 397 job histories with per-turn `context_bytes` and 4,792 turns with `prompt_eval_count`
  (`output/`, `.earendel-jobs/`): the largest prompt any job sent was 56,632 tokens, 22 % of 262,144;
  the largest view 147,447 bytes, at the old 144 KiB budget. Since 2026-10-29 the view budget is
  576 KiB and no job has passed 147 KB. Prompt density: 2.41 (min) to 3.27 (median) bytes per token.
- So ds4-agent's soft compaction (85 % of context, a summary turn and a verbatim tail) and its
  50,000-token system reminder would not have fired in any job; our sticky elision already keeps the
  prefix stable. Not adopted; revisit when a job's prompt passes 150K tokens.
- Two gaps were real: no cap on a tool message as a whole (only per tool; the largest seen was a
  34 KB `read_file`), and `project_context_too_large` once the 6 newest exchanges alone exceeded the
  budget (one job ended so on 2026-10-16, at the old 64 KiB view). Now: 128 KiB cap with head and
  tail; a hard pass elides and drops the newer exchanges, the newest kept whole, before failing.
- Risk: a full 576 KiB view at 2.41 bytes/token is ≈ 245K tokens, ≈ 261K with the 16,384-token output.
- Evidence: docs/design/job-context.md; tests `job_tests::a_tool_result_over_128_kib_keeps_head_and_tail`,
  `job_tests::the_newer_exchanges_give_way_before_the_context_is_too_large`.

## 2026-11-02 — A saved slot of a hybrid model is reusable only at llama-server's checkpoints

Read in llama.cpp b11960 (tools/server/server-context.cpp, the bundled release): `POST /slots/N?action=save`
writes the sequence state at the slot's last token and then appends the slot's context checkpoints;
`restore` loads both. For Qwen3.5/3.6 (recurrent layers) a new prompt sharing only part of the
restored tokens cannot roll the state back token by token: the server takes the last checkpoint at or
below the common prefix, else reads the whole prompt again ("forcing full prompt re-processing").
Checkpoints are made at the start of a user message (always the first one and the last one, others
at least `checkpoint_min_step` apart) and 4 + ubatch and 4 tokens before the prompt's end, at most
`n_ctx_checkpoints`, oldest dropped first. Consequences for the slot cache (ds4 ideas, commits
42f88a6a..f0195ac7): a file is worth restoring for another request only if it shares at least the
messages before the first question (system, tools), so the lookup counts shared messages, not bytes;
an anchor needs no special prefill stop as ds4 does, because the first user message's checkpoint is
already in any saved file. A very long chat may have lost its first checkpoint (oldest dropped):
then the restore costs time and llama-server reads everything again; the miss line shows it.
`timings.cache_n` (or `usage.prompt_tokens_details.cached_tokens`) is the reused count after any
checkpoint rollback, which is what the miss line reports. Not yet measured live: route time with
Light cold after an anchor exists, a long attachment asked again after a timeout.

## 2026-11-02 — A saved slot loads only with the slot count it was saved with; anchors filled the budget

Live final27p (engine.log, llama-server.log): every restore of a Heavy anchor failed with HTTP 400
«Unable to restore slot: No available space in KV cache or invalid slot save file», on each request.
The real message is in llama-server.log: `llama_state_seq_load_file: … n_stream mismatch`. The
server runs with `kv_unified = false`, one KV stream per slot, and the memory plan loads Heavy with 1
or 2 slots, so a file saved under one count never loads under the other (its size or token count do
not matter). The marks file now records `slots`; other counts are skipped (kept for a load that
matches), and a file the server refuses is removed. Second defect, same build: a 28,920-token chat
on an attached document saved at 21:54 was gone at 22:16, and its follow-up read 29,035 tokens again
(45.5 s). Not deleted by the restart: the 6 GiB budget dropped every chat before any anchor, and
twenty Heavy anchors (one per distinct system and tools, 270-620 MB each, since a hybrid state
carries its recurrent cells and checkpoints) held 5.6 GB, so each later save pruned the oldest
chats. Anchors now keep at most half of the budget and count half their age. Tests:
`a_file_is_restored_only_with_the_slot_count_it_was_saved_with_and_dropped_when_it_fails`,
`many_old_anchors_do_not_push_out_a_recent_chat`.

## 2026-11-02 — "Sum with search_document" sent the model to a tool that could not sum

Live final27f, Arc Heavy, `utenze-2023-2025.csv` (72 rows, `data;voce;importo`), «Quanto ho speso
in totale per ogni anno?» (request bce3b8ae…, chat b278e7ba…): the whole file was in the context
(`context: full`; its indexing had failed because the engine refused the embedding model, «0.0 GB
do not fit… 4.8 GB left»). The system rule says to sum an attached document's data with
`search_document`, but that tool only found lines. The model searched «importo» with «2023»,
«2024», «2025»: «importo» is the column name, in no row, so all three found 0 lines. It then wrote
1.569,00 / 1.598,99 / 1.674,61 € «calcolato dai dati del file»; the truth is 2064,54 / 1946,69 /
2113,34. The diagnostics' `response_verified: true` only means the turn ended normally (the export
says so: «non verifica semantica»), never that the numbers were checked. Fix: on a table the tool
sums every numeric column exactly over all rows found (`earendel_tabular.totals`), a column name
takes every row, and an empty result says no total was computed. The 12.3 s route was the routing
rule, from the code (not measured per call): with an attachment the classifier's quick «chat» never
stands and is asked again with thinking (≈2 + 10 s, measured on 2026-11-02 for another request).
Lesson: an instruction that names a tool for a job must be checked against what the tool returns
for that job. Evidence: `test_a_column_name_takes_every_row_and_the_tool_sums_it`,
`test_sums_cover_every_row_found_and_only_numeric_columns`,
`test_nothing_found_says_that_no_total_was_computed` (fail on the old tool); still to verify live.

## 2026-11-02 — An exact tool is not enough when the model may not call it

Live final27g, 17:53, same CSV and question as final27f («Quanto ho speso in totale per ogni
anno?»), after `search_document` learned to sum (434b4ce2): Heavy was waiting for memory, Light
answered. It never called the tool; it wrote the additions out («35,38 + 92,15 + …») and got
1.603,68 / 1.782,68 / 1.762,00 € (the 2025 sum had 18 of 24 terms; truth 2064,54 / 1946,69 /
2113,34). The turn still ended `response_verified: true`, which then meant only «succeeded». Fix:
the chat filter (`context_budget.choose_file_context` → `earendel_tabular.figures`) reads each
attached table's own file and puts its exact figures in the system message (totals over all rows,
by year of a date column, by columns with 2-12 values, by year and such a column), so no model has
to choose a tool or add numbers; table labels pass only as short plain words. The trace now marks
a response verified only after an `artifact … verified` event. Lesson: when correctness depends on
a model choosing a tool, a model that does not choose it (Light here) brings the defect back;
compute what can be computed before the model answers. Not done: checking the reply's numbers
against the figures. Evidence: `test_the_yearly_totals_of_an_attached_table_are_computed_by_the_host`,
`test_a_cell_or_column_that_is_not_a_plain_label_never_reaches_the_system_message`,
`only_a_checked_result_makes_a_response_verified` (fail before the fix); still to verify live.

## 2026-11-02 — Where 32 s went on a correct table answer

Live final27j, 18:57, Heavy, the CSV of the two entries above (request 872be247…): correct totals,
first text at 31.95 s. From events.jsonl, the saved message and engine.log (no new inference):
route 10.5 s (an attachment always gets the classifier's thinking confirmation; on final27j Heavy
also routes, Light yields its room); round 1 from 10.6 s: 3,300 of 4,716 prompt tokens read again
(engine «cache miss … 1416 reused»), first thought at 15.9 s, three `search_document` calls at
19.9 s although the figures were in the system message, because the system rule said «per
sommare… chiama search_document» (its reasoning quotes it); round 2: about 2,750 more prompt tokens
from the tool results, then 245 output tokens in all, first text at 31.95 s. Fix: an aggregate
question on attached tables only is chat by rule (`asks_table_figures`); the system rule and the
figures note say to answer from Earendel's figures without the tool; a small table goes as its own
CSV text (Open WebUI's "column: value" rows are about three times longer). bench/routing k06 and
k12 (a count and a sum over a CSV) now also accept the chat: both paths give an exact answer since
the figures exist; r11 already did. Expected: no route wait, one round of about 2,000 prompt tokens
(≈3 s) plus a short answer; not measured yet. Evidence:
`an_aggregate_question_on_attached_tables_is_chat_without_the_classifier`,
`test_the_figures_answer_without_a_tool_round_and_the_table_goes_as_its_own_text`.

## 2026-11-02 — The table rule missed the app's request shape

Live final27k, 19:12, Heavy, same CSV and question: right totals, first text 17.6 s, but the route
still took 10.2 s by `model`. The app's request names the file three times: `files`,
`user_message.files` and the message's own `files`. `carries_media` treats any non-empty `files`
list on a message as media, so the turn looked like one with an image and the table rule
(b75f8ca9) never applied; its test had put the file only at the top level. Fix: for a question on
tables only, just real images count (`carries_images`); the test now uses the live shape, with the
preview and text the task loop adds. The rest, from the saved usage and engine.log: 4,183 prompt
tokens all read again (4.5 s; slot 0 held the router's 1,159-token anchor, and this build's
changed system text had no chat anchor yet, likely a first turn after the build, not proven),
then about 2 s of reasoning before the first word; reasoning is now off for answers from the
figures when the level is «auto». Lesson: write a routing test from the request as the app sends
it (saved in Open WebUI), not from a hand-made body. Evidence:
`the_live_request_shape_of_a_total_over_an_attached_csv_is_settled_by_the_rules`,
`an_answer_from_the_table_figures_does_not_think_unless_the_person_chose_it`.


## 2026-11-02 — "Attached" but never uploaded: read the saved chat before the filter

- Live final27m: Arc answered «allega il file» about a 121 KB text. open-webui.log had no
  `POST /api/v1/files` for the whole process lifetime (21:04–21:06). In webui.db, the chat's first user
  message (21:04:40) was the file's path as plain text, and neither message carried `files`. The upload
  never left the page, so the filter and router never saw a file. The likely cause is that the path typed
  for the file panel went into the chat input instead (not reproduced). Evidence order for "the model did
  not see my file": the upload line in open-webui.log, then `files` on the message in webui.db, then
  the prompt size in engine.log.
- The same check found a real gap: a pointed question on an indexed text above 24 KB got only
  retrieved pieces, and with no notice. Now a text up to 160 KB goes whole (about a minute of cold
  prefill on Heavy at about 925 tokens/s); past that it is searched, and the answer says so. A turn with a file
  gets a fixed note never to ask for it again (tests/test_document_context.py).

## 2026-11-02 — Cloud chats had no web search: «Collega» rewrote the cloud records without Arc's tools

Read-only look at the live `webui.db`: Arc's `qwen3.5:9b` has `toolIds` (`write_file`, sessions),
`defaultFeatureIds: ["web_search"]` and `builtinTools` with only web, files and time on; every
`cloud/*` record had only `capabilities`, tags and description. The host's `selector_record` writes
them after each cloud settings change and overwrote the fuller record the start-up pinning makes.
In Open WebUI 0.11.4 `search_web`/`fetch_url` are offered only when the request's
`features.web_search` is on (`utils/tools.py:677-685`), which `defaultFeatureIds` sets by default,
and a missing `builtinTools` turns every category on (`:536-540`). So cloud chats searched nothing
unless the person switched it on, and sent memory, notes, channels and other tools each turn. The
engine's tool conversion was right all along (fixtures). Lesson: when one thing is written in two
places (setup at start, host after a change), a parity test across both writers; and read the
real stored record before guessing at the composer. Evidence: `a_cloud_record_has_arcs_tools_and_composer`,
`cloud_records_after_collega_match_the_ones_written_at_start`; live check in
docs/design/cloud-tools.md §6.

## 2026-11-02 — The ChatGPT plan's tool format: settled from Codex CLI's source, not from the docs alone

OpenAI's SIWC preview limits say only «Group function/custom tools in namespaces or supply them
through `additional_tools` input items»; the tool-search guide shows each shape separately. Codex CLI
(openai/codex `ba0dfd38`, Apache-2.0) settles how they combine on this route: for models with
`use_responses_lite` it sends no top-level `tools`, and puts one `additional_tools` item
(`role: developer`) first in `input`, holding a namespace `functions` with an empty description
(`codex-rs/core/src/client.rs:1053-1068`, `tools/src/tool_spec.rs:95-140`); calls come back whole in
`response.output_item.done` as `function_call` items with `namespace` and `call_id`. Earendel copies
that behind `chatgpt_tools` (off). Not settled: whether the plan's models accept it today (Codex
reads the lite flag from OpenAI's model metadata per model). Lesson: when a protocol's docs are
terse, the vendor's own open-source client is the reference; a sparse, depth-1 clone of the
relevant folders takes seconds. Evidence: `chatgpt_tools_behind_the_flag_go_as_a_functions_namespace_and_calls_round_trip`.

## 2026-11-02 — A project request in a cloud chat: refused or silently local; a job's budget needs a hold, not a check

Two paths existed and neither said what happened. A chat set to a cloud model in the selector sends
`model: cloud/…`; the developer runtime admits only Arc's models (`owned.rs` `CHAT_MODELS`) and
answered 403 «Utente o modello locale non disponibile.». A chat set with the status-bar chip keeps
Arc's model in the body (the choice is applied after dispatch), so its job ran locally without a
word. Now the host marks the chat's cloud model (`cloud_projects::JOB_KEY`), the runtime admits the
request as Arc's, and the job's model is decided once the project folder is known (consent, then
the engine's hold). A plain «is there budget left?» check before a job is not enough: the job makes
dozens of calls and a chat on another model can spend the rest meanwhile, so the engine holds the
estimate per model name and the job's own calls draw from it. Evidence:
`a_cloud_chats_project_job_runs_locally_without_consent_and_says_why`,
`a_jobs_hold_is_kept_from_other_models_and_spent_by_its_own_calls`,
`a_cloud_job_holds_its_estimate_and_its_calls_draw_from_it`; not run live.

## 2026-11-02 — xAI calls cost $0 in the budget: a missing usage must never count as zero

Live final27o: every grok-4.7 call in `cloud-egress.jsonl` had bytes each way, outcome ok, and
0 input tokens, 0 output tokens, $0 — Grok's spending escaped the daily budget and the test budget.
The gate reads usage from every Chat Completions chunk, and a stream shaped as docs.x.ai's streaming
guide shows it (cumulative `usage` in each chunk) is counted exactly (test), so the live stream
carried no usage at all; xAI's docs do not list `stream_options.include_usage`, so it is not sent
(an undocumented field could be refused). The cause on xAI's side stays **non verificato** without a
live capture. Rule now: an answered call with no usage counts bytes/3 tokens each way at the
provider's highest known price, marked `usage_estimated`. Lesson: a cost path must fail high, never
to zero. Evidence: `xai_usage_from_its_documented_stream_is_counted_exactly`,
`a_call_without_reported_usage_counts_a_prudent_estimate_never_zero`.

## 2026-11-02 — Document questions route by rule; the 383 tok/s prefill was the whole process, not the file

- Live final27o: every turn with an attached document waited 11–12.6 s for the classifier's
  thinking confirmation, the same cost the table rule removed for totals. The rule now covers a
  question about attached documents (`asks_about_documents`, chat_agent.rs). It gives way to any
  verb of making, changing or running, any program word, any save or export word, code files and
  images. The follow-up counts files of earlier messages too, since Open WebUI may not repeat them in
  `files`. Tests: rule_tests.rs, with both kinds of request in the app's shape.
- The 28,840-token prefill at 383 tok/s (llama-server.log, task 1991) ran in 512-token batches. It
  started at 663 tok/s for the first 2,048 tokens and fell steadily as the context grew. In the same
  process, short prompts of about 1,200 tokens also ran at only 470–700 tok/s, against 1,057
  standalone (Earendel closed). So the whole process was slow, not the long file. The likely causes
  are memory pressure or heat (15.9 GB free, a memory-pressure unload earlier in engine.log), plus
  attention cost growing with length. Not proven: measure the same file in ABBA order with the app
  idle.
- Same run: the embedding model was refused («0.0 GB do not fit», 503), so Open WebUI marked the
  upload failed. The filter then sends a failed file whole, which is why the answer still worked.

## 2026-11-02 — A request to only run the tests became a 10-minute editing job

- Live final27 (13:53): the routine «Esegui i test del progetto e dimmi in una riga se passano» routed
  develop in 12.3 s and the tests really ran; then `finish` ran its change checks on the project as it
  was. `ascii_words` found `[a-z]+` in the existing main.py and answered "use [^\W\d_]+, add a test,
  then finish", so the model edited main.py and run_tests.py. Nothing in the contract said that the
  request asked for no change; `source_readonly` covers only "verify and keep every source byte for byte".
- Fix: the contract carries `run_only` (developer_intent::run_only_requested, on the person's last
  message only): run or check verbs with something a project runs, and no verb that changes, creates
  or fixes. The tool loop then refuses file tools and `delegate`, skips the brief, the acceptance
  contract and the builders, and `finish` delivers the report without change checks or review, with
  the headline "Solo esecuzione…" (or that a command changed files).
- Still open: `finish`'s ASCII-words and foreign-script checks read every source file, also the ones
  the job never touched; a normal change request can be sent to edit files it did not ask about.
- Tests: `developer_intent::tests::a_request_only_to_run_or_check_is_run_only`,
  `job_tests::a_run_only_job_changes_no_file_and_delivers_its_report`.

## 2026-11-02 — Tool parity: Arc's job already had most of a coding agent; the gaps were search, long files, images, background runs

- Compared with Claude Code's tools reference and Codex CLI's source (commit `db227aed`):
  docs/design/tool-parity.md. The job's one tool table (`tools_tools.json` plus appended tools) goes
  unchanged to local and cloud models (the engine converts it per provider), so a tool added there
  reaches every model at once; the chat's tools are Open WebUI's and do not read Mac folders by design.
- Missing and now built (fakes only, no live run): `search_files` (Grep+Glob; explore subagents had
  no way to search at all), `read_file` with `from_line`/`lines` (over 32 KiB the middle of a file was
  unreadable), `view_image` (the checker's vision path reused, so the image stays on the Mac).
- Tool arguments must be strings (`tool_arguments`, `arguments_must_be_strings`): a boolean option
  such as `ignore_case` would be refused for models that send JSON booleans; use `(?i)` in the pattern.
- A range read must cap one long line too (minified code): the first version pushed a whole line
  over the limit (security review, fixed with `read_lines` and its test).
- Background commands are not a tool change: a run holds the workspace mutex until the process ends
  (`job_runner.rs:417-423`), so it would block every other tool. It needs a sandbox spawn outside
  the lock with a shared capture (docs/design/tool-parity.md G4).
- Evidence: tests `search_files_finds_lines_in_sources_and_names_by_glob`,
  `read_file_by_lines_reaches_the_middle_of_a_long_file`,
  `view_image_asks_the_local_vision_model_about_an_image_under_build`, `search_files::tests`.

## 2026-11-02 — Background commands without loosening the sandbox: a twin on the shared run state

- The sandbox already allowed one run at a time through `Shared.running` (`begin`), an `Arc` shared
  across threads; only the job's `Mutex<Workspace>` made a long run block reads. A run-only twin
  (`Workspace::command_runner`) with the same root, tools and `shared`, but no history, verified
  artifacts or data store, runs on its own thread: files stay readable and writable, a second run still
  gets `workspace_busy`, and nothing in the policy changed. Output in parts came from one more sink in
  the I/O pump (`exec::Live`, a 64 KiB tail with a byte count).
- Stopping must wait for the run to end: `finish` runs the final checks at once, and a run killed but
  not yet reaped would still hold `running` (`stop_background` waits up to 10 s).
- Real-sandbox evidence: `background_runs.rs` (earendel-sandbox) and
  `a_background_shell_line_leaves_the_workspace_free_and_stops_on_request` (earendel-job).

## 2026-11-02 — A job question reuses the approval card; notebooks are edited by cell, never as JSON

- `ask_person` needed no new UI: the app's one confirmation card (`Confirmation`) takes a third kind,
  with «Decidi tu» first so the default (Invio) and an unanswered card both leave the choice to Arc.
  Offered only when the host installed the gate, so bench jobs keep their tool table.
- A test that installs a global gate (`OnceLock`) would change every other test's tool list:
  `ask_person_with(gate, …)` takes the gate as an argument instead.
- `notebook_edit` writes nbformat's own layout (1-space indent, keys in nbformat's order, final
  newline) through the guarded writer, drops a replaced code cell's outputs (they no longer match its
  source) and gives cell ids only from nbformat 4.5. It counts as a file change everywhere the three
  file tools are named (journal effect, builder parts, live summary, previous sources).


## 2026-11-02 — The first question on a long attachment can be read before it is asked

- Read in code: between the upload and the question nothing reaches the chat model. `POST
  /api/v1/files/` goes through the host's proxy (handle.rs generic forward); Open WebUI extracts the
  text and indexes it (status pending → processing → completed, or failed when the embedding model
  is refused, as in final27o); the frontend polls it. The person then types for 10–30 s. Only the
  question's request carries the file: the context filter marks a text ≤160 KB `full`, Open WebUI
  puts it in the system message (`RAG_SYSTEM_CONTEXT`), and llama-server reads it all then
  (final27o/p: 28,840 tokens, 75 s of 88 s to the first word).
- The prompt's start (Arc's system line with the date, notes, Open WebUI's RAG template, the source
  tags, the tools) is built by Open WebUI and the filter, so the host does not rebuild it: it sends
  Open WebUI the question-to-be with an invisible mark (`prewarm::MARK`) and the person's last chat
  settings, and the facade recognises the mark. Exact by construction as long as the question uses
  the same model, tools and features; otherwise the question reads as before (never a wrong answer,
  only no gain). Test: `the_prewarm_reads_exactly_the_start_the_question_will_send` compares the
  rendered prompts byte for byte up to the first user message.
- For Qwen's hybrid layers the reuse needs a checkpoint at or below the shared prefix: llama-server
  makes one at the first user message's start, exactly where the prewarm and the question part. A
  prewarm cut before its end leaves no checkpoint inside the system message, so it saves nothing.
- Not yet verified live: that llama-server b11960 accepts `n_predict: 0` on `/v1/chat/completions`
  with `stream` and `return_progress` (llama.cpp's README documents `n_predict` 0 as "the prompt is
  evaluated into the cache"), the progress frames' shape (`prompt_progress` with `total`, `cache`,
  `processed`), and that Open WebUI builds the same file source for the mark request as for the
  frontend's. The engine log lines `prewarm …` and `cache … reused …` settle all three.

## 2026-11-03 — «si calcola la media» in a code question is not a calculation

- Live final27s, 00:23: in a project chat, «Nel progetto trova in quali file e in quali righe si
  calcola la media dei voti, e mostrami quelle righe senza cambiare nulla» had keyword route chat.
  The classifier also said chat, after 8.69 s. The reasoning step's `calc_intent` then matched «calcola»
  and the turn ended in UNVERIFIED at 28.8 s (events.jsonl, request f8fa9be7). Three fixes:
  `names_code` keeps calc_intent off code questions (reasoning.rs and scripts/reasoning.py);
  `di::inspection_requested` makes find/show requests about code run_only, with «senza
  cambiare nulla» and «non modificare» left out of the change check; and `project_read` routes
  such a request in a chat with a project to that project by rule. A general question in a
  project chat still goes to the classifier.

## 2026-11-03 — A job ended in 1.9 s because the engine was reloading Heavy for it

- Live final27t: a read-only question in a project chat routed develop in 0.08 s and the job ended
  `local_model_failed` 0.17 s after measuring the existing tests. engine.log: on "job opened" the engine
  unloaded Light, then unloaded Heavy to reload it with one slot, and refused six requests with
  "Arc Heavy aspetta che il Mac liberi memoria (servono 34,0 GB, macOS ne ha liberi 7,6)"; Heavy loaded
  by itself a little later. Not specific to the read-only path: any job opening then would fail.
- Why the job gave up: the client turned every non-200 answer into a bare `local_model_failed` and
  dropped the engine's words; the one retry waited only for `/api/version`, which already answered.
- Fix: a refused request keeps `upstream_status` and `upstream_error`; a 503 is waited out (asked
  again every 10 s, at most 10 minutes, within the job's time) and is not counted as a retry.
- Also: a read-only job's request is the person's last message only, and it answers in the chat (headline
  and report, lines kept) with no archive; when it fails it says why, never "archivio incompleto".
- Tests: `ollama::tests::a_refused_request_keeps_the_status_and_the_engines_words`,
  `job_tests::a_model_waiting_for_memory_is_waited_for`, `developer_intent::tests::a_request_only_to_run_or_check_is_run_only`,
  `developer_runtime::tests::a_run_only_job_answers_without_an_archive`.

## 2026-11-03 — A job's MCP write reuses the chat's confirmation, but never its «write without asking»

- The host already had everything a job write needs: a pending card per exact call (connector,
  tool, arguments hash), the app's card in the asking chat, and one-call grants. What a waiting job
  lacked was the answer: `answer_pending` removed the card, so a no and an expiry looked the same as
  "not yet". Answers are now kept for the grant's lifetime (`State.answered`).
- A job's write ignores the chat's «scrivi senza chiedere» (`Origin::JobWrite`): a job runs many
  turns unattended, so every write it makes is shown to the person.
- Evidence: `a_job_writes_only_after_the_persons_yes_for_that_call` (host, fake MCP service),
  `connector_write_waits_for_the_persons_yes_and_reports_a_no` (job).

## 2026-11-03 — The prewarm's settings were only in memory, so the first upload after a start had none

- Live final27v: task-loop.log «prewarm skipped: no local chat settings of this login yet» twice;
  the question then read 28,834 tokens (49 s, 586 tok/s). The "settings" are not Open WebUI's
  per-account settings: they are the model, tools, features and own system messages of the last
  chat request the host proxied for that login, kept in memory (prewarm.rs `remember`). A fresh host
  (every app start, every build) had none until the person sent a message. Now they are also on
  disk, and a login with none gets the defaults (last chat model, no own system message). Defaults
  that differ from what the question sends cost nothing but the gain. Test:
  `test_an_upload_before_any_chat_request_is_read_ahead_with_the_defaults` (red before the fix).

## 2026-11-03 — A fix elsewhere turned a failure the document path relied on into a slow success

- Live final27y 04:27: the 118.5 KB text that answered right on final27o got «La richiesta non è
  riuscita» and «Tool-call limit reached (6 iterations)». Open WebUI's log showed «generating
  embeddings» at 04:27:15 and no «added … to collection» before the question at 04:28:50; on final27o
  the same step failed in 0.05 s with a 503 (the embedding model did not fit), so the file was
  `failed` and the context filter sent it whole. The memory merges made the embedding model fit, and
  indexing that text took 47 s to 14 minutes (02:38:56 → 02:52:44). While `processing`, the filter
  sent the first 16,000 characters and offered `search_document` over an empty index.
- Open WebUI stores `data.content` before it embeds (`routers/retrieval.py`, `process_file`), and its
  full-context path reads the stored content without looking at the status. So the status only
  matters for a text too long to go whole. The prewarm waited for `completed` for the same reason
  and never started before the question.
- Lesson: when a path works because something upstream fails fast, write that down where the
  decision is made; a fix to the upstream failure will change it silently. Test the attachment path
  with the file still `processing`, not only `completed` or `failed`.
- Also: the route rule wanted a question word first; «in che anno…?» opens with a preposition.
  Tests: `tests/test_document_context.py`, `prewarm::tests::only_a_stored_text…`,
  `rule_tests::a_question_about_an_attached_document_is_chat_without_the_classifier`.

## 2026-11-03 — The prewarm never helped: it yielded to indexing, and its settings key changed every start

- Live final27z 04:48: «prewarm of 30a5f5e6…: starts», then nothing for 75 s. Open WebUI's log showed
  the host's second file poll at 04:48:17 (text stored) and the prewarm's POST answered only at
  04:49:33.5, after the question; engine.log: «prewarm …: cancelled while waiting for the engine»,
  «a request of another start stopped the prewarm».
- Wait: `engine_busy` counted every model's inflight requests, and the documents model
  (models.ini: n-gpu-layers 0, 4 threads) spends 15-20 minutes on a 118 KB text. It shares no GPU
  with the chat models, so it no longer counts.
- Another start: prewarm-settings.json held four keys for one person. Open WebUI's token is a JWT
  with `id`, `jti` and `iat` (`utils/auth.py create_token`), so a hash of the headers changed every
  start and the upload fell back to the defaults, without tools. The key is now the user id as Open
  WebUI gives it (the upload's own `user_id`, `GET /api/v1/auths/` on a chat request), never the id
  claimed inside the token: its signature is not checked here, so a forged token could otherwise
  write into another user's entry (security review of ee542cdd).
- Lesson: a «waits for X» log line with nothing after it needs the other side's log read at once;
  here Open WebUI's request times and the engine's two lines named both causes.

## 2026-11-03 — The prewarm read the document, and the question shared none of it: off by default

- Live final28a 05:15 (attached 05:15:52, asked after 75 s): the host found the stored text at its
  first poll, the engine's prewarm began at once and read 28,236 tokens in 70.4 s (≈405 tok/s, the
  documents model indexing on the CPU beside it); the question came 3 s after it ended and logged
  «0 of 28825 prompt tokens reused … the slot held 28236 tokens, 1 messages, 0 shared». Mark 0 is the
  model and the tools, so the question's tools were not the prewarm's. Not two reads in parallel:
  two reads in a row, the second whole. First text 74.67 s, against 48 s with no prewarm (final27z).
- The prewarm request goes from the host straight to Open WebUI's `/api/chat/completions` without a
  chat; the question comes from the chat window through the host. Open WebUI adds tools by the
  request's context (the chat, the features, the tool servers), so a byte-identical start is not
  ensured by «the same pipeline». The unit test that compares the two prompts built both requests
  by hand: it proved the engine side, not that Open WebUI sends the same tools.
- Decision: off by default (`prewarm_documents` in arc-settings.json) so it never makes the first
  answer slower. Before turning it on again: capture the two requests' tools from the engine log
  (both are now logged) and make the prewarm's request carry the question's tools, or have the
  engine read the start with the question's own tools.

## 2026-11-03 — A large table went whole as «column: value» text: 177,615 tokens and no answer

- Live final28f 13:35: a 174 KB CSV (874 rows, 18 quoted columns, BOM, one unnamed column) and a
  question asking for totals. The message's status history (webui.db) shows the engine reading
  «0 … 12.800 di 177.615 token» about 500 tokens per second while the documents model embedded the
  rows on the CPU at ~245 %. «No engine line for qwen3.6» did not mean no request: the engine logs a
  request's cache line only at its end.
- Cause: `context_budget.choose_file_context` sent a table as its own text only up to
  SMALL_FILE_CHARS (24,000). Past that it fell to the document rules, which read Open WebUI's stored
  copy (one «column: value» block per row, 361,605 characters, about twice the file) and, for a
  question about the whole document, sent it whole because `fits_whole` counts three bytes a token.
  On this text it was about two: 177,615 tokens, not ~120,000.
- Rule: a table never goes as Open WebUI's copy. Its own text whole when small, else a sample with
  the exact figures and a filtering tool (`search_document` `where`) for totals over conditions. The
  model never reads all the rows to add them up. Read the stored message's statusHistory before
  concluding a request never reached the model.


## 2026-11-03 — Big tables: a query engine, not retrieval and not a sample

- A table is answered by code over the file in Claude Code, Codex and Anthropic's xlsx skill; a
  top-k of row chunks cannot give a total, a count or a ranking. Earendel now prepares a table once
  with DuckDB (docs/design/big-tables.md) and the model gets a card plus one SQL tool. Measured
  (release, M2 Max, generated 2,000,000 rows, 369 MB, 18 columns): card 16.2 s once (inference 8.9 s, typed copy 6.1 s), queries ~25 ms,
  peak RSS 2.1 GB with `memory_limit` 4 GB.
- DuckDB's `read_csv(skip = N)` counts blank lines, while the csv crate puts a record that follows
  blank lines at the first of them and its line number skips them: count newlines before the
  header's byte offset after stepping over blank lines (`tables::text_source`).
- DuckDB without ICU reads `current_date` in UTC: the engine replaces `oggi()`, `today()` and
  `current_date` with the Mac's local date before running a query.
- `duckdb` (crate) always pulls arrow (≈ 70 crates) and its `libduckdb-sys` build script carries an
  HTTP client used only when `bundled` is off; the bundled C++ build takes ≈ 5.5 min in debug and
  ≈ 6.5 min in release at `CARGO_BUILD_JOBS=4`, once per profile.
- A workbook's declared zip sizes are not a limit: inflate each entry yourself under a byte budget
  into a stored copy, and stream `.xlsx` cells (`worksheet_cells_reader`) instead of a dense range
  (security review 2026-11-03).

## 2026-11-03 — query_table found no table: Open WebUI's tools read only items of type "file"

- Live final28h: the card reached Heavy and it called query_table six times; each answered «no table
  attached». `context_budget` had replaced the table's file item with a text item (card or sample),
  and Open WebUI's `_get_accessible_chat_files` (tools/builtin.py) skips anything not of type
  "file". The real-csv sample path had broken `search_document` the same way. Rule: an item the
  filter rewrites keeps the file id (`earendel_file_id`) and the tools turn it back into a file item.
- The follow-up went to run_command because a «[prova]» lead-in failed the rule's question form; on
  attached tables any request without work words is now the chat, and a classifier's run_command on
  tables only becomes the chat. `approx_count_distinct` is HyperLogLog: a card's counts must be exact.
- Read the saved message's `output` (function_call / function_call_output) before guessing: the
  tool calls and their answers are all there.
- (2026-11-03, later) quick-xml's `trim_text(true)` also drops the spaces around an entity: «Bottega
  &amp; Figli» became «Bottega&Figli». Trim a value whole at its end tag instead. In the routing
  rules, words that name an attachment («file Excel», «foglio», «questo export») read as requests
  for a file; on attached tables only verbs that save, download or export count.


## 2026-11-03 — Media on a Mac need no ffmpeg; whisper's server gives times only when asked

- AVFoundation's `AVAssetReader` with LPCM output settings (16 kHz, mono, 16-bit) decodes mp3, m4a,
  wav, ADTS aac, flac, aiff, caf and the sound of mp4/mov in ~0.2 s for a short file, no codec of our
  own (`host/crates/media/tests/media.rs`). `AVAssetImageGenerator` gives frames; Vision's
  `VNRecognizeTextRequest` (accurate, it-IT + en-US) read the generated Italian text exactly.
- The first Vision OCR in a session took 25.7 s once (model load), later calls 0.3 s a page: a test or
  a first chat upload pays it.
- `AVAssetWriter` stalls if one input is fed to the end before the other: interleave video and audio
  samples by readiness (the fixture maker hung until it did).
- whisper.cpp's server runs with `-nt`; a request's `no_timestamps=false` with
  `response_format=verbose_json` turns segment times back on, and `language` in that reply is the
  detected one. Not yet checked live: that with `--vad` the times are mapped back to the original
  audio (they are clamped to each piece here).
- Routing: making attached recordings «documents» in `chat_agent::DOCUMENT_SUFFIXES` broke
  `a_request_the_rules_cannot_settle_still_reaches_the_classifier` (a question about `gita.mov`) and
  the bench routing guard; left unchanged, the classifier still decides for media questions.


## 2026-11-03 — Integration worktree drifted off its branch (coordinator)

From 08:58 the integration worktree's HEAD was detached (reflog entry with no action), so every
merge landed on a detached HEAD and `ai/final27` stayed at 9339dc53 for seven hours; from 13:58 a
session started "in its own worktree" checked out and committed its branches inside the integration
worktree. Builds were right (they use the files), the branch ref was not. Rule: the merge helper
refuses unless `git branch --show-current` is the integration branch, and a session brief names
the worktree it must not touch. Evidence: `git reflog --date=iso` of `031-integration-73fe8f`.

## 2026-11-03 — A guard refusal is not a failed preparation: read the answer's own record first

- Live final28i: «no card for this file» was a misreading (the card's `file` holds Open WebUI's
  storage name, `<id>_<name>`); the card was there and right. The real cause was the model: on
  follow-ups Heavy (one call, 124 tokens, 1–4 s) wrote figures without calling query_table, and the
  guard refused them. A system note alone did not make it call the tool; a short reminder at the end
  of the person's message does the job the note could not (to verify live). Neither the engine nor
  Open WebUI can force a tool call (`tool_choice` is not passed).
- The guard used to replace the whole `output` of the answer, erasing the tool calls that prove
  what happened: it now keeps them.

## 2026-11-03 — Every saved answer lost its newlines (since at least 2026-11-02)

- `task_loop/recall.rs` `apply_decision` re-publishes an accepted answer through `declare_message`
  with the decided text, which equals `view::visible` prose: whitespace collapsed to compare texts.
  The saved `content` became one line while `output` kept the newlines; a reopened chat renders
  `content`, so a markdown table showed as one line of pipes. Compare collapsed, publish as written
  (`published_text`). Checked in webui.db: chats from 2026-11-02 21:05 on show `content` with 0
  newlines and `output` with several.

## 2026-11-03 — Mail, archives and data files: what the fixtures taught

- `textutil -noload -nostore -convert txt -stdout` reads .doc, .rtf, .odt and .webarchive written by
  textutil itself in 0.1–0.3 s; sniff the format from the bytes (`{\rtf`, OLE `D0CF11E0`, `bplist00`,
  the ODF mimetype) and give textutil a file with that extension.
- An HTML-to-text pass that ends lines at both opening and closing block tags leaves a blank line
  between a heading and its paragraph; drop empty lines instead of collapsing them.
- A zip's declared sizes are no limit (LEARNINGS 2026-11-03, tables): an 80 MB file of zeros deflates
  to ~80 KB; the archive reader counts the bytes it inflates. Tar has no compression of its own, so
  the gzip stream is inflated under the same budget before any header is read.
- DuckDB `DATE + BIGINT` has no overload: cast (`i::INTEGER`). Turning on the crate's `parquet` feature
  rebuilds libduckdb-sys once per profile (minutes): a build started before the Cargo.toml change
  fails with unresolved crates, rerun it.

## 2026-11-03 — «No user query found in messages.»: what the Qwen template checks, and what it is not

- Qwen 3.6's template (the GGUF's tokenizer.chat_template, lines 67-80) raises when no message with role
  "user" renders to something other than `<tool_response>…</tool_response>`. So the failing request
  reached llama-server with no user question at all: not a changed text, not a list content (a list
  with an image renders as '' and is accepted).
- Not the cause, read and tested on final28l (3a0e4dd4): the chat filter (a follow-up with or without
  the file's name, document pending or indexed, table, image: tests/test_template_user_query.py), Open
  WebUI 0.11.4's process_messages_with_output and convert_messages_openai_to_ollama, the engine's
  translate and prewarm, the host's published_text and continuation_body. The kept chat (72c2c00d) had
  plain string messages and one output message per answer, and both turns succeeded.
- llama-server does not log the prompt; the suite deleted the failing chat. The engine now logs the
  refused request's message shapes («system:str(…) user:… assistant:none+tool_calls …»). Next time,
  read that line first.


## 2026-11-04 — Voice orb: what made earlier orbs look detached, jerky or blank
- Separate points (particles, threads) never read as one fluid body, whatever their number: the founder
  rejected every point-based preview. A per-pixel field (distance to a deformed, tilted ring, summed over
  the same ring a moment earlier along its path) did: the motion is continuous by construction.
- A phase written as `twist * angle` where the angle grows without bound makes any change of `twist` flip
  the whole shape (the «spasm» of the thinking state). Keep periodic phases bounded or the multiplier fixed.
- A WebGL uniform declared in both shaders must have the same precision (highp in the vertex shader,
  mediump in the fragment one): otherwise the program does not link and nothing is drawn, with no error
  unless LINK_STATUS is checked. Check it, and look at the canvas in a browser before showing a preview.

## 2026-11-05 — Live inventory: what five passes over 817 controls taught

- **CHANGED hides the real rate.** A row whose control moved on by design is neither PASS nor FAIL; 81 of 817
  (10 %) sat there. When a design change lands, rewrite its inventory check to the new behaviour in the same
  change, or the percentage stops meaning anything. Measured on the live inventory, 2026-11-05.
- **One row's leftovers break every next row.** Open dialogs left by part D disabled every menu of part E (all
  BLOCKED); a row left the app in English; F-070 left `approval_mode` on «always», so every later job waited for
  «Consenti». The runner now cancels dialogs and sheets after each row (never confirms), and rows must restore
  every setting they change.
- **Dry runs must not write the live results.** The last line for an ID wins, so 53 dry PASS lines silently
  replaced the live results on 2026-11-05 (caught and removed). Dry runs now write under `dry/`.
- **Never edit a bash script while it runs.** bash reads it by offset; the edit lands mid-command when the loop
  ends. Copy it (`rerun2.sh`) instead.
- **Other sessions moved this worktree's HEAD** twice (detached, branch switch). The merge helper refuses unless
  the integration worktree is on its branch.
- **The engine outlives an app swap.** After quitting final28p and opening final28q the host on 47321 was
  28q's, but `earendel-engine serve`, its llama-servers and `earendel-host resident hold` still ran from
  28p's bundle (2026-11-05, `pgrep -fl dist-031-final28p`). Before trashing an old build, check
  `pgrep -f <its path>`; for an engine change, stop the engine too, not only the app.

## 2026-11-23 — final28r failures: read the journal and the diagnostics before blaming the product

- **A stop that «did not work» had worked.** B-006: the job journal showed `stopped_by_person` on the helper 3 s
  after the press; the next builder part started at once with the same «Ferma Costruttore» button, and the check
  took it for the stopped one. Identical labels for distinct things fool checks and VoiceOver alike.
- **A rule obeyed can still miss the intent.** «At most 3 sentences» was respected with 66 words. Instruct in the
  unit the person notices and a check can count (words).
- **A hint that names an impossible way out makes the model loop.** The sandbox refusal said «use write_file»;
  write_file holds text only, so an image could not reach the project and the job base64-encoded it for 29 minutes.
  A refusal must name a way that works for that kind of file.
- **Tests leave state that breaks later rows.** H-082 left its memory proposal every run; after ten (MAX_PENDING)
  every «ricorda che…» was refused (H-082, G-143). Rows clean what they create, and are BLOCKED, not FAIL, when the
  starting state makes the measurement meaningless. The refusal itself reached only the log: errors the person
  can fix must reach the chat.
- **A routing rule fixed on a failing row stops being an unseen test of itself.** Rules must be generic and checked
  on new requests (coordinator, 2026-11-23); the row that showed the gap no longer counts as unseen for them.
- **Evidence for chat turns:** `RuntimeDiagnostics/events.jsonl` (route, tool start/complete, stop, terminal, with
  timestamps) answers «what happened in this turn» when the chat was deleted by the row's cleanup.

## 2026-11-23 — Open WebUI serves a model's data: image only as a raster type; an empty slice replaces everywhere

Open WebUI 0.11.4 `routers/models.py` (`profile/image`) answers a `data:` profile image only for PNG, JPEG,
GIF or WebP; an SVG falls back to the favicon (it could run script on the chat's origin). The selector's
provider icons are therefore PNG made from SVG sources (scripts/make-provider-icons.sh). Second lesson, from
this session's own mistake: a Python `text.replace(text[i:j], new)` where the end marker came *before* the
start one made the slice empty, and `replace("", new)` inserts between every character; the file was
restored from git at once. Assert a slice is non-empty (or `count == 1`) before replacing. Evidence:
`provider_icons::tests`, commit 6e214854.


## 2026-11-24 — A Q4 compression can make the reasoning run in circles

- Inkling 2 Mini, eight one-shot Arc Bench tasks with hidden verifiers, same llama.cpp b12649, 256K, q8_0 KV,
  recommended sampling, 24,576-token cap: IQ4_NL passed 4/8 and hit the cap without writing code on the other
  4; Q8_0 passed 7/8 with no cap hit (1 cap in 10 runs counting a second try). The Q4 model did not answer
  wrongly: it kept reasoning until the cap. A model that loops at a cap is a compression suspect before it is
  a prompt suspect: measure the lightest compression that fits (Q8_0 at 38.82 GB needs `memory_mode` «one» on
  64 GB). Evidence: `output/memoria-modelli/RAPPORTO.md` (worktree suspicious-mirzakhani-d662b4, branch
  `ai/memoria-modelli`); single attempts per task, so each verdict has margin.

## 2026-11-24 — Screen-driven checks: stop for the person only while the prompt is sent

- The five chat requests of the Inkling session sent nothing in a whole day: the foreground mode waited for
  10 idle minutes before starting and stopped at the first input, and background typing does not reach the
  chat after an `open`. Only the step that types and sends the prompt needs the screen and keyboard to
  itself; waiting for the answer, reading the logs and the database need neither. Founder rule
  (relayed by the coordinator, 2026-11-24): pause a screen check only while the prompt is being sent, not for the whole run. Evidence:
  `output/inkling-2-mini/RAPPORTO.md` lines 39-42 (worktree suspicious-almeida-074e67).

## 2026-11-24 — Measure delivery through the final review

For Inkling 2 Mini Q8, the first single-page run reached `finish` in 36 min 27 s. Review was still running 47 minutes after the request. Record the time to first file, to `finish`, and to a terminal review separately. The observed 47 minutes is a lower bound on delivery time. Source: `output/inkling-2-mini/turbina-volo.md`, worktree suspicious-almeida-074e67, attempt 1.

## 2026-11-25 — Stop does not interrupt the model's turn, and a follow-up sent while the job stops is refused

Build 23, collaudo-app, project `progetto-35866f4c7b5f` (Rust, square moved with the arrow keys). Stop
did not end the job within 60 s, and the follow-up sent next was lost.
Evidence:
- RuntimeDiagnostics/events.jsonl, job `16cba03b`: its journal's last model turn ran 53.75 s of output
  and ended normally at 04:40:50, and the job was recorded `cancelled` only at 04:41:09.
- The follow-up `0905f277` at 04:40:45 was routed `develop` and closed `partial` in 1 s.
- The next message `ccdd8f97` went to the chat (`unavailable`).

Causes:
1. **The actor's model call ignores cancellation.** `host/crates/job/src/job_runner.rs`, `ChatFn::call`,
   calls `chat_turn(&turn, &mut sink, std::future::pending::<()>())`. `chat_turn` accepts a cancel
   future (`bounded(timeout, cancel, exchange…)`), but the one it gets never resolves. The job's cancel
   event is already at hand in `observers.cancel`. So Stop waits for the whole generation, up to the
   turn's timeout. The fix is to pass a future that resolves once `observers.cancel.is_set()` (poll it
   every 200 ms with `tokio::time::sleep`). The same holds for the vision call at
   `tool_loop.rs:422`.
2. **A develop request is refused while any other turn is busy.**
   `host/crates/host/src/developer_runtime/owned.rs`, the loop over `ACTIVE`: the request gets 409
   `BUSY` («Una richiesta è già in corso…»), and that includes a turn that was cancelled but is still
   ending. With cause 1 fixed, that window shrinks from about a minute to a few seconds. It is still
   there: a follow-up of the same chat should wait for a cancelled turn to end (a few seconds), not be
   refused.

The files written before Stop stay: the journal records every write and nothing removes them. The next
message reopens the same project through the ancestor receipt, once it is admitted.

**Correction, the same night, with the tester's times.** Stop was clicked at 04:38:21; the 04:41:09
`cancelled` is when the driver closed the app, not the Stop.
- After the click the job ran six more whole model turns (turns 38-43, until 04:40:50). The tool loop
  checks `h.cancel` between turns, so the cancellation **never reached the job**: cause 1 above makes
  a Stop slow, but it is not why this one failed.
- No stop request reached the host. A `POST /api/tasks/chat/<id>/stop` that the host owns runs
  `stop_provider`, which emits a `stop` trace event and posts the same stop to Open WebUI; one it does
  not own is forwarded. Neither the trace event (events.jsonl, request `16cba03b`) nor a POST to
  `/api/tasks/…/stop` (open-webui.log, 04:38-04:41) is there.
- Open WebUI's `stopResponse` (src/lib/components/chat/Chat.svelte, in the build 23 bundle) sends
  `stopTasksByChatId` only when it holds `taskIds` or the last assistant message has `done !== true`.
  Otherwise it only aborts its own stream and runs `processNextInQueue`. The host's live posts send
  `done: false` (developer_runtime.rs, `chat:completion`). Which condition failed in the app is not
  verified: it needs the browser console of a live Stop.
- The follow-up typed in the same chat at 04:39:27 emptied the composer and no request reached the
  host in 60 s. That matches Open WebUI queueing a message while it believes a response is still
  generating: the queue drains only after a finished stop.
- A new chat at 04:40:46 got 409 «Una richiesta è già in corso» in 0.4 s. `owned.rs` refuses a develop
  request while **any** turn is busy, in any chat (one job at a time, by design). The person is not
  told that the earlier job is still running.

Next step: reproduce a Stop in the real app with the browser's network panel open. Check whether
`/api/tasks/chat/<id>/stop` leaves the page; if not, read `taskIds` and the message's `done` at that
moment. Then pass the job's cancel to the model call (cause 1).
## 2026-11-25 — The correction «lost» after the Stop at 5 s was held by the page, not lost

On final2 the tester's Stop was a native «Ferma» button. There was no POST /stop and no «matched»
line, so neither job stopped at its Stop. Read in RuntimeDiagnostics/events.jsonl and open-webui.log:
- Stop at 5 s (`bF2S5`): job `8d8be9fd` started at 07:19:09. Its message events went on every second.
  It ended `cancelled` at 07:20:45.3 (95.9 s), when the driver gave up at 07:20:43 and closed the app.
  The correction typed at 07:19:43 reached the host 1.5 s later as request `03d601eb` (07:20:46.8,
  routed develop). The app was quitting, and it ended in an `upstream` error at 07:20:53.
- Stop at 30 s (`bF2S30`): job `b25b90b2` was not stopped either. It delivered at 07:23:02.1
  (89.4 s). The correction arrived as `3f737886` at 07:23:01.9 and was delivered in 34.2 s. It
  "worked" only because the job ended.

In both runs the page held the correction until the job ended. Open WebUI's `submitPrompt`
(Chat.svelte, around source line 3188) queues every message while the last assistant message has
`done: false`, and the host's job message stays not done until the job ends.

The host side the logs did not reach: with a Stop that does arrive, the correction comes while the
stopped job is still ending. A developer turn counts as busy while its task runs, even when it is
cancelled (`state::turn_busy`). So `dispatch_inner` refused the correction with 409, and so did
`blocked_by_job` («Il progetto sta lavorando»). Fixed: the message waits for the stopped job to end
(at most `STOPPED_JOB_WAIT_S`, 60 s), then goes on as a new request. Test:
`task_loop::job_chat_tests::a_correction_right_after_a_stop_waits_for_the_stopped_job_to_end`
(409 after 1.6 s before the fix). The page queue is lifted for a running job's chat by
`patch_open_webui.py` (QUEUE_OLD/QUEUE_NEW).

Lesson: a driver's timeout is not the system's. Before calling a message lost, find the next
request in open-webui.log after the window, not only inside it.

## 2026-11-24 — First HTML write and completed chat delivery are separate measurements

On Inkling 2 Mini Q8_0 at 32K, the first three preparatory calls used 235 s. A later write_file turn used 815.25 s and generated 15,283 tokens, but wrote a working 24,484-byte standalone page. Tool arguments were buffered until the complete call. An empty directory during generation could not distinguish a pending write from a stalled job. Record first HTML, completed checks and downloadable delivery separately. The baseline was stopped before export. The handoff and candidate are recorded in commit `a5cb65e6`.

## 2026-11-25 — Offline libraries: what a mirror needs, and what local models will trip on
- `cargo vendor --locked --versioned-dirs` over a workspace of small "smoke" projects gives a
  directory source that resolves a *fresh* Cargo.toml offline (no Cargo.lock needed). The source is
  828 crates and 1.1 GB, and it includes every target's dependencies (windows-*, wayland) even on
  macOS. Optional features are vendored only if some smoke project turns them on.
- Cold debug build with network denied, nice 10, M2 Max: bevy 0.20 takes 348 s and 7.4 GB of
  target, eframe 103 s, macroquad 7 s. A target cloned with APFS (`cp -cR`, 2 s, no extra disk)
  from a built project cuts bevy to 10 s. Prebuilt targets are the lever for heavy crates.
- APIs moved after most training data: rand 0.10 needs `use rand::RngExt` for `random_range`
  (0.8's `Rng::gen_range` is gone), eframe 0.37 replaced `App::update(&Context)` with
  `App::ui(&mut Ui)`, and bevy 0.20 uses `MessageWriter<AppExit>`. Both of my first drafts failed on
  these. The mirror therefore also carries rand 0.8, and the skill names the new signatures.
- pygame has no wheel for Python 3.15; pygame-ce does (same `import pygame`). Plain `pip download
  --platform` fails the whole set on one missing wheel, so pin per interpreter.
- npm `--offline` with a read-only cache fails with ENOTCACHED even when every tarball is there.
  It needs a writable cache; an APFS clone per run costs 2.4 s. npm 11.17 here does not run install
  scripts without approval. `npm ci` alone does not store the registry metadata that a lockfile-less
  `npm install --offline` needs: resolve once without a lock into the same cache.
- Evidence: docs/offline/packages.md, scripts/offline-packages/verify-*.sh.

## 2026-11-25 — ensurepip in the sandbox: a readable stat, an unreadable file

- `python3 -m venv build/venv` failed in `Workspace::run_shell` at ensurepip with
  `OSError: [Errno 1] Operation not permitted: '/etc/apache2/mime.types'`. pip calls `mimetypes.init()`,
  which checks each known mime.types path with `os.path.isfile` and then opens it. The policy allows
  `file-read-metadata` everywhere but `file-read*` only on its list, so the check passed and the open
  raised EPERM, which mimetypes does not catch. Any profile that allows metadata but not data trips
  code that probes before reading: read the real error (the inner pip command) first. Fix: that one
  file readable; regression `a_venv_with_pip_can_be_made_in_run_shell`.
- A venv made with `python3` from run_shell's private PATH folder (`.earendel/bin-<id>`, a symlink per
  program) works during that run only, when the interpreter is not a framework build: its pyvenv.cfg
  `home` and `bin/python3.12` point into the folder that is removed after the run (the app's bundled 3.12;
  Homebrew's framework 3.15 resolves to the real path). The host repoints such venvs after each run.
- zsh hashes a command at its first lookup: in one line `python3 -m venv build/venv && pip install x &&
  python3 main.py` the second python3 was still the base interpreter, though build/venv/bin is first on
  PATH. run_shell now starts zsh with `+o hashcmds`.
- With node from nvm, npm's `npm-cli.js` is outside every read rule (`EPERM ... open npm-cli.js`): npm
  needs its own package folder readable, nothing else of node's prefix.
- Evidence: host/crates/sandbox/src/workspace_tests.rs (three tests), docs/offline/packages.md.
## 2026-11-24 — The developer job cannot work on a large existing repository

- `Workspace` admits at most 128 files and 1 MB of source (`host/crates/sandbox/src/workspace.rs`,
  `MAX_FILES`, `MAX_SOURCE_BYTES`); `run_command` starts only python3/python/node/rustc/ffmpeg/ffprobe.
  ACP's staging copy stops at 2000 files without saying so (`external/acp.rs` `snapshot`). A SWE-bench
  repository (thousands of files, needs git and pip) is therefore out of reach, whatever the model.
  Public coding leaderboards (SWE-bench, Terminal-Bench) assume exactly that kind of work, so this limit,
  not model quality, decides which board Earendel can enter. Evidence: `docs/leaderboards.md` §2.
- A test command that fails with empty output is a failure. Aider's benchmark harness reads `''` as a pass
  (`run_unit_tests` returns the empty text, the caller checks `if errors:`). Our adapter records an exit
  status instead (`tests/test_leaderboard_aider_polyglot.py`).


## 2026-11-25 — Settings rows: a control stack loses to a wrapping description

- A row's control that is an `NSStackView` is set to required compression resistance as a whole, but
  its arranged subviews keep 750, the same as a wrapping label whose `preferredMaxLayoutWidth` was
  measured wide. Shown after «Altro…», the budget's popup and «Salva» were squeezed (Salva to a few
  points, its title drawn past the card) instead of the words narrowing. Fix: required horizontal
  compression resistance on each part of the line (`CloudSettingsView.line`); `SettingsCheck` checks
  every part is whole inside the row. Evidence: `output/impostazioni-render/impostazioni-providers-scuro.png`
  before, the check failing without the fix (popup at 95 pt).
- Provider logos (founder decision 2026-11-25): OpenAI's and Anthropic's brand pages give direct
  downloads (`cdn.openai.com/brand/openai-logos.zip`, the Anthropic press kit zip); xAI's
  (`data.x.ai/logos/...zip`) answers 403 to scripts behind a bot check, so it stays a monogram until it
  is downloaded by hand. Sources and hashes: `packaging/provider-icons/SOURCES.md`.

## 2026-11-25 — A Stop that sends nothing leaves no trace in either log

- Build d3769b0d: Giuseppe pressed the «■ Stop» of the Comandi di Arc panel about a hundred times
  (10:40–10:50) while Arc worked, and nothing stopped. Cause: that button (`TerminalDockView` in
  `packaging/ProjectPanel.swift`) only sent Ctrl-C to the shown shell; on Arc's own tab there is no
  shell, so it was disabled and its action did nothing. Fix: on Arc's tab it now sends the chat Stop
  the page sends (`POST /api/tasks/chat/{id}/stop` through 47321, `TerminalPresenter.stopArc`). It is on
  whenever the host lists a running job or chat answer (`arcStopChat`), and reads «Fermo in corso…»
  from the click until Arc ends; a refused stop turns it back on.
- How it was found: the host prints «stop chat …: N running job(s) matched» for every stop it
  receives (`handle.rs`), and there was none. The one Open WebUI stop at 10:45:31 looked like the
  person's, but the host sent it itself (`recall.rs` `stop_provider` after a file turn's card, preceded
  by `file_attempt_finished`'s GET). Host-to-Open-WebUI calls skip `handle.rs`, so they print no stop
  line. A probe stop for a nonexistent chat through 47321 printed the line at once, so the host path
  worked and the click never left the app. Read the client's controls before the server's routes.
- Two more silent Stops, fixed together: the page's Stop beside the composer (`#earendel-arc-stop`)
  returned on any pending stop of any chat (`if (!chat || stopping)`), and chat-answer rows had no
  Ferma (`stoppable: false`). Tests: `host/.../task_loop/tests.rs` `*chat_stop_over_tcp*` (a real
  socket to `handle::connection`, with and without a job, and from another window), `ProjectPanelCheck`
  (Arc's Stop sends, says «Fermo in corso…», is off when idle), `tests/test_arc_stop_button.py`.
## 2026-11-25 — Homebrew's node keeps npm outside its own prefix

The sandbox looked for `npm-cli.js` only at `<node prefix>/lib/node_modules/npm/bin`, the nvm and
official-tarball layout. The host resolves `/opt/homebrew/bin/node` to the keg
`/opt/homebrew/Cellar/node/26.13.1_2/bin/node`, whose `lib` holds only `libnode.dylib`: npm is in the keg's
`libexec/lib/node_modules/npm` (and linked from `/opt/homebrew/lib/node_modules/npm`). So npm and npx were never
on run_shell's PATH, and Express, jest and vitest from the mirror could not be installed (collaudo-unica on build
d3769b0d). The existing `express_installs_offline_and_requires` test passed by skipping: under `cargo test` the
PATH found nvm's node first. `offline::npm_scripts` now tries `lib/`, the keg's `libexec/lib/` and the folder
above `Cellar`; `npm_installs_express_offline_with_homebrew_node` forces the Homebrew node and runs
`npm install --offline express` in the real sandbox. A test that skips when a tool is missing must be checked
with the tool the app actually finds, not the one the developer's shell finds first.

## 2026-11-25 — The command shown to the person ran with the job's PATH, not the person's

run_shell puts `build/venv/bin` and `build/node_modules/.bin` first on PATH and sets `NODE_PATH`, so a job that
installed pandas or Pillow into `build/venv` recorded `python3 main.py` as a working run. The delivery repeated
those words verbatim; in a plain Terminal `python3` is the system's and the person got ModuleNotFoundError
(collaudo-unica on build d3769b0d). The job's environment is not the person's: a command copied from a sandbox
run must be rewritten for the environment it will be typed in, and tested there. `person_command` now names
`build/venv/bin/<program>` and `build/node_modules/.bin/<program>` when the project holds them, prefixes `node`
with `NODE_PATH=build/node_modules`, and adds one line saying where the libraries are; the test runs the shown
block with `env -i PATH=/usr/bin:/bin`, and the pandas sandbox test runs the venv's interpreter outside the sandbox.

## 2026-11-26 — Live test of f72833bb in English: every failure was the host's own rule, text or check

Six unseen English requests in the real app (Gemma 4 26B-A4B Q8 in the Heavy slot on f72833bb, then Qwen3.6
35B-A3B Q8 on the fixed build); evidence and causes per row in `output/collaudo-f72833bb/RISULTATI.md` and
`output/collaudo-02b1e52a/RISULTATI.md`. One request of six was delivered right. None of the failures was a
model that could not write the program:
- **A sandbox that lacks what every Mac has makes the model break correct code.** `mktemp` was not on the job
  shell's PATH: a script right for a person failed only in the job, and the model rewrote it to keep its
  temporary files in `build/`, which does not exist outside the job. A tool missing in the sandbox must be
  told apart from a fault of the code, or be there.
- **A refusal with no end is a loop.** «Whole rewrites only when the person asks» refused the same 70-line file
  twelve times; the model's `apply_edit` never found its lines. Every refusal needs a bound and a way that works.
- **A stale sentence in a prompt outranks the request.** `brief_environment_node.txt` still said «no express or
  other npm packages» after the offline npm mirror shipped: «Build an Express API» became «an Express-like API
  using only built-in modules» in the brief. When a capability ships, grep every prompt, skill and tool text for
  the sentence that denies it (still open: «pytest is not installed» in the brief and the helpers' texts).
- **A rule keyed on a verb list fails on the next verb.** «Make a Rust tool … with tests that run with cargo
  test» was `run_only` because «make a» was not among the verbs that ask to create. A structural guard is worth
  more than the list: an empty project is never run-only.
- **A fact the contract knows must reach every prompt built from it.** The contract chose an HTML page for «make
  me a game», but the brief derived its environment from the request's words and wrote «a football game using
  Python».
- **A check the host adds for one runtime must know every runtime.** `guard_test_result` covers every
  profile ending in `_test`; `shell_test` had no summary parser, so a passing shell test was always
  `no_test_summary` (25 of 30 minutes lost on the fixed build).
- **A rule that lives only in a skill is not known.** Servers may listen only on `EARENDEL_TEST_PORTS`; the
  model met «listen EPERM» 27 times without reading the skill. Say the rule in the failure it explains.
- **Checks must not write the person's files.** A Settings check rewrote
  `~/Library/Application Support/Earendel/language` to «it» while the live app ran in English: the next delivery
  came in Italian. Checks get `EARENDEL_SUPPORT_DIR` or a temporary home; `EARENDEL_TEST_ISOLATION=1` refuses the
  real folder.
- **Never hold two guards of one mutex in one statement.** `f(&self.st().a, self.st().b)` deadlocks: the first
  temporary lives until the statement ends. It hung a test binary for eight hours unnoticed; run tests to a log
  with a timeout.
- **The chat's 83 s wait during a job was the job's own turn** (79.6 s of a 199 s write_file generation), not
  the prompt (under 3 s). A question now queues in the engine so the job's slot is saved first, and the chat says
  Arc is finishing other work; the wait itself stays with one slot.
- **The OCR test failed under load because Vision compiles its model on a cold start** (50–90 s measured, limit
  62 s), and a helper killed while compiling caches nothing, so every retry failed too. A limit must cover the
  slowest measured cold start; a page whose OCR failed now says so.
- **Setup stops when the default Heavy does not fit** (45.2 GB needed, 40–44 free with the usual apps open),
  though Medium would: the app opens no chat at all. Open decision.
- **Live-test tooling**: `tests/live` knows the Italian names of the chat's model selector only; background
  typing did not reach the composer while the person used the Mac; computer-use access was declined. The
  driver's foreground mode worked. Its limits are BLOCKED, not defects of the app.

## 2026-11-27 — Terminal levels: a normal terminal inside the project, the same wall outside

Founder decision of 2026-11-26 (ROADMAP Now 9), built on `claude/livelli-terminale-6290db`; measured live on 2026-11-27.

- **The wall and the restrictions were two different things.** The deny-default sandbox (network, files outside
  the project, Apple events, launch services) is the wall. The list of programs that may start, «writes only in
  build/», `-I` on Python and the refused argument paths were restrictions inside it, and they caused the failures
  counted on 2026-11-26. Protected removes the second and keeps the first. The ways out are tested for real
  (`sandbox/tests/terminal_levels.rs`): network, home, `/tmp`, the host's folder, and `launchctl`, `osascript` and
  `open` both by name and as copies inside the project, where any program may start: the sandbox goes with the
  process, the list of refused names is only a courtesy.
- **What the levels cost and do not cover.** Each tool call hashes the project's non-source files again (up to 32
  MB each, 512 files) and a job's start copies them for the undo: not measured on a project with large data.
  Hidden files, `node_modules/`, `target/` and venvs are not followed, so not undone. The bench runner now runs
  jobs in Protected (`EARENDEL_TERMINAL` names another level); the bench was not run.
- **A listing that fails closed cannot live with commands that write.** One picture or `node_modules/` in the
  project made `sources()` fail, and with it the journal, the preview and the undo. Where commands may write, the
  listing skips what it cannot hold (generated and hidden folders, links, restricted names) and lists files that
  are no sources apart; a mark in `.earendel/` keeps that for whoever opens the project later.
- **«One Python» holds only if it exists before the first command.** `build/venv` is made by the host, with the
  interpreter's real path, before the first command that uses Python; `pip` and `pytest` are shims bound to
  `python3`, so Apple's and Homebrew's are never picked. Live: `pytest` and `python3 main.py` with pandas worked
  at the first try.
- **`/usr/bin/cc` and `/usr/bin/git` are shims that ask xcodebuild**, which a sandbox cannot answer (exit 69,
  then 72). The real folders of the compiler and of the developer tools go on the PATH before `/usr/bin`.
- **`localhost` needs `/etc/hosts`** readable (ENOTFOUND otherwise), and the local time zone needs
  `/var/db/timezone`.
- **Loopback stays leased.** Opening every local port would let a job talk to Ollama, the host and Postgres; a
  server on a fixed port (3001) still gets EPERM, and the note says which ports answer.
- **A name in a prompt is typed as a command.** «skill offline-packages» was run as a shell command in three
  jobs, `cargo install_package` in one: name the tool as a tool («the read_skill tool with name…»).
- **A diagnosis that cannot see what the build sees is worse than none.** After each write the host compiled
  `main.rs` with rustc alone: a cargo package with serde_json got «cannot find crate» every time and the model
  wrote the same right file six times (5 of 10 minutes).
- **npm installs all or nothing.** `npm install jest supertest` failed whole because supertest is not in the
  mirror; the job then did without jest too. The note now names the missing library.
- **A run-only contract can still deliver nothing** on «Make up a CSV… then with pandas…» (l3): the host's own
  `leggi_dati.py` is written into the empty project first. Not fixed here.
- **The chat's composer turns `--` into `—` and quotes into curly quotes** when text is typed (macOS
  substitutions in the web view): a person typing `--dry-run` sends `—dry-run`. Not fixed here.
- **Two guards of one mutex in one tuple deadlock too** (`(job.st().x.clone(), job.history())`); only the
  operands of `&&` and `||` drop their temporaries in between. Run new tests to a log with a time limit.
- **Live driver**: with a person at the Mac the foreground mode stops by design; the background mode worked for
  every request once its check ignored the composer's substitutions. A new build shows the nine-step
  introduction again: «Skip» closes it.

## 2026-11-26 (evening) — Fresh install of the final build on Medium: eight more causes, all the host's

Reset of all Earendel data, first start of ce4ad10e, then b3c3e7b4 and 83bc1000 on the same install; unseen
requests in English then Italian on Gemma 4 26B-A4B Q8 (Medium, the level a 64 GB Mac works on). Rows, times and
evidence: `output/collaudo-finale/RISULTATI.md`.

- **Routing by words alone cannot be the last word.** With one model in memory the routing model (Light) is away
  after the first job, and `route_request` then settled «I'd like a brick breaker…» as a chat because no word in
  it was on the work list: the chat failed in 11 s («Tool-call limit reached»). Wishes (I'd like, I want, I need,
  vorrei, mi serve…) now reach the classifier. Any new shortcut that answers «chat» without the model needs a
  positive sign of a question, never the absence of a work word.
- **A visual word must not outrank data work.** «use pandas… draw a chart as a PNG» was contracted as one HTML
  page (`draw`); the script's first `write_file` was then refused as a second implementation and the model
  believed the file existed. A library names its language (pandas, numpy, matplotlib, pytest, flask…; express,
  jest, vitest), and draw/plot is visual only when no data file is worked on.
- **«Stored in a JSON file» is not a JSON deliverable.** A Python project that keeps its data in a file was
  contracted as the delivery of `output.json` (seen on f72833bb e4 and again on i4). A project in a language or
  something used from the command line is a program whatever files it keeps.
- **The repeated-call guard compared project files only.** After `install_package matplotlib` the command that
  had failed for the missing library was refused thirty times («no file changed since»). Successful commands and
  installs now count as changes.
- **Gemma 4 26B repeats an edit it cannot place.** `apply_edit` with an `old` that is not in the file came back
  nine times at 40 s each (7 of 11 minutes), and an edit that had succeeded came back eight times. After two
  misses on a file (a repeat counts) the answer names the two ways out and the whole rewrite is taken at once;
  a repeated edit that had succeeded is answered «already done in turn N, go on». Measured on the same request:
  654 s → 219 s (game with a correction), 769 s → 258 s (Python project).
- **`pip install --target` leaves the person without the library.** The model installed pandas that way; the
  delivery then named `python3 main.py`, which fails on the person's Python. A pip install typed as a command is
  refused and sent to `install_package`, which prepares `build/venv` with its own Python.
- **Sandbox gaps cost minutes, not seconds**: `dd` was missing (19 failed commands in a bash job); pytest left a
  `pytest-cache-files-*` folder per run (now `PYTEST_ADDOPTS=-p no:cacheprovider`).
- **First start works without the mirrors in the app, for Python only.** Light in under 2 min, chat at 3 min,
  49 wheels and the voice weights verified by then, Medium at 17 min with one automatic retry after a reset
  connection. npm and cargo mirrors are not downloaded yet: an Express + vitest request delivered a service on
  built-in modules with failing tests, and the job was told nothing (session «primo avvio» has the task).
- **Build traps found on the way**: the onnxruntime licence URL pinned in `bundle-voice.sh` answers 404 upstream
  (seeded from the previous build after checking its SHA-256: the pin needs a new source); the package check asked
  for the voice weights even with `EARENDEL_VOICE_WEIGHTS=download`; notarization and Hugging Face both dropped
  connections during the evening, so every network step needs its retry.
- **Tests that read the live mirror**: with the app installed, `install_package_through_the_job_workspace…` and
  three sandbox tests pick up `~/Library/Application Support/Earendel/offline-packages` (cp312 wheels) with
  Homebrew's Python 3.15 and fail. `scripts/check.sh` is unaffected (isolated HOME); run them with
  `EARENDEL_OFFLINE_PACKAGES=/nonexistent` on a Mac that has the app.
- **Second form of the same routing fault, and the general rule.** After the wishes, «Set up a tiny Express
  server…» was again settled as a chat (no listed verb) and failed in 9.7 s. The shortcut now needs a question
  mark: with the routing model away, anything that is not a question is decided by the model (about 10-14 s),
  whatever its words. Word lists of «work» will always miss a wording.
- **The setup blamed Earendel's own chat for holding its port.** On the second fresh start, with the Mac busy,
  «port 47322 is held by a program I cannot see (pid 0)» stopped the setup; the listener was the chat the host
  had just started. `owner` listed the listeners and then probed the port: a chat that began to listen between
  the two answered on the port with an empty list. The list is asked again first. «Try again» recovered at once.
- **One missed edit is enough to take the whole rewrite.** On Qwen3.6 35B-A3B (Heavy) a 17 KB rewrite (148 s of
  generation) was refused after one `edit_source_missing`; the model deleted the file and wrote it again (137 s).
- **npm and cargo mirrors download at first start** (385 tarballs, 37 MB; 828 crates, 1.1 GB on disk): with
  Python, all three were ready five minutes after the first start, and live jobs used express + jest and clap from
  them. A job is told when an ecosystem is still downloading or missing.
- **Measured on a fresh install, Medium (Gemma 4 26B-A4B Q8)**: on f4be57f1 pandas analysis 131 s, pomodoro page
  247 s, Rust CLI with clap 103 s (unseen requests; the fourth failed on routing); on 6ff8eb92 the guestbook API
  with real jest 108 s (a rerun after the rule changed); Heavy (Qwen3.6 35B-A3B Q8) loads on the
  64 GB Mac after a reboot but took 17 min for a small Rust tool (512 lines, 34 tokens/s).
- **Still open, seen live**: quitting the app leaves `earendel-engine serve` alive; a new chat proposes «Arc
  Heavy» on a 64 GB Mac whose working level is Medium; the delivery lists compiler objects (`build/*.rcgu.o`),
  quotes the model's own shell comments among the facts, and sometimes names a command without its argument or
  with `--help`; the download error sentence is Italian in the English app; test folders the model makes stay
  in the project; the language switch from the Settings menu was not clicked today.
- **A message sent while the finishing turn is generating was only named as «not applied».** A page is often
  one turn: «Put the yearly overview first», sent at second 25 of 67, was lost. `finish` is now sent back with the
  person's words (twice at most, while a turn is left); live on 363f683f the overview moved to the top.
- **A wait loop that greps its own command line never ends**: `until ! pgrep -f "scripts/check.sh"` matches the
  shell that runs it. Wait on a line in the output file instead.

## 2026-11-27 — Untracking files with a merge deletes them from disk

`git rm --cached` on a branch keeps the files, but merging that commit into a checkout where they are still
tracked removes them from the working tree. On 2026-11-27 this took `output/ear-104` and `output/ear-102`
(65,482 files) off the disk for a minute; they were restored with `git checkout <commit> -- <paths>` followed by
`git rm -r --cached`. To stop tracking files that must stay: commit the removal in the checkout that holds them,
or restore them right after the merge, and count the files before and after.

## 2026-12-03 — RC7: a plan that never answers, IDs as numbers, and how to qualify a Mac nobody is at

- **Inkling's structured plan ran 31 minutes in its reasoning channel and never answered** (builds 14 and 15, lowest
  level). A strict-JSON call with no reasoning allowance lets the model think without end. Plan and check calls now
  start in the answer channel with a 4,096-token reasoning allowance (`BRIEF_THINK_TOKENS`); build 16 planned in
  about 4 minutes. The separate plan call still costs those minutes before the first file (0.5.0, session 3).
- **Generated CSV tools wrote `01` back as `1`.** Models parse identifiers as integers unless told otherwise. One
  sentence in the job's opening (identifiers and codes stay text as written) fixed it on build 17 on both Macs; a
  length ratchet on the opening kept the sentence short.
- **A watcher that matches «the newest card» can capture the previous chat's delivery.** The first build-17 capture
  on the M2 was build 16's ZIP, byte for byte. A watcher must require the job's own project marker and reject the
  stale one.
- **A project job needs `X-Earendel-Window`**, which only the native window's page script adds. A chat driven from a
  plain or headless browser is refused with 403. To qualify a Mac remotely: headless Chrome for Testing over SSH
  with the same fetch wrapper, only `page.evaluate` (an SSH-launched Chrome cannot render: CVDisplayLink fails), and
  the delivered file fetched from the chat's file address when the page stops answering.


## 2026-12-04 — Running an isolated host by hand (session 2, chat protocol)

- `EARENDEL_SUPPORT_DIR` is not enough under `EARENDEL_TEST_ISOLATION=1`: the host also reads
  `$HOME/Library/Application Support/Earendel` (Verification, RuntimeDiagnostics, the settings files) and
  panics on the real one. Set `HOME` to a scratch folder too, plus `EARENDEL_SCRIPTS_DIR=<repo>/scripts`
  (else `FileNotFoundError … (sources in host/target/debug)`), `EARENDEL_PROJECTS_DIR` and
  `EARENDEL_TEST_TASK_LOOP_PORT`. `arc-settings.json` (approval mode) is read next to
  developer-settings.json, i.e. under `$HOME`, not under `EARENDEL_SUPPORT_DIR`.
- `target/debug/earendel-host` is built by `cargo build -p earendel-verify --bin earendel-host`; a
  `cargo build -p earendel-host` does not refresh it.
- macOS has no `timeout` command: `timeout 600 cargo build …` fails at once with "command not found" and a
  following `; echo ok` makes it look like a build. Use the tool's own time limit instead.
- The engine belongs to the app that started it: quitting the app stops the engine ("Earendel is no
  longer running"), so a live run that relies on another session's app must check `/api/tags` right
  before it starts, not only `/api/ps`.

## 2026-12-04 — Tests that set a process environment variable race each other (session 2)

- Rust integration tests of one binary run at once in one process. Two tests each calling
  `std::env::set_var("EARENDEL_TABLES_CACHE", <own dir>)` and removing that dir at the end made the
  other's table "not prepared" about one run in three (`chat_tools_turn.rs`). Set such a variable once
  per binary (`std::sync::Once`) to a folder no test removes.
- `cmd | grep …` reports grep's status, not the command's: a failed `cargo test` piped into grep and
  chained with `&& git commit` committed anyway. Use `set -o pipefail`, or check the test result
  before committing.

## 2026-12-04 — macOS pgrep leaves out its own ancestors: a host under the Tauri shell stopped itself (session 7)

- `app_watch::app_running_at` asks `/usr/bin/pgrep -x -U uid Earendel`. BSD pgrep excludes the pgrep
  process and all its ancestors unless `-a` is given (man pgrep). The Swift app's host was detached by
  mac-setup (parent launchd), so the app was not its ancestor; the Tauri shell starts the host as its
  own child (key on fd 3), so pgrep exits 1 and the host stops itself after two checks (~10 s, «Earendel
  is no longer running: stopping the host»). Evidence: a probe run by the shell as its child got rc=1
  with its ppid being `…/Contents/MacOS/Earendel`; the same call from a terminal found it.
- It stayed hidden for hours of dev runs because another process named Earendel (the Swift QA app)
  was running, and a host outside a bundle counts any process of that name. A live test that depends
  on "the app is running" must make sure the only such app is the one under test.
- Fix (S2's host, 232294af5): `pgrep -a`, for the host, the engine and the resident monitor. Verified
  under the shell launched with `open`, no other process named Earendel: the host was still up after
  45 s (before: stopped after ~10 s).
- A build copied over the same file keeps macOS's cached code signature: every new start of it is
  killed («SIGKILL (Code Signature Invalid)», taskgated) although `codesign -v` passes. Write the new
  build under a temporary name and `mv` it into place.

## 2026-12-04 — An off-screen WKWebView never ends a CSS animation: Radix menus stay mounted (session 7)

- A WKWebView in a window off screen runs no animation frames, so `animationend` never fires. Radix's Presence keeps a
  closed menu mounted (`data-state="closed"`) until its exit animation ends, and the next menu then does not open: a
  probe saw «nothing opened» for every menu after the first. Turn animations off in the probe page
  (`* { animation: none !important }`: Presence unmounts at once when there is no animation) and count only elements
  whose `data-state` is not `closed`. `shell/dev-checks/wk-menus/probe.js` does both.
- Tauri's `generate_context!` refuses a PNG icon without alpha («icon … is not RGBA»); `sips` keeps the brand icon's
  RGB. The `.icns` has no such check.

## 2026-12-04 — Porting Settings to the web interface (session 6b, `chat-ui/`)

- macOS file names are case-insensitive: `ModelSearch.tsx` next to `modelSearch.ts` makes Vite and
  TypeScript resolve the wrong module. Give a component and its logic file different names.
- `fetch` rejects a GET with a body; `hostSend` used to send `{}` on every method. A GET sends none.
- A failed `hostSend` now carries `status` (0 when no answer came at all), so a page can tell
  "the engine did not answer in time" from a refusal and read the state again instead of erroring.
- The lint rule `react-hooks/set-state-in-effect` forbids a synchronous `setState` in an effect:
  derive rows in render, put `setState` in `.then` callbacks, and use React 19.3 `useEffectEvent` so
  an effect depends only on data. Any function named `use…` is linted as a hook: name actions
  otherwise (`assignLevel`, not `use`).
- While a Radix AlertDialog is open the rest of the page is `aria-hidden`: a test must read a
  background element's title before it opens the dialog.
- Every legacy host route answers 403 to the chat session (gap A in
  `docs/0.6.0/settings-progress.md`), so the pages were verified against in-page fetch fixtures; a
  Vite reload drops such a patch, re-inject it before reopening Settings.
- The React Compiler memoizes a function called during render with no reactive argument (for example a
  helper that reads zustand `getState()`), so the UI never updates: pass the values from a hook. It also
  forbids `Date.now()` in render (`useState(() => Date.now())`). Texts kept in data tables escape the
  i18n test unless they are marked `msg()`.
- A Radix Dialog handles Escape on the document before an input's own `onKeyDown` runs, so
  `stopPropagation` in the input does not keep the window open. Decide in the dialog's
  `onEscapeKeyDown` (`preventDefault()` while a shortcut is being recorded or a search has text).
- `ChatApi` keeps only 200 characters of a refusal without `error.message`, so a long JSON body (a 409
  with a long description) no longer parses. Kept as an expected failure in
  `chat-ui/src/settings/host.test.ts` (gap D.1); proposal: `ApiError` carries the parsed body.
- 2026-12-04: macOS's disk ignores case, so `settings/cloudChip.ts` beside `settings/CloudChip.tsx` is one
  name to Vite: `import { CloudChip } from "./CloudChip"` resolved to the `.ts` module, and the component was
  `undefined` ("Element type is invalid") only in some tests. Never give a module and a component the same
  name in different case (renamed to `cloudStatus.ts`).
- 2026-12-04: before starting a scripted engine or proxy on a port, check that the port is free
  (`lsof -iTCP:<port> -sTCP:LISTEN`) and that the start succeeded. A fake engine that failed with
  EADDRINUSE left a proxy sending one session's isolated host to another session's fake engine.

## 2026-12-04 — A person's shell inside the protected sandbox (host workspace session, G3b)

- `sandbox-exec -f <protected policy> zsh -i` on a PTY works with one addition: the PTY's own device.
  The protected policy allows only the literal `/dev/tty`, but a terminal's end is `/dev/ttysNNN`:
  without `(allow file-read* file-write* file-ioctl (literal "/dev/ttysNNN"))` zsh says «can't set tty
  pgrp: operation not permitted» (no job control) and `stty` fails (TIOCGETD). Allow only that
  terminal's device, written after `openpty` (`fenced_shell::FencedShell::command`); a rule for every
  `/dev/ttys*` would let the shell write to (and with TIOCSTI type into) the person's other terminals.
  Left as is: `tty` says «not a tty» (ttyname cannot look the device up) and zsh warns «nice(5)
  failed» on `&` (BG_NICE). Ctrl-C, writes, reads, `open` and the network behave as for a job's command.
- Not a login shell when fenced: `/etc/zprofile`'s `path_helper` puts `/usr/bin` before the host's
  program links, so `python3` would not be the project's.
- A fenced shell's end is the shell's own exit (`child.wait`), not the PTY's EOF: a background command
  keeps the PTY open, so ending the fence (the sweep by policy marker) only after EOF never came.
- `pgrep -f "sleep 30123"` in a test matched the harness's own `zsh -c` whose command line held the
  same text, and a correct sweep looked broken. Anchor it: `pgrep -f '^sleep 30123$'`.
- A protected run's sweep by program (`Sweep::Programs`: sandboxed, working in the project, running
  one of the run's programs) killed a `python3` the person had started in a fenced terminal of the same
  project, whenever any job command there ended (reproduced 3/3). The sweep now spares every marker
  `crate::live` holds for that root, not only the background and beside runs.
- The fence's own environment must not go through the terminal's `EARENDEL_*` filter:
  `EARENDEL_TEST_PORTS` (read by the leased-port preloads) and `EARENDEL_OFFLINE_PACKAGES` were lost.
  Only the host's environment is filtered.

## 2026-12-04 — Without the 0.5 app nobody tells the host its language (session 2)

- The host's own texts (job phases, approval reasons, a delivery's notes) follow `<support>/language`,
  which only the Swift app writes (`L10n.bootstrap`, at every start). With no file the host speaks
  Italian; the new chat's store defaults to English. 6a's isolated host showed «Progetto: preparo il
  brief…» and «parte dei comandi è girata nel terminale aperto…» in an English chat.
- Fix (contract 1.14.1): the chat's `settings.language` is that file (read and written through
  `Config.app_language`), a Mac with no file gets the chat's language once, and a delivery's notes are
  said in the request's language (`earendel_i18n::said_in`), because the job writes them in the app's.
- Any host text written at job time and shown later has this shape: translate what is a whole table
  entry when it is shown; a text made from a template with values cannot be looked up.
## 2026-12-04 — APFS: clone the folder, not the files (0.5.0 session 5)

- **One `clonefile` of a directory is the instant snapshot; a clone per file is not.** On Django 5.1.4
  (6,848 files, M2 Max): `cp -c -R` (a clone per file) 0.90 s, `cp -R` 1.89 s, one `clonefile(2)` of the
  folder 0.074 s, `rm -rf` of either copy 0.52–0.58 s. Cloning every file into the journal's blob store made a
  job's start slower than copying (1.8 → 3.0 s). The job start and a builder's copy now clone the project's top
  entries (`Root::clone_tree`, `clonefileat`, no link followed) and make undo blobs only for changed files.
  Remove a snapshot in the background: deleting a clone of thousands of files costs half a second.
  Evidence: docs/0.5.0/s5-workspace-progress.md, `host/crates/job/tests/workspace_overhead.rs`.
- **The per-call cost on a large project is the tree walk, not hashing.** One walk of 1,000 folders /
  6,823 files is ~70 ms (opendir ~23 ms, lstat ~17 ms, getdirentries ~13 ms); a write call took four. The
  workspace's hash cache lived one job, so each job start re-read every file (0.6 s, 2 s cold); it is now kept in
  `.earendel/hashes-v1` by stamp, without entries hashed within 2 s of their change (same-tick writes).
- **Two background removals of the same folder race.** `remove_dir_all` returns ENOENT when another thread
  removes a child first: retention's snapshot cleanup is best effort. Inferred from the code: the full job
  suite failed once on that test (message not captured) and passed on four reruns after the change.
- **Every reader of listed sources must use the level's rule.** The open level lists hidden names
  (`.util.py`, founder decision 2026-11-30); `export_project_zip`, the offline HTML packaging and the web
  check still read them with `bytes(path, false)` (the fenced rule), so a real repository (Django) failed
  finish with `restricted_file` after a correct, tested change. Read through `Workspace::named` /
  `source_bytes`. Found only by a live job on a real repository: fixtures had no hidden sources.


## 2026-12-03 — Inkling re-reads a whole turn when the re-sent turn parts from its cached tokens (cause inferred)

Today's real jobs on b17 (Inkling 2 Mini Q8_0, llama.cpp b12649) re-read the entire previous output on 6 of 70
follow-up turns (1,244–5,842 tokens, ≈ 175 s). Cause, inferred from the engine's own records (one of the six localized; the sampled tokens were not seen): on job dd582b36 the turn
after a 5,087-token turn was selected with `f_keep = 0.756` of 18,317 cached tokens, i.e. the cached and new
prompts agreed up to ≈ 13,848 tokens, 617 tokens inside the previous generation. The job's saved slot
(`qwen3.6-35b-coding-f66436e47f56c3daa99fb7f2.bin`: magic `ggsq`, version 4, then `n_seq`/stream fields, the token
count and the int32 tokens) shows the re-sent text near there (`f_keep` has three decimals: ±9 tokens) as `datetime.date.from|isof|ormat`.
The likeliest reading is the same text tokenized differently from how the model sampled it (non-canonical
tokenization); thinking blocks the parser merged would look the same in the slot, so this is to be confirmed
with a probe that compares the sampled token ids with `/tokenize` of the raw text. llama-server
(`server_tokens::get_common_prefix`) compares token ids only, and Inkling's hybrid SWA memory cannot drop a tail
inside the generation: it rolls back to the last context checkpoint, which llama-server makes only while reading
a prompt (near its end), never while generating. So one odd split anywhere in an answer costs the whole answer.
- Not the template in short turns: five probes re-rendered Inkling's parsed turn byte-identical to the raw generation (one
  thinking block, sorted tool-call keys).
- Not a slot restore: no `load_slot` line between the two tasks.
- No configuration fixes it in b12649: checkpoints are made only during prompt processing
  (`server-context.cpp` ~4500), and `/v1/chat/completions` cannot take token ids. A fix needs llama-server to
  reuse its cached tokens when their text matches the new prompt's text (or to checkpoint during generation).
- To diagnose a miss: read the `select:` line's `f_keep` × the slot's previous `n_tokens`, then decode the saved
  slot file's tokens around that position with `/detokenize`.

## 2026-12-04 — A compaction's stop must be in the unit of its trigger

The job's view compacts past 68 % of the context in tokens or past the byte budget. The first version folded
until the view was at 40 % of the byte budget only. A view dense in tokens per byte can be past the token mark
and already under that byte target: one exchange folded, the next turn was still past the mark, and it would
have compacted again every turn, each time re-reading the job from the end of the opening. The view-level tests
missed it (they set the token count by hand once); a scripted job through `run_tool_loop`, whose turn reports
`prompt_cached_count`, caught it. Fix (23e57bad7): past the token mark the fold also stops at 40 % of the
context, the view's bytes scaled by the tokens just measured. Rule: stop where the trigger is well clear, in the
trigger's own unit, and test the trigger through the loop that produces the measure.

## 2026-12-04 — Inkling's ubatch trades prefill speed for memory almost linearly; Light beside it is not worth it

Measured in an engine window (s4 progress file): Inkling 2 Mini Q8_0 at 256K reads a 16K real prompt at 161 tok/s
with ubatch 128, 124 with 64, 90 with 32. The compute buffer is linear in ubatch × context (6.8 / 3.4 / 1.7 GB), so
memory and prefill speed move together. Keeping Light resident beside Inkling on the 64 GB Mac needs ubatch 32:
44 % slower prompt reading on every job turn, to save a model swap that Inkling alone does not need. Keep
ubatch 128 and Inkling alone. A raw `/completion` prompt to Gemma 4 without its template ends at once: test a
chat model through its template (`/v1/chat/completions`) when measuring its generation.

## 2026-12-04 — llama-server's `usage.prompt_tokens` already holds the cached prompt; read `timings`

On llama.cpp b12649 (`tools/server/server-task.cpp`, `server-common.cpp` `server_slot_stats::to_json`) a
chat stream's last chunk carries `usage.prompt_tokens` = every prompt token, cached ones included
(`prompt_tokens_details.cached_tokens` repeats them), and `timings.prompt_n` = only the tokens read now,
`timings.cache_n` = the ones reused. The job's context size (`turn_context_tokens`) adds read + cached +
written, so a reader that takes `usage.prompt_tokens` as "read now" counts the cached prompt twice and
compacts far too early. Both the facade's Ollama frames and the direct wire's decoder (`ChatSse`) read
`timings` first and fall back to `usage` only without it; a test pins it
(`the_counts_come_from_timings_so_the_cached_prompt_is_counted_once`).

Also from building the direct wire: the Ollama wire's `outputbytes` adds 2 bytes (`[]`, Python's
`json.dumps(tool_calls or [])`) for every frame sent, heartbeats included, so it depends on how often the
facade beat. The direct wire counts what the model wrote; compare the two wires without it.

## 2026-12-04 — One raw line break in a tool call's arguments fails every later turn of the job

Inkling 2 Mini Q8_0 wrote a 14 KB `write_file` call whose arguments were escaped JSON except for two raw line
feeds inside one Rust string literal (quick bench 20261204T0157-inkling-q8, sys-wordfreq-threads-rust,
`transcript.json` message 7, char 11557). The engine kept the unparseable arguments as a string and sent them
back on every later turn; llama-server b12649 refuses such a request whole, at parse time, before reading the
prompt (HTTP 500 «Failed to parse tool call arguments as JSON … U+000A (LF) must be escaped», 0.02 s). The job
retried six times and ended `local_model_failed`. Reproduced on the live server with the stored arguments
(500) and with them repaired (200, 6,172 prompt tokens read).
Fix (225657117): `openai_stream::{arguments_value, arguments_text}` escape raw control characters inside JSON
strings; the job receives the object the model meant, and arguments past repair go back as
`{"arguments": text}`. Retrying an unchanged request that the server refused at parse time cannot succeed.

## 2026-12-04 — developer_api tests fail only in the full parallel lib run: a passed descriptor above the child's limit (session 2, fixed 2026-12-05)

- `test_allocation_failure_cleanup_and_first_recovery`, `d10_m2_sandboxed_api_cannot_bind_its_port_on_other_addresses`
  and the slow-probe test passed alone and failed in the full `cargo test --lib` run (7 of 7 runs): the
  sandboxed Node listened, wrote `READY`, then idled in `kevent` with the connection queued.
- Measured: with a 60 s startup limit the probe still got nothing after 59.8 s (stuck, not slow); in
  another run the probe was answered and the next request timed out (one accept, never woken again).
- Cause: `ffi::spawn` passed inherited descriptors with their host numbers, and the child's
  RLIMIT_NOFILE is 256. macOS refuses kqueue registration (EINVAL) for a descriptor at or above the
  soft RLIMIT_NOFILE. In the busy test process the lease's listener was numbered above 255. A sandboxed
  Python child given a listener at 400 reports `kqueue errno 22` (test
  `a_passed_descriptor_numbered_above_the_child_limit_can_be_watched_with_kqueue`, red 3/3 before).
- Fix: passed descriptors arrive in the child as 3, 4, … (`ffi::INHERITED_BASE`), copied in the
  parent above that range first so the dup2s never overwrite each other; `developer_api` passes "3"
  and "4" to the runner. `a_host_with_many_descriptors_open_still_serves` (holds 300 descriptors,
  real Node) failed `api_startup_failed` before and passes now. A product bug, not a test one: a host
  with more than 255 descriptors open had the same dead API server.
- Not the cause, ruled out on the way: the 1 s readiness-probe cap (fixed separately, 9bd01954f), nice,
  CPU starvation, sandbox denials, a scratch HOME (passes 3/3 alone with check.sh's isolated HOME).
- Lesson: when a child must use a descriptor with kqueue/poll, give it a low number; a limit you set
  in the child applies to the numbers you hand it.
- Running `cargo test --lib` by hand without check.sh's isolated HOME makes four `task_loop` tests
  panic at `guard_support` (the real support folder refused): the guard working; use the isolated
  HOME (scripts/check.sh lines 41-56) for any full run.

## 2026-12-04 — A route tested on a hand-made fixture missed that real jobs never wrote it (host workspace session, G4)

- `GET /jobs/{id}/commands` read the journals in the project folder whose `job_start` names the chat,
  and its tests wrote such a journal by hand. Every job of the new chat answered `{"commands": []}`
  (session 6c, live on a debug build): `job_runner::run`, which the chat v1 runner uses, never opened a
  journal; only the app's old path did (`runtime_env::run_job`: `defer_journal`, `open_journal`,
  `finish_job`). The first fix opened the journal but still showed `[]`: the `command` rows are written
  by the `journal::Journaled` workspace wrapper, which `runtime_env` gives the job and `job_runner` did
  not; without it the journal holds only `intent` and `result`, which `commands_of` drops. Both are in
  `job_runner::run` now, for jobs of a chat; bench and editor jobs (no chat) keep none, as before.
  Regression: `job_runner::tests::a_chats_job_keeps_a_journal_of_its_commands_named_by_its_chat` (the
  real `run` with a scripted engine: one `run_command`, its exit code and saved output read back).
- Lesson: when a read route depends on a file another component writes, one test must produce that
  file through the real writer, not by hand.

## 2026-12-04 — An isolated host wrote Arc's settings into the person's real support folder (host workspace session)

- `EARENDEL_SUPPORT_DIR` isolates a host (tests, the 0.6.0 sessions' debug hosts), but the
  settings files did not follow it. `Resident::support_dir` was `$HOME/Library/Application
  Support/Earendel`, so `developer_settings::current_path`, `arc_settings::path` and everything
  built on them all resolved from `$HOME`. That covers the Settings page's PATCH, the command
  approvals, the questions to the person and the chat bundle's `EARENDEL_ARC_SETTINGS`. The
  Capacità switches (`capabilities::this_mac`) and core's skill learning (`Ctx::from_env`:
  settings, learned skills, `SkillUsage`) also resolved from `$HOME`. Run with the person's real
  HOME, an isolated host could overwrite their Arc settings. The tests set both variables to
  scratch folders, so nothing showed it.
- Fix: one resolver, `resident_model::io::support_dir`. It returns `EARENDEL_SUPPORT_DIR` when set,
  else `$HOME`'s folder. `Resident::support_dir`, `cloud_gate`, `external` and `capabilities` use
  it; core's `skill_usage::support_from_env` mirrors it. Regressions:
  `host/tests/support_dir_isolated.rs` (an isolated host's PATCH and switch, nothing under
  `$HOME`) and `core/tests/support_dir_isolated.rs`.
- The same day, every other folder of the person's data was moved onto the same resolver:
  - memory and lessons;
  - connectors (state, key, the run ledger);
  - the chat's sandboxes and session search;
  - Open WebUI's data and `.env`;
  - the native project access key and the Projects fallbacks (`services`, `mcp`, `acp`,
    `developer_runtime`);
  - runtime diagnostics and the host's web-search key;
  - Verifica's reports (`earendel_verify::report::directory`), found later the same day when an
    isolated debug host with the guard on stopped at start on the real `Verification` folder
    (`verify/tests/isolation_guards.rs`).
  Each keeps its own variable first. The same regression test exercises them: it checks every
  resolver and writes the profiles and keys, and nothing appears under `$HOME`. Still from
  `$HOME`, on purpose: the desktop apps' own folders that connectors use (Blender, Unity), REA's
  tools folder (given a home by its caller) and the tables crate's cache
  (`EARENDEL_TABLES_CACHE`).
- Lesson: an isolation test keeps HOME and the support folder apart. With both pointing at
  scratch folders, a path that follows the wrong one still passes.

## 2026-12-05 — The live kit read every answer as empty: the window had been renamed

- **What happened.** The gate's picture and document cases on 0.4.0 b17 reported each answer as «» and
  the ready check failed on the 0.5.0 candidate, while the screenshots showed right answers.
- **Cause.** The work window is titled «‹session› / Earendel» once a session has a name; the kit's tool
  matches `--window` titles exactly, so «Earendel» found no window and every read returned nothing. A
  picture also shows as a thumbnail without its file name, so the kit's chip check never saw it although
  Open WebUI logged the upload.
- **Fix.** The driver resolves the real title (`livekit.Driver._title`); a picture counts as attached once its
  upload is logged (f73c7d0b3).
- **Also learned.** Heavy (Inkling 2 Mini) has no projector: a picture sent straight to it gets HTTP 500
  «image input is not supported». The chat's photo filter must keep sending every picture to `qwen3-vl:8b`
  (`VISION_CHAT` empty); checked on the candidate, 28–43 s per question with right answers.
- **Rule.** When a kit result contradicts its own screenshots, the kit is the first suspect: read what it
  looked up (`*-lookups.txt`, `*-chat-ax.txt`) before calling the product wrong.

## 2026-12-05 — Qwen4 «did not fit» 64 GB: the 55.7 GB came from the fallback formula, not the model

- **What happened.** The engine refused Qwen4 35B-A3B Q8_0 on 64 GB with «needs 55.7 GB». The first test ran
  with a raised reserve, and the premise «Qwen4 needs 55.7 GB» went into the decision notes.
- **Cause.** 55.7 GB came from `role_files::check`, the formula used when no llama-server is found. It counted
  the whole file as resident, including Qwen4's `per_layer_token_embd` (PLE) table: 11.5 GB that llama.cpp keeps
  mmapped on the host and reads lazily. Gemma 4 E4B has one too (3.0 GB). llama-server's own dry run
  (`check_measured`, router `/models` memory, device rows) gives 41.38 GB at 256K: 36.93 model, 3.64 context,
  0.80 compute.
- **Also.** `size_vram` in `/api/ps` is the engine's estimate (41.8), not a measurement. Wired memory is measured,
  but only from a clean baseline: the 48.6 GB at 256K did not start from one. Qwen4's template raises on
  `reasoning_effort: "none"` (it says «off»), so the slot probe failed until it tried «off». A split GGUF's
  file name ends in `-00001-of-00003`, so the quantization read from it came back empty.
- **Fix.** aab42c72c: the formula subtracts the PLE table (`gguf::host_table_bytes`), and the probe tries «none»
  then «off». 1652ab79a: catalog costs come from the dry run, and the split suffix is stripped before the
  quantization is read.
- **Rule.** Take a model's cost from llama-server's dry run, never from the fallback formula, `size_vram` or a
  wired figure without a clean baseline. When the engine refuses a model, first check which path computed the
  refusal.

## 2026-12-05 — A model can change level without a download or a migration

- **Fact.** A Hugging Face model's file sits at `models/offers/<repo>/<file>` with its SHA-256 marker
  (`HfFile::path`, `present`). Neither the caller name nor the level is part of that path. Setting choices are
  kept per level (`roles`).
- **So.** Moving Inkling 2 Mini from Heavy (`qwen3.6:35b-coding`) to Medium (`qwen3.8:27b`) finds the file that is
  already on disk, with no migration (test `the_levels_are_the_decided_models_under_the_names_callers_use`).
  Before the move, the plan picks per memory size were printed (working model, resident set, downloads) and
  compared with the picks after it: identical on 16–128 GB. Only the models that are not in use changed.
- **Watch.** A per-name override (`ctx` in model-engine.json, the `qwen3.8:27b` key) now applies to Inkling, not
  to Qwen3.8 27B. A stored chat that named Medium is answered by Inkling.

## 2026-12-05 — WKWebView rects already include body zoom; background clicks don't type into the shell (session 7)

- The page zooms with CSS `zoom` on body. In WebKit, `getBoundingClientRect()` already returns the zoomed size
  (a probe: a 100 px box at zoom 1.25 measured `[125,125,250,62.5]`). So the Browser slot's rect, in CSS px, equals
  window points, and the native child view needs no zoom correction. Multiplying by the zoom again would place it
  wrong.
- At launch the shell reads `/preferences` twice: once from the GET, once from the `preferences.updated` the
  carry-over sends. Any action taken on those values must happen once per value, otherwise a refusal is logged and
  acted on twice (1f8b4b798).
- Background computer-use (`app_*`) can press the Tauri shell's menus and click its web buttons. Its typing does
  not reach the web view's fields: the address stays empty. It also cannot press a global hot key, and a key
  posted to the app's pid (`CGEvent.postToPid`) does nothing while the app is not in front: ⌘N did not open a chat.
  Live checks of keys, Quick Entry and the Browser panel therefore need full-screen control. Plan them in one
  sitting with Giuseppe present.
  - But the accessibility API drives the web view from the background. Setting a field's `AXValue` updates React's
    state, so the composer's Send becomes active. Then `AXPress` on Send sends it. `AXPress` on menu items runs
    them, and `AXMenuItemCmdChar` and `AXMenuItemMarkChar` give each item's key and check mark. The test chats
    and the menu walk of the checklist (§8, §9, §11) were made this way (S7, 2026-12-05).
  - The Edit menu's actions (Undo, Copy…) go to the first responder. A background app has none, so they do
    nothing there. Test them in front.
- muda's `set_as_windows_menu_for_nsapp` (and the Help one) finds the copy of the submenu that hangs in
  NSApp's *current* main menu. Called inside `menu::build`, before `set_menu`, it found none. So rc.1's Window
  menu listed no windows, and had none of the items macOS adds (Fill, Move & Resize…). Register after every
  `set_menu` (dc8562e66).
- AppKit's own texts (the About panel's «Version», the open panel's buttons, the Edit menu's AutoFill,
  Dictation and Emoji items) follow the app's `AppleLanguages`, not the app's menus. The Swift app wrote the
  person's language choice there (L10n.swift `applyToSystem`). The shell must too, or Italian shows
  English system texts (d3e3ef87d).
- An isolated 0.6 launch on a test home with no `models` folder downloads the default models. It took 737 MB
  in a minute, and `EARENDEL_SHELL_SKIP_SETUP=1` did not stop the engine's own downloads. Link the real `models`
  folder into the test home, as `isolated-launch.sh` does.
- Foundation caps an `NSHTTPCookie`'s expiry at 400 days from now (RFC 6265bis), so an imported cookie that
  lives longer comes back with the cap; a test that compares the expiry must use a near date (found by
  `an_imported_cookie_is_foundations`, 2026-12-05).
- `HOME` alone does not isolate an app's macOS-side data. The Swift app also rewrites `language` and
  `onboarding-seen` in the real home.
  - `HOME` + `CFFIXED_USER_HOME` + `EARENDEL_SUPPORT_DIR` move the support folder, WebKit, Caches and
    HTTPStorages under the test home.
  - **They do not move preferences.** UserDefaults go through cfprefsd to the real
    `~/Library/Preferences/<bundle id>.plist`. An rc.1 copy with all three variables still rewrote Giuseppe's
    real `com.formray.earendel.plist` with its test chats' tabs (coordinator, 2026-12-05).
  - A test copy of an installed app must get its own `CFBundleIdentifier`, re-signed ad hoc.
  - Prove isolation by the domain's content (`defaults export <id> -`) and the file's hash, read again after
    quit, not by mtimes alone.
  - My own Dev Shell check passed only because it runs under another id and wrote no preferences in that
    run: a pass under a different id says nothing about the id that matters.
  - The 0.5.0's host port 47321 is fixed in its code.
- Foundation caps an `NSHTTPCookie`'s expiry at 400 days from now (RFC 6265bis), so an imported cookie that
  lives longer comes back with the cap; a test that compares the expiry must use a near date (found by
  `an_imported_cookie_is_foundations`, 2026-12-05).
- `HOME` alone does not isolate an app's macOS-side data. Preferences (cfprefsd), WebKit's website data,
  Caches and HTTPStorages follow the bundle id into the real `~/Library`. A copy of Earendel 0.5.0 run with
  only a test HOME writes the real `com.formray.earendel.plist` and the real chat page's WebKit storage. The
  Swift app also rewrites `language` and `onboarding-seen` in the real home.
  - Isolation takes `HOME`, `CFFIXED_USER_HOME` and `EARENDEL_SUPPORT_DIR` together, on the test home:
    0 real files changed (6c). The Dev Shell's WebKit and Caches went under the test home (S7).
  - Seen on 2026-12-05 with before/after snapshots of the real profile.
  - The 0.5.0's host port 47321 is fixed in its code.
- Foundation caps an `NSHTTPCookie`'s expiry at 400 days from now (RFC 6265bis), so an imported cookie that
  lives longer comes back with the cap; a test that compares the expiry must use a near date (found by
  `an_imported_cookie_is_foundations`, 2026-12-05).
- `HOME` does not isolate an app's macOS-side data. Preferences (cfprefsd), WebKit's website data, Caches
  and HTTPStorages follow the bundle id into the real `~/Library`. A copy of Earendel 0.5.0 run «isolated»
  with a test HOME still writes the real `com.formray.earendel.plist` and the real chat page's WebKit storage.
  Seen on 2026-12-05: a before/after snapshot during an rc.1 copy's run. A copy used for tests needs its own
  `CFBundleIdentifier` (re-signed ad hoc). The 0.6 shell's own support files follow HOME (snapshot: nothing
  in the real support folder changed).
- A session's scratchpad can be emptied during the day (2026-12-05 09:13: kit, builds and processes gone). Keep the
  launch kit small enough to rebuild in minutes. Start the host through the shell
  (`EARENDEL_SHELL_SKIP_SETUP` + `EARENDEL_SHELL_HOST_BIN`), not by hand.

## 2026-12-05 — Beside Qwen4 the documents model went on the CPU: the placement read another figure than the load (session 2)

- Symptom (0.5.0, engine.log): «qwen3-embedding-4b loads for a request (3.8 GB on the CPU; 0.0 GB
  read, 58.4 by macOS)», spawned with `--n-gpu-layers 0 --threads 4`; a 199 KB document (160
  pieces) took about 7 minutes to index. The memory plan held it (46.4 GB with Heavy at 41.4).
- Cause: `place_documents_model` decided with `fits(available_now, …)`, the strict figure alone,
  while the load itself is judged by `policy::fit`, whose room is the larger of the strict figure
  and macOS's own while swap is steady. The memory simulator (`tests/memory_sim.rs`, `Ev::Attach`)
  already placed it with `policy::fit`; the engine had drifted from it. Fixed in f6a46f039 with
  `facade::the_documents_model_is_placed_by_the_same_room_as_every_load` (live case → GPU,
  no unload; no room by either figure, or swap growing with no strict room → CPU).
- Why the strict figure was 0.0 (not changed): with swap ≥ 90 % full `available_gb` takes free +
  file-backed + purgeable pages, and the engine then takes the loaded weights off as file-backed.
  Measured beside a loaded Qwen4 Q8 (swap 8.6 of 9.2 GB, level 14 %): 49 GB wired, 2.8 GB
  file-backed, 0.1 GB free. Metal holds the weights wired, so they are taken off a figure that never
  counted them. It feeds every decision and Heavy's slots; correcting it needs its own measurements.
- Lesson: when two places decide about the same load, they read the same view through the same
  rule; a copy of the rule in a simulator does not protect the engine from drifting.

## 2026-12-05 — A server started in the foreground cost the job 10 minutes when the model spelled the flag differently (session 2, from the video session's root cause)

- Symptom (X video take x050rc1, 0.5.0-rc.1): Qwen4 35B-A3B at «high» called
  `run_command {"command":"node game/server.js 8787","background":"True"}`. The server printed
  «Star Catcher running at http://127.0.0.1:8787/» in its first second, and the job waited from
  19:23:06 to 19:33:11Z (journal seq 39/40/53; the command record says `background:false`).
- Cause, three things together: `dispatch.rs` and `developer_subagent.rs` matched only the string
  `"true"`, so "True" took the foreground path; `starts_dedicated_server` knew only
  `python -m http.server` and `php -S`; and only `COMMAND_WAIT_S` = 600 s ended the wait.
- The idle stop does not skip a run because it printed once: the sandbox counts quiet from the last
  byte of output, the last change in the run's CPU time or a process joining or leaving its group
  (`exec.rs`, `active_at`). So in x050 the server's processes kept changing in one of those ways (not
  checked which). A file server with no timers is stopped 300 s after its last request, in the
  foreground or once moved by the 600 s window; an explicit background run never had the idle stop.
- Cause underneath (founder review: «a newbie bug»): the flags were declared as the strings
  "true"/"false" (since 21054a244), compared case-sensitively, and any other value silently took the
  other branch. Fix: `background` and `stop` are JSON booleans in the schemas; `tool_arguments`
  checks every flag and enum argument of the tool tables (`developer_tools::argument_values`, read
  from the schemas) for the job and its helpers alike. A flag is JSON true/false, "true"/"false" in
  any case, or 1/0 (`jobs_py::flag_value`); an enum value in another case is that value; anything
  else is refused `invalid_argument_value`, naming what is accepted, before anything runs. The audit
  found one more silent branch, `try_input_variants` how ("Stdin" ran the command with the input
  neither as a file nor on standard input);
  `on`, notebook mode and cell type, delegate kind and plan status were already refused, and
  run_check's profile keeps its own check (the recipe profile is not in its enum). Tests:
  `a_flag_is_true_false_or_neither`, `a_flag_or_a_choice_outside_its_values_is_refused_naming_them`,
  `the_background_flag_is_read_in_every_spelling_of_true`, the helper refusal in
  `refusal_boundaries`; the fenced tool pins changed only in these two schemas.
- And the safety net: a foreground command that printed a loopback port, on which a process that
  began after it listens (lsof and the process start time, so the engine or a database it only names
  never counts), and that then printed nothing for `LISTEN_SETTLE_S` = 3 s, is moved to the background
  at once and its idle stop is lifted, like an explicit background server
  (`a_foreground_server_that_listens_is_moved_to_the_background_at_once` with a real node server:
  without the change it reproduced the take, «Still running after 10 minutes» at 607 s;
  `a_port_another_process_listens_on_does_not_move_the_command_early`,
  `a_run_whose_idle_stop_is_lifted_while_it_runs_is_not_stopped`).
- Known limit: a server that logs without pause (a request log under load, a tick printed every
  second) never goes quiet, so it still waits the 600 s window; a test run that starts a server and
  then sits silent for more than 3 s is moved, and is read to its end with command_status.
- Lesson: a model's argument outside a declared enum is not a refusal unless the host makes it one;
  otherwise it silently takes the other branch. Declare a flag as a boolean, check every declared
  value where arguments are read, refuse the rest by name, and do not let a safety net depend on
  knowing the runtime by name.

## 2026-12-05 — A scratch tree that borrows node_modules breaks check.sh's npm ci (session 6a)

- What happened: to work on the chat UI while check.sh ran on the trunk, a scratch worktree linked the
  trunk's `chat-ui/node_modules`. Its vitest run wrote `node_modules/.vite/vitest` in the same second
  check.sh's `npm ci` emptied that folder: `ENOTEMPTY ... rmdir .../node_modules/.vite/vitest`, then
  `eslint: command not found`, so `chat-ui-install` and `chat-ui` failed (check-rc2-06d3be51a.log).
- Fix: the check run was stopped, `npm ci` restored the trunk's modules, and the scratch tree got its own.
- Lesson: a scratch tree runs `npm ci` into its own `node_modules`; never link another tree's while a
  check or build may run there (vite and vitest write caches inside `node_modules`). Same rule as cargo
  targets (temp worktree, own target).

## 2026-12-05 — Copying a live SQLite database and its -wal as two files can tear; read it with VACUUM INTO (session 2)

- What: the first-start import of a 0.5 install's Open WebUI chats (16311afe5) copied `webui.db`
  and `webui.db-wal` with two `std::fs::copy` calls while Open WebUI, started by the same host, may
  write and checkpoint them. On macOS each copy is an atomic clone, so the tear sits only in the gap
  between the two: 0 of 20 runs tore with no gap, 8 of 20 with 50 ms between them
  (`PRAGMA integrity_check`: "wrong # of entries in index sqlite_autoindex_chat_1"). A torn copy can
  open cleanly with fewer or broken rows, and the import recorded it as done.
- Fix (3f0b3f607): a read-only connection, URI `mode=ro&readonly_shm=1` (the database, its `-wal` and
  `-shm` stay byte for byte, measured on the 0.5.0-rc.1 test profile), writes `VACUUM INTO` a
  snapshot: one consistent state, its chat count checked against the source's before and after.
- Correction (2026-12-06, rc.4 on Giuseppe's Mac: «unable to open database file», no chats): `readonly_shm=1`
  cannot open a WAL database that nothing holds open, the state 0.5 leaves when it quits: no `-shm` and
  `-wal` exist and the connection may not create them. Every test and the live clone read a source with
  those files present (a writer open, or a copy of a running profile). Plain `mode=ro` reads it (SQLite
  creates the two empty side files; the database's bytes stay). Test the state the person's Mac is
  really in: an app that quit. Regression: `a_closed_wal_database_as_0_5_leaves_it_comes_over`.
- Also learned: a chat may only count as imported once read back, and a run with failed chats is
  not done (it ran again never: 16311afe5); ids given at random per run break references between
  chats when a run stops midway (derive them from the source id).
- Test trap: `GET /conversations` pages by 50; a test counting through it saw 51 of 93 and looked
  like a tear. Count through the store.
- Evidence: host/crates/chat/tests/import.rs `a_source_written_while_it_is_read_comes_over_consistent`
  (writer invariant + integrity_check); live run on a clone of release-050-rc1-home: 9 of 9 chats,
  18 messages, 7 files, second run 0 added, source hashes unchanged.

## 2026-12-05 — The chat model's lead-in before a job promised a game the job did not make (session 2)

- What: Giuseppe asked 0.6.0-rc.1 «ottimo mi realizzi un giochino veloce con three.js? scegli tu cosa»
  (6c's copy, chat a58255b8…, job 4a1b6707…). qwen3.6:35b-coding wrote in 9 s, before `start_project`:
  «…**"Orbital Dash"**… devi Collectare anelli luminosi avoiding le mine orbitanti. Scritte 4 righe di
  comandi, particella dopo particella. Lo lancio subito.» The job made «Monete dal Cielo» (works, 299 s).
- Cause: Automatico gave this request «spento» (`automatic_level`: no attachments, no earlier job), so
  the lead-in was written with thinking off; nothing told the model the job decides the contents, and
  with «scegli tu» it chose. The job never reads that text: it is given the person's request (its
  brief's goal is the request word for word). The folder was named `slug(task)`, the model's own
  15-word `task`, so it carried the invented game (three-js-mini-game-pilot-a-ship-orbiting).
- 0.5 had no such text: the chat showed the host's «Preparo il progetto locale.» while the job
  started, and named the folder `progetto-<hash of the message id>`.
- Fix: the round that calls `start_project` ends with the host's line instead of the model's text (after
  what earlier rounds said); the folder is named from the request; the system prompt says to call it
  without writing first. Test: host/tests/chat_job_lead_in.rs replays the recorded turn (red before).
- Lesson: a model's words about work another component will decide are a promise nobody keeps; let
  the component that decides report it.

## 2026-12-06 — ⌘= did not zoom on «Italian - Pro»: AppKit rewrites menu keys when the menu is installed (session 7)

- Seen in the full-screen key walk on the 0.6 shell: neither ⌘= nor ⌘+ zoomed, while ⌘− and ⌘0 did. The menu
  showed Zoom In as ⌘* and Help as ⌘⇧'. muda sets the key equivalent to the character itself («=», «/»), but
  AppKit's automatic key-equivalent localization (macOS 12+) rewrites the item's `keyEquivalent` itself to the
  key position on the current layout as soon as the menu is installed. So, read after `set_menu`, the property
  was already «*». A first fix that searched the items by muda's key found only ⌘− and ⌘0 («menu keys: 2 of 4»).
  It has to search by title.
- The Swift app had paid for this already (AppShortcuts.swift `literalDefaults`, final26): it turns localization
  off for ⌘= ⌘− ⌘0 while they keep their default keys, adds a hidden ⌘+ item (`allowsKeyEquivalentWhenHidden`),
  and shows Help as ⌘? (`characterDefaults`). The shell now does the same after every `set_menu`
  (core `shortcuts::literal_ids`, platform `literal_menu_keys`).
- «Quit and Keep Windows» (⌥⌘Q) is AppKit's alternate of its own `terminate:` item. The shell's Quit runs the quit
  sequence, so it is not AppKit's, and the alternate has to be added (core `menus::ALTERNATES`).
- Checked by reading `AXMenuItemCmdChar` in EN and IT: Zoom In ⌘=, Help ⌘?, Quit and Keep Windows ⌥⌘Q. The keys
  themselves need the full-screen slot, because background key events never reach a menu.
- Quick Entry over a hidden Earendel: Tauri's `set_focus` activates the app, which unhides every window. The Swift
  panel was non-activating. The shell now orders the main window out while the panel is up, and after
  Esc/close puts it back at the back and hides the app (core `quick_entry::main_window_after`).
- Two test copies of 0.6 on one Mac both register ⌃⌥Space, and one press opens both panels. Run one 0.6 copy at a
  time when testing Quick Entry.
- The 0.6 rc.1 copy that «quit by itself» at 23:50:08 during the slot did not crash: there is no crash report, its
  log shows the normal quit sequence, and the system log has `Earendel[4141] (AppKit) perform action for menu item`
  3.7 s after WindowServer made it the front process (23:50:04.38). So something chose Quit or pressed ⌘Q while it
  was in front. It was not the ⌃⌥Space handler, and not S7's ⌘Q at 23:47:58, which went to S7's own copy. The
  shell's log did not say which way a quit came from; now every quit logs «quit: asked by …» (the menu, the
  close button, macOS, the page, the last window).
- 2026-12-06, rc.4 check: test_leaderboard_aider_polyglot passed in every worktree and failed every time in the
  release build's checkout on `/Volumes/M2 990 PRO/…`. The test passed `--runner f'{sys.executable} {FAKE}'`, the
  adapter splits it like a shell (`shlex.split`), and the space cut the path, so the fake runner never started (exit 3,
  «harness error», hidden by the test's redirect_stdout). A command-line string built from a path is `shlex.join`ed,
  and an assertion on a captured run prints what the run printed.
## 2026-12-06 — A deferred level waited the whole room window with nothing answering

- rc.4 on Giuseppe's Mac: at launch another engine held Qwen4 (41 GB), so Heavy's preload was deferred
  («needs 41.2 GB free and 7.6 are left … it loads by itself once it fits») and setup stayed at «Models».
  That engine unloaded at about 01:24 and `memory_pressure` showed 81 % free; at 01:26 the app was
  restarted and engine.log had no «loaded again» line.
- Cause (most likely; the log has no timestamps, so a second blocker is not ruled out): the reaper does
  recheck every 5 s, but `policy::Settle` counts the lowest room of the last `ROOM_WINDOW` (120 s), so
  freed memory could not count for two minutes. The window exists for final27s (room free for a moment
  while «Riavvia ora» restarts the apps); it also held a level nothing stands in for.
- Fix: while no chat level is loaded and a kept one is not (`level_waits`), the lowest of the last
  `WAITING_WINDOW` (15 s, three readings) decides; every other load keeps 120 s. Tests:
  facade.rs `a_deferred_heavy_loads_by_itself_once_memory_frees` (red with the 120 s window),
  `a_deferred_heavy_does_not_load_on_memory_free_for_a_moment`, memory_sim.rs
  `a_waiting_level_counts_room_once_a_few_readings_held_it`. Fake router only; not yet seen live.
- The free-memory figure (`memory::available_gb_with`) already counts what macOS gives back, not
  «free» alone: the larger of macOS's own level (`kern.memorystatus_level`, the per cent
  `memory_pressure` prints, times the RAM) and vm_stat's free + inactive + speculative + purgeable
  pages. Only with swap almost full (≥ 90 %) does it take the stricter free + file-backed + purgeable.
- Every engine stop in engine.log says «the stop did not end within 5 s (a load or a download was
  waiting)» (35 of 35): that line is not evidence of a held request.

## 2026-12-06 — A live preview must read the project as the page asks, node_modules included (6a)
- rc.4, Giuseppe: a three.js job (NEON HORIZON) delivered a page whose importmap points at
  `./node_modules/three/build/three.module.js`. The live preview served a snapshot of the
  *listed* files, and the listing skips `node_modules` (artifacts.rs `SKIPPED`), so three never
  loaded and the page would have stayed black even when it opened. The model had also opened
  `http://127.0.0.1:8123` with its own `npm start` server, which the job stopped: the link in its
  summary led to a dead port.
- Now `earendel_sandbox::web::Server::start_private` takes a reader: each requested path, cleaned
  (no hidden segment, no `..`), is read from the project folder without following links
  (`dir_fd` → `subdir` → `open_file`, one link, ≤ 32 MiB). `check_web`'s snapshot server is
  unchanged. A loopback link in a page job's card opens the same live preview at the same path.
- Not found: why the card's button did nothing in the signed shell. In a plain browser the same
  button on the same build opens the page; driving the shell needs computer-use approval at the Mac.
- Test trap: the live slot is one global; tests that start a preview must take turns (`live_turn()`),
  and a test reading a PNG through a TCP answer must not use `read_to_string`.

## 2026-12-06 — The report needs the host's result sentence; a test host on the person's engine loads embeddings (6a)

- 0.5's report opened with the host's sentence (`delivery_headline` plus `delivery_parts`: «Fatto.» and
  what was made and how to open it, owned.rs). The 0.6 contract carries only the model's
  `finish_summary`, which can be a bare file name: a 23 s three.js page job on Qwen4 delivered
  `summary == "index.html"`. The UI can fold the report as 0.5 did (JobCard, 4cfbe84fe), but the
  result sentence must come from the host (`Delivery.headline`, asked of S2).
- «Thinking · N s» counts from `turn.started`. The host timed the folded «Thought for…» from the first
  reasoning token: live it said 1.8 s where the line had shown 3 s, and 1.3 s against about 2.5 s. The
  first round now counts from the turn's start (`turn()`), a later one from its send; a fake engine
  that waits 1.5 s before thinking proves it (tests/chat_think_time.rs: 0 ms before, ≥ 1500 ms now).
- `cargo build -p earendel-host` builds the library only. The `earendel-host` binary belongs to
  `earendel-verify` (`cargo build --bin earendel-host`); two live checks ran on a stale binary before
  its date gave it away.
- A delivered project's ZIP is queued for document search: the indexer (`documents::start_indexer`,
  `EngineEmbedder`) embeds its text through the engine. The three.js job's `progetto.zip` (239 KB, with
  `three.min.js`) kept the engine busy for minutes after delivery and loaded `qwen3-embedding:4b` beside
  the person's model; a host restarted while it was still `pending` starts it again. Seen on a test host
  pointed at the person's engine (unloaded at once); the same queue runs in the app after every job.

## 2026-12-06 — «Open the delivered page» left the shell's Browser empty: two causes, neither in the host (session 7)

- Seen on rc.4 (Giuseppe): the Browser panel opened, its address bar stayed empty, no page. Reproduced on an
  isolated copy of the signed rc.4 with NEON HORIZON's project and job copied into its own chat.db, read through
  the accessibility tree (no screen control). The host answered and the page loaded: the native view held
  «NEON HORIZON · vaporwave», PUNTEGGIO 0.
- Cause 1, the view outside the window: the window spanned x 0–1280, the view sat at x 1281 (351×710, the
  panel's size). `NativeSlot` measured its box once at mount, while the side panel was still sliding in from
  the right edge (`Collapse`, 220 ms). A slide moves the box without resizing it, so neither `ResizeObserver`
  nor `resize` fired again. Fix: the slot places the view again at the end of every slide (`SLID`).
- Cause 2, the chat heard nothing from the shell: a second press, with the panel already listening, still left
  the address empty. Tauri 2.11.5's `get_webview_window(label)` answers None once the window holds a second
  webview (`Window::is_webview_window` wants every webview of the window to carry the window's label; same rule
  for a command's `WebviewWindow` argument). With the Browser's view open, the shell's 23 lookups of "main"
  went silent: page events, menu commands, the quit question, focus on a notification, sheet parents, the
  title-bar double-click. Fix: `main_page` (`get_webview`) and `main_window` (`get_window`) everywhere; a test
  holds a window with the Browser's view on Tauri's mock runtime, and a scan refuses the old lookup.
- Why a plain browser on 5178 worked: there is no native view there (the panel shows an iframe), so neither
  cause can happen. A shell-only path needs a shell-only check.

## 2026-12-06 — A bridge method declared and never defined looks like «not in the app» to the page (session 7)

- Seen in the rc.5 shell walk (EN and IT, isolated copy, accessibility tree): the introduction's «Yes, have a
  look» showed only the «ALL» list, with Notion and Blender installed. `shell/bridge.d.ts` declared `scanMac`,
  but `window.earendelShell` never defined it and no `scan_mac` command existed. The page asks
  `shellCall("scanMac")`, gets undefined and quietly takes the shell for one without the feature; nothing failed,
  so no test noticed. The browser walk could not see it either: there `earendelShell` is absent by design.
- Rule: every method of `EarendelShell` and `ShellBrowser` is defined in the injected script, and every command
  that script calls is in build.rs, `BRIDGE_PERMISSIONS` and `capabilities/local.json`
  (`every_method_of_the_bridge_contract_is_in_the_page`).
- Also learned: a copy opened with `open -n --env …` runs as a launchd application job, as from the Finder; there
  Settings › Language › «Restart now» (Tauri's `restart()`, which spawns the app binary as a child, then exits)
  still opened the new copy in 2 s: parent launchd, the old job's process group, the same isolated environment.
  0.5 had seen its `Process` waiter die with the job (packaging/Relaunch.swift). Measured once, macOS 27; why the
  two differ is not established.

## 2026-12-09 — Most of the host's steering was added for one case each

- **Fact.** Of the ~25 steering items in the developer job (inventory: docs/research/harness-rules-inventory.md),
  most came from one failed job each (a spinning top, a JPEG renamer, a board-games job, collaudo-f72833bb), and
  two only from other agents' designs (the plan from Claude Code, the reflect note from OpenHands). No commit
  or PROGRESS entry found records an A/B of one of them on its own after it landed (searched by constant and
  sentence; not exhaustive); together they make the opening longer and add text to tool results.
- **So.** Each family is now a switch with today's default, and `EARENDEL_RULES_OFF` lets the quick bench run an
  arm without any of it. A rule is kept, changed or turned off only by an A/B on the same model and tasks, k ≥ 3.
- **Watch.** The bench runner never reads developer-settings.json: every new switch needs an environment variable
  that the job crate reads, or the bench cannot measure it.

## 2026-12-09 — A text swap must be tested in the order it is applied; a per-turn line rides on the newest tool result

- **Swaps.** The Open, Strict and guide variants are `str::replace` folds (`OPEN_PASSAGES`, `STRICT_PASSAGES`,
  `OPEN_SKILL_PASSAGES`, `OPEN_TOOL_WORDS`). The earlier checks looked for each source in the raw text, which
  misses a swap whose source an earlier swap of the same fold ate, and the `||` over the shell and no-shell
  instructions hid a passage lost from one of them. `developer_tools/passage_tests.rs` folds as the job does and
  pins which instruction each Open swap changes (shell 0–3, no-shell 3–5). None was broken on 2026-12-09. Two
  traps the first version of the test fell into: `observe_app` is taken out of `tools()` into
  `WINDOW_OBSERVATION` and its words are swapped only when restored per job; the no-shell text already names the
  offline mirror, so the Open Python swap is the shell job's only.
- **Per-turn line.** `host_note` appends to the newest tool result, but with none it pushes a new user message,
  which makes Qwen's renderer reread the prompt (M1.15). A line meant for every turn (the turn clock) must append
  only to a tool result the turn sends for the first time, before the view is built, and skip the turn otherwise;
  then each view is the previous one plus new messages (test
  `the_turn_clock_rides_on_the_newest_tool_result_only_when_on`).
- **Bench switches.** The bench runner builds `ClassAttrs::default()` and never reads developer-settings.json, so
  a Settings switch reaches a bench job only through an environment variable read in that default; the app's
  `configure_job` lets the variable win when it says on or off.

## 2026-12-10 — Git: what a merge and an import must not assume

- **A merge must refuse an untracked file on the side merged from.** `git status --untracked-files=no` is the
  right «dirty» test for the side merged *into* (git keeps untracked files there and refuses if one would be
  overwritten), but on the lane a new file not yet committed is work that a merge silently leaves behind: git says
  «Already up to date» and exits 0. Live walk: README.md written by a lane job was «merged into main» and main did
  not get it. Also refuse a lane the target already contains (`merge-base --is-ancestor`), or the person is told
  «merged» for nothing (test `a_lane_with_only_new_untracked_files_or_nothing_new_is_not_reported_as_merged`).
- **`git merge-tree --write-tree --name-only --no-messages <ours> <theirs>`** (git ≥ 2.38) answers «would this
  conflict, and where» without touching either checkout: exit 1 and the conflicted paths after the tree id.
- **The chat's undo knew only `Projects/chat/<name>`.** Every job in a project the person added (copied or in
  place) was `workspace_refused` from the chat; nothing tested it because the tests made their projects in
  `Projects/chat`. A new folder shape needs a chat review/undo test of its own
  (`chat_git_lanes.rs`, the added-repository part).

## 2026-12-10 — An isolated app copy still starts its engine and may download models

- `shell/dev-checks/isolated-launch.sh` with `EARENDEL_SHELL_SKIP_SETUP=1` and `EARENDEL_OLLAMA_URL` set still
  started the copy's own `earendel-engine serve` (on 11434, the port in the real `engine-port` file) and a
  `llama-server`, and a setup step downloaded about 17 GB of weights into the copy's support folder. For a walk
  that must run no model, run the bundle's `earendel-host` alone with an isolated HOME and support folder and a
  fake engine, and open `/earendel/chat/` with a session ticket (`POST /session/ticket`, chat-protocol §2.1).
- **Stop processes by exact PID read from the command line, never by a name in a traffic list.** During this walk
  `nettop` showed `earendel-engine` and `earendel-setup` and I stopped them as mine: they belonged to another
  session's release walk on another disk. `ps -o command= -p <pid>` before every kill.
- An undo or redo changes files without a turn ending: whatever refreshes «on job end» must also listen to
  `job.undone`/`job.redone`, or it shows the files that are gone.

## 2026-12-11 — Two catalog models can share one router id; a «what if chosen» trial must count the loaded one as leaving

- Qwen4 35B-A3B and Qwen3.6 35B-A3B MTP are both served as `qwen3.6-35b-coding`. Settings «adesso» for the MTP row ran
  the memory trial with that id marked unloaded, so Qwen4's 45 GB never counted as freed and the row said «adesso non
  entra» while choosing it would have replaced Qwen4 (rc.20 gate). Fix 9ef85b84e: the trial keeps the loaded model
  under an id of its own, as a loaded model that may leave. Any per-model memory answer keyed by router id has the
  same trap. Evidence: `host/crates/engine/tests/facade.rs`
  `the_models_page_counts_the_loaded_level_as_leaving_for_a_choice_of_the_same_level`.
- A test world must be one where the answer is true: at 12 GB free the MTP model does not fit even with Qwen4 gone
  (12 + 29 − 2 < 43.3), so the first version of that test failed with the fix too. Work the arithmetic before
  blaming the code.
- Playwright drives the copy's server in its own Chromium, not the app's WKWebView: a real ⌘V or a Finder drag cannot
  be sent (simulate `ClipboardEvent`/`DragEvent` and say so), and its localStorage is not the app window's.

## 2026-12-11 — macOS keeps paging out for seconds after a model is «loaded»; a calculator answer drops engine notes

- The swap guard took growth from the engine's own loads for outside pressure. Measuring from the moment the router
  says a model is loaded was not enough: in four live loads swap still grew +0.99, +0.53, +0.44 and +0.19 GB within
  2-6 s after «loaded» (rc.20 gate, upgrade from rc.18; Qwen4 reloaded with its projector at 96K on the +0.53, read as
  0.504 GB against a 0.5 threshold). Fix da4a86afd, then cf79b7d4d (coordinator's decision): no growth counts for
  `pressure_settle` (60 s, the grace memory pressure already had) after the engine's own change; a load planned inside
  that grace is not guarded. Two more upgrades on the final build landed at 256K without reaching the threshold, so the
  fix is proven by the replay, not live. Evidence: `load_window.rs` `swap_still_pushed_out_seconds_after_the_router_says_loaded_is_the_loads_own`
  replays the live series. A test whose numbers come from the same assumption as the code (73c86a980's tests) cannot
  catch this; replay the measured series.
- One live run that lands on the right window proves nothing about a threshold bug: two of the four runs stayed under
  0.5 GB by chance. Read the swap series around the decision before calling a run a pass.
- `sysctl vm.swapusage` is in binary MiB; the engine turns it into decimal GB (`memory::swap_gb_in`).
- The host's outlet replaced the whole answer with a value the calculator verified (`chat_tools/src/outlet.rs`), so
  an engine note in front of it (window, download) was lost; fixed in 7b8151c2c (the engine's `_…_` lines stay). Test a
  note with a question that is not a calculation too.

