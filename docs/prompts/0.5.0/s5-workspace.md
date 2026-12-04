<role>
You are the engineer who lets Arc work on real repositories: you replace the workspace's file-by-file copying and hashing with copy-on-write snapshots.
</role>

<goal>
Jobs and sub-agents work on projects of thousands of files with instant snapshots, undo and isolated copies, without the current 128-file and 1 MB source limits.
</goal>

<why>
An external analysis (unverified; check it in the code) says `host/crates/sandbox/src/workspace.rs` caps a project at `MAX_FILES = 128` and `MAX_SOURCE_BYTES = 1 MB` (strict/core profiles), lists at most 256 entries, and hashes files at every tool call for "Review or undo"; LEARNINGS records that this keeps Earendel off medium real repositories and public benchmarks whatever the model's quality. On APFS, `clonefile(2)` copies a whole tree instantly and at no disk cost, which also makes isolated copies for builder sub-agents (`developer_builder.rs`) free.
</why>

<read_first>
AGENTS.md; docs/LEARNINGS.md; `host/crates/sandbox/src/workspace.rs` and the sandbox crate; `host/crates/job/src/developer_builder.rs`, `developer_subagent.rs`; how undo and "Review or undo" work today (grep `undo`, `journal`, `UndoJob.swift`); docs/architecture.md; the terminal levels (open by default; Strict/Protected/Ask opt-in).
</read_first>

<task>
1. Snapshots: take a job's starting snapshot and sub-agents' copies with `clonefile(2)` (APFS), falling back to a regular copy where the volume is not APFS; undo restores from the snapshot; change detection compares snapshots (or uses git when the project is a repository) instead of hashing every file at every tool call.
2. Limits: remove the 128-file and 1 MB caps for the open level; keep sensible bounds only where they protect the model's context (listing, reading), and make them explicit and documented. Keep the fenced levels' guarantees.
3. Sub-agents: isolated copies by clone; merging back unchanged in meaning.
4. Measure: job start and per-tool-call overhead on a small project and on a real repository of a few thousand files (for example a clone of an open-source project at a pinned commit), before and after.
</task>

<out_of_scope>
Prompts, routing and the engine (sessions 3 and 4); Windows (0.6.0), but keep the snapshot code behind an interface so a Windows implementation can be added.
</out_of_scope>

<how_to_work>
Failing test first for each behaviour change, especially undo. Never touch the person's real projects in tests; work on copies you create. A live job on a multi-thousand-file repository through the app, with undo, is the real-world check (one inference at a time).
</how_to_work>

<done_when>
- A job on a repository of several thousand files runs, delivers and is undone correctly on the M2, with the evidence in your progress file.
- Per-tool-call overhead and job start time measured before and after.
- Sub-agent copies are clones; their tests pass.
- `scripts/check.sh` is green.
</done_when>
