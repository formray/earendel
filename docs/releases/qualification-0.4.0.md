# Earendel 0.4.0 release candidate qualification

## RC7 for Apple Silicon

The public release is **0.4.0-rc.7, build 17** (source `3378e5a6e`). The ZIP is 869,133,685 bytes. SHA-256 is `e57417204b9093a31acac4a41cb1a2d325ff029cececb057dfe2e57c2270f92c`. Apple accepted submission `b2a91531-e351-4ae5-ac94-080b073ca344`. The app extracted from that ZIP passed deep signature verification, ticket validation and Gatekeeper assessment. All 82,970 entries matched the stapled app. [Public tag and assets](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.7)

The source gate passed: `scripts/check.sh` 42 of 42 groups, 3,013 Rust host tests. One Python panel test (`test_project_panel.test_terminal_shell_tree_and_tabs`) failed once under load and passed alone and in the full rerun.

### Same Registro request on both Macs, build 17

Both Macs received the same Italian Registro request (a Python CLI with SQLite, CSV import, a monthly report and an export ordered by id), with Arc Heavy · Inkling 2 Mini Q8, the lowest reasoning level, Web Search off and Auto. One inference ran per Mac. The downloaded ZIP was checked by running it: import, duplicate import, an invalid row rejected with rollback, the exact monthly report, the export ordered by id, and the project's own tests.

| Mac | Delivery time | ZIP from the chat (SHA-256) | Result |
|---|---|---|---|
| M2 Max, 64 GB, native window | 25 min 12 s | `e544b8390edd45c97519b72ac0ad4d314255ab500a3596a863123630b30995e9` | 7 of 7 checks; IDs `01`…`05` kept; no ZIP inside the ZIP |
| M4 Max, 128 GB | 39 min 13 s | `31d8d824c54619aa7fc4e12519aa50b19cd88dec4f3a06fc8fb27eb3702426eb` | 7 of 7 checks; IDs `01`…`05` kept; no ZIP inside the ZIP |

On the M4 nobody was at the keyboard. The chat ran in a headless Chrome for Testing driven over SSH, with the request header the native window adds to chat requests. The settings were read back before sending. That page stopped answering while the job ran, so the Download link was not clicked: the ZIP attached to the saved answer was fetched from the address that link opens. The M2 trial used the native window and the link.

### How build 17 was reached

- Builds 14 and 15: Inkling's structured plan ran in its reasoning channel for 31 minutes at the lowest level and never answered. Build 16 starts the plan in the answer channel and gives plan and check calls a 4,096-token reasoning allowance.
- Build 16 delivered on the M2, but its export wrote the IDs as integers (`1` for `01`). Build 17 adds one sentence to the job's opening: values stored and written back but never computed with stay text as written.

### Known issues found on build 17

- On the M4 the delivery included `leggi_dati.py`, the host's data helper, which no delivered source imports.
- A project job needs the native window's request header; a chat opened in a plain browser is refused with a clear reason.
- The M4's job took 14 minutes longer than the M2's on the same request; the cause was not measured.

## RC6 for Apple Silicon

The public release is **0.4.0-rc.6, build 10**. The ZIP is 869,934,668 bytes. SHA-256 is `e1af812a1094757068ae3eda3469500744f1dc193cbaf729340b25b98c2efdc3`. Apple accepted submission `9aa6debc-89fd-4c5f-adf5-79e03f4a8992`. The app extracted from that ZIP passed deep signature verification, ticket validation and Gatekeeper assessment. All 74,799 members matched the stapled app. [Public tag and assets](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.6)

The source gate passed with 2,990 Rust tests, zero retries, 913 Python tests reported (30 skipped), 39 Node groups and 14 SDK tests. The native settings checks exercised recommendation, name and size sorting. The two optional Heavy offers passed catalog tests against the 64 and 128 GiB budgets at 32K. Inference, speed, peak memory and tool use of those two downloads remain unmeasured.

### Release handoff, 2026-12-03 evening

Public RC6 is build 10. The next candidate is the signed internal build 14, source `4a9ce5d5402de2e5fcf3e5084cac6f9d798e0ab7` on local branch `ai/rc6-multifile-delivery`. The branch is available in the main repository even if the temporary checkout is removed. Build 14 was not promoted, published or submitted to Apple.

| Registro b13, Inkling Heavy Q8 | Time to clickable ZIP | Independent CLI checks after download |
| --- | --- | --- |
| M2 Max, 64 GB | 26 min 52 s | 6/7. Export changed ID 01 to 1. Duplicate source ZIP inside. |
| M4 Max, 128 GB | 33 min 19 s | 7/7, including ID 01. Duplicate source ZIP inside. |

Build 14 carries requested preservation into the planner's checks and removes a redundant source archive when its content and provenance match. Its live qualification was stopped at the founder's request before a verified pair of downloads. No two-Mac result is recorded for build 14. The complete build 13 source gate passed. Consult the saved build 14 gate log for its own outcome.

On the M2 the signed internal ZIP, prompt, verifier and local test evidence are under `/Volumes/M2 990 PRO/Earendel-builds/earendel-040-semantic-b14-qa/`. Internal ZIP SHA-256: `2671a57629bf4c12aa1856a488816cf05b0d9b8e979b96c4fb5bb40af2967de0`. The paired M4 chat ID is `01a23adf-c813-7663-86a3-97410310dc86`.

Resume from build 14. Check prior terminal events before sending a fresh request. Use the same saved Registro prompt, selected Inkling, Auto, lowest reasoning and Web off on each Mac. Save each archive through Download in the native chat, extract into a fresh directory, run the common independent verifier and inspect archive membership. Only after both complete successfully and the full source gate passes, merge, notarize, staple and validate the final distribution ZIP, then publish the public-source export as a new RC.

### Multi-file delivery reliability

The public RC6 failed the long Registro task on the 128 GiB Mac. A project that consumed CSV was routed to the single-document writer. Distinct filenames returned the first README receipt. The tool rejected a placeholder ZIP, yet the turn reported success. Count this as one failed request, including the time spent on all attempts.

On the M2 Max with the internal build 13, Inkling selected a project and delivered a clickable ZIP after 26 min 51.88 s. The ZIP saved through the native Download action was 21,244 bytes (SHA-256 `a2b69d7b4cd96bf11b05289c49bfc10a2fb812bcbec6988534105a8aa5168d60`). From a clean extraction the CLI passed six of seven checks. It preserved duplicate handling, atomic rollback and cent-accurate monthly totals, but exporting converted identifiers such as `01` to `1`. Its own tests passed. The source archive also contained a second archive of the same files. This is a failed first-attempt delivery.

For the corrected candidate, replay Registro as a regression and download the attachment from the native chat. Extract it into an empty directory and exercise its documented commands with independent input. For the Rust trial, build and test using the manifest in the download, then check the CLI output and exit status. Record build, Mac, effective model, elapsed time, operator intervention, and the first failing stage. Keep retries with their original request.

The 99% target applies to successful end-to-end deliveries on representative new requests. Track first-attempt successes over all attempted requests and report the sample size, with a breakdown by task and model. Keep tuned regressions and repeat runs on a second Mac separate from that rate. The current qualification has no measured 99% end-to-end result.

### Paired Inkling trial on build 10

Both Macs ran the public RC6 with **Arc Heavy · Inkling 2 Mini Q8**, automatic routing and the minimum reasoning setting. Each received the same warm-up, then the same five-word sorting request and Python file request in fresh chats. The M2 Max used the copy in Applications. The M4 Max used the app extracted from the public ZIP, with its own build 10 host and engine.

| Single warm trial | M2 Max, 64 GiB | M4 Max, 128 GiB |
| --- | ---: | ---: |
| Host receives request to first content | 11.084 s | 14.547 s |
| Host receives request to terminal event | 11.095 s | 14.561 s |
| Send to observed clickable Python file | 14.175 s | ≤17.64 s |

Both chats returned the five words in the requested order. Both downloaded Python scripts returned `1:02:01` for 60 and 3661 seconds separated by a blank line, and `0:00:00` for empty input. Each execution exited successfully. The M4 file timing is an upper bound because the link was already clickable when observed. The M4 UI monitor missed the first text, so both sorting measurements above use matching host events. This trial measures one request per Mac. It does not characterize sustained throughput or either of the two new optional models.

## RC5 for Apple Silicon

The RC5 build 7 archive for Apple Silicon is `Earendel-0.4.0-rc.5.zip` (869,856,221 bytes). Its SHA-256 is `8eef3f05198523686eefa5184dc3857a86b520968890c7a509cb1db36517fd61`. [RC5 release assets](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.5)

Apple accepted submission `f47335bb-8518-42ee-9798-92ab4e02cee8`. The app extracted from this ZIP passed signature verification and stapled-ticket validation. Gatekeeper accepted it as a notarized Developer ID app.

The seven Files checks passed, including a native AppKit executable that loaded a source file, filtered the tree and exercised saving. The empty panel hid the editor and Save action. The 16 chat progress tests passed, including the M4 tool-output format with a failed write, a successful retry, a repeated receipt and a second distinct file. The activity counted two files and retained all four calls in the disclosure.

The clean installations, first responses and independent M4 download verification below were on RC4 build 6. The following check used the public RC5 build 7.

### First model shown on a clean RC5 profile on the 128 GiB M4 Max

Before launch, the test profile had no Earendel preferences, WebKit data, chat database or models. At 13:59:19 CET on December 3, after skipping the introduction, the empty chat displayed **Arc Light · Gemma 4 E4B Q8**. The same window showed Arc Heavy downloading at 2% and 54.5 MB/s. The partial Inkling file grew from 1,078,984,704 to 1,138,753,536 bytes between 13:59:23 and 13:59:24. The tester observed the initial selection without opening the picker or sending a message. Afterward the personal profile reopened with its preferences, three chats and both complete models.

### Five new requests on the 64 GB M2 Max

Five requests sent through the native RC5 chat with Arc Light (Gemma 4 E4B Q8) all produced the requested result.

| Request | Observed result | Elapsed |
| --- | --- | ---: |
| Arithmetic about stamps | Correct answer of 27 stamps | 6.62 s |
| Translation | Correct translation | 1.77 s |
| Sorting | Correct order | 1.78 s |
| JSON attachment | Downloaded `binari.json`, 32 bytes, with the requested value types | 3.46 s |
| Python command-line utility | Delivered `settimine.py`, 390 bytes | 28.12 s |

The downloaded Python program returned 3, 0, 0 and 6 for inputs 10, 0, 42 and −1 respectively. It also rejected an omitted argument and a non-integer argument as expected.

In Files on the M2 Max, a project already associated with the chat supported case-insensitive filtering, a no-results state and restoration of the full list after clearing the filter. Double-clicking opened a file in the editor. Save changed its bytes on disk. Undo followed by Save restored the original SHA-256.

### Reopening the original M4 Max conversation on RC5

On the 128 GiB Mac, the tester checked the RC5 archive hash, signature, stapled ticket and Gatekeeper assessment and opened the installed copy in Applications. Reopening the same Heavy chat from RC4 build 6 showed **Ha scritto collaudo-128-b6.txt**. The disclosure retained the first write's missing-content error and the successful 10-byte write. The tester reviewed the saved conversation without regenerating the reply. Opening Files in a session without a project also showed the new empty state. The tester also imported a temporary project folder and selected it in an empty chat. Its reference appeared in the unsent draft and Files continued to show **No Project** before submission. Filtering and saving on the M4 were not exercised.

## RC4 build 6 for Apple Silicon

The archive `Earendel-0.4.0-rc.4.zip` is 869,908,273 bytes. Its SHA-256 is `d40d06eab46e7d2b60ada293b0fe6bd5e62eeaa8185b41b35ab64d8c8bbf3119`. [Release assets](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.4) · [public product source](https://github.com/formray/earendel/commit/1bc7202ec8290a81a2ee818354c163eb1658d3c7)

| Area | Evidence on candidate source |
| --- | --- |
| Models and providers | Native Settings regressions cover provider navigation, the unified library, and download-to-verification at an unchanged byte count. The transfer guard prevents a second request. Commits `f2abe497e`, `243ee851e`, `924613df5`, `b84459a21`. |
| Chat attachments | Seven project-panel checks and three browser checks passed for `aa41a8a0e`. They cover a pathless HTML source, the native browser button, and JavaScript execution in WebKit. A separate fixture chat opened the real 7,162-byte Mechazilla attachment, preserved its source bytes and started the game. |
| Cloud progress | Rust regression checks distinguish waiting for first text, writing, tool execution, and an interrupted stream under `51fba1941`. The timing from the observed RC3 cloud turn is recorded in the [integration audit](rc3-integration-audit.md). |

On the extracted RC4 build 4, five fresh requests in the native chat reached Arc Light (Gemma 4 E4B Q8) and received replies. Four answers were correct: a time difference, alphabetical sorting, a translation and a number sequence. For Python’s `len("brina")`, the model answered 4 instead of 5. This run measures those five requests on that model.

The same build exposed a collapsed editor when opening an attachment from chat. Build 5 fixes the competing width constraints. A native window regression checked the 440-point editor at two window widths and clicked **Open in browser** at its visible position. Testing the replacement archive through the app remains pending.

Build 6 passed eight Settings checks. At window widths of 1,100 and 1,500 points, the five provider disclosure arrows aligned at the right inset, within a point. The tests also checked the adjacent action and the placement of Save and the key creation link. A visual check in light appearance used a populated fixture catalog and three assigned roles at widths of 1,100 and 1,600 points. The heading stayed above the cards. Reopening the page in the isolated app bundle also preserved the separation with an empty catalog.

Apple accepted submission `f4a65904-c0bb-4f1b-9d9a-52bf7344cf88`. On the extracted app, strict recursive signature verification passed, the stapled ticket validated and Gatekeeper returned `accepted` with source `Notarized Developer ID`. Live checks still include a fresh model download and removal, cloud-provider persistence and the separate helper reasoning levels. The RC3 distribution details below identify the earlier archive.

## RC4 build 6 first install on the 64 GB M2 Max

The tester cleared Earendel's app data, models and saved provider credentials and installed the app from the final ZIP in Applications. Signature, ticket and Gatekeeper checks passed on the installed copy. Arc Light downloaded and loaded in about 3 min 15 s. Its first reply correctly subtracted 5 from 12 in 3.38 s. The tester selected Light for that chat because the composer proposed Heavy while Inkling was still downloading.

## RC4 first install on a 128 GiB M4 Max

The tester downloaded the public build 6 archive in Safari, verified its size and SHA-256, checked the app signature and stapled ticket, and confirmed Gatekeeper accepted it. The data and model directories were absent before launch. Setup downloaded Arc Light (8.03 GB) and reported ready after 5 min 3 s. After skipping the optional introduction, the first message asked for 7 + 5. Arc Light (Gemma 4 E4B Q8) replied 12. The engine recorded 0.416 s of processing. The time until the reply appeared on screen was not measured. The composer showed Arc Heavy (Inkling 2 Mini Q8) while Heavy was still downloading.

Two subsequent native chats tested explicit model selection on the same M4 Max. The selected model, reply attribution and engine request agreed in both chats.

| Selection | Requested result | Observed on build 6 |
| --- | --- | --- |
| Arc Light · Gemma 4 E4B Q8 | Uppercase `luna verde` | Replied `LUNA VERDE`. First content at 3.035 s, turn completed at 3.046 s. |
| Arc Heavy · Inkling 2 Mini Q8 | Deliver a plain-text file containing `ARC-128-B6` | Opened the attachment in Files and downloaded it. The download contained exactly the requested 10 ASCII bytes without a trailing newline. Its SHA-256 matched the app. The successful write occurred at 29.510 s, the turn ended at 37.559 s. |

The Heavy chat reported two files written. The first write omitted the content and failed. The retry produced the single downloaded file.

## RC3 first install on a 128 GiB Mac

The public RC3 ZIP passed checksum, signature, ticket and Gatekeeper checks on an M4 Max. The tester removed the previous Earendel installation and its app data, kept the existing macOS account permissions, and installed the downloaded app in Applications. Setup started the 8.03 GB Light download after four seconds and reported ready after 22 min 46 s. The first chat answered 2 + 2 with 4 within 4.7 s, attributed to Arc Light (Gemma 4 E4B Q8). The composer still showed Heavy while that model was downloading. During setup, Connections briefly reported that the local module was unavailable. These observations concern RC3.

## RC3 for Apple Silicon

[Download the notarized RC3](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.3). The archive is `Earendel-0.4.0-rc.3.zip` (869,860,046 bytes). Its SHA-256 is `32e62ee75d8045ab125901a2da9e9c2579c9d072be1ed4c2b45456844dc782ed`.

On the 64 GB M2 Max the app extracted from this ZIP passed Gatekeeper, signature and stapled-ticket checks. The native Settings window offers **Below** and **Above** for the project selector. **Below** is the default.

Apple submission `3c70d1c5-c5bc-43f8-98fe-1ad7c6f5225c` was accepted on December 3, 2026 (Europe/Rome). The five native requests ran on the earlier signed RC3 before the final presentation-only changes. The Lua output handled positive and negative integer arguments and zero distance. It rejected an explicit leading plus sign.

## Same-prompt comparison on the published RC1

On the M2 Max with 64 GB, local Inkling 2 Mini received the same 132-byte Python game request on baseline `d04d134f2` and RC1 `f8f3f2ab6`. From submission to completed chat response, the time fell from 17 min 16 s to 14 min 25 s. First write moved from 9 min 00 s to 5 min 34 s. The tester closed two generated test windows on the baseline. RC1 finished without intervention. This is one paired trial.

The tester downloaded and played the RC1 game. Arrow keys moved the player, catching apples increased the score, and R reset it. Stems left trails that eventually obscured the score and persisted after reset.

In a separate trial on RC1, the user left the language open for a text-processing utility. The cloud model chose the Mac's Perl interpreter. The 1,010-byte download matched the project file and passed four independent input checks, including Unicode, CRLF and empty input.

## Notarized f8f3f2ab6 candidate on the M2 Max

The complete check on the frozen production revision exited with status 0. The Rust workspace passed 2,971 tests without a retry. The Python suite reported 910 tests including 30 skips. All 40 Node groups and the Rust SDK check passed.

In the extracted application, a request to read the current main.py as a standalone download produced a clarification in about one second. A request to read src/main.rs also received a clarification. Following the suggested “Attach main.py” instruction returned a single 4,575-byte file. The downloaded bytes matched the original. The workspace and job receipts stayed unchanged and the test observed no cloud call for that transfer.

Two new chats received the same Harbor Light Python game request. The chats, reply IDs and project folders were distinct. Both games responded to two right-arrow presses with a successful docking message and restarted on R when played from the downloads. Times start at the stored user message, which has one-second resolution. This single paired trial measures these deliveries on the M2 Max.

| Model | First successful write | Job finished | Saved on disk | First download |
|---|---:|---:|---:|---|
| GPT-6.2-Sol through ChatGPT | 82 s | 132 s | 168 s | Project ZIP |
| Inkling 2 Mini Q8 locally | 291 s | 445 s | 473 s | Python source |

The local and cloud jobs overlapped. Both delivered on the first request. The ZIP for the separate Lua task contained all six project files, despite the request for just triple.lua. Lua was selected correctly, only triple.lua changed, and running the downloaded script with -4, 0, 7 and 7 produced -12, 0, 21 and 21.

Signal Garden used Rust and Bevy. The first write occurred at 66 s. A cloud call failed before receiving a response and the job ended at 279 s. The chat offered a partial ZIP, downloaded at 344 s. The 32,650-byte archive included the Cargo manifest, lockfile, README and Rust source. From its extracted sources, a clean target build completed in 45.66 s and all three project tests passed. Playing that executable with the arrow keys reached the blue flower and displayed “You reached the flower!”; pressing R restored the starting position and instruction. The game was playable from the first archive, while Earendel recorded a failed job.

On the Harbor Light branch, a second edit stopped at 11.9 s without changing a project file. Asking for the last completed project as a downloadable ZIP then opened cloud consent and started a new job at 7.9 s. The tester stopped it before any files changed. An independent subsequent edit added only keys.txt to the project. The first request to retrieve the previous archive failed. On the same branch, “Send the previous attachment.” returned the original attachment ID. A second native download produced the same 3,690 bytes (SHA-256 `5675d3420e194e8c160e08174358f4fad0923b6ec33065128eae8c63b0ef708a`). The workspace and job journals stayed unchanged and cloud egress recorded zero new events.

## Signed host on the frozen f8f3f2ab6 candidate

The host returned the original 2,739-byte attachment after Stop in Italian and English on the local and cloud paths. The original attachment ID, workspace and job receipts matched. In the cloud Python project, “Could you put the existing main.py in this chat as a separate download?” still selected the project route. “Attach the existing main.py.” returned only its 4,575 original bytes.

A second replay restored the same twelve chat messages, five receipts and four files from the Python project used in the Mac trial. The simulated model issued identical write and finish calls for both phrasings. The signed host performed the actual file writes, checks, packaging and upload. “This Python game also needs a standalone Lua helper called mirror.lua” and “Attach just that helper” selected Python and produced a five-file ZIP. Asking for a standalone Lua script and naming mirror.lua again in the delivery sentence selected Lua, ran the script syntax check and uploaded only the 107-byte mirror.lua. The difference arose in host routing and packaging with model actions held constant. See the [release notes](0.4.0.md#known-issues) for the workaround.

## Source transfer on the replacement build

The host extracted from the intermediate 2651356b0 app routed a request for the current src/main.rs into project work. An isolated HTTP replay used the original Bevy receipt and chat and branch identifiers. The corrected host returned the 8,585-byte source through the attachment upload and readback path. An explicit request to fix the source before attaching it still routed to the project. A conditional transfer with an unclear requested change produced a clarification. Two creation requests subsequently exposed an overly broad clarification in e89cb701e. The 906af0e5e integration distinguishes requests to create a new source from requests to retrieve the current source, even when both use the same filename. Its preview and dispatch check the current project for ambiguous transfers. The signed host in 906af0e5e passed seven isolated HTTP cases. Reading the uploaded main.rs returned 8,585 identical bytes in 1.033 seconds. The tests compared the workspace and job receipts before and after the replay. The 988e0f906 check uses the 906af0e5e production sources with an updated wiring test and complete Cargo diagnostic logging. Native trials on the replacement ZIP are pending.

## Additional Mac trials on 2651356b0

In the existing Python game folder, the cloud model wrote doubled.lua and delivered after 36 seconds. Running the downloaded script on -3, 0, 7 and 7 produced -6, 0, 14 and 14. The finish step checked two Lua sources and the person received a four-file ZIP. The request had explicitly asked for just the Lua utility. The mixed-project regression on 7985047a0 checks and returns only the named source, keeping an older Lua source and the Python file in the workspace.

When the operator stopped a change before a project journal existed, asking again for the completed download created another project job. Its brief included old instructions. The operator stopped that job before any source changes. The signed 906af0e5e host reproduced this admission error on the saved branch. Verification of the correction on a replacement ZIP is pending.

## Replaying a request for the previous attachment after Stop

On 7cfeab3a1, the isolated host replayed the saved branch in Italian and English through both local and cloud routes. The returned attachment kept the original ID. Opening it yielded the same 2,739 bytes (SHA-256 `68403e839a76bea6a1240ac50d2c90cc1fed4175dfb2aa8a1b9c0888157060c5`). Workspace contents and job receipts stayed unchanged. Requests explicitly asking for an edit still entered the project route. This replay covers retrieving a completed attachment. A subsequent request to make a *new* edit exercises a separate admission path.

## Notarized candidate on production revision ffa1cfc8e

Apple accepted the macOS 0.4.0 submission. The distributed ZIP has SHA-256 `d4c8625417cdfb415856e1f4e0b8875a051a1284460409387ddf125ba6ba4933`. The extracted application passed signature, stapling and Gatekeeper checks. All 74,798 manifest entries matched the stapled application, and the six extracted Rust executables matched their signed hashes. The application launched from this extracted copy on the M2 Max for the interactive trials.

On integration revision 05c570bba, scripts/check.sh exited with status 0. All 2,965 Rust workspace tests passed on the first run. The same run passed the Python, Node and Rust SDK groups. The integration delta from the signed source contained only tests. Live testing still found routing errors.

The same 331-byte Python game request ran in distinct Inkling and GPT conversations and project folders. Two local samples showed 43 additional decoded Inkling tokens during a successful GPT request. GPT started the project 1.6 seconds after Send, delivered it at 124.3 seconds and the downloaded ZIP appeared on disk at 140.8 seconds. The 2,511-byte archive contained main.py and README.md. Playing the extracted game with the keyboard produced “You win!” on a correct sequence and “Miss” on a wrong one. R returned to “Ready?” after both outcomes.

Inkling delivered the same brief in 527.3 seconds. Its generated Tk check defined a callback and never scheduled it. The operator closed that test window after 46.3 seconds. This timing includes the intervention. The downloaded 2,316-byte Inkling game opened on the Mac. Repeating the displayed 3, 2, 2 sequence won, entering 1, 1, 1 against 3, 2, 3 lost, and R reset the game after both. Both lanes received the same 21 tools on their first implementation turn. A later request in the GPT chat for the current main.py as a standalone attachment opened project consent, started another job and returned the 2,511-byte project ZIP. The before/after comparison found one new job journal and one newly written file, build/out/main.py. The source main.py was unchanged and the returned ZIP was byte-identical to the original game ZIP.

In the existing Python game folder, GPT produced shift.lua. Extracted into a fresh directory, the script returned 5 -7 -3 for an offset of -3 and inputs 8 -4 0. With an offset of zero, 2 2 remained 2 2. All pre-existing workspace entries retained their bytes and modification times. The recorded finish check covered Python only and the attachment included the old game sources alongside the Lua utility. The Lua implementation worked, while the host checked a different language and packaged the whole project.

After stopping an edit, asking for the last finished version started another job. It replayed the stopped edit, changed main.py and delivered a different 2,739-byte archive. On the language-open trial, GPT chose Python and delivered a 975-byte source file. Running the downloaded command on a file with repeated lines and an empty line returned 2, and an empty file returned 0.

GPT delivered the Landing Practice Bevy project on the first attempt in 5 minutes 1 second. The 31,073-byte ZIP contained Cargo.toml, Cargo.lock, README.md and src/main.rs. Building and opening the downloaded copy with cargo run took 2 minutes 5 seconds. For targeted keyboard input, the tester used the same compiled executable in a macOS application wrapper. Right moved the pod into the green zone, the game displayed “Landing successful!”, and R restored the initial position.

## Mac results on production revision 2177a6859

The tests used the app extracted from the notarized ZIP on the development M2 Max. Both Signal Memory games launched from downloaded archives. A correct sequence won, an incorrect one lost, and R reset each game. Inkling delivered in 644 seconds, including installing Tk for the Homebrew Python. The ChatGPT run delivered in 493 seconds, including about 381 seconds before the job started. It used the already-installed Tk and a prompt with an explicit project path. These runs cannot establish relative model speed.

The first Bevy archive compiled and passed its tests but panicked on launch. After one follow-up, the downloaded revision opened, collected both batteries, displayed victory and reset. The Lua initials script ran directly and printed the expected initials on unseen names. The ZIP also contained a Python wrapper and the job ran a Python check. Existing-file redelivery returned matching bytes without another project write.

## Mac results on production revision 1fc0f3d8f

The notarized ZIP tested on the M2 Max had SHA-256 `1b4effbfd6765c7f006f32f6878cf29905797a9d9e566be9b31452312a590e3b`. GPT delivered the Signal Memory archive in 141.5 seconds after job start. The downloaded game showed victory after the correct sequence, failure after a wrong sequence, and reset after each. The two identical prompts landed in the same conversation. Pressing Stop with the GPT response selected stopped Inkling. The jobs never overlapped, so these timings cannot support a model comparison.

In a separate new project, GPT delivered a single 668-byte Lua script in 36.6 seconds after job start. The downloaded script printed 27 for `-8 3 19 -1`, zero for `5 5`, and 18446744073709551615 for the two signed 64-bit limits. It rejected a fractional input with exit status 1. The host recorded a generic runtime. Switching an existing project from another language to Lua still needs an app test.

## Changes requiring qualification on the replacement ZIP

Check cloud selection throughout admission, queueing, generation and reload. A new empty project should require one Send after selecting GPT. For an existing folder, show which files can be shared before sending. With an independent local project running, check a real outgoing request and actual overlap. Check the reasoning control against the levels advertised by the selected provider. For an explicitly named script language, check both the delivered contents and the finish command.

A source test, an accepted notarization and an interactive test each cover a different property. Record the source revision, exact ZIP digest and extracted app used for each new result. The public release decision follows verification of the replacement artifact.

## Automatic chat routing and integrated Settings candidate

The release driver started packaging source `0fad5cbf525131d704d12cf401a0b0dfce2a63ff` on December 2. The integrated Settings window uses the production model catalog, transfer state, provider configuration, fallback roles and subagent settings. The chat composer allows Arc to route each request automatically, including in sessions with a legacy project preference. The full check and extracted-app qualification are pending for this source.

For the identical 132-byte Python game prompt, timing from the persisted user message to the job delivery event was 1,034.682 seconds on d04d and 864.663 seconds on f8f3. The starting timestamp has one-second resolution. Both runs attached one file. The original run needed operator intervention and a different Python/Tk interpreter to play the game. The second download ran, caught an apple and reset. Interpreter availability and model residency are relevant when comparing runs. The new candidate has no measurement for this prompt yet.

On the earlier notarized candidate 6f1b, Bell Tower reached victory and reset from the extracted download. The follow-up Lua script returned the expected output for three inputs, but the download contained four files instead of the one requested. On 0fad5, targeted host tests cover that mixed-language follow-up and the requested output. The Lua download still requires a native test on the new ZIP.

## Mixed-language follow-ups and the Paper Kite trial

On 6f1b, Inkling delivered Paper Kite in one chat turn, 57 min 24 s after Send. The downloaded ZIP contained Cargo.toml, Cargo.lock, README.md, src/main.rs and src/game.rs. On the M2 Max, the extracted project rebuilt in 4.11 s with a populated Cargo cache. Holding Right reached the lantern and displayed “Lantern reached”. Pressing R restored the start position and cleared the message. The first Cargo.toml write took 27 min 8 s. The two background game launches recorded with exit code -9 were stopped by the model through command_status. Both had already opened a window.

On 0fad5, an isolated replay of the actual Lua follow-up found that the host selected Lua but retained the prior Python project's window instruction. Production revision ffbc6adef corrects the standalone script's interface and makes failure reproduction conditional on the person reporting a defect. Six targeted tests covered admission, the model's instructions, file selection and the enclosing project's behavior. Two isolated HTTP replays on the signed ffbc6adef host also returned the requested source and the original stopped-edit archive byte for byte across 12 phrasings, with no new jobs or project changes. These replays used the signed host directly. The downloaded-app trial has its own results.


### Apple developer Python on the M4 Max

RC5 build 7 refused the spool_totals.py project before the first model call on the M4 Max with 128 GiB. Its Open terminal selected /usr/bin/python3. Outside confinement that launcher started Python 3.9.6. During the first admission check it attempted to spawn xcodebuild and exited with code 71. Using the interpreter selected by xcrun passed all four admission profiles on the M4 Max. The regression reproduced the refusal on the M2 Max and passed after the fix. On the M4 Max the signed 0.4.0b8 app, built with host commit efb8d4b8f, received the original request once through its native chat. Arc Heavy (Inkling 2 Mini) delivered spool_totals.py in five steps. Chat reported 2 min 12 s. The downloaded script produced exactly `a\t5\nz\t-2\n` from `z\t3\na\t-2\nz\t-5\n\na\t7\n` and zero bytes from empty input. Both executions exited 0.
