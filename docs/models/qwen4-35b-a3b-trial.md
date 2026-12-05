# Qwen4-35B-A3B: trial plan (2026-12-04)

Branch `ai/llama-v111-qwen4` (from `ai/050-integration` 8a51aadb3). Not for 0.5.0: its gate stays on Inkling 2 Mini
Q8_0 with llama.cpp b12649. If Qwen4 wins on measurement, it enters as a catalog option after that.
Founder rules that apply: Q8_0 by default; capability first, speed never decides; on 64 GB one model must suffice;
context never below 256K; timings on the 128 GB Mac (Giuseppe, 2026-12-04), memory at 256K on the 64 GB M2.

## 1. Sources (pinned)

`ggml-org/Qwen4-35B-A3B-GGUF` at commit **06c1bf24df22f0045948928730f4ac8169a81f30** (re-upload 2026-12-04 13:45 UTC;
the `-old` repository is not used). Apache-2.0. Saved to
`/Volumes/M2 990 PRO/Earendel-models/ggml-org--Qwen4-35B-A3B-GGUF@06c1bf24/`, each file with a `.sha256` marker
written only after its hash matched (download log: session scratchpad `dl-qwen4.log`).

| File | Bytes | SHA-256 |
|---|---:|---|
| Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf | 10,948,032 | b03df4acf9c15005f646f0fe5800e08f6612d8e91542037c5efec740752afe97 |
| Qwen4-35B-A3B-Q8_0-00002-of-00003.gguf | 42,619,392,576 | 3c4409015f3c39342f41797094ba5d0789c4001c8cf5ad0162292f9737146ff7 |
| Qwen4-35B-A3B-Q8_0-00003-of-00003.gguf | 6,373,625,248 | 1711040e2f336c3772a028c25efd184327278ee07461ae4f2e913da883f15a8d |
| mtp-Qwen4-35B-A3B-Q8_0.gguf | 2,006,806,176 | 665a2bdff3350c3fece326cb27c93d181ef1a24eeaf7490cc07b9127714ab0e4 |
| mmproj-Qwen4-35B-A3B-Q8_0.gguf | 614,194,208 | a9a7a9f782a7865bf7df063814d0c7914d4c726979c397f9bcad7bd8a79cc491 |

Weights 49.0 GB (10^9) in three parts, plus MTP 2.0 and mmproj 0.6: 51.6 GB on disk.

**What the header says** (part 1, read 2026-12-04, no inference): `general.architecture = qwen4exp` (llama.cpp's name;
the maker's config says `qwen4_moe`), 40 blocks, MoE 256 experts / 8 used (expert FFN 512, shared 512), embedding 2048.
Hybrid: 30 recurrent layers (SSM state 128, inner 4096) and 10 full-attention layers (`full_attention_interval = 4`),
each with 16 heads, **2 KV heads of 256**, and a QSA indexer (4 heads × 128, top-k 2048, keys pooled by 4).
Hyper-connections: 4 streams, low rank 256. One PLE layer (block 1): 3-gram hash embeddings, 16 heads of ≈10M rows ×
128 (≈20.5 B parameters), which llama.cpp reads lazily (`TENSOR_READ_LAZY` in `src/models/qwen4exp.cpp`).
Trained context 1,048,576. Sampling defaults in the file: temp 1.0, top-p 0.95, top-k 20.

**Reasoning control** (`tokenizer.chat_template`, 11,670 chars): `reasoning_effort` ∈ `off`, `low`, `high`
(default), `xhigh`; `enable_thinking` true/false (false = `off`, a conflicting pair raises). `preserve_thinking`
defaults to **true**: earlier turns' reasoning stays in the prompt. That makes the history, prefill and KV grow
faster than Inkling's. Tool calls use the Qwen3-Coder XML form (`<tool_call><function=…><parameter=…>`), parsed by
`common/parsers/qwen3-coder.cpp` (changed by PR 33626).

## 2. Engine: llama.cpp b12977 (v1.1.1)

PR 33626 «model: qwen4» was merged on 2026-12-03 at 18:18Z as 74e7f446. The first nightly containing it is b12969. The
first **official** release containing it is **v1.1.1** (tag object 731c0117 → commit
1579b02545274244eb159d204218d8dfab37baf0), whose macOS build is nightly **b12977**:
`llama-b12977-bin-macos-arm64.tar.gz`, 17,066,377 bytes, SHA-256
`3eca6041c3a4e1a42c56136c34b88c55f5dc52028b8947f3e688548de1d7b1c9`. GitHub's digest and a local `shasum` agree.
v1.1.1 has no assets of its own; its notes point to b12977.

Pinned on this branch (commits c9f16508d, 24ffe1464):
- `scripts/bundle-llama-cpp.sh`, `LLAMA_CPP_*` in `host/crates/engine/src/lib.rs`, and `components.tsv`;
- the llama.cpp rows in `files.tsv` and `macho.tsv` (distribution label only);
- a new test, `tests/test_llama_cpp_pin.py`, which checks that the script and the engine name the same release,
  commit and archive.

`macho.tsv` still holds b12649's Mach-O versions and section hashes: `packaging/release_inventory.py`
regenerates them from the first app built here, and `release-mac-app.sh` refuses a release until they match.
The Rust tests were not run, because the gate owns the M2 tonight; they only change version strings.

**What changed between b12649 and b12977** (328 commits, `compare/1f8baae2...1579b025`). These are the changes that
can touch Inkling 2 Mini or Gemma 4 here (Metal, M2 Max, router mode, q8_0 K cache, flash attention, one slot):

| Area | Commits | Risk for us |
|---|---|---|
| Inkling 2 graph | #32855 and #32948 (mix/control with fewer ops), #33053 (indexed bias), #33186 (tau after the embeddings) | Numerics and speed of today's Heavy change. Rerun the quick bench; a score drop is a blocker. |
| Inkling 2 chat parser/grammar | #32833 | Its tool calls are parsed differently. This could fix the HTTP 500 «tool call arguments as JSON» seen in the baseline, or break it differently. Check `sys-wordfreq-threads-rust` first. |
| Inkling 2 speculative decoding | #33073 (DFlash2 head), #32218 (DSpark) | A possible speed-up for Heavy, with no draft file pinned yet. Out of scope here; note it for a later measurement. |
| Inkling 2 vision | #32940 (clip `l2_norm`) | `view_image` with the Inkling mmproj: try one image. |
| Metal NVFP4 | #32825 (Metal NVFP4 support), #33062 | unsloth's UD-Q4_K_M Inkling (experts in NVFP4) might now run on Metal. The 2026-12-03 finding («no Metal-runnable Q4_K_M») was for b12649 only. |
| Metal scheduling | #32947 (graph committed in chunks), #33175, #33217, #33189, #33034 | Speed on the M2: measure, don't assume. |
| Flash-attention API | #32740, #33178, #33016 (bias), #33534 (quantized FA kernels removed for head sizes not divisible by 32) | Inkling heads are 128 and Gemma 4's are 256/512 (read from the files), so #33534 does not apply. |
| KV cache | #33382 (graph node budget for KV rotation with **quantized K/V**), #32309 (SWA cells shared across sequences) | We run `cache-type-k q8_0`, and Inkling and Gemma 4 both use SWA. Watch long contexts (context shift) and the Light + Heavy pair. |
| Server prompt cache | #32828, #28992 (skipped cache lookups), #30997, #33373 (checkpoint replay at temp 0) | Cache hits may change. The baseline's 81–97 % is the reference. |
| Server API | #31564 (named tool choice), #31862 (`--json-schema` with reasoning), #33439 (alias), #33391/#33367 (built-in shell tasks) | We don't use the built-in tools. The `/v1/chat/completions` shapes we use are unchanged on paper. Check against `host/crates/engine/tests/fixtures/llama-sse/`. |
| Libraries | ggml 1.2.0: `libggml*.1.2.0.dylib` behind `.1.dylib` links, and `libllama.1.1.1.dylib` | The bundle script copies by `@rpath` name with `cp -L`, so this should work. The first build confirms it (the script's own `--version` check). |
| Gemma 4 | #33275 (12B size label only) | Nothing functional is listed. Run Light routing (68 cases) and one Medium job. |

## 3. What Earendel needs before Qwen4 can run in the app

1. **Split GGUF.** `catalog::HfFile` is one file, and the download marks and hashes one file. Qwen4's Q8_0 comes in
   three parts, which llama.cpp loads by itself when it is given part 1 and the other parts sit beside it. Two choices:
   - **(a)** An `HfFile` with parts: each part is pinned, resumed and hashed, and the engine is given part 1.
   - **(b)** Merging with `llama-gguf-split --merge` gives one file, but with our own SHA-256 instead of the source's.

   Recommendation: (a), because provenance stays the source's own hashes. **Done on this branch:**
   `HfFile::parts`, `Entry::hugging_face_split`, `Entry::parts` and `Entry::hf_files`, with downloads,
   resolve, verification and protected files covering every part (test
   `a_split_gguf_level_resolves_only_with_every_part_and_loads_from_the_first`).
   «Usa per» on part 1 now counts every part (`gguf::model_bytes`, test `a_split_gguf_is_checked_with_all_its_parts`).
   Before this it counted only part 1's 10.9 MB, so the memory plan would have taken a 49 GB model for a few
   megabytes. For the first trial, a **role file** whose
   `gguf` is the absolute path of part 1 on the external SSD needs no catalog change. Check that `facade.rs`
   (role-file path, size and memory reading) accepts a split file, with a test first.
2. **Thinking family.** `earendel-core/src/thinking.rs` has no `qwen4exp` family. Add one line: architecture
   `qwen4exp`, control `Effort { off: "off", values: low, high, xhigh }`. Record the `off_floor` (thinking tokens
   still written at `off`) once measured. The default is the template's `high`. Keep only the levels measured on
   this Mac, as for Inkling and Qwen3.8 on 2026-11-29. **Done:** the `qwen4` family, on/off only until the levels are
   measured (test `qwen4_is_turned_off_with_the_effort_its_template_accepts`). Without its own line, the template
   reads both variables, so the family would fall back to `Both`, whose «off» sends `reasoning_effort: "none"`, which
   Qwen4's template raises on.
3. **MTP head.** The engine runs a separate head with `spec-type = draft-mtp` and `spec-draft-model` (preset.rs).
   `gguf::is_mtp_head` decides from `<arch>.nextn_predict_layers` and the lowest block in the file. b12977's
   `qwen4exp.cpp` builds the MTP block (`layers[il].nextn`, eh_proj, enorm/hnorm, `hc_head_norm`). Whether ggml-org's
   `mtp-Qwen4-35B-A3B-Q8_0.gguf` passes `is_mtp_head` is read from its header once downloaded (§6). Whether drafts
   are **accepted** can only be measured: llama-server's draft acceptance in `llama-server.log`, run with and
   without the head.
4. **Memory accounting.** `gguf::kv_bytes_per_token` counts only full-attention layers through
   `full_attention_interval`, which fits this model (10 of 40). The indexer keys, recurrent states and PLE are
   not in that formula: the measured cost replaces the estimate.

## 4. Memory at 256K on the 64 GB M2 (estimate, to be measured)

| Part | Estimate | Basis |
|---|---:|---|
| Weights resident (without PLE) | ≈ 27 GB | 49.0 GB of files minus the PLE table (≈ 20.5 B values, ≈ 21.8 GB at Q8_0), lazily read |
| MTP head | 2.0 GB | file size |
| KV cache at 262,144 | ≈ 4.2 GB (K q8_0, V f16), 5.4 at f16 | 10 layers × 2 KV heads × 256 × (K + V) per token |
| Indexer keys, recurrent states, hyper-connection compute | 2–4 GB | not computable from the header; measure |
| **Total** | **≈ 35–38 GB** | Inkling 2 Mini Q8_0 is 38.82 GB at 256K |

If the measurement agrees, Qwen4 Q8_0 fits the 64 GB plan alone (≥ 5 GB margin), like Inkling. It does not fit beside
Light unless it stays under about 43 GB.

The PLE table is not resident but is read through the page cache. Under memory pressure its pages are dropped and read
again from disk: about 2 KB of random reads per token (16 heads × 128 B). From the external SSD over USB/Thunderbolt
this may cost decode speed. The timing runs on the 128 GB Mac should keep the files on its internal disk, and the
weights' location is to be recorded with every timing.

How to measure (in an engine window, one model loaded):
- llama-server's own memory breakdown at load (`llama_memory_breakdown`, `ggml_metal` buffers) at 262,144, `ubatch`
  128 and 512;
- `/api/ps` size;
- `vm_stat` and `footprint` of the llama-server process after a 200K-token prompt, with and without MTP.

## 5. Trial, in order

Every inference step waits for an engine window from the coordinator. The 0.5.0 gate and S3's run come first.
Timings are measured on the 128 GB Mac (Giuseppe, 2026-12-04), following [qwen4-128gb-procedure.md](qwen4-128gb-procedure.md),
with three runs on the same runner: 0.4.0 b17 with Inkling (b12649), the trial build with Inkling (b12977), and the
trial build with Qwen4. The 64 GB M2 measures memory at 256K (step 3), and the bump check (step 2) runs on it too
if a window comes before the 128 GB runs.

1. **Build** an app from this branch (b12977) into a fresh `EARENDEL_DIST_DIR`, outside other sessions' windows. Run
   `release_inventory.py` and commit the regenerated `macho.tsv`/`files.tsv` rows for `llama.cpp/`. Run the Rust tests
   (`cargo test -p earendel-engine`).
2. **No regression on b12977** (this decides the bump on its own):
   - quick bench, Inkling 2 Mini Q8_0 at 256K, same 12 tasks: `bench/quick/run.py --model qwen3.6:35b-coding --label
     inkling-q8-b12977 --expect-quant Q8_0`;
   - compare with `compare.py inkling-q8 inkling-q8-b12977`. Not lower in L3 passes, and no new engine errors;
   - Light routing, 68 cases (`bench/routing`), Gemma 4 E4B, thinking off: not below 65/68.
3. **Qwen4 loads and fits.** A role file for Heavy pointing at part 1, the MTP head and the mmproj. Measure memory at
   256K (§4) on the M2. Check that `/api/ps` reports Q8_0 and that Settings → Models shows the model and its
   window. Then a short chat in English and Italian with a tool call and an image.
4. **MTP.** Read the head's header (§6), run the same short prompt with and without `spec-draft-model`, and record
   draft acceptance and tok/s. Keep the head only if the output matches and acceptance is reported.
5. **Reasoning table**, measured the same way as for the current models (`output/ragionamento-2026-11-29/`):
   - one-shot rows at `off`, `low`, `high`, `xhigh`;
   - thinking tokens per level, including the `off` floor;
   - write/read tok/s;
   - routing alone (68 cases), since in memory mode «one» the working model also routes.

   Add a row to a new TABELLA with the same columns. Timings come from the 128 GB Mac; the 64 GB M2 contributes
   memory only.
6. **Quick bench**, the same 12 L3 tasks as the Inkling baseline, helpers on, at 256K: `bench/quick/run.py --model
   <Heavy name> --label qwen4-q8 --expect-quant Q8_0`, compared with `inkling-q8` (and with `inkling-q8-b12977` from
   step 2, which isolates the model from the engine change). Also run the bonus Franzon exercises
   (`ai/bench-bonus-franzon`), as in every model comparison. A job that ends in an engine error is a failure with its
   cause, not a skipped row.
7. **Live use.** At least five new, differently worded requests through the native app's chat, in English first, with
   Qwen4 as the working model. Each one must take the right path and show progress.
8. **Decision.** The catalog entry is data, and its rank follows the measured capability (L3 passes, one-shot rows),
   never speed. If Qwen4 outranks Inkling and fits at 256K with the margin, `for_budget` picks it on 64 GB.
   Otherwise it is an alternative. Draft entry (costs to be replaced by step 3's measurement):

   ```rust
   ranked(Entry::hugging_face("qwen3.6:35b-coding", Role::Heavy, "Qwen4 35B-A3B",
       HfFile::parts("ggml-org/Qwen4-35B-A3B-GGUF", "06c1bf24df22f0045948928730f4ac8169a81f30", &[
           ("Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", 10_948_032, "b03df4acf9c15005f646f0fe5800e08f6612d8e91542037c5efec740752afe97"),
           ("Qwen4-35B-A3B-Q8_0-00002-of-00003.gguf", 42_619_392_576, "3c4409015f3c39342f41797094ba5d0789c4001c8cf5ad0162292f9737146ff7"),
           ("Qwen4-35B-A3B-Q8_0-00003-of-00003.gguf", 6_373_625_248, "1711040e2f336c3772a028c25efd184327278ee07461ae4f2e913da883f15a8d")]),
       Some(HfFile::new("ggml-org/Qwen4-35B-A3B-GGUF", "06c1bf24df22f0045948928730f4ac8169a81f30", "mtp-Qwen4-35B-A3B-Q8_0.gguf", 2_006_806_176, "665a2bdff3350c3fece326cb27c93d181ef1a24eeaf7490cc07b9127714ab0e4"))),
       /* rank: from step 5–6 */ 0, &[(262_144, /* GB measured in step 3 */ 0.0, Some(128))], /* per more slot */ 0.0)
   ```

   `HfFile::parts` does not exist yet (§3.1). Rank 0 keeps it out of every plan until it is measured.

## 6. Results so far

- Downloads complete (2026-12-04, about 23:00–00:30): all five files at the sizes and SHA-256 of §1, each with its `.sha256` marker.
- MTP head header (read 2026-12-04, hash verified): `qwen4exp`, `block_count = 41`, `nextn_predict_layers = 1`, 32 tensors,
  only block 40, plus its own `token_embd` and `output` (Q8_0). The model's part 1 says 40 blocks and no
  `nextn_predict_layers`: the MTP layer is only in the head. `gguf::is_mtp_head` returns true (lowest block 40 + 1 ≥ 41),
  so the engine will run it with `spec-draft-model`, never as a model. Acceptance is still to be measured (§5 step 4).
- Nothing has been run.
