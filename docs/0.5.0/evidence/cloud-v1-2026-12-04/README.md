# Cloud models in the new chat (B.8), live check 2026-12-04

Isolated debug host (`earendel-host` at commit after 5f8fd6320) on 47411, with `EARENDEL_ENGINE_PORT` and a
cloud pass file pointing at a scripted engine on 47412 (`engine.py`). The engine lists one cloud model
and answers it as the engine's gate does, notice first. No provider was called; no model ran.

- `GET /models`: the three chat models, then `cloud/anthropic/claude-sonnet-5-5` named «Claude Sonnet 5.5», `cloud: true`.
- `POST /conversations` with the listed cloud id: 201; with an unlisted one: 400 `invalid`.
- A cloud turn asking for a program: one cloud call with the pass, the cloud system sentence and the
  tools `start_project, write_file, ask_person`; the job then ran on the local models with no pass
  (`engine-calls.txt`); the answer shows the notice once and «This project job runs on this Mac: its
  files do not leave it.»

Reproduce: `bash run.sh` (paths inside are this machine's scratchpad).
