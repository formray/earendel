# What `EarendelWindow.swift` does beyond window chrome, and where it lives in 0.5.0

Session 2 of 0.5.0, 2026-12-04. `packaging/EarendelWindow.swift` (4,038 lines) and the scripts it
injects into Open WebUI's page do three kinds of work: window chrome (menus, panels, sheets), logic
that exists only because the chat page was not Earendel's (DOM patches), and logic the host should
own. This file lists the third kind and the host route that replaces each piece for the new chat
(`/earendel/chat/v1`, [chat-protocol.md](chat-protocol.md)). Nothing in the Swift app is removed
here: the app keeps driving Open WebUI until the new interface (session 3) replaces it.

| Window logic today | Why it was in the window | In the host now (new chat) |
|---|---|---|
| `localSession()` / `signInWithRetries()`: signs in to Open WebUI with the local account, retries 3 times, hands the token to every native panel (`setToken`) | Open WebUI's JWT was the only credential | The chat's session token: `<support>/chat/session-token` (0600, 64 hex), created by the host at start; `POST /session/rotate`; cookie `earendel_chat` or `Authorization: Bearer` (§2). `earendel-host chat token` prints the file's path. No sign-in, no retries |
| `chatIsUp()` + `chatProbeStep`: polls `http://127.0.0.1:47321` until 200, gives up after 60 s or a refused connection | The page could not say why it was not ready | `GET /system` answers at once with `ready: {host, engine, models}` and `reasons` (`engine_unreachable`, `no_chat_model`); the host answers it as soon as it listens, so "refused" means the host is not running |
| `runPreparation()` (setup-runner, `mac-setup.sh`) before the page loads, then the probe | Setup must finish before Open WebUI loads filters | Unchanged in 0.5.0: setup still runs first (engine and models are session 4). The new shell starts the host, then reads `/system` instead of probing the page |
| Injected `localStorage` writes: `locale`, theme, view mode, reasoning sync (`AppearanceSettings.pageScript`) | Open WebUI kept these in its page storage | `GET/PATCH /settings` (`language`, `appearance`, `reasoning_default`, `voice`, `web_search_default`), `settings.updated` on the app stream |
| Job-status polling every 2 s to show a Stop on the composer, `runChatStop` from the Agents panel | Open WebUI's own Stop did not reach the host's job | `turn.started` / `turn.finished` and `job.*` on the conversation stream; `POST /conversations/{id}/stop` stops the model and the job; `GET /jobs?running=true` for the Agents panel |
| `ComposerProjectBridge` (`earendelComposerProject`), `/earendel/chat-files` for the «@» picker | Open WebUI had no notion of the chat's project | `Conversation.project`, `Job.project_dir`; the runner reuses the last job's folder for the next request in the same conversation |
| `earendelModelChoice` handler, `refreshAfterModelChoice` | Open WebUI listed models it fetched itself | `GET /models` (from the engine's `/api/tags`), `models.updated` |
| Chat cards (`chatCards`): command approvals and Arc's questions drawn over the page | Approvals lived in the host's list, not in the chat | `approval.requested` / `approval.resolved` in the conversation; `POST /approvals/{id}`. A job started by the new chat asks through `chat_v1::gate` (its chat id `earendel-chat:<conv>:<msg>:<job>`), so the card appears in its conversation |
| Quit: `POST /earendel/stop` with the window id, then stop shells and projects | Turns belonged to Open WebUI's request | The new chat's turns run in the host: a host that stops ends them, and the next start marks what was running `failed` with `RESTARTED` (§6.4). A shell that wants a clean stop first sends `POST /conversations/{id}/stop` for each conversation `GET /jobs?running=true` lists |
| Heavy-model discovery script, download alerts (`/earendel/models/download`) | Page-side | Unchanged (host route); listed with `downloading` in `/models` when session 4 adds it |

What remains Swift-only and is chrome: menus, windows and sheets, the native sidebar, settings
windows, the terminal tab, voice controls, onboarding. Session 3 rebuilds those in the new shell.

Not done here (stated as partial): the host does not yet report a setup in progress in `/system`
(`reasons: ["setup_running"]`); the shell would need it only if it shows the chat while setup runs.
