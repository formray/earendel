<project>
Earendel is a local, offline-first agent harness for macOS: its assistant Arc runs open-weight models through a bundled llama.cpp server, a Rust host (`host/`, binary `earendel-host`) runs developer jobs, and today's chat is a rebranded Open WebUI. The founder is Giuseppe (talk to him in Italian; technical docs and code in English). AGENTS.md is the operating manual: read it completely before anything else and follow it, especially §1 (start of session), §4 (verification rules), §5 (decision authority) and §6 (how to work). Then read docs/LEARNINGS.md.
</project>

<release_context>
0.4.0-rc.7 (build b17, branch `ai/rc7-b16`, commit 3378e5a6e) is being published tonight by a coordinating session; your worktree starts from that branch. 0.5.0 has two goals: make Earendel's jobs much faster, and replace Open WebUI with Earendel's own agentic chat. Five sessions work in parallel, each on one part:
1 measurement (quick bench with time breakdown, Q4 test options) · 2 chat protocol and Open WebUI migration in the host · 3 thinner harness · 4 engine and KV cache · 5 APFS workspace.
Two later sessions will build the new web chat (after session 2's contract) and the Tauri 2 shell.
</release_context>

<founder_decisions>
- The host does not judge whether a delivery is right; it shows the facts of what ran and the person decides (2026-11-25).
- Defaults stay GGUF Q8_0; the served context stays 256K, never smaller. Q4 builds may exist only as opt-in test options in Settings, measured, never defaults.
- One model must suffice on a 64 GB Mac; no time or token cap cuts a slow model's job.
- The job terminal is the Mac's own at the open level; fenced levels are opt-in.
- English first for product UI and tests.
- 0.5.0 replaces Open WebUI with a web chat (TypeScript, React 19 + React Compiler, Vite, Tailwind 4, Radix, TanStack Virtual, Shiki) whose contract is generated from Rust types; shell Tauri 2 (Mac now, Windows later). Choose technology on merit, current and not heavy.
</founder_decisions>

<shared_rules>
- Work only in your own worktree and branch. Do not merge into `main`, do not push, do not publish: the coordinating session integrates. When RC7 lands on `main`, rebase your branch onto it.
- One model inference at a time per Mac (AGENTS.md §1.4): before any live model run, check `ps` and the engine's `/api/ps`; if another job or bench is running, do non-inference work or wait in the background. Two concurrent runs make timings meaningless.
- Never move, delete or clean anything you did not create, nor anything of another project or session (other worktrees, `/private/tmp/claude-*` scratchpads, Docker, models). Ask Giuseppe item by item first. Never empty the Trash.
- Do not open `bench/gate/`.
- Bugs: failing test first, then the fix. Never weaken, skip or delete tests or verifiers; never write a solution shaped around specific test inputs.
- A change counts only when verified as AGENTS.md §4 says (real build, real run, the app used as a person would); report partial results as partial.
- Keep a progress file `docs/0.5.0/<your-session-name>-progress.md` on your branch (what is done, what is next, measured results) and commit small steps with conventional commits. This lets you, or a later session, resume after a context reset: when you start in a fresh context, read it and `git log` first.
- Keep going until your completion criteria are met. Stop only for what AGENTS.md §5 reserves to Giuseppe (money, accounts, credentials, deleting what you did not create, anything visible outside this Mac); write it down and continue with what you can do.
- At the end: a short report (Italian, ten lines at most) with branch, commits, measured results, what is left.
</shared_rules>
