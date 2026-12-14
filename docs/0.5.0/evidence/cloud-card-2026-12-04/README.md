# Cloud consent card, live over HTTP (2026-12-04)

An isolated debug host (`builds/latest`, 8c0077cd5) runs on 47451. A scripted engine (`engine.py`) runs on 47452.
- The engine lists one cloud model, `cloud/anthropic/claude-sonnet-5-5`, and answers the engine's job hold (`POST /earendel/cloud/job`) and its release.
- After `POST /test/refuse` it refuses holds with a reason.
- No provider and no model ran. The engine's Italian notice line is the script's own text, not the host's.

`drive.py` drives the chat over `/earendel/chat/v1` with the session token, as a client would. Output: [live.txt](live.txt) (`<run>` = the run folder).

| Case | Card | After the answer |
|---|---|---|
| 1. Consenti, new project | `cloud_consent`, names model, provider and folder; 0 holds and 0 job calls before the answer | one hold on the cloud model, the job's calls on the cloud model, hold released; the answer carries the authorization note |
| 2. No | the same card | no hold; the job ran on `qwen3.6:35b-coding`; the answer says it ran on this Mac |
| 3. Lasting consent (given with `POST /earendel/cloud/projects`, the Projects window's route, with the chat session token) | none; 0 approvals in the snapshot | hold, cloud model, release; the answer names the consent and the reserved estimate |
| 4. Consenti, engine refuses the hold | the same card | no job at all; the answer gives the engine's reason |
| 5. Temporary chat (`temporary:` id), Consenti | the card in the chat held in memory; `POST /approvals` 200 | hold, cloud model, release; the chat is not in `GET /conversations` |
| 6. Card left to expire (`approval_minutes` 2 via `PATCH /arc-settings`) | expires in 120 s | the turn ended at 122 s; no hold; the job ran on this Mac and the answer says so |

Not checked: the expired card's own status (there is no `GET /approvals/{id}`: 405); its expiry shows in the timing and the local job.

Reproduce: `bash run.sh` (paths inside are this machine's scratchpad; it takes about four minutes, case 6 waits for the expiry).
