<project>
Earendel is a local, offline-first agent harness for macOS: its assistant Arc runs open-weight models through a bundled llama.cpp server; a Rust host (`host/`, binary `earendel-host`) runs developer jobs and serves the app's data on 127.0.0.1:47321. Today the person uses a native Swift app (`packaging/*.swift`, 106 files, ~45,700 lines) wrapped around a rebranded Open WebUI. The founder is Giuseppe (talk to him in Italian; code and technical docs in English). AGENTS.md is the operating manual: read it completely first and follow it (§1, §4 verification, §5 decision authority, §6). Then read docs/LEARNINGS.md.
</project>

<program>
Founder decision 2026-12-04 (ROADMAP «Founder decisions»): 0.5.0 ships speed work inside today's Swift app. Earendel's own web chat and a Tauri 2 shell ship in 0.6.0, and only when they have EVERY feature a person uses today, each tried live, with visuals at the level of today's best agent chat apps (Claude desktop, ChatGPT desktop, Codex, t3code). Giuseppe's words: nothing may be missing — browser, files, chat settings, the chat list on the left, every feature, all the settings — and it must not look amateur. Until then the Swift app stays the shipped app.

The UI is one web codebase in `chat-ui/` (TypeScript, React 19 + React Compiler, Vite, Tailwind 4, Radix, TanStack Virtual, Shiki), built by four parallel sessions:
- 6a: app frame, chat list, conversation, and the shared design foundation (tokens, components, routing, page and panel slots). Its branch is `claude/gallant-joliot-3610f1`; it will message you the commit of the foundation and `docs/0.6.0/ui-foundation.md`.
- 6b: Settings (every section), local model library, providers and cloud models, connectors.
- 6c: right-side panels Files, Changes, Terminal, Browser; the code editor; review and undo of a job.
- 6d: memory, routines, artifacts, onboarding, agents and activity board.
Other sessions: 2 owns the host's chat contract and backend (`docs/0.5.0/chat-protocol.md`, contract 1.1.x, `contract/chat/v1/index.ts`); 7 owns the Tauri shell and the truly native pieces (native browser web view, global Quick Entry hotkey, notifications, dictation, windows), and is writing `docs/0.5.0/native-app-inventory.md`, which assigns every native feature to 6a–6d or 7.
</program>

<acceptance>
This is a port, not a redesign of scope (Giuseppe, 2026-12-04): take everything the person can see or use today in your area, in the Swift app and in the chat page, and bring all of it into the new interface. Nothing is dropped and there is nothing to approve: if it exists today and a person can use it, it exists in the new UI. Giuseppe likes today's interface; it is being replaced because Open WebUI and the Swift window limit the project, so keep what works and how it feels, at market-standard visual quality.
`docs/0.5.0/native-app-inventory.md` (session 7) and `docs/0.5.0/open-webui-inventory.md` are checklists so nothing is missed, not lists to trim; when you find something they miss, add it to your progress file and port it. A feature counts as done only when it works against the real host as a person would use it; compare each screen with today's (nothing missing) and with a market reference (quality), with screenshots in your progress file.
</acceptance>

<clean_code>
Giuseppe's standing requirement: the code stays clean at every commit. Concretely: one way to do each thing (shared components, hooks and API client from 6a's foundation, no copies); types from the generated contract, no `any`, strict TypeScript and lint with zero warnings; small modules with one responsibility and clear names; no dead code, commented-out code, TODO piles or debug leftovers; no logic duplicated between UI and host (the host decides, the UI shows); tests next to the behaviour they check. Before each commit, reread your diff as a reviewer would and simplify it.
</clean_code>

<rules>
- Work only in your own worktree and branch, which starts from 6a's branch; rebase on 6a's branch when it advances. Use 6a's components and tokens; if you need a new shared component, build it in a way 6a can adopt and tell 6a. Do not merge into `main`, push or publish: the coordinating session integrates.
- Talk to the host only through its routes. Many native pages already use `/earendel/...` routes that stay; where a route is missing or only accepts the native window, write the gap with the reason and send it to the coordinating session, which routes it to session 2. Do not change the host's contract yourself.
- One model inference at a time on each Mac: ask the coordinating session (message the session named "Earendel 0.4.0-rc.7 b15 testing") for an engine window before anything that makes a model answer. While other sessions measure timings on the M2, no `cargo build --release` and no full `scripts/check.sh`; Vite dev builds, vitest and debug builds are fine. Use an isolated host on your own port with its own support folder in your scratchpad, never the person's real data.
- Never move, delete or clean anything you did not create, nor anything of another project or session. Never empty the Trash. Do not open `bench/gate/`.
- Failing test first for behaviour; never weaken or delete tests. English first for every string, Italian available; no emojis; the `formray-brand` skill for user-facing copy.
- Keep `docs/0.6.0/<your-session>-progress.md` current (area list with status, screenshots, gaps sent to session 2) and commit small steps with conventional commits, so you or a later session can resume after a context reset: when you start in a fresh context, read it and `git log` first.
- Keep going until your criteria are met; do not end a turn announcing next steps you could take now. Stop only for what AGENTS.md §5 reserves to Giuseppe.
- At the end: a short report in Italian (ten lines at most): branch, commits, which rows are done and tried live, what is left and why.
</rules>
