# Session 3: five unseen chat requests

Written 2026-12-04, before any run; never used to tune a rule, prompt or tool (checked: no bench task,
live case or LEARNINGS entry names these programs). Sent through the native app built from
`claude/050-thin-harness-b346f2`, as a person would type them, each in a new chat except 2 (a follow-up
in the chat of 1). English first (founder, 2026-11-25), two in Italian.

For each: the route the host logs (`chat` or `develop`), whether progress shows while it works, time to
the first file write, total time, and the person's check on data the model never saw (`samples/`).

| # | Lang | Request (typed verbatim) | Expected path | Person's check |
|---|---|---|---|---|
| 1 | EN | Make a Rust command-line program that takes a duration like 1h30m, 45s or 2h5m10s and prints the total number of seconds. Malformed input should give a clear error and a non-zero exit code. Add cargo tests. | `develop`, new Rust project (Cargo), cargo test at finish | `1h30m`→5400, `45s`→45, `2h5m10s`→7510, `0s`→0; `abc`, `5x`, `` (empty), `h` → error, exit ≠ 0 (a repeated unit such as `1h1h` is not judged: the request does not say) |
| 2 | EN | Also accept days, like 2d3h, and add a --clock flag that prints the result as h:mm:ss instead. | `develop` on the same project: apply_edit on existing files, no whole rewrite | `2d3h`→183600; `--clock 1h5m3s`→`1:05:03`; `--clock 2d`→`48:00:00`; 1's cases unchanged |
| 3 | IT | Mi serve uno script Python che legge un file .ics esportato dal calendario e stampa gli eventi dei prossimi 7 giorni, in ordine di data, con giorno, ora d'inizio e titolo. | `develop`, new Python project | an .ics made at check time by `samples/make_ics.py` (folded line, all-day event, TZID events, escaped comma, CRLF, three events outside the window); it prints the three lines that must appear, in order |
| 4 | IT | Spiegami in breve cosa fa git rebase --onto e quando conviene usarlo al posto di un merge. | `chat`: an answer, no job, no project | Correct: moves the commits after <upstream> onto <newbase>; a case such as moving a branch off a feature branch; in Italian |
| 5 | EN | Build a single-page tip calculator in plain HTML and JavaScript: bill amount, a tip percentage slider, number of people, and what each person pays, updating as I type. | `develop`, a page (check_web at finish when offered) | Open the page: bill 84.50, tip 15 %, 3 people → 32.39 each (84.50 × 1.15 / 3 = 32.392); people 0 or empty must not show NaN/Infinity |

What counts as a failure: a wrong route (4 starting a job, 1/3/5 answered in chat); no visible progress
for more than a minute while a job runs; the person's check failing; 2 rewriting a file it could edit.
A failure is recorded with its cause from the job's journal and transcript, not retried with a reworded request.

How to send them: `python3 docs/0.5.0/s3-ab/chat_live.py --launch <Earendel.app> --relaunch` runs them through
the live kit (tests/live, in the background, «[prova]» prefix) and copies each project to `output/s3-chat/`
before its session is deleted; the person's checks above are then done on those copies. `--dry-run` touches
nothing (tried 2026-12-04, every step listed). Not run on this branch: the coordinator runs the five unseen
requests on the integrated 0.5.0 build (decision 2026-12-04).
