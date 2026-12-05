# 128 GB Mac: Qwen4 trial and 0.4.0 again (procedure, 2026-12-04)

For the founder. Giuseppe asked for the timings to be measured on the 128 GB Mac, because the 64 GB M2 is too busy.
As in October ([PROCEDURE-128GB.md](../research/model-refresh-2026-10/PROCEDURE-128GB.md)), there is no SSH
between the Macs: everything runs on the 128 GB Mac alone, and the results come back as one zip. The trial and its
reasons are in [qwen4-35b-a3b-trial.md](qwen4-35b-a3b-trial.md). On the 64 GB M2 this trial measures memory only.

Four runs, in this order: A, A2, B, C. All use the same 12 L3 tasks (`bench/quick/tasks.json`), the same runner,
helpers on and 256K. One model is loaded at a time, and the Mac stays quiet throughout. Its load is recorded every
minute (§3), so a disturbed run can be shown and rerun.

| Run | App (engine) | Heavy | Label |
|---|---|---|---|
| A | Earendel 0.4.0 b17, the app the M2 baseline used (llama.cpp b12649) | Inkling 2 Mini Q8_0 | `m128-inkling-q8-b12649` |
| A2 | Earendel 0.5.0, the integrated gate build from `ai/050-integration` (llama.cpp b12649) | Inkling 2 Mini Q8_0 | `m128-050-inkling-q8` |
| B | trial build of `ai/llama-v111-qwen4` (llama.cpp b12977) | Inkling 2 Mini Q8_0 | `m128-inkling-q8-b12977` |
| C | trial build, the same app | Qwen4-35B-A3B Q8_0 + its MTP head | `m128-qwen4-q8` |

What each comparison tells:
- **A against A2** is the 0.5.0 speed claim (0.5.0 against 0.4.0 on the same Mac, model and engine).
- **A2 against B** isolates the engine bump: Inkling's graph changes, and the tool parser #32833 against the
  baseline's HTTP 500. B is built from `ai/llama-v111-qwen4`; once that branch is rebased on the gate commit, the
  only difference is llama.cpp.
- **B against C** isolates the model.
- **A against the M2 baseline `inkling-q8`** shows what the faster Mac changes.

Expected time: about 6 h for A on the M2. Probably less on the 128 GB Mac (not measured), so a day and a half for
the four runs, plus the reasoning table (§3D).

## 1. On the 64 GB M2: the package (a session prepares it; the founder carries it)

1. Build the trial app from `ai/llama-v111-qwen4` into a fresh `EARENDEL_DIST_DIR`, outside other sessions'
   measuring windows. Zip it, and record its SHA-256 here.
2. The 0.5.0 gate app, given by two values that change with each gate build, so A2 runs whichever build they name:
   ```bash
   GATE_ZIP="/Volumes/M2 990 PRO/Earendel-builds/gate-050-bf1182508/Earendel-0.4.0.zip"
   GATE_SHA=6b1ba950a04a50b9c9c725cfa8d129446af19ed6d6e22c78ff82c57162d02dd9
   ```
   These are the values of 2026-12-04: commit bf1182508 on `ai/050-integration`, signed, passes
   `codesign --verify --deep --strict`. The bundle still reads 0.4.0, because VERSION is not bumped yet. The final
   0.5.0 build gets a new path and SHA from the coordinator; set the two variables to them and change nothing else.
   Copy the zip into the package and write both values beside it in `gate.txt`.
3. The 0.4.0 b17 app: `/Volumes/M2 990 PRO/Earendel-builds/earendel-040-semantic-b17-qa/zip-check/Earendel.app`
   (`CFBundleVersion` 0.4.0b17). Zip it and record its SHA-256.
4. `git bundle create earendel-qwen4.bundle ai/llama-v111-qwen4`. The runner is built on the 128 GB Mac from this
   commit; its SHA-256 is in every result line (`settings.runner`).
5. The weights stay on the external SSD «M2 990 PRO». Every file has its `.sha256` marker, written after its hash
   matched:
   - `Earendel-models/ggml-org--Qwen4-35B-A3B-GGUF@06c1bf24/` (5 files, 51.6 GB);
   - Inkling 2 Mini Q8_0 and its mmproj: copied first from the M2's
     `~/Library/Application Support/Earendel/models/offers/ggml-org--Inkling-2-Mini-GGUF/`, with their markers;
   - Light's Gemma 4 E4B Q8_0 and its MTP head.

   About 90 GB in all. No download is needed on the 128 GB Mac.

## 2. On the 128 GB Mac: install

1. Xcode command-line tools; Homebrew `python@3.15 node rust` (the verifiers build Rust, C, Python and Node).
2. Clone the bundle into `~/Repos/Formray/earendel`. Then, in `host/`:
   ```bash
   cargo build --release --locked -p earendel-job --bin earendel-job-runner -p earendel-data --bin earendel-migrate
   ```
3. Copy the weights **onto the internal disk**, never served from the SSD. The PLE table of Qwen4 is read lazily
   from disk at every token, so the SSD would measure the cable. They go into
   `~/Library/Application Support/Earendel/models/offers/<repo with -- for />/`, each with its `.sha256`.
   Check each file:
   ```bash
   shasum -a 256 -c <(awk '{print $1"  "$2}' FILE.gguf.sha256)
   ```

## 3. The runs

Before each run:
- quit every other app;
- start the load log, and stop it after the run:
  ```bash
  mkdir -p output/m128 && while true; do echo "$(date +%FT%T) load $(sysctl -n vm.loadavg) $(sysctl -n vm.swapusage) pressure $(sysctl -n kern.memorystatus_vm_pressure_level)"; sleep 60; done > output/m128/load-<label>.log &
  ```
  A minute whose 1-min load rises well above the run's own level (other work on the Mac) makes that run invalid; it
  is rerun, not counted;
- `curl -s "$(python3 -B scripts/engine_address.py)/api/ps"` shows only the model of that run, with
  `quantization_level` Q8_0;
- Settings → Models names it;
- the job's terminal is at its default (open) level.

**A.** Install the 0.4.0 b17 app, launch it, and let it finish its first start. Heavy is Inkling 2 Mini Q8_0 (its
default on 64 GB; on 128 GB check that the plan did not pick something else, and choose Inkling with «Usa per»
if it did). Then:
```bash
EARENDEL_JOB_RUNNER=$PWD/host/target/release/earendel-job-runner python3 -B bench/quick/run.py \
  --model qwen3.6:35b-coding --label m128-inkling-q8-b12649 --expect-quant Q8_0 --results output/m128/results.jsonl
```

**A2.** Quit the app. Check the gate zip against the SHA in `gate.txt` before installing it:
```bash
source <(grep -E '^GATE_(ZIP|SHA)=' ~/Desktop/package/gate.txt)
echo "$GATE_SHA  $(basename "$GATE_ZIP")" | (cd ~/Desktop/package && shasum -a 256 -c -)
```
Install it in place of 0.4.0, launch it, and wait for its first start. Run the same command with
`--label m128-050-inkling-q8`. The line's `settings` and `gate.txt` say which gate build ran.

**B.** Quit the app. Install the trial app in its place, launch it, and wait for its first start. Run the same
command with `--label m128-inkling-q8-b12977`.

**C.** Quit the trial app. Write `~/Library/Application Support/Earendel/model-engine.json`, or add to it if it
exists:
```json
{"roles": {"heavy": {
  "gguf":   "<models>/offers/ggml-org--Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf",
  "mmproj": "<models>/offers/ggml-org--Qwen4-35B-A3B-GGUF/mmproj-Qwen4-35B-A3B-Q8_0.gguf",
  "draft":  "<models>/offers/ggml-org--Qwen4-35B-A3B-GGUF/mtp-Qwen4-35B-A3B-Q8_0.gguf"}}}
```
Launch the app. Settings → Models must show Qwen4 in Heavy at 256K, and `/api/ps` must report it at Q8_0 with its
size. Run the same command with `--label m128-qwen4-q8`. Then remove the `roles` entry («Torna al modello di Arc»).

After each run, copy the engine's log: `~/Library/Application Support/Earendel/engine/llama-server.log` and its
rotations. The memory breakdown at load and the MTP draft acceptance are read from it.

## 4. Bring back

```bash
cd ~/Repos/Formray/earendel && zip -r ~/Desktop/earendel-m128-qwen4.zip output/m128 output/bench-quick output/reasoning-table
```
Add the copied engine logs to the zip, and `sysctl hw.memsize machdep.cpu.brand_string` and `sw_vers` as text. On
the M2:
```bash
python3 -B bench/quick/compare.py <a> <b> --results bench/results.jsonl output/m128/results.jsonl
```
compares any two labels (A–B, B–C, A against `inkling-q8`). The results then go into `bench/results.jsonl` on the
branch.

**D. The reasoning table.** With the trial app open and Arc idle (no model loaded: `/api/ps` shows none), run
[bench/reasoning/](../../bench/reasoning/README.md):
- `measure.py` for Qwen4 with and without its MTP head, levels off, low, high and xhigh;
- `oneshot.py` on its 8 tasks at off and high, then low and xhigh if time allows;
- the same two for Inkling 2 Mini at its levels, so both rows come from this Mac;
- `live_routing_sets` with each model as the working model.

Keep the load log running here too. The output goes in `output/reasoning-table/`.

## What this does not cover

- **Memory at 256K on 64 GB:** measured on the M2 in an engine window (plan §4), not here.
- **The router's thinking levels** of 2026-11-29: that day used a patched host, which is not in the repository
  (bench/reasoning/README.md).
