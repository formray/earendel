# Session 5 — APFS workspace (branch claude/050-workspace-fed2d0)

Goal: jobs and builder sub-agents work on projects of thousands of files with instant snapshots,
undo and isolated copies (clonefile on APFS), without the 128-file / 1 MB caps at the open level.

## What the code did before (read 2026-12-03, base 3378e5a6e)

- The 128-file / 1 MB caps (`MAX_FILES`, `MAX_SOURCE_BYTES`) apply only to the **Strict** level's
  fail-closed listing. Open/Protected/Ask ("tolerant") list every text file up to 8 MB
  (`TOLERANT_MAX_FILE_BYTES`) with no count or total since the 2026-11-29 audit. The external
  analysis was right for Strict only. The model's `list_files` shows at most 256 paths
  (`tool_policy::LISTED`) and pages the rest: a context bound, kept.
- Job start (`journal::begin`): `manifest_of` walks the tree twice (sources, then other files) and
  hashes every file (the workspace's hash cache is new per job, so every file is read); then
  `Journal::start` reads every file again and writes a copy of it into
  `.earendel/journal/blobs/<sha256>` (the undo's copy) unless that blob exists.
- Each side-effecting tool call: `manifest_of` before and after (four tree walks, stat of every
  file; unchanged files are not re-read thanks to the per-workspace stamp cache). Dispatch lists the
  files again and de-duplicates them with a quadratic loop.
- Builder copy (`developer_builder::build_in_copy`): reads every source into memory, opens a fresh
  workspace under `.earendel/parts/<id>` and writes the files one by one through `write_file`,
  which lists the whole copy at every write (quadratic); change detection re-reads every file of
  the copy and of the project (three full reads).
- Undo (`journal::restore_files`): per changed file, from the blob store, through `write_file`.

## Measurements

`host/crates/job/tests/workspace_overhead.rs` (release build, `--ignored`), on a copy of each project,
open level, M2 Max 64 GB, APFS. Small = 8 files; Django = django/django tag 5.1.4
(2d4add11fd57b05f7ea48e8b3e89e743c9871aa3), 6,823 listed files, 71 MB. Times in ms.

| step | small before | small after | Django before | Django after |
|---|---|---|---|---|
| open workspace, first job (hashes every file) | 1037* | 838–1006* | 2024 | 2624–3144 (no cache file yet) |
| open workspace, next job | 67 | 63–69 | 633 | **194–225** (hash cache) |
| journal start, first job (baseline + undo copies) | 7.4 | 6.9–9.5 | 1832 | **219–238** (one folder clone) |
| journal start, next job | 4.3 | 5.0–5.7 | 196 | 216–402 |
| one write_file call with its two manifests (median of 10) | 11.2 | 10.3–11.5 | 394–462 | **222–286** |
| the two manifests alone | 0.26 | 0.09–0.13 | 302–325 | 192–259 |
| dispatch's listing before a tool (median of 5) | 0.07 | 0.06–0.08 | 87–95 | 94–162 (load) |
| undo of a one-file job | 79–89 | 69–83 | 727–734 | **299–574** |
| builder copy (5,448 sources) | 68 | 66 | 407,800 | **1,830–2,142** (clone 280–453) |

\* the first xcrun/tool discovery of the process; not file work.

"Django after" = commit f8b40cb45, three runs on 2026-12-04 00:36–00:40 while other sessions ran a
bench and test suites (load average 22–33; the "before" runs had a quiet machine), so they are
upper bounds: the tree walk itself measured ~100 ms here against ~70 ms quiet. The builder copy's
remaining time is the copy's first listing (it has no hash cache yet: 5,448 sources hashed).

After step 1 (commit eae2983ad + one-walk manifest + indexed dispatch), Django: open 2268 / 612,
journal start first job **3027** (worse: per-file clones), next job 95; write call 222–225; two
manifests 136–151; dispatch listing 73; undo 713–726; builder copy **3090** (clone 1633 of it,
6,823 files cloned, 5,448 sources in the copy).

Raw APFS costs on the same tree (6,848 files incl. .git): `cp -c -R` (per-file clones) 0.90 s,
`cp -R` 1.89 s, one `clonefile` of the directory **0.074 s**, `rm -rf` of either copy 0.52–0.58 s,
`find -type f` 0.04 s. So: a per-file clone costs ~120 µs in the kernel; a directory clone is the
instant snapshot; the per-call cost is now the tree walk (~70 ms) taken about four times per write.

## Done

- `snapshot.rs`: the `Snapshotter` interface (`Native` = clonefile with fallback, `PlainCopy`), so a
  Windows build can supply its own; `Root::clone_file` and `Root::clone_tree` (clonefileat of the
  top entries, no link followed, ENOTSUP/EXDEV → copy path).
- Journal: blobs are cloned and hash-checked (`.pending-*` then rename); the manifest is one walk;
  the job start is **one clone of the project folder** into `.earendel/snapshots/<job>` and blobs are
  made only for changed files (at each call, and at the end for what the end manifest finds). An
  earlier version that cannot be saved is named `unsaved` in the end row and its snapshot kept;
  review and undo of a job stopped before its end read the snapshot; retention removes snapshots
  of ended jobs, orphans, and unended ones after 24 h. Strict levels: same journal (the snapshot is
  host-internal); without APFS the per-file blob copy runs as before.
- Hash cache kept between jobs in `.earendel/hashes-v1` (stamp-keyed, racy entries not written).
- Writers at tolerant levels ask about one file (`listed_source`) instead of listing the project.
- Dispatch de-duplicates its listing with a map (was quadratic).
- Builder copy: one clone of the project tree outside Strict (`clone_listed_into` → `clone_tree`),
  per-file clone/copy at Strict; change detection by digests; merge unchanged in meaning (only the
  part's changed listed files go back through write_file/delete_file).
- Limits: the 128-file / 1 MB caps were already Strict-only (audit 2026-11-29); now covered by
  `the_open_level_has_no_file_count_or_total_size_cap`. Bounds that remain, each for a reason: one
  source ≤ 8 MB (`TOLERANT_MAX_FILE_BYTES`, model context and diff size), other files hashed ≤ 32 MB
  (`MAX_OTHER_HASH_BYTES`, undo copies), the model's `list_files` shows 256 paths per page
  (`tool_policy::LISTED`, context), Strict's fail-closed 128 files / 1 MB, journals kept 50 / 200 MB.
- `earendel-job-runner` spec field `journal` (off by default) journals a job as the app does.

## Next

- 2026-12-04 01:00 `scripts/check.sh` on 6d6724bbf+: Rust host 3026/3026, every node suite passed; one
  Python failure, `test_project_panel.test_terminal_shell_tree_and_tabs` (Ctrl-C not seen within 60 s
  at load 30+, a PTY test of the terminal panel); alone it passes (44 s). Not related to the
  workspace; a full green run is still due on the final commit.
- Non-APFS path checked on an HFS+ disk image (TMPDIR there): every journal, undo, review and builder
  test passes on the copy path; only the five tests that assert an APFS clone fail, as they must.
- **Live jobs on Django 5.1.4** (copy with its .venv; 6,829 files in the baseline; open level;
  Inkling 2 Mini Q8_0 under the caller name `qwen3.6:35b-coding`, on the b17 QA app's engine in the
  window the coordinator gave; `earendel-job-runner` with `"journal": true`; request: add
  `count_words(text)` to django/utils/text.py with tests, run `tests/runtests.py utils_tests.test_text`).
  - Run 1 (01:27, 585 s): the change was made and its tests passed (exit 0), but finish failed with
    `restricted_file`: `export_project_zip` read the listed hidden source
    `tests/migrations/test_migrations_private/.util.py` with the fenced levels' rule. Root-caused with
    `read_every_listed_source` (archive refused, every `read_file` fine), failing test first, fixed in
    86fed2ddc (archive, offline HTML and web check read sources by their level's rule).
  - Run 2 (01:45, 672 s, fresh copy): **delivered**; journal start was one folder clone
    (`.earendel/snapshots/<job>`), end with manifest, nothing unsaved. Review: 2 files (+14, +11),
    restorable. **Undo 202 ms**, both files reverted; `diff -r` against the pristine clone: identical
    but the host's empty `build/` and `.earendel-tmp/` and `.git/index` (stat cache refreshed by the
    script's own `git diff`); `git status` shows no tracked change.
  - Seen, not mine (session 3's area): finish's mandatory checks compile every `.py` (Django keeps a
    file with a deliberate syntax error) and run `unittest discover` on the whole repository: both fail
    on a project like this and are declined as rework; the foreign_script / ascii_words notes list
    hundreds of Django files.
  - The runner exits right after the end, so the background removal of the snapshot does not finish;
    the next job's retention removes it (inline, ~0.5 s once).
- Final `scripts/check.sh` on f1e1d3934 (2026-12-04 02:20): **green**, exit 0; Rust host 3027/3027, Python 917.
- ACP staging (editors, `host/src/external/acp.rs`): the copy of the editor's folder stopped at 2,000
  files / 50 MB without a word, so on a large project the job saw part of it and a file past the cut it
  wrote was proposed as new over the editor's own. Now every text file (≤ 1 MB each) is staged; past
  512 MB of text the job is refused with a message instead of starting on part of the project. Kept: text
  only, no hidden files, no build/dependency folders (its existing test). Test first:
  `staging_holds_every_text_file_of_a_large_project_or_refuses` (2,500 files). No live editor run.

