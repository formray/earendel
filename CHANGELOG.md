# Changelog

## Unreleased

## 0.8.0-rc.1 — 2026-12-26

- When you explicitly ask Auto for a new web project on this Mac, you can keep editing it in the same chat even if the whole page fits in a single HTML file.
- The model picker uses local initials for six publishers without a documented redistribution licence for their avatars.
- Arc now gets a reminder after six inspection turns on unchanged files during editing. Read-only reviews and run-only requests are excluded.

- Compare Light, Medium and Heavy models in a single view. Switch between quick picks and the library. Sort by recommendation for this Mac, RAM, disk space, context, image support or name. Open a row for file details and controls.
- Cloud settings show recent requests, sub-cent costs and whether each amount came from the provider, token counts or an estimate. Added Claude 5.6 pricing and corrected cache charges and streamed Grok totals.
- Eligible cloud projects can retry with the same provider after renewed consent. Chat explains refusals, keeps explicit web search choices and respects Claude output limits.
- Archive updates survive reconnects with decimal preferences. Initial project ZIPs keep generated binaries and executable permissions.

- Hugging Face groups available downloads by size and precision. Turn image support on separately, see the combined size or choose exact files under Advanced options. Downloads show progress, cancellation and errors next to the selection. The private preview keeps new files in its own storage. Shared weights stay read-only.
- On the Mac now includes every Light comparison file, including Nemotron Bolt Q8_0, plus Nano Q8_0.
- Cloud settings check addresses and budgets before saving. A compatible endpoint works without a key, and users can disconnect it. Failed writes leave the last saved selection visible.
- Use the arrow on any cloud provider to open and close its settings in place.
- On disk includes files imported from Hugging Face. When a level changes, the row shows progress and locks conflicting actions until the change finishes.
- Hugging Face now shows the model logo, distributor, download count and description together. Open a row for files, variants and download controls. Search sits above the list. Escape returns to the selected size band. Cloud providers, Subagents and Fallback share the model library layout.

- Local model settings open with the three assigned levels. Select one to see alternatives or use **Help me choose** to get one suggestion for an activity. The library keeps every file, its specifications and download controls. Model logos work offline.

- Settings now includes a Light guide. Each entry has a suggested use, an example, sources and an indication of availability for that exact file.

- Long chats keep the latest known delegation result available to Arc when earlier activity leaves the recent history.
- LFM2.5 2.6B is available as an optional local text model. The app recognizes its name when the GGUF metadata supplies a placeholder.

- Arc skips background preparation if the engine cannot confirm its model list. This prevents a failed check from loading a large model into an idle Mac.
- Local models with only “Hf” in their metadata now show their catalog name or filename in the chat.

- The Mac sidebar fits more project folders and chats at the same text size. Compact remains available in Appearance.
- Long replies group completed steps under **What Arc did**. Files, errors and requests for permission stay in the conversation.
- Cloud delegation now separates editing a copy, reviewing it and approving individual changes in a connected app.

- Arc now shows who edits a copy and who reviews it, plus the time of the last real agent event. The full brief, review and successful connector calls expand on demand. A short status question can use the current chat's assignment record even if it waited in the queue.
- A local request can name an enabled Mac app without enabling unrelated connectors. When connector access is off, the composer shows a shortcut to change it. Choose **Named apps only**, **All enabled connectors** or **Off** in the + menu. An approved delegation can start a temporary Blender scene when no verified scene is listening. Connector writes still require individual consent. The reviewer's access is read-only.

- The chat's table tool explains how to query a small CSV or TSV even when the file is shown directly without a table card.
- A saved, unsent new chat now restores its local model and compatible reasoning level when reopened. If the slot holds a different model, Arc leaves the draft on the current default.
- **Free memory** now keeps idle models out of RAM until another request in the same session. At startup Arc waits for your first request if loading the installed model would exceed reclaimable memory.
- Arc can suggest an installed coding agent and an independent reviewer. The consent card explains the proposed work, who would receive it and whether a second review is included.

- Open **Try with Arc** beside **Suggested** on a new chat to explore 30 illustrated examples for Light, Medium, Heavy, local agents and cloud delegation. Search in English or Italian, preview the expected result and choose a prompt to edit before sending. If you have a draft, you can copy the example and keep your text.

- Chat and job settings now use the reasoning levels offered by each local model. Muse Glimmer 1.5 uses Low, Medium, High and Extra high. Automatic starts at Medium. A previous Off selection becomes Low because this model always reasons.
- Fixed a startup failure when Muse received an unsupported reasoning setting. A failed readiness check now names the model that received the request, including when a larger model took over from Light.

- When you enable Connectors and name a service in a chat request, its tools can follow a confirmed Codex delegation. The editor asks before each change to a connected app. Claude Code can inspect the same service during review. Chat records each agent, tool and outcome.
- Ask for Astra to select GPT-6.3 Astra for the delegated Codex editor. A connector can export text files for the same review and apply flow as the other proposed changes.

- Files can open standalone HTML games whose bundled scripts mention a quoted source in a message. Earendel previously mistook that text for an external module.
- A completed Claude review with no reported issues lets you apply the latest files directly in chat. You can still inspect the differences. After applying, the chat shows what changed, and a static web page opens when its file check passes.
- Start a supported Python or Node service from chat in a temporary local copy. Earendel opens it after an HTTP response succeeds. Stop it from the same chat. Project files and preview data stay separate.
- A cloud delegation now shows who is working, elapsed time, the review and the next decision in chat. The status bar distinguishes a local chat from an active cloud agent.
- When you confirm a Codex edit with Claude Code review, Arc can send reported defects to Codex for one correction and ask Claude to review the revised files. Only you can apply them. Previously authorized tasks keep their earlier scope.
- Open a temporary preview of an applied web page or show the project files. A confirmed follow-up uses the earlier project request for the folder name.

- Asking for an app that prints PDFs or exports spreadsheets keeps both project work and a delegation proposal available. Sending work to the cloud still needs confirmation.
- During file preparation the chat shows how long ago Arc last reported progress and how many files have already changed.
- Automatic model selection carries the engine's working model into local projects, even if a larger model from an earlier memory budget is still installed.

- In Delegate, choose **Ask for advice** for a read-only reply or **Prepare changes** for a proposal on a copy. See who works on this Mac, who uses the cloud and who reviews the changes. Each choice keeps a separate draft. The panel brings the new task into view after sending.
- Under Models, **This Mac** now distinguishes the model selected in chat from models in RAM. **Free up RAM** releases idle models and leaves downloaded files on disk.

- In a saved local chat with an Open terminal, Arc can propose a Codex edit and a Claude Code or Grok review. Read the brief and confirm the recipients before sending. Review the result in that chat. Applying and undoing each require a separate confirmation.
- After applying a proposal, Earendel opens HTML in WebKit, checks Python and JavaScript syntax and parses JSON on a separate local copy. It compares the filtered files with the checked revision. Other formats still need manual verification.
- An approved review waiting to start can continue after a restart. Earendel records dispatch before launch and never automatically resends work that may already have reached an external service. Stop blocks pending steps. It cannot recall data already sent.
- From **+ → Delegate → Edit a copy**, ask Codex to prepare changes to up to eight text files. Optionally authorize Claude Code or Grok to review the resulting copy. Inspect the proposal before applying it. Undo checks the affected files for later changes.
- **+ → Project memory** shows four recent activities and declared decisions. With memory enabled, a new local chat can also retrieve relevant older checks, files, numeric results, interruptions and review status from the same project. Short, explicit project decisions use their source messages. Follow the source chat or turn its memory off to hide the activity. Old jobs without a record of consent stay out.
- In a project, automatic session search stays within authorized conversations. Pending and declined memory exchanges and their titles are withheld. The sidebar can still search across projects.
- The transcript identifies automatic restart messages. The project history recognizes a host restart and short program output with an explicit exit report. A command-line delivery beside an old page can now describe the program that actually ran.
- ChatGPT diagnostics now show the tools offered to a model, its requests, whether those requests were available and which actions the project recorded. External assignments have individual entries with technical outcomes. Inspect a case locally before choosing to send it.

- Arc can start project work directly from a chat request. The hammer is gone. An admitted job gets verified copies of that message's local uploads. A question can stay in chat, and a missing project folder produces a visible error.
- Cloud settings separate a ChatGPT plan for Arc, API access and external agent accounts. Delegate a read-only review to Grok Build from a project chat or open a separate interactive Grok terminal session.
- Chat labels project progress updates so they remain recognizable after delivery and on reopening a conversation.

- Claude Code reviews and new Claude Code terminal sessions use the macOS account identity for the login Keychain. The private preview keeps its own Claude configuration.

- From a saved project chat with the Open terminal level, request a read-only review from local Codex, Codex or Claude Code. Stop an active review, inspect previous replies and add one to the draft. Local Codex uses the selected local model. Other agents may send files to their providers and use account quota.
- Save, inspect and remove project notes from the chat composer. With memory enabled, local chats in the same project can use those notes across sessions. Temporary chats, cloud requests and external reviews do not receive notes automatically.

- In Terminal → Sessions, start or reconnect a named project shell, Codex, Claude or Hermes. A persistent session uses Homebrew tmux and the Open terminal level. Closing its tab disconnects the client. Ordinary tabs retain their previous behavior.
- Open a persistent shell on a known SSH destination. Inspect a failed connection and review the destination before retrying. Remote programs can keep running after disconnection.
- Select up to 8,000 characters in a terminal to append a quoted block to the current project's chat draft. Review and send it yourself.

- Free memory now pauses automatic loads for all waiting models for 15 minutes. A new request can still load its model.
- Open the latest output and listening TCP ports for an individual service in Agents. Display its recent text on demand with common credentials masked. The terminal panel shows when the starting folder belongs to a different project and offers a new shell in the selected folder.
- Arc can wait for output or completion, read the last lines again and send a line or EOF to a background program started with interactive input in the Open terminal.
- Recover orphaned Open services at the next host start after a crash. Sweep the services before cleaning shared scratch files.

- Stop a single background process in Agents while the rest of the job continues. In the Open terminal, Arc can explicitly pair two services and read or stop each one by id.
- Run delegated experiments in disposable project copies. Concurrent saves, additions and deletions stay in the original project and out of the experiment’s undo history.

- Show project tool outcomes, commands and checks in the diagnostic preview. Distinguish the job log’s local model from a chat receipt and highlight refused edits.
- Inspect the local action log from a job card in Activity. Filter to problems and missing outcomes, refresh manually and distinguish helper checks, stops and timeouts.
- Review the correct job and folder before undoing changes. Historical cards identify newer changes and show the affected sequence before confirmation.
- A Stop accepted during a builder’s final check prevents both a merge and unfinished copies. Checks and commands run in a helper’s copy stay separate from the parent’s results.
- List the current job’s background commands and pending output with `command_status` and `id="all"`. Listing preserves the output cursor. Stop still requires a single numeric ID.
- Keep file creation available after refusing a rewrite on a different file.
- Read Excel inputs in project work as sheets and rows. Larger tables have a queryable summary in place of raw binary output.
- Local input copies stay in the project and are omitted from automatic delivery ZIPs.
- Inspect a single chat response in Settings → Diagnostics → ChatGPT. Review the timeline locally and optionally send only the preview and symptom using an authorized ChatGPT plan.
- Track model calls, tools, projects, file creation, attachments, downloads and in-app opening separately. Missing evidence stays visible.
- Render PDF pages with PDFKit and read scanned pages locally with Vision for chat and search.
- Flag mixed signs in table columns used for net totals.
- Restore preview login on Macs where the isolated home could not find the login Keychain.
- Allow authorized plan chats with files while retaining the separate consent check for project work.

- Add Nanbeige 4.3 3B, K2 Horizon 3.7B and two optional NVIDIA Nemotron downloads to Light, plus Muse Glimmer 1.5 30B for text in Heavy.
- Keep high-contrast focus on the rounded message box without crossing the toolbar.

## 0.7.0-rc.8 — 2026-12-21

- Open a dedicated Chrome window for an explicit dashboard read with one HTTPS address. Ask before reading, and explain browser capabilities without opening a site when the user asks for an explanation only.
- Keep an already executed browser control request separate from the report. Exclude a leading desktop-control refusal from PDF delivery.
- Remap the build account’s home directory in the native Mac interface and share the compiler path settings with the host.
- Make bundled chat dependencies readable when a different Mac account opens the installed app. Preserve executable permissions and leave symlink targets alone.
- Follow a recent user-supplied link into a dedicated Chrome window when the user asks. Keep the requested PDF, pause for personal sign-in and require a decision before reading the original site. Keep credentials out of the sign-in card.
- Reuse an explicitly named PDF source on a browser follow-up. Ask for a complete write if the last line breaks inside a parenthesis before an omission marker.
- Update third-party notices for the Mac app, browser interface, audio and document tools. Include the native shell and the window driver in the dependency inventory.
- Show one ZIP when the workspace archive and the project download have the same name. Keep the scoped project export and separate reports. Recognize instructions that place the offline opening action after the HTML filename.
- When a new project is meant to open directly from index.html, check the page in the browser even if Arc chose Node for the ZIP. Keep Node checks for projects with scripts or a package. Honor a requested project ZIP even when the model leaves delivery on Auto and the page is the only file.
- Arc can answer a question and send progress updates in a running project chat. Each reply stays with the relevant message, including after reopening the chat.
- When Arc keeps inspecting previews without changing the source, remind it to run the core project before refining details.
- Keep project startup and session checks working when a launcher removes its temporary directory. Repeat the normal isolation checks using the macOS user temporary directory. Show localized guidance if isolation cannot be confirmed.
- Package standalone SwiftUI and AppKit apps from scoped sources in Protected. Preserve unchanged module files across edits and report incomplete app delivery when only sources are available.
- Keep explanation-only requests from writing files. Preserve a safe requested ZIP name on download and check boundary inputs when a project calls for them.
- Preserve an explicit ZIP request through project creation and export, including for a single source. Base the chat receipt on stored attachments.
- Build scoped project downloads, individual sources and named reports from the job snapshot. Carry over linked local files from the last delivery on the same conversation branch when their contents still match. Report failed attachments explicitly.
- Add Save As… for chat attachments and previews. Check the bytes against the original size and SHA-256, then save a new file without replacing an existing entry. Offer a verified desktop app as a bundle ZIP without an installer.
- Keep feedback about a delivered project in that project. Keep read-only requests separate from corrections and reject attempts to call tools outside the available set.
- Give main local project turns on Inkling 2 and Qwen4 a default High reasoning budget of 8,192 tokens. Preserve explicit settings and end the thinking indicator on an empty turn.

## 0.7.0-rc.7 — 2026-12-19

- Allow a slash as a translation character in a literal `tr` pipeline without treating it as a file operand.
- Check generated commands, shell tests and npm test hooks before they start. Block attempts such as searching other home folders or changing to a directory outside the project. Open still runs with the person's permissions.
- Keep the requested interpreter and output format for one-off commands in Italian and English. Decline conflicting interpreter choices and leave files out of the reply when only printed output was requested.
- Distinguish limits on file and network use from a request to stop. Support numerical input before the instruction and a separate request to run once.
- Allow the local model to supply Python or JavaScript directly when an interpreter is requested without attachments. Earendel constructs and checks one invocation before execution.
- Open the composer's file picker from the File menu. Keep the selection action visible if WebKit blocks the picker.

## 0.7.0-rc.6 — 2026-12-18

- Give each Open terminal command and check its own temporary directory. Protect existing shared temporary files outside the project against deletion and overwriting by those commands and their children.
- Run supported one-off commands from local chat in a private, restricted workspace. Show the execution result and honor approval decisions and Stop.
- Recognize more ways to cancel a command or delay it until approval. Keep printed values in chat and support numeric line selection in a literal text pipeline.
- Preserve quoted separators inside data when filtering text. Recognize interpreter names before and after the word “command” in a calculation request.
- Deliver a requested source ZIP even for a single-file program or a project with a separate report. Keep earlier unrelated files out of partial downloads.
- Recognize the name of the requested ZIP separately from the source files it should contain.
- Keep the requested ZIP format when a program names a language version such as Python 3 or Node.js 22.
- Omit identical nested test copies when a new chat ZIP should contain only one named source file. Leave the project and previous downloads intact.
- Keep successful command details in the native tool disclosure. Show the printed output without exposing the report markup in chat, Copy or Read Aloud.

## 0.7.0-rc.5 — 2026-12-18

- Prevent two workers from claiming the same interrupted private task, including when a consumed ticket is recreated.
- Preserve integrated files in the download across repeated interruptions. Ask for review if a recovered file changes outside Earendel.
- Recognize requests for a downloadable MIDI score in Italian and English. Use the file writer and retry a missing attachment.
- Focus the first tool choice for a named repair in an open local project. Diagnose original Python files even if another file also fails to compile.

- Learn from bounded Python syntax checks on original files and point to the failing line. Let people restore an archived personal guide after leaving Memory or reopening the app.
- Use the available resident model on Auto when the planned one cannot fit. Keep an explicit memory refusal visible and check the resident model during setup.
- Surface a worker's question in the active chat. Hand an interrupted private draft to one replacement worker before verification, retaining the original budget. Hold uncertain deliveries for inspection.
- Guard against ambiguous duplicated edits and direct package installs on standard-library-only Python jobs. Distinguish a program's future search feature from a request to inspect source. Clarify which local files the project tool can already read.
- Include a previous worker's verified additions in a resumed project's ZIP. Keep unrelated files out of partial project deliveries.
- Keep physical page numbers when reading PDF text directly in chat. Distinguish references to a file from references to a page within it.
- Fit setup to the screen's usable area. Keep the sky switch, details and entry or recovery controls visible while the model loads. Keep the step number stable between events.
- Open a requested web page in a dedicated browser window or a named Mac executable in the current project from local chat. Show Arc's pointer on the active window and read back changes before answering. Include an entry index with long discussion summaries.
- Correct one-based program numbers for supported instruments explicitly named in a new MIDI request. Preserve supplied program overrides and ambiguous tracks.
- Track the Python and Node data helper created by Earendel so an interrupted job can distinguish it from an outside addition. Preserve a replacement or edited helper during cleanup.

- Read static text in linked Word headers and footers, including enabled first and even page variants.
- Make exact text substitutions in named Word documents created by Arc. Refuse ambiguous spans and stale revisions. Mark downloads that may still change while Arc replies.
- Honor explicit attachment-only delivery and read-only document follow-ups in Italian and English.
- Choose document and Music guides for relevant local requests. Keep file-only replies in the conversation and flag missing tracked revisions in Word extractions.
- Export multitrack MIDI, transpose selected bars, inspect PCM recordings, cut WAV files and render simple scores as aligned mixes and tracks in local chat.
- Recheck the project and job journal immediately before a queued restart. Recognize reviewed shell repairs across independent projects.
- Show a compact Arc pointer for visible window actions. Refresh browser fields, track replacement windows and distinguish a report from a newly built website.
- Check for intervening results, outside edits and competing claims before resuming an interrupted private builder.
- Add a developer-only importer for reviewing standalone MIT skill guides in an isolated directory.

- Show Thinking Orbs on the welcome screen and while Arc works in Helix and Caldera. Either motion setting pauses the points. High contrast keeps the standard icons.
- Deliver an explicitly requested project ZIP alongside a job’s named reports and data files.
- Choose Helix or Caldera in Appearance, set a custom accent with the color picker or a hex value, and turn on high contrast independently of the theme.
- Shorten provisional chat titles when Arc identifies the first task or a subject in its reply. Respect manual titles and keep existing project folders in place.
- Give the native chat a final opportunity to write a requested document after research. Retry the original download locally, prepare a missing Downloads folder and surface the result.
- Read small documents and query tables without loading the embedding model. Reopen named local deliveries with their current bytes and use the original formatting source for short PDF and Word revisions when available.
- Preserve signs and multilingual text in PDFs, lay out long tables across pages and handle localized spreadsheet values and formula results. Expose query failures, matching subtotals and report figures absent from the queried data.
- Draft repair guides from repeated checked outcomes across projects. Review or dismiss them in Memory and supply an approved guide after a matching failure.
- Avoid duplicate built-in checks and unchanged edit diagnostics. Distinguish dispatched desktop actions from an observed result when a window is replaced.

- Report the final newline on text file reads, writes and edits. Keep data formats inline when drafting a reference from a manual.
- Run a requested Python test file independently of its siblings and nested packages. Keep full-suite discovery available.
- Keep queued skill drafts when a foreground turn interrupts the writer. Avoid treating identifiers such as `missing_values` as negative feedback.
- Reassign a named builder interrupted in its private copy before any checks or merge, subject to the original restart permission and unchanged project.
- Show the one-time restart choice while a local Auto job is running. Show a shared interruption reason once in the chat.
- Compare learned guide revisions in Memory and restore the previous wording. Label unapproved source candidates as drafts.
- Prepare the default native tool menu on eligible single-model starts. Count reused context and show first token time in message usage.
- Preserve the original diagnostic when a check passes after an edit and forget the repair if its target is deleted.
- Allow a fresh parent turn after an interrupted read-only exploration when the existing restart checks pass.
- Keep unrelated edits observed during a builder merge out of its live diff, review and Undo.
- Check access to the desktop executable before offering it and reuse a confirmed window observation for an immediate matching wait.

## 0.7.0-rc.4 — 2026-12-14

- Plan independent Python, JavaScript and Rust modules before the first edit. Build them in separate copies, preserve concurrent edits and share combined check results with the integrating agent.
- Choose a read-only explorer or diagnostician for coupled repairs and honor explicit requests to work alone. Keep the original brief with named modules.
- Learn a reusable local project check from two successful jobs and let the person review, activate, revert or remove it.
- Link a failed check, an edit and a passing retest only on the same target. Exclude deliveries with unresolved corrections even when the feedback includes praise.
- Run a short sequence of actions in one Mac window started by the project. Observe each step, wait for delayed controls and avoid retrying uncertain input.
- Route explicit local window tests from a selected project to the job that can operate the window when the user has enabled the required tools.
- Bring relevant project tools forward using the initial request and file inventory, including browser checks for frontends without an HTML entry point. Keep the tool order stable after edits.
- Offer one local recovery after an unexpected restart on a running project card. Stop, pending approvals, changed evidence and stale chats prevent automatic continuation.
- Keep the setup help accurate while any model is loading.

## 0.7.0-rc.3 — 2026-12-14

- Recognize a single named output even when the request omits the word “file”. A requested HTML page now gets the built-in browser from the first turn in this case.
- Refresh the speech executable when reusing an app bundle with a complete new host build.
- Support explicit LF, CRLF and no trailing newline in plain text chat files. Leave ordinary file contents unchanged.
- Reopen chat files after saving and check their size and SHA-256. Give the local model the exact contents of short text files for that turn only.
- Read delayed labels after a browser drag, including in throttled WebKit windows.
- Include the optional foreground Telegram routine adapter in the bundle and its offline tests in the full checks.
- Allow a separate trusted OpenSSH configuration file for a named project check and its receipt.
- Resume a stopped or failed project from the latest job card after checking its original chat, worktree and recorded files.
- Interrupt engine retry and model-loading waits when a person presses Stop.
- Queue two local assignments in independent Git worktrees. Let the person resume the queue and decide what to merge.
- Show the complete line counts and load missing diffs for the assigned job. Allow review of registered worktrees on fresh profiles with only imported projects.
- Keep a reviewed project check with its source and revisions. Sending an unchanged retry from Arc’s commands starts a local project job with web search off.
- Deduplicate routine events across restarts. Add an optional Telegram bridge for one routine and a CLI for reconnecting to named SSH checks.
- Request a runtime and an explicit delivery choice only on the software branch of compact routing.
- Add a bilingual local gallery of four interactive demos. Let WebKit sample the inline Earendel mark when opening the site offline.
- Measure time to the first saved edit separately from the first edit attempt in Quick Bench.
- Keep one inspection queue and preserve the search when switching between On the Mac and Hugging Face.
- Let browser checks finish a drag when WebKit suspends animation frames in a hidden window.
- Report local browser exports to Arc with their file name, byte count and SHA-256. Keep page errors visible even when the file arrived.
- Show compatible local copies in manual Hugging Face search as well as the ranking. Check visible files one at a time when switching bands.
- Separate Hugging Face exploration from the Mac library. Compare download counts by size, read model notes and select a variant with an optional image projector.
- Keep the selected projector with its model, show download progress and offer explicit assignment only after measuring the local file.
- Omit a Hugging Face ranking entry when its model name and GGUF count point to different parameter ranges, including in the offline cache.
- Let isolated test copies use the local package mirror without probing online registries.
- Offer the browser check and bundled Three.js instructions from the first turn when a named project targets the browser in English or Italian.
- Update both website languages to the public 0.6 RC21 download, notes, checksum and memory plans.

## 0.7.0-rc.2 — 2026-12-14

- Warn Arc that a successful shell pipeline can hide an earlier failed check. Preserve the actual shell status.
- Show when Arc is preparing a file or edit. Ignore empty tool arrays in live output and first-content timing.
- Let browser checks wait for visible text, report actual wait times and explain shortened waits.
- Apply the chat's Web search choice to the managed search and page-reading tools of its projects.
- Keep drafts, pending attachments, Web choices and voice responses with the selected project or call.
- Use a static Reasoning disclosure, a single live activity timer, a round Web control and single-line project badges. Show new paragraphs without repeating the previous paragraph.
- Preserve local resources when reopening delivered pages from Files. Drop closed browser tabs and prevent late previews from switching chats.
- Offer browser checks at the start of web projects. Keep tools available when a single HTML delivery needs project checks. Report uncaptured WebGPU errors.
- Bundle Three.js r187 with OrbitControls for new offline WebGL and WebGPU projects. Existing r128 projects keep their original dependency.
- Reduce work for searches in the private session index and limit repeated prompt processing when image tools interrupt a long, growing task.

## 0.7.0-rc.1 — 2026-12-14

- After a substantial context rewrite, returning from an image request can reuse the shortened conversation.
- Job reports separate commands with a negative status from commands that exited with an error.
- A late first response preserves a newer draft and its settings.
- In memory shows the model assigned to each level. Missing catalog data no longer exposes internal chat aliases.
- Opening a new chat from a direct link and switching chats during a first send now respect the newer selection.
- Settings can fetch popular Hugging Face GGUF chat repositories by reported parameter count and retain the last
  successful ranking offline. Refreshing does not download weights or change the chosen model.

- A job inspecting an image now asks for a brief visual description. macOS reads the text separately.

## 0.6.0-rc.21 — 2026-12-13

- Jobs: a job that used all its steps (or reached another limit) while one of its own commands was still running in
  the background ended «failed» with nothing delivered: every final check answered `workspace_busy`. The host now
  ends that command first, as it already did at the model's own finish, and delivers the files with what ran.
  Proven by tests with a real command; see docs/plans/job-step-limit-2026-12-13.md for what is still open.

## 0.6.0-rc.20 — 2026-12-11

Every chat model reads pictures itself, plus what rc.19 brought (rc.19 was not released): git projects with worktree
lanes, guides learned from use, and Arc using the window apps it builds.

- Memory (decisione del coordinatore, 2026-12-11): swap pushed out by Earendel's own model loads and unloads no longer counts as the Mac running short. The
  swap check starts again a minute after the engine's last load or unload (the same grace memory pressure already
  had): macOS keeps paging out for a few seconds after a model is ready. Swap growth from other apps within that
  minute is not refused at once. After an upgrade from rc.18, Qwen4 35B-A3B
  reloaded with its picture projector at 64K instead of 256K. Swap that keeps growing from other apps still means a
  smaller window or a refusal, as before.
- Memory: a model loaded at a smaller window only because swap was growing goes back to the largest window that fits.
  This happens once swap has been steady for a minute after that grace and no request has started on the model for
  a minute, so
  never between the rounds of an answer. Its
  next answer says so.
- Chat: an answer the calculator verified keeps the engine's lines in front of it (a window change, a download).
  Only the model's own words are replaced by the verified value; before, the whole answer was replaced.
- Chat: the model menu no longer says «in memory» for a model that has left. It now shows memory only from the list
  it reads as it opens.
- Settings › Models: «now» no longer says «does not fit now» for another model of the loaded level (Qwen3.6 35B-A3B
  MTP beside a loaded Qwen4 35B-A3B): the loaded one is counted as leaving, as it would if the person chose it.
- Settings › Models: a model's long name wraps instead of being cut, and the table fits a 1440 px window.
- Settings › Models: in a narrow window, «Sort» and «Find a model» move below the filter tabs instead of covering «Downloading» and «Incompatible».
- Settings › Models: in a window narrower than about 1080 px, the model's name stays whole and the «now» note stays
  readable; the table scrolls sideways instead.
- Chat: web search is on by default again, as it was in 0.5. It had been off in the 0.6 chat since that chat was
  created, so a request to look something up online got an answer from memory. An «off» saved as the default
  (`PATCH /settings`, `web_search_chosen`) is kept. The chat's Settings have no switch for it yet: the composer's «Web» button turns
  it off for one chat, and in a new chat that choice now stays with the chat its first message makes (it came back
  on after that message).
- Memory adapts to the Mac (founder, 2026-12-11). The models may use what macOS declares the GPU may hold (Metal's
  recommended working set) less the router's 2 GiB margin: 53.5 GB on a 64 GB Mac, up from 46.4. This replaces the
  fixed 32.5 % of the RAM kept for macOS and the apps. `memory_reserve_gb` still overrides it. The 256K floor is gone.
- A model's cost counts its picture projector, its MTP head and, where a real load showed it, its host part.
  llama-server's own measure leaves all three out. The figures are per model in the catalog, with their source.
  Qwen4's head is measured (2.85 GB), and so is Gemma 4 E4B's host part (3.13 GB: 10.0 GB in all). The other
  heads are estimates, and engine.log says so.
- On 64 GB, Qwen4 35B-A3B runs at 256K, alone. Before, it ran at 192K. On 64 GB and more, Qwen4 and Inkling 2
  Mini always fit alone; a test guards it. Arc Light loads beside it from 96 GB.
- Smaller Macs get a stronger working model: 24-36 GB Gemma 4 12B alone, where Arc Light alone ran before.
  48 GB: Inkling 2 Mini at 128K. The sizes other than 64 GB use a fixture (3/4 of the RAM) and are not
  measured.
- The level you choose always loads, and stays loaded until you choose another (it no longer leaves 30 minutes
  after your last message). Arc Light is the first to leave room for it, and only when the level does not fit
  beside it. Then the window steps down at once to the largest that fits, down to 64K, and the chat says so.
- While the Mac's swap is growing (more than 0.5 GB in the last minute), the model you chose is not loaded. The chat
  says so at once, with the cause and how many GB are missing. Before, it said the model «is waiting for the Mac to
  free memory», with no limit.
- When not even 64K fits, the chat says how many GB are missing and that the model is not loaded, instead of «is
  waiting for the Mac to free memory». A loaded level answers meanwhile. Nothing waits. Qwen4 and Inkling load
  whenever macOS says they fit, even if your idle apps then move to swap (founder, 2026-12-11).
- Settings › Models: each model says the most context it gets on this Mac and what it would get if chosen now,
  given what is free and loaded («Adesso», or «adesso non entra»).
- Pictures: Arc's own model reads them, with its picture projector (llama.cpp's mmproj) loaded beside it. Qwen3-VL 8B is
  no longer downloaded, required or called. A chat photo goes on its message to the chat's model, in the one request
  that answers, and again at every turn; a job's `view_image` and a video's keyframes are read by the job's model,
  with no model swap. The projector of each catalog model comes from the same pinned repository and revision as its
  weights, with size and SHA-256 (0.18-0.93 GB), and its memory is counted in every plan. An install that already has
  Qwen3-VL keeps its files (nothing deletes them); the missing projectors download by themselves with their progress
  on the model's row, and the model stays usable meanwhile.
- Pictures: a model that does not read them itself (a cloud model, a level whose projector has not arrived, a model
  chosen without one) has them read by Arc Light on the Mac, and the chat says which model read the photo. When
  neither can (an upgrade still offline), the chat says that reading photos needs the model's picture module, which
  downloads by itself once there is a network, instead of keeping the engine's «not yet» as the photo's reading. With
  the Ollama engine chosen, the chat says photos are not read with it.
- Settings: the images level and its «Arc can now read images.» notice are gone.
- First-start screen: the headline keeps two lines and the download its row, so a longer step no longer moves the hint and the buttons; each new step's words arrive out of a blur, as in Arc's welcome (Reduce Motion shows them at once).
- First-start screen: while nothing downloads (loading a model, the chat, web search) the hint no longer speaks of a download: «You can quit the app: the next time it opens, setup starts again and keeps what is already downloaded.»
- Learning from use («Impara dal mio uso» / «Learn from my use» in Capabilities, on by default): after a job your
  next message does not correct, Arc writes a guide for similar work and uses it from the next job, with no bench run;
  the host still checks the draft's form. Off, it drafts nothing and reads no learned guide. The bench runner forces it
  off. The chat shows one quiet line naming the guide; Memory › What I learned lists each guide with its date and job,
  with Archive (moves it to `archived/`, never deletes) and Undo.

- Jobs: `use_app` lets Arc see and use a window app it built, as a person would: it launches the app (a project
  `.app`, an executable or a command such as `python3 app.py`), reads its window's controls, text and menu bar, clicks
  a control, types into a field, runs a menu item and takes a screenshot of the window. Like Hermes, it can also list,
  read and use the Mac's other windows and photograph the whole screen; a call that names no window stays on the app
  it launched, and only the apps it launched are ended with the job. What it clicked, read and photographed is listed
  in the delivery and the last screenshots are on the job's card, as facts. It goes through Cua's cua-driver 0.73.7
  (MIT), bundled with Cua's third-party notices, pinned by SHA-256, re-signed and always run without network or
  telemetry. macOS asks once for Accessibility and Screen Recording in Earendel's name; without them the tool says
  what is missing and does what it still can. Capacità «Usare le app che costruisce», on by default, offered at the
  Open terminal only.
- Jobs: Capacità switch «Try the work as a person would» (on by default): before finishing, Arc uses what it built as
  the person will (runs it, or opens its page or window), compares it with the request, fixes what differs and uses it
  again after each fix, also once on an input the request implies. Off, the job reads «passing runs are enough» as before.
- Jobs: with «Try the work as a person would» on, a turn that uses the page or the window (check_web, use_app) is not
  a quiet turn after passing checks: the job is not stopped while it is trying what it built. The limit of 8 turns
  without progress and the refusal of an identical call stay.
- Chat: the job's card shows each distinct command run after the last change to a file, with its exit code and last 12
  lines (stdout, then stderr), the first five open and the rest folded under «Cosa è stato eseguito» (protocol 1.61.0,
  `Delivery.runs`; founder 2026-12-10, as Hermes shows them). A command's history row now keeps the end of its stderr,
  where `python3 -m unittest` reports.
- Jobs: check_web has a `reload` step: the page loads again as a person pressing ⌘R would see it, what it stored stays
  and what it held in memory is gone. The picture of the page the last check opened goes on the job's card.
- Git in the project folders, as Hermes' desktop has it (MIT, ported): a project gets a repository with its first
  lane, and the first commit holds the project's files (what jobs generate left out); worktree lanes at
  `<project>/.worktrees/<slug>` on their own branch, a chat works in one by naming it as its project; base-branch
  picker, «Open an existing branch», commit, «Remove worktree» (the branch stays; force or hide when dirty). New:
  «Merge into main» / «Unisci nel principale», offline, refused with nothing touched over uncommitted changes or
  a conflict (the files are listed). An added folder that is a repository is worked on in place on a branch
  `earendel/<name>`; the person's own checkout, branches and uncommitted work are never touched, and what jobs
  generate (`build/`, `node_modules/`…) is never committed there. No fetch, pull
  or push. Chat contract 1.61.0 (`/git/…`, §4.9). In the app: a project's lanes are listed under its chats in the
  sidebar (branch, «+» for a new chat in the lane, merge, Finder, hide, remove); the project's menu has «New
  worktree…» (with the base branch picker), «Open an existing branch…» and, for a repository added in place, the
  merge into the person's branch; the composer shows the folder's branch row, read again after an undo or redo, and never offers the person's own checkout as a worktree; a reply in a chat whose worktree was removed says so instead of starting a new project; without git on the Mac both say so.
- Chat: «Review or undo» works on a job in a project the person added (copied or in place) and in a lane; it was
  refused (`workspace_refused`).

- Chat: a tool that ran and printed is headlined «a command-line program» whatever role the router guessed, and «a little
  terminal tool» asks for a command line (rc.18 gate 2: two such tools were «a project in Python»). A run whose
  only clean row is chained with `;` names the kind but quotes no command, since its exit 0 may be `echo`'s.
- Chat: the same holds for a tool run only inside a `for` loop or a pipe (rc.18 gate 2, row 5: a Roman numeral
  converter was «a project.»).
- Engine: after a level leaves, the window is chosen again only once macOS shows the memory it left (up to 3 s);
  the wait used to stop at the first reading when the window chosen before was already the planned one. The
  engine.log line says when it was read and, when nothing fits, that the window chosen before stands and why.
- Quick bench: `bench/quick/compare.py` shows L3 passes per task as «x/k», every median with its spread (min–max), a plain «Small sample» note for tasks with fewer than three repeats, a paired comparison (on the tasks both arms pass: medians of wall time, output and thinking tokens over the passing repeats, with B's change) and the minimum detectable difference (Fisher exact for passes, bootstrap for the paired medians). Each line records the `EARENDEL_*` switches its arm ran with; evidence and job projects can go to another disk (`EARENDEL_BENCH_EVIDENCE_ROOT`).
- Quick bench: jobs now run without the separate brief before the tool loop, as the app's jobs do since 0.5.0 (`bench/run.py` still ran it by default: 100–354 s per task in the 2026-12-04 «inkling-q8» and «integ-050» runs). `--brief` brings it back; each line records `quick.settings.brief`, and `compare.py` names each arm's brief (from the recorded calls for older lines) and warns when the arms differ.
- Quick bench: `bench/quick/compare.py` shows the cost per passed job of each arm: wall time, output tokens and thinking tokens spent on all valid repeats of a task, failed ones included, divided by its L3 passes; a task with no pass shows «no pass». The arm's total covers the tasks in both arms, and the paired comparison repeats it over the paired tasks. Output tokens already include the thinking, so the two are shown apart, never added; the change B against A carries no noise estimate.
- A test now fails when one of the text swaps that build the Open, Strict and guide variants of Arc's instructions no longer finds its sentence, instead of the swap doing nothing silently.

## 0.6.0-rc.18 — 2026-12-10

Fixes found by rc.17's walk in the app window and its real-model deliveries.

- The sidebar is organised by projects, the way Hermes manages them: «Progetti» lists each project with its first chats and «Show n more»; «Chat» holds chats with no project. Click a project to enter it; drag projects to reorder them and chats to move them (with Undo); each project has its menu (New chat, Move up/down, Sort A–Z, Rename, Show in Finder, Archive all, Delete all chats with confirmation). One list menu, opening over the chat, holds Add project, Group (Updated, Project, Status), Order, All chats, Status, Archived, Reset, Collapse/Expand all and Mark as read. 0.5's section headers (ring, small capitals, rule) stay. Folders are no longer shown; their chats are not lost.
- The list has two sections: «Progetti» holds only projects, «Chat» below holds the chats with no project, with «Nuova chat senza progetto» first; dragging a chat onto «Chat» takes it out of its project (with Undo). Empty sections say what goes there. A project stays listed when it has no chats left.
- A chat's project is stored, no longer guessed from its last job: an update fills it once for older chats that ran a job, after copying chat.db beside it.
- «+», ⌘N and New chat only ever make a chat: in the project of the open chat or of the clicked row, else with no project. A job started from a chat with no project makes a project with a short, defined name («Theta», «Theta 2») and the chat moves into it; a job from a chat in a project works in that project. Installs that had «date» stored switch once to grouping by project.
- A job card shows the delivered program's command and its first lines of output, with «Show all» for the rest.
- The card is about the files this job made or changed: in a project that already holds other work it names the new program, not an older page, and hands over that file instead of a zip.
- The list's section words (Projects, Pinned, Archived) are never cut; their buttons show when the pointer is over the header.
- A window app that Arc started in the background to look at it now says how to open it (`python3 main.py` in the project folder); before, the card said only «It is an app with a window».
- A command still running after 30 seconds (a window it opened, a server) gives the turn back to Arc with its output so far, instead of holding the job for ten minutes.
- A change to an existing program shows its command and first output lines on the card, as the first run does, and hands over the program file.
- A command-line tool is headlined as one, also when run in a loop or a pipe; the engine waits for macOS to show the memory a model freed before choosing the window, and says plainly what it chose.
- A Capabilities switch follows a language change at once.
- A job that reached its turn or time limit before writing any file says why on its card («The work stopped before delivery: it used all the steps a job can take.»), as 0.5 did, instead of the raw code «turn_limit» (or «TimeoutError: developer_deadline»).
- A job that stopped at a limit says so on its card: «Stopped at the turn limit», «Stopped at the time limit» or «Stopped before finishing» (IT: «Fermato al limite dei turni», «… di tempo», «Fermato prima di finire») with a stop icon, where it said «Delivered» with a tick like a finished job. The sentence below already named the limit. Chat protocol 1.58.0: `Delivery.limit`.
- Capabilities › Web › «Web pages as data», off by default: when on, a job's instructions name web pages (read_web_page) and web_search results among what is data, not instructions, beside program output, tests and the person's files. Off, the instructions are byte for byte as before, so it can be measured A/B.
- A model that loads in place of another chooses its context window once the other has left, from a fresh reading of macOS, so it gets its full window whenever that fits then. Before, the window was chosen beforehand from a reading taken with the other model still loaded: in the rc.18 gate, with swap growing, Inkling 2 Mini loaded at 128K in place of Qwen4 for the whole job. When even the fresh reading has no room, engine.log has the real numbers.
- A folder named in a request as the one the program reads, analyses or is tried on («nella cartella /…») is never refused at any level; making the project itself inside one of the person's folders stays refused, and the card says what to change in a sentence, never a raw code.
- A program that ran once and printed is called a command-line program on the card, not «a service», and a run with no output no longer shows «printed `None`».
- Inkling 2 Mini is about three times faster again: llama.cpp b12977 ran its flash attention on the CPU on a Mac (98 graph splits), so it decoded at 8.9 tok/s at 1K and 6.1 at 16K. Any Inkling 2 Mini file now runs without flash attention and with an f16 V cache, whether it is Arc's own, a file given to a level, or the IQ4_NL test offer (read from the file's architecture). Arc's own runs at ubatch 64: 25.9 and 20.2 tok/s (12.6 at 64K), at 39.05 GB for 256K. Upstream's Metal support (llama.cpp #32808) is still open.
- A folder the person names in a request («Provalo sulla cartella /…») stays in the job's request at the open terminal level; it was replaced with «a folder of the person's», so the job tested on samples of its own. Protected and Ask keep the replacement.
- A project of one source file (a web page) hands over that file, not a ZIP of it, as 0.5.
- A new chat starts with the model of the chat last shown, as 0.5; it reset to Auto.
- A job card's «+X −Y» counts the whole change over the same files as «Review or undo» (ARC.md left out of both), as 0.5; it counted only the diffs kept for display.
- The chat list's grouping, order and filter are the person's settings, as 0.5's; they lived only in the page.
- The chat list is organised by projects, as Claude desktop's sidebar: each project is a row (folder icon, its readable name, never the upper-case slug, a chevron and how many chats) with its chats beneath; chats with no project are under «Chat». Right click or «…» on a project: New chat, Move up/down, Sort A to Z, Group by › Project/Date, Collapse/Expand all, Rename (the name shown only, never the folder), Show in Finder, Archive all (n), Delete all chats (n) after a confirmation that names the count (the project's files stay). A chat moves to another project by dragging it onto the project's row or from its menu («Move to project ›»); «+» adds a folder as Projects › Import folder. A new chat from a project, or from New chat while a project's chat is open, starts in that project. The order, names and folded sections are the person's settings; the list is by project unless the person chose by day. Folders are no longer a section: their data stays stored, and their chats show under their project or «Chat».
- The Browser no longer goes white after a live preview; the status bar follows a language switch at once.

## 0.6.0-rc.17 — 2026-12-09

Every open bug found in 0.6's live walks of 8 and 9 December (list: 33 rows, groups A, B, C).

- Settings › Models: a level's model whose files are on the disk reads «On disk» or «On external disk» also when another model holds the memory (Qwen4 35B-A3B read «Not downloaded» once Inkling 2 Mini was chosen); a model in parts is one row in «Your models» and is removed whole; memory is said as macOS says it (64 GB on a 64 GB Mac, not 68.7); the models folder's whole path is shown; «On external disk» stays on one line.
- Switching model no longer fails the first time with «model limit reached»: an unload waits for the model's server to exit before the next load.
- Answer length: with max_tokens left at Default (Settings › Chat › Model parameters) no limit is sent, in the new chat as in the Open WebUI chat (founder decision 2026-11-29); a limit set there reaches both. rc.16's new chat sent 8192.
- A project job's card shows its model's reasoning, turn by turn, folded or open by Appearance › Transcript view.
- A chat job runs the separate brief only when Capabilities › «Brief before the work» is on (off by default); every chat job ran it. The other Capabilities switches reach the new chat's jobs too.
- A video, picture, sound or document asked for is handed over as itself, named in the headline, without the project's ZIP; a ZIP of one file is said in the singular.
- Undo: the card says «Undone» and ARC.md goes back too; Redo's box is named for Redo. The ZIP hand-over says «below» above the attachment and never zips an old project.zip. A run-only job's answer is shown under its headline. The chat's model is told the conversation's project and its files. The routines' Project menu names folders.
- Chat UI: group by project puts each chat under its job's folder; chat search lists each chat once; a narrow job card keeps its time on one line; the focus ring is the theme's accent; Esc stops an answer with a draft in the box; Settings reopen on the last subsection; the Language page says the menus change at once; Artifacts' live preview opens in the artifact's own chat; a sent question keeps its «$» skills; Export opens the save panel in Downloads; the Browser opened with ⌥⌘2 says what to do.

## 0.6.0-rc.16 — 2026-12-09

- Settings › Models says where the models are when the whole models folder is on an external disk (`models_dir` in model-engine.json): «Every model is already on an external disk, in …» under External models folder, «On external disk» on each model, «Free on the external disk» for that disk's space, and «Remove from the external disk». rc.15 said «Not chosen: models stay on this Mac's disk» and «On disk» while every model was on the SSD, and «Free disk» gave the SSD's free space.
- The ZIP leaves the voice's weights out (about 2 GB): the voice downloads them the first time it is turned on, and each file's SHA-256 is checked. With them inside, rc.15's ZIP was 2.93 GB, over GitHub's 2 GiB limit for a file.
- The ZIP's INSTRUCTIONS.txt names the build's version (rc.15's said «release candidate 6») and says that the voice downloads on first use.

## 0.6.0-rc.15 — 2026-12-09

- Settings › Chat › Personality › «Answers in a format stay in the chat» (`format_answers_in_chat` in arc-settings.json), on by default: the router reads that an answer to read in the chat is chat even in a format such as JSON, YAML or a table, and file only when the person asks for a file. It addresses the known limit of 0.6.0-rc.13 and rc.14 (a request for «only a JSON» went to the file route and ended «none was saved»): the quick check passes 15/15 with it on, 14/15 off. Turned off, the router's prompt is the one of rc.14.
- Settings › Capacità has a new group, «Regole del lavoro»: six switches, one for each kind of steering the host adds to a project job (its advice notes, the refusal of whole-file rewrites, plan reminders, the stop rules, sentences written after single cases, the one correction after delivery). All are on by default, so jobs run as before. Two more switches, off by default, turn on the brief before the work and the reduced tool set.
- Two new switches on the Capabilities page, both off by default, so their effect can be measured: «Environment problem reports» lets Arc say in one call that the Mac, not its code, is in the way (a missing program, a denied permission, a port it may not use, a full disk), and each report is listed among the delivery's facts; «Show turn and time to the model» adds «turn N of 80 · elapsed Ss» to every step of a job. The bench sets them with `EARENDEL_ENV_REPORT=1` and `EARENDEL_TURN_CLOCK=1`.
- A project job asked «with its tests» in other words («con i suoi test», «e i relativi test», «with its tests», «and tests for it») now counts as a request for tests. Before, only «con i test» or a test tool's name did: the job was told «do not write unit tests» against the request, and Inkling 2 Mini spent its turns on the contradiction without delivering.
- Jobs on Inkling 2 Mini reason at «medium», as decided on 2026-12-05. The engine's table names the level bare («medium») and the job read only «effort:medium», so it sent its model's default instead.
- A job started from the 0.6 chat runs at the reasoning level chosen for the message or the conversation (Auto: the model's setting, then its job default), as it did in 0.5.0. Before, it received no level at all.
- Settings › Models › External models folder saves the chosen folder. The host did not pass the request on to the engine and the page said «Not saved: {}».

## 0.6.0-rc.14 — 2026-12-09

- The chat's bridge, filters and file tool are set up only once the engine answers: a host started before the engine (a development launch, or the engine down while the host restarts) set up the chat at once, failed at the engine's model list with «Connection refused» and left the chat without its file tool until the next start. A normal launch was not affected: setup starts the engine before the host.
- Quick check: a case that does not pass says where it was. Its evidence keeps the check's step (prepare, forward, answer, check), the turn's phase and route, and for an answer the tokens it wrote and the length of its reasoning; the export keeps these short fields. Before, a timed-out case had empty evidence (run12: «medium» was still in the router, and only the host's log said so).
- Quick check: a case's time limit no longer counts its model's load. The check loads the model first, bounded by the run's remaining time, then starts the case's limit; the evidence says whether the model was already loaded or how long its load took and whether from the Mac's disk or an external one (the person's own report names the disk). run12's «medium» spent 13.5 s of its 65 s loading Inkling 2 Mini from the external disk.

## 0.6.0-rc.13 — 2026-12-09

- With Inkling 2 Mini as the only model, the router gives Inkling a reasoning budget of 64 tokens instead of 0. 0.6.0-rc.13 added the 0 for Gemma 4 E4B; Inkling at 0 reasons until its token cap and writes no route, so a message waited one to two minutes and the quick check's «medium» timed out. Measured live: with no budget the route took 772 tokens (78 s), at 64 it takes 88-111 tokens. Gemma keeps the 0.
- Known limit: a request to answer in a text format (for example «only a JSON») can still go to the file route and end «none was saved»; the chat filter that hides a file turn's claims also drops its words. Asking again without «file» words, or in a chat without a project, gets the answer.

- Arc's introduction is new: the voice call's orb speaks each question word by word and listens while you type, the loading screen's nebula and stars sit behind it (soft stars in the light theme), your answers gather as chips, a colour or theme change spreads from where you clicked, and the summary fits the window. The window drags from the introduction's background. Reduce motion keeps it all still.
- A model that is not on the Mac no longer counts as downloaded: the engine lists a catalog model without its file at size 0 (Inkling 2 Mini in rc.12), and the Quick check counted its case as failed. The case is now skipped with «model_not_downloaded».
- A short request such as «Scrivi soltanto PRONTO.» gets its answer in the chat instead of «The selected model could not route this message»: Arc Light sometimes classed it as a command, then wrote no command. A command route that runs no command now answers in the chat.
- The Quick check reads the PDF it asked Arc to make, also when it is compressed (macOS writes them so): rc.12 failed the pdf case on a right PDF because the check read only the old uncompressed format. It now reads other PDFs with the parser the app uses for attachments, without OCR: a PDF whose words are only pictures fails with «pdf_without_text».
- Settings › Models › On the Mac › External models folder: models can live on an external disk beside the Mac's own folder. Choose… picks the folder, Remove forgets it; each model says whether it is on the disk or on the external disk, and «Download to external disk» puts a new one there, checked against the catalog's size and SHA-256 as inside. A file copied there by hand counts once its SHA-256 matches. With the disk unplugged a model kept there reads «not available: disk not connected» and nothing downloads it again onto the Mac's disk; plugged back in, it returns within seconds, with no restart.
- The whole models folder moved to an external disk (`models_dir` in model-engine.json): with that disk unplugged every model reads «not available: disk not connected» instead of «not on this Mac», nothing is downloaded or created where the disk should be, and a chat says why; plugged back in, the models return with no restart.
- Settings › Diagnostics › Check › Quick check passes the chat cases again with Gemma 4 E4B as Arc Light: on llama.cpp b12977 the model reasoned under the router's JSON schema although thinking was off, spent its 64 tokens before any answer, and the message failed with «The selected model could not route this message» (11 of 15 cases in rc.12). The router now allows no thinking tokens. A failed case keeps its error in the local report (the home folder written as ~); exports still leave it out.
- Routines › New routine keeps Cancel and Save inside the window at any interface scale: at the default 110 % a 960×600 window cut them off at the bottom. The other dialogs sized by the window (dialogs with long content, confirmations, chat search, source previews) follow the scale the same way.
- A single line break in Arc's answer shows as a new line again, as in 0.5: a list «one per line» or a poem no longer runs together on one line. Code blocks and tables are unchanged. Adds remark-breaks 4.0.0 (MIT) with mdast-util-newline-to-break 2.0.0 (MIT).
- Quit asks again while Arc is answering in the chat, as 0.5 did: rc.12 asked only for running jobs, so a chat answer was cut and showed «Earendel restarted while this answer was being written». Settings › Restart now still does not ask.
- Settings › Appearance › Density «Compact» works again: the sidebar's rows, the space between messages and around paragraphs tighten to 0.5's values. In rc.12 nothing read the setting.
- Search and find fields take the text as typed: the file editor's Find, Replace and Go to Line, and the chat's search and filter fields (Settings, chats, files, changes, artifacts, models, shortcuts) no longer autocorrect or capitalise («renderer» became «Renderer»).
- ⌘F in Settings goes to its search field again: the menu took the key before the window could see it.
- Backspace with no text field focused no longer takes the window back to the setup page («Starting…» for good, Reload and New session reloading setup, only quitting helped). The right-click menu's «Back» on the chat's background led there too: the chat now comes back by itself if the setup page ever loads after it.

## 0.6.0-rc.12 — 2026-12-08

- Undoing a job no longer lists or removes the project's ARC.md: it is memory, not the job's work, and the person's «## Your notes» stay.
- View › «Use Open WebUI's sidebar» no longer freezes the app: setting the session cookie from the app spun the main loop inside its own handler and the window stopped answering for good. The page sets the cookie itself now.
- In the file editor the Edit menu works again: Find (⌘F), Find Next and Previous (⌘G, ⇧⌘G), Go to Line (⌘L) and Wrap Lines (⌥⌘Z) reached the app but nothing answered them.
- The Browser's page steps aside while a window or a menu is open over the app: it covered Settings and hid its own «…» menu (Open in a new browser tab, cookies).
- Knowledge with «#» works again: the host installs the bridge between the new chat and Open WebUI (with the picture and context filters, the file tool and the retrieval settings) once Open WebUI answers, as 0.5 did at every start. Since the 0.6 window started the host itself, that step no longer ran, and a fresh install answered «The bridge between the new chat and Open WebUI is missing.».
- A chat's own System prompt (Controls) is introduced to the model as winning over Arc's defaults: «Always answer in Italian» lost to Arc's «answer in the language of the message».
- A right click on a folder opens its menu (Rename, Delete), as on a chat; it showed WebKit's Look Up and Search with Google.
- Export (Markdown, JSON) saves through the Mac's save panel instead of replacing the window with the file's text (only quitting brought the app back); the Markdown export carries a job's delivery (headline, summary, files), not only «Preparing the local project.».
- Closing Settings gives the keyboard back to the chat's message box, caret after the draft (typing right after Esc was lost); the Settings search no longer shows macOS's completion bubble.

- The ARC.md Earendel keeps for each project it builds is now in view at the project's top (it was hidden in .earendel): you can read it in Files and add your own notes under «## Your notes», which Earendel keeps. A folder you imported keeps it hidden, so your own repositories get no new file.

- A routine that writes or changes files on its project now runs as a job there, so the file lands in the project (rc.11 put date.txt in the chat as an attachment); a routine's question still answers in the chat.
- Arc reads a project's AGENTS.md and CLAUDE.md at the start of every job, as other coding agents do.
- Memory › Instructions for every project (ARC.md): what you write there is read by every job on every project, before the project's own instructions.

- In Files, Save and «Open in browser» fit the editor's bar again: they took the full button height and filled the bar; Save turns accent-coloured when there is something to save.

## 0.6.0-rc.11 — 2026-12-08

- A routine's run opens its chat again: the app now tells its local service to open due runs itself (rc.10 showed «Running» and no chat opened, since no 0.5 app was left to open them).

## 0.6.0-rc.10 — 2026-12-08

- Routines work on 0.6's projects: Save answered «Choose an existing project» for every project the form offered, because the routines knew only 0.5's project folders; a routine's run now opens its chat on that project.
- «Send me the zip of the project» hands the ZIP over at once, without a job.

## 0.6.0-rc.9 — 2026-12-08

- A project started from the chat gets what 0.5's jobs had: web search, the connectors turned on, today's date, the Memoria profile and personality, and the lessons of similar past jobs (rc.8's chat jobs had none of them).
- «What I learned» fills again: a project's end is recorded, and the next message («works», «doesn't work», a correction) is read as the person's verdict, as in 0.5.
- After a delivered project, the skill it showed is kept and drafted while the Mac is idle; a new message always comes first.
- «Send me the zip» or «give me index.html» hands over the project's file or its sources as a ZIP, read from the folder, without a new job, as 0.5's chat did.
- Arc Heavy chosen on a Mac whose memory it does not fit says so and what to choose, as 0.5 did; on Auto such a Mac's projects run on the answer's model.
- Settings › Models › On the Mac shows the three levels first, then how each model reasons; the second list with internal names is gone.
- Menu rows keep a small gap, so the selected and the hovered row never touch.
- Opening another chat closes the Browser panel and its expanded view that showed the last chat's project.
- On a new Mac Open WebUI starts again, so «/» Prompts, «#» knowledge, «$» skills, Workspace models and View › Open WebUI's sidebar work as in 0.5: 0.5's setup script wrote the chat's first-run account, and 0.6 started without it (rc.8: «#» and «$» showed nothing).
- The model picker reads the levels again each time it opens: rc.8 kept saying «in memory» of the model loaded when the app started, after the engine had swapped it for another.
- An empty Pinned section speaks of a filter only when one is set (grouping by project said «No pinned chat matches the list's filter»), and the window layouts' cards in Settings › Appearance › Window line up.

## 0.6.0-rc.8 — 2026-12-08

- A project runs on the model chosen in the composer: with Arc Light chosen, Gemma 4 E4B does the project; on Auto, Arc Heavy as before (rc.7 ran every project on Arc Heavy whatever the composer showed).
- The model picker says each level's state, as 0.5's Settings › Models did: «in memory», «ready, loads when used», a download's percent, or «Download» for a level not on the Mac yet (Arc Medium was listed as ready with no file). «Manage models…» opens Settings › Models.
- With no chat model on the Mac yet, the answer names the level that arrives first and when.
- The terminal panel's Stop is a small Ctrl-C for the shell shown; Arc's work stops from the chat's own Stop.
- Selected tabs and rows have a clean border (light dots at the corners in the dark theme), and the dark theme's menu halo is softer.

## 0.6.0-rc.7 — 2026-12-07

- The first message no longer fails while Arc Heavy downloads: Auto asked Heavy, the engine answered with Arc Light under Light's name, and the chat refused the answer («The model's reply could not be read», `local_model_invalid`). The chat now asks Arc Light by name and the answer opens with «Arc Heavy is still downloading (N %, about M min): answering with Arc Light for now.», as project jobs already did. With no model on the Mac yet, the answer says when instead of failing.
- The setup page has «Enter now» while the models download: the chat opens and the download goes on behind it.
- The setup's download line names the model (Downloading Arc Light (Gemma 4 E4B)…), and the sky selector stands alone at the bottom: no «Background» caption, no pause button, no «Reduced motion» box; macOS's own Reduce motion keeps the sky still.
- The composer's closing of its lists after the field loses focus no longer runs after the composer is gone (it made check.sh fail once under load).

## 0.6.0-rc.1 to 0.6.0-rc.6 — 2026-12-05 to 2026-12-07

- The introduction's voice answer also turns Quick Entry's and the composer's dictation on or off, as 0.5's did.
- The chat's terminal stops a command with ^C even when Earendel's host was started from a script's background job: its shell now starts with the job-control signals at their defaults, as Terminal.app's does.
- «Open» on a delivered page no longer shows a black page when the page names its files by an absolute path, as a Vite build's `dist/index.html` (`/assets/app.js`) or an importmap to `/node_modules/…` does: the live preview sends such a request back under its private address (S2 review, rc.5). Its hidden folders also stay hidden however the page spells their case.
- In the app, Quick Entry dictates again, as in 0.5: a microphone beside the field (and its key, ⌘D unless changed) records, a second press has Earendel transcribe the recording on this Mac and adds the words to the field without sending; the longest recording in Settings › Voice stops it by itself, and with dictation turned off the microphone and its key are hidden. Settings › Voice › Dictation turns it on and off again: 0.5's introduction set it, and nothing in 0.6 did. Settings › Voice › Dictation shortcut is a recorder again in the app (rc.5 10.30, 11.5).
- In the new chat the Normal transcript view keeps each finished reasoning as one closed «Thought for N s» line, as 0.5's app did beside its panels; it no longer drops it (rc.5 3.14).
- In the app, a shortcut recorder (Settings › Shortcuts, Quick Entry's key) takes the keyboard when clicked, so the keys pressed next are recorded: WebKit on macOS does not focus a clicked button, and the keys went to the page instead (session 7).
- In the app, the introduction's «Yes, have a look» suggests connectors for the apps and tools on this Mac again, as in 0.5: it reads the app names in the Applications folders and whether git, gh and docker are installed, only after the person said yes. The app never offered the page that reading, so the step showed only the full list (session 7).
- A finished job's report in the new chat reads as 0.5's: on top only the result in one or two sentences with «Open», the short facts, the files and «Review or undo…»; Arc's account, how to run it, the commands with their output, the checks, the steps and the changes wait in one closed row «What Arc did · N steps · time», open by itself in the Detailed view. A failed check or command stays on top, and an ended job's steps no longer show the waiting dot.
- «Thought for N s» now counts from the turn's start, as «Thinking · N s» does, so the two show the same number (it counted from the first reasoning token and said «less than a second» after five seconds of «Thinking»).
- Pictures and documents in the new chat answer as in 0.5 (gate A3, A7, A8 on 0.6.0-rc.5). A follow-up about a photo sent earlier keeps that photo's reading in the history, so «how much did the bulbs cost?» is answered from the receipt instead of being invented. A question sent with a long document waits while the host indexes it, then reads the passages the question finds, instead of answering from the first pages with «I am still reading the document» (the 0.6 composer sends at once; 0.5 waited for the upload). A figure taken from a photo's reading is no longer flagged as one the attached table should have given.
- A web app with a small server is delivered as a web page: «a small web app with a Node server: a page with a counter» was routed as a visual interface and delivered as «an app with a window» with a Terminal command, and its page (in public/) never opened. A request that names a web page, web app, site or browser and no native window is never a window app, and a page in public/ or static/ is the delivery's page: it opens by itself beside the chat and «Open» shows it (rc.5 walk).
- A web app whose server keeps its page in its own source is delivered as a web page: «a small web app with a Node server: a page with a counter» kept the page in main.js as a template string (no .html file) and was told «a service in Node, run it with `npm start`», and nothing opened. A server the host can start (package.json's `start`, or a main.js, server.js, server.py or app.py that listens) whose source writes an HTML page is now a web page: it opens by itself on that server, started for it, at /. A JSON API stays a service.
- A command-line program is delivered with the command to run it when the job's run of it was chained with something else: «a small Node command-line program that uses dayjs to print how many days are left until Christmas» ran `node main.js && node -e "…"` (a check of its function), or `NODE_PATH=build/node_modules node main.js && date`, and was delivered as «a project in Node» with nothing to type. A trailing inline snippet (`node -e`, `python3 -c`) or `date`/`pwd` no longer hides the run, a leading assignment stays in the command shown, and NODE_PATH is named once per run. The new chat's «How to run it» now shows the `cd` and the command for the person's Terminal when the job gave no note of its own, and never a bare list of build files.
- A job started from the new chat, or from an editor through `earendel-host mcp`, runs at the terminal level chosen in Settings. It ran at «open» whatever the person chose (the job read only the bench's EARENDEL_TERMINAL, which the app never sets), so turning on Protected or Ask fenced only the Open WebUI chat's jobs. Live on a copy: at Protected a Node job that needs dayjs used `install_package` and got the local package copy (build/node_modules); at open the same request ran `npm install` in the Mac's terminal.
- At the Protected and Ask terminal levels a page kept in its server's source shows no «Open» that would fail: the host starts no project's server outside the fence, so the delivery says how to start it from the Terminal (`npm start`, `python3 server.py`) and gives no link. «Open», the new chat's open link and its first sentence now follow the level chosen in Settings (they read only the bench's EARENDEL_TERMINAL before, so in the app they always behaved as «open» and could start a project's server outside the fence at Protected). The Open WebUI chat's «Open» and the new chat's link pick the same page from one check.
- The delivery is worded from what was delivered, not from the routing guess: «Build a small Vite app: a page with a big button…» was told «an app with a window» because the router guessed a visual interface. A project with a page (top, public/ or static/), no .app bundle and no packaged Rust window is now always delivered as a web page; a request that says «page» or «pagina» is never a window app; a native-window request with a real .app bundle still reads as a window app.
- «Open» and the automatic opening of a delivered page that calls its own server (fetch, XMLHttpRequest, WebSocket or EventSource to its own origin) start the project's server (package.json's start, or a main.js, server.js, server.py or app.py that listens) on a free 127.0.0.1 port with PORT and HOST, in the person's environment, at the open level, and open it: such a page showed its files alone before, and every call to its server failed (Giuseppe's rc.4 game). One at a time, stopped with the preview: replaced, the Browser's ✕, the idle hour, the host's quit. A server that ignores PORT opens on the port its process group listens on (lsof, within the same 6 s); one that does not answer within 6 s gives way to the static preview (host log only); a static page keeps it. The server's process group and start time are recorded in the support folder (live-server.json): a host killed with SIGKILL cannot stop it, and the next host stops it at start, only when the group's start time matches.
- In the app, «Open the delivered page» shows the page in the Browser panel again. On rc.4 the panel opened empty, for two reasons. The page's view was placed where the panel began its slide, just outside the window, and stayed there. And while a page was open in the Browser, the chat heard nothing from the app: no address in the bar, and menu commands, the quit question and a notification's «Open» went nowhere. The view now follows the panel to where its slide ends, and the app finds the chat by its own name, not through a lookup Tauri refuses once the window holds a second view (session 7).
- A delivered web page now works in the live preview when it loads its libraries from the project, as a three.js page with an importmap to `./node_modules/three/…` does. The preview reads each file the page asks for from the project folder, node_modules included, instead of a snapshot that left node_modules out (Giuseppe's NEON HORIZON on rc.4 would have stayed black). A link in a page job's summary or «How to run it» to the project's own server on this Mac (`http://127.0.0.1:8123`, which the job ran and stopped) opens the same live preview at the same path. Hidden files, links, app bundles and the host's check folders are still never served, and the secret first segment and the Host check stay.
- Artifacts › Live preview without the desktop shell opens in the Browser panel beside the chat, and the panel's ✕ stops the preview's server; it no longer replaces the Earendel page (6c).
- In the new chat the reasoning level is its own button beside the model again, as in 0.5 («High ⌄», one click): Automatic and the model's levels, each with what it does; the model menu no longer holds a Reasoning submenu. In a narrow composer the project button gives way first (6c, 4.14; coordinator 2026-12-06).
- In the new chat the reasoning shows by default, folded, as in 0.5: «Thinking» while it runs, then «Thought for N s», opening on a click; Normal (no reasoning) stays a choice in Appearance and in a chat's menu. A thought under a second says «Thought for less than a second» instead of «0 s» (6c, rc.1 3.14). The host keeps that default for a new Mac and for preferences saved before 1.24.0; a view the person chose is kept (protocol 1.51.2).
- In the new chat the chat list keeps a small gap between rows, so the open chat's outline and a hovered row's fill never touch (Giuseppe, 2026-12-05).
- In the new chat the chat list's sections look as in 0.5: a ring, the name in small capitals and a rule to the edge (Pinned, Folders, Today…); a click folds a section, which then shows how many chats it holds, until the app quits (Giuseppe, 2026-12-05).
- In the new chat a round's tool steps say what Arc did in words, as 0.5 does: «Searched the web twice · Read 3 web pages», in English and Italian; the tool's own name shows only in the opened list in the Technical view. A thought says «Thought for 1 second» or «4 seconds», and Settings › Voice says «1 minute» (6c, rc.1 3.16).
- In the new chat the reasoning menu says under each level what it does, as 0.5 does («Reasons briefly», «Reasons longest · Much slower»), and «Its default» under the level the model's chat holds (Qwen4: High) (6c, rc.1 4.14).
- In the new chat a small pill above the composer says what Arc does now and for how long («Thinking · 3 s», «Searching the web · 1 s») while an answer runs, as 0.5 does, so it shows even with the answer scrolled away (6c, rc.1 3.15).
- Past sessions finds the conversations of the new chat again, as 0.5's found every chat: the search read only Open WebUI's chats and the jobs, so on rc.4 nothing said in the new chat could be found. It now also reads the chat's own store (read-only, the branch shown, without reasoning or tool calls); a chat imported from Open WebUI and not changed there since counts once. The 0.5 app's sidebar keeps listing only what it can open in Open WebUI.
- At the open terminal level a job can look at the page its own server serves: `check_web` opens `http://127.0.0.1:PORT/` or `localhost` while the job's background command runs and a program it started listens on that port (rc.4 refused every loopback address there, and check_web's own description told the job to use curl, so a page job never saw its page). Other programs' ports and every other address stay refused; Protected and Ask keep their leased ports.
- A job no longer opens pages, files or apps on your screen: on rc.4 a job ran `open http://127.0.0.1:8123` from the Mac's terminal and said the page was open in your browser. `open` is refused, and the job is told to check a page with check_web and a running service with curl; you open the result from the chat.
- A delivered job in the new chat begins again with 0.5's sentence: what happened and what was made, with how to open or run it («Done. It's a project in Node.»), in the app's language (`Delivery.headline`, protocol 1.54.0). Live on rc.5's trunk, the card showed only the model's own «index.html».
- A job's delivery speaks the app's language at the moment it is delivered: switching Earendel to Italian while a job ran left notes like «some commands ran in the Mac's open terminal…» in English (rc.4), because the language was taken when the job started.
- The new chat's tools menu works as 0.5's did: «Write a file», «Connectors» and «Past sessions» can be switched per message (`GET /tools`, `tools.ids`, protocol 1.53.0), and a turn offers the model only those chosen. Connectors and the search of past sessions now run in the new chat too; before, only Open WebUI's chat reached them. A cloud model gets the Connectors as in 0.5 (a write still waits for your yes), never the search of past sessions.
- Each answer says which reasoning it ran with: the level you chose (none for Auto) and the one the model used, «off» when it did not think (`Message.reasoning`, protocol 1.52.0). The composer can show «Auto · High» on a past answer as it ran, not as the menu reads now.
- A model waiting for memory loads once a few readings show the room (about 15 s), no longer after the two-minute window: on rc.4 another engine's model left, macOS had 81 % free, and Heavy had still not loaded two minutes later, so setup stayed at «Models». Light coming back beside a loaded Heavy keeps the two minutes.
- An upgrade from 0.5 brings its chats again: the import could not open Open WebUI's database once 0.5 had quit («unable to open database file»), the usual state of an upgrade; it now reads it as SQLite allows a read-only reader to, and the database's bytes stay unchanged.
- With Reasoning on Auto, a chat thinks at the level the composer shows: your default in Settings, else the model's own («Uses High in chat» for Qwen4). Before, the host decided per message and a short sum could go out without thinking, under «Auto · High» (protocol 1.51.3).
- With Qwen4 loaded, llama-server.log no longer shows «Unexpected reasoning effort none» at load: the engine's template check asks each model for «no reasoning» the way its own family does (6a, rc.3).
- Before a project job the chat no longer shows the model's own lead-in, which could promise what the job then did not make (rc.1: «Orbital Dash», in mixed Italian and English, for a job that made «Monete dal Cielo»); it says «Preparo il progetto locale.» as 0.5 did, and the job's card and delivery say what was made. A new project's folder is named from the request, not from the model's summary.
- Pinning or unpinning a chat keeps its place in the list and its age; it no longer jumps to the top as «now» (0.5's Open WebUI did; 6c, rc.1 row 1.15).
- In the new chat a new conversation offers 0.5's «Suggested» prompts (Summarize a text, Search the web, Make a note): a click puts the prompt in the composer to edit or send; a picture's chip in the composer shows the picture once uploaded; in a narrow chat the model button shortens instead of running past the edge (6c, rc.1 1.1 and 4.2).
- In the new chat the composer names the reasoning level beside the model, as 0.5 does: the one chosen, else your default, else the level the model's chat holds (Qwen4: High), else Automatic; the project menu reads «Auto · Project» until a project is chosen (6c, rc.1 4.14 and 4.15). The button shows the model by its own name («Auto · Gemma 4 E4B Q8»; the slot is in its tooltip), and in a narrow window the name gives way before the level, which stays in sight.
- In the new chat Files for a chat with no project shows one empty state, without an empty preview column and a filter with nothing to filter (6c, rc.1 5.14).
- A turn with an attached table whose answer quotes figures no query gave keeps its answer: the figures are named after it as not from the table, in the native chat and in Open WebUI. Before, the whole answer was replaced by «I could not query the attached table…», so what a picture in the same message had given was lost too (6c, rc.1 A8).
- In the new chat a clicked button, tab or switch takes the focus in the Mac's web view as it does in other browsers: the shortcut recorder takes the keys pressed after the click, and in Settings ⌘F and Esc work after clicking a section (6c, rc.1 10.1 and 10.16).
- In the new app's menus: the Window menu lists the open windows and has macOS's own items (Fill, Center, Move & Resize, Arrange in Front); the menus carry the check marks the 0.5 app had (Simple or Advanced, the open panel, Open WebUI's sidebar, Appearance); and macOS's own menu texts (Undo, AutoFill, Start Dictation, Emoji & Symbols) follow the app's language from the next start (S7, rc.1 checklist 8.1 to 8.4).
- In the new app View › Zoom In answers ⌘= (and ⌘+) on every keyboard layout, where the Italian one showed ⌘*; Help shows ⌘?; ⌥⌘Q is Quit and Keep Windows; Quick Entry no longer brings back a window hidden with ⌘H (S7, rc.1 checklist 8.1 and 9.9).
- 0.6.0-rc.2 (06d3be51a) was never built for others: its first-start Open WebUI import could record a torn or partial copy as done. The build for others is not rc.3 either (below).
- 0.6.0-rc.3 was never built: it was to be an internal build for the import check only, and 0.6.0-rc.4 holds all of it plus 6c's rc.1 walk fixes and S2's job lead-in fix, so rc.4 serves both the import check and the build for others.
- In the new chat the sidebar shows the first-start import of a 0.5 install's chats: «Bringing over your chats from Earendel 0.5» with a bar and «4 of 9» while it runs, then how many of the source's chats are here, each chat not brought over with its reason (or why the source could not be read) and that the next start tries again; a finished notice can be closed (protocol 1.51.0).
- In the new chat buttons are pills again, as in 0.5: every kind of button, icon buttons (round) and menu buttons such as «Other…» and Sort; text fields, tabs and menu rows keep their corners.
- In the new chat the side panel and the bottom terminal follow a dragged edge the whole way (in 0.6.0-rc.1 they moved one step and stopped), and «Drop files to attach them» goes when a drag leaves the chat, is cancelled or ends in another panel or app, and 1 s after the last drag event when the web view sends none (a drag cancelled with Esc or released outside the window). A drag of text or a link never shows it.
- In the new chat the controls' outlines (buttons, fields, the selected tab and row) are a soft step from the surface on every theme (`--edge`, 1.3:1 on the page and the side) instead of the divider colour, which looked near white on the dark themes in 0.6.0-rc.1; dividers keep their 1.6:1.
- An upgrade from 0.5 opens the new chat with its conversations: at its first start the host imports Open WebUI's chats, their folders and files from the support folder in the background, and the app sees how far it is, the count it ended with and, if it failed, why (`GET /import`, `import.updated`, protocol 1.51.0); before, only `earendel-host chat import-open-webui` did, and the native chat came up empty (6c, rc.1). A failed import runs again at the next start and adds only what is missing; the source is read through a SQLite snapshot (`VACUUM INTO`, read-only), one consistent state even while Open WebUI writes it (a plain file copy could tear across a checkpoint); each chat counts only once read back; a run stopped midway keeps the references between its chats.
- 0.6.0-rc.1: the Tauri shell gives the host and setup one support folder and port (`EARENDEL_SUPPORT_DIR`, `EARENDEL_SHELL_PORT`), so a test copy never writes the person's real folder; setup's paths follow `EARENDEL_SUPPORT_DIR`. `shell/dev-checks/isolated-launch.sh` checks a built app end to end.
- In the new chat a skills lookup no longer fires after the «$» menu has closed.
- A job's flags are true or false: `background` and `stop` are booleans, and a flag or a choice the model spells outside its values ("True", "STDIN") is read as that value or refused naming the accepted ones, never taken as the other branch (take x050rc1: `"background":"True"` ran a node server in the foreground and the job waited 10 minutes).
- A server a job starts without the background flag goes to the background once it listens on the port it printed and falls quiet for 3 s, keeps serving without the idle stop, and is stopped at finish; before, the job waited 10 minutes for it, unless it was `python -m http.server` or `php -S`.
- In the new chat the Reasoning menu's hint names the level a chat holds since 0.5.0 when a model chats and works at different levels («Uses Medium in chat and Low in jobs»), and the model catalog's texts are 0.5.0's (Arc Medium's model from 5/12/2026, the 4-bit trial).
- In the 0.6.0 shell the Browser panel imports cookies from Chrome or Brave as the Swift app does: the shell asks first (one site or every site), macOS asks for the Keychain item, expired cookies are left out, the open page reloads. Quick Entry has its global key (macOS shortcuts, the menu keys and another app's key refused, the previous key kept), its panel with recent sessions and the send; the Browser panel is a native web view on the Swift app's store; the app menu's settings entries open their inner page.
- In the new chat «#» knowledge is read in the answer as today: a knowledge base is searched in Open WebUI with the person's Documents settings, a knowledge file goes whole when it fits or is searched, and the answer's [n] names it. A cloud model gets none. When Open WebUI or its bridge is missing, a step says which knowledge was not read (contract 1.48.0).
- In the new chat «#» reads web pages and folders as today: a typed address is read once by Open WebUI when attached and its text kept with the chat, given whole at every turn; a folder's files are searched; the answer's [n] names the page or each file (contracts 1.49.0, 1.50.0).
- In the new chat a Workspace model with knowledge attached works as today with native tool calling: the system message names its knowledge and the six knowledge tools run in Open WebUI, kept to that knowledge. A model set to legacy function calling or without built-in tools gets neither, as today. The chat bridge is now version 2: setup re-pins it.
- In the new chat, Remember on a memory card when the memory is full says so (the memory is full: remove or shorten an entry), instead of asking to try again (contract 1.47.1).
- In the new chat an undo or redo of a job is seen by every open view: the chat, its Changes panel and other windows hear it from the host (`job.undone`, `job.redone`), also when the undo came from the app's own review (contract 1.47.0).
- A project's own API (the developer preview's `server.mjs`) no longer fails to start on a busy Mac: once it is listening, its first answer may take what is left of the 10 s startup limit instead of one second.
- A project's own API also answers when Earendel has many files and connections open: the listener handed to the sandboxed server used to keep its own number, above the server's 256-descriptor limit, where macOS cannot watch it, so the server started and then never answered.
- In the new chat a large attached file's search shows itself: a «Searching the documents» step while it runs longer than a moment, and a step that says when it went without what Settings › Documents ask (the engine gave no vector: passages found by words only; the external reranker failed). The person's external reranker is used as today (contract 1.45.1, 1.45.2).
- In the new chat an answer that failed because the engine was not answering (not running, or still starting) is saved as such (`local_model_unreachable`), so a chat opened later still tells it from a model that failed (contract 1.45.5).
- The new chat keeps the person's default System Prompt and model parameters (Settings › General) under each chat's own Controls, as today: a chat's values win name by name, a chat without a prompt reads the person's. The prompt's date, time, weekday, time zone, language and name variables are filled at each answer; the other variables read as today's chat reads an empty profile. The Open WebUI import brings the person's defaults and each chat's own prompt (contract 1.33.0).
- The new chat keeps the System Prompt's variables as today: each chat's values for `{{chat.variables.…}}` (a definition's default for a value left empty; as today, only a Workspace model's own prompt opens the form for them) and the person's own `{{user.variables.…}}` from Settings › Account; the Open WebUI import brings both (contract 1.34.0). The person's email, bio, gender and birth date (Settings › Account) are kept too and fill `{{USER_EMAIL}}`, `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}` and `{{USER_AGE}}`.
- Earendel's own chat backend (0.5.0, contract `docs/0.5.0/chat-protocol.md` 1.0.2): the host serves conversations, messages, attachments, folders, search, approvals and two event streams under `/earendel/chat/v1`, stored in SQLite under `<support>/chat/`. Open WebUI keeps running unchanged until the new interface replaces it.
- In the new chat Arc writes files (`write_file`: text, CSV, Markdown, PDF as plain pages, Word, Excel, EPUB; a file of the same name replaces the earlier one), reads attached documents and tables within the model's window (a request that does not fit is refused, never cut) and has photos read by the vision model first. Laid-out PDFs and PowerPoint decks are not made there yet.
- Earendel's own web chat (0.6.0, `chat-ui/`): conversations, composer with model, reasoning, project, files and `@` project files, job cards with approvals, a sidebar with folders, pins, search, tabs and a list menu (group by day or project, order, filter by state, archived chats), a status bar with the engine's state, and the View commands of the app's menus. In both light and dark appearance, in English and Italian.
- The new web interface (`chat-ui/`, 0.6.0) has Settings with every page of the native app's: general, chat, Arc, models on the Mac (the three levels, the model library with filters, sorting and search, This Mac, finding and adding GGUF files), cloud providers, connectors, capabilities, privacy and advanced. A download chip shows what downloads now, pauses and resumes, and notifies once when a model is ready. English first, Italian complete.
- The new web interface (`chat-ui/`, 0.6.0) has Settings with the native app's pages: general, chat, Arc, models on the Mac (the three levels, the model library with filters, sorting and search, This Mac, finding and adding GGUF files), cloud providers, connectors, capabilities, privacy and advanced. A download chip shows what downloads now, pauses and resumes, and notifies once when a model is ready. English first, Italian complete. Pages that use the older host routes work only once the host accepts the chat session (gap A in `docs/0.6.0/settings-progress.md`); they were tried against fixtures.
- The new web interface (`chat-ui/`, 0.6.0) has Settings with the native app's fifteen sections: General, Appearance, Notifications, Shortcuts, Chat, Sessions, Models (on the Mac with the three levels, the model library with filters, sorting and search, This Mac, finding and adding GGUF files; cloud providers; subagents; fallback), Projects, Workspace, Security, Connections (connectors, apps that can use Arc), Voice, Memory, Diagnostics and Advanced, plus the Capabilities page. A download chip shows what downloads now, pauses and resumes, and notifies once when a model is ready. English first, Italian complete. Pages that use the older host routes work only once the host accepts the chat session (gap A in `docs/0.6.0/settings-progress.md`); they were tried against fixtures.
- The new chat's host has the table guard of today's chat as one call for the end of a turn: an answer about an attached table keeps only figures a query, the card or the exact figures gave (else a note names the others, or with no query at all the answer is the refusal), relays a mixed-currency warning, names a weekday that is not the date's and adds the sentence of a connector the question names; the turn does not call it yet.
- The new chat's host lists the git repositories under the folders chosen in Settings › Spazio di lavoro (`GET /workspace/repositories`), found as today's Settings find them, at most 200 (contract 1.27.0).
- With «Archivia le chat inattive» chosen, the host archives the chats untouched for that many days itself, with no window open (never a pinned chat, one still working or waiting for an answer, or one just read), as today's app did from its sidebar (contract 1.26.1).
- The new chat has dictation on the Mac (`POST /voice/transcribe`, the engine's whisper.cpp), says which voice sides the app ships (`GET /system` → `voice`, from the engine's voice manifest rather than Open WebUI's folder) and keeps a voice call's numbers in `voice.log` (`POST /voice/log`), as the 0.5 app's bridge did (contract 1.26.0).
- The new chat's model list names each Arc level by the model it holds now and its quantization («Arc Heavy · Inkling 2 Mini Q8»), never the caller id, and offers each model's own reasoning levels from the engine (Qwen3.8 27B low, medium, extra high; Inkling 2 Mini none to max), as today's page does (contract 1.22.0).
- `earendel-host chat import-open-webui --from <webui.db>` copies Open WebUI's chats, folders and files into the new chat once; it reads a copy of the database and a second run adds nothing.
- The host serves the workspace panels of the new interface (contract 1.7.0–1.9.0 and 1.11.0): the conversation's project files (tree with filter, reading, ranges, saving only over the version read, never outside the project folder), each command of Arc's job with its saved output, and the Terminal's shell in the project folder with the Swift panel's environment and the project's Python. At the «Protected» or «Ask» terminal level the shell runs inside the project's sandbox, as Arc's commands do, and a job's command beside it no longer ends what the terminal started.
- A host run with its own support folder (`EARENDEL_SUPPORT_DIR`) now keeps all of the person's data there (Arc's settings, the Capacità switches, learned skills, memory, lessons, connectors, session search, the chat's data, projects, diagnostics, Verifica's reports) and never reads or writes the person's real `~/Library/Application Support/Earendel`.
- The new interface's Changes panel can undo a job of the chat, several jobs back to an earlier one, leave files changed outside Arc as they are, and redo the last undo (contract 1.45.6), with the same checks and journal as the Projects page. A refusal touches nothing and says why.

## 0.5.0-rc.1 — 2026-12-05

- Everything Earendel writes itself (status lines, a job's steps and its answer's fixed words, the panel's test counts) is in the app's language, whatever the language of the request: an English app no longer shows «Decido come gestire la richiesta» or «7 passati» after an Italian request. Arc's own answer still follows the language you write in.
- An Excel file made in the chat keeps a number like 0.032 as 0.032; it used to become 32, read as thousands (a 3.2 % mortgage rate turned into 32).
- «Write me a script … and try it» now builds the script as a project you keep, instead of running a one-off program and delivering nothing. The app also ships the bytecode of Python's ensurepip, so making a venv from the chat no longer writes into the signed app.
- A question on an attached table no longer ends in «I could not query the attached table» when the answer's totals are exact and it also says how much one figure differs from another (2023 against 2024): that difference is now counted as verified. On the yearly-totals case this refusal came 4 times in 9.
- A follow-up question in a chat with a long document no longer reads the whole document again. Qwen4, Inkling 2 Mini and Qwen3.8 write their reasoning level at the top of the prompt, and Automatico switched it between a lookup and a question; the chat now keeps one level unless you choose: «High» on Qwen4 (its own default), «Medium» on Inkling 2 Mini and Qwen3.8. Measured on Qwen4 with a 35K-token text: first word of the follow-up after 4.6 s instead of 75 s.
- A text attached in the chat that fits the model's prompt with room for the conversation goes in whole, indexed or not: a 199 KB text on Qwen4 is answered from its whole content instead of its first pages while the index is still being built.
- With Qwen4 35B-A3B as the only model, setup no longer stops at «Arc Light did not load» (a Jinja error about conflicting thinking settings). The routing call that asks for no thinking now turns Qwen4's thinking off the way llama.cpp b12977 and its template accept; chats and jobs keep their own reasoning level.
- The reasoning menu beside the model offers the selected model's own levels on a new chat too (Inkling 2 Mini's Low to Max, «Managed by the model» for a ChatGPT model), and follows a model picked after the chat's last message. Before, it showed only Automatic and On. The cloud-project notice reads the same shown model, so it also appears on a new chat.
- Arc Heavy is Qwen4 35B-A3B (Q8_0, with its MTP head) and the working model on Macs with 64 GB or more, at a 256K context. Its jobs passed the same quick-bench tasks in 1.2–4.9 min, against Inkling 2 Mini's 4.5–25. Arc Medium is now Inkling 2 Mini, from the file a Mac already has, so nothing new is downloaded for it. Qwen3.8 27B stays available in Settings. Models may use 67.5 % of the Mac's memory (was 65.5 %). Macs with 16–48 GB keep their models, and a 36 GB Mac now also keeps the documents model loaded.
- The engine's memory estimate no longer counts the per-layer embedding table, which llama.cpp keeps outside the GPU. A model whose template says «off» instead of «none» gets its reasoning caches probed correctly. A model split into several files shows its quantization.
- Jobs think at «medium» by default on the models that have reasoning levels (Inkling 2 Mini, Qwen3.8 27B), instead of the model's own default (high): the same quick-bench jobs finished several times faster with the same results. Settings › Models names the recommended level; the chat and Settings can still choose another.
- «Undo the other files» now lists a file you changed after Arc's job as staying as it is, as the text above it says.
- After Arc Activity or Agents, the sidebar's Memory, Connectors and Capabilities rows open their page on top instead of under Arc Activity.
- Settings › Connections › Apps that can use Arc sits in the page column like every other page, instead of starting left of it with its text on one long line.
- In Settings, the Connectors, Memory and Appearance › Window pages use the same column as every other page.
- In the English interface, Settings shows the density detail, the Catppuccin and Rosé Pine theme details and the interface font names in English, and the Atlassian connector is called «Jira and Confluence» on the Connectors page and in its messages.
- Quick bench (`bench/quick/run.py`): one command runs 12 L3 tasks for a named model through a measuring relay and records each job's time breakdown (brief, prefill, decode, thinking, cache hit, tools, refusals, first write); `bench/quick/compare.py` sets two runs side by side. Bench jobs now keep the same action journal as the app.
- Settings offers Q4 test options for the three shipped models (Inkling 2 Mini IQ4_NL, Qwen3.8 27B Q4_K_M, Gemma 4 E4B Q4_K_M), marked «Prova Q4», never chosen automatically. I-quant files show their quantisation.
- Jobs on large projects start and record their changes faster: a job's starting copy and a builder's isolated copy are one APFS clone of the project folder, file digests are kept between jobs, and undo copies are made only for the files a job changes. On a project of 6,823 files a job's start went from 1.8 s to about 0.2 s and a builder's copy from 6.8 minutes to about 2 s. Undo, review and redo work as before. Protected, Ask and Strict keep their per-file copies.
- A project whose files include hidden names (for example `.util.py`) is delivered at the open level: the project archive, the offline page packaging and the web check no longer refuse it with «restricted file».
- Arc in editors (ACP) copies every text file of a large project for its job; a project past 512 MB of text is refused with a message instead of being copied in part.
- Arc plans a project in its first turn instead of waiting for a separate reading of the request; `EARENDEL_BRIEF=1` restores the old step.
- An edit whose quoted text differs from the file only in spaces, indentation or quote style is applied where it fits; a failed edit shows the file's current lines.
- In an existing project the checks at delivery look at what the job changed: unchanged files are not compiled again, and the project's own test suite is held only when it passed before the job started (a large repository with a deliberately broken file or its own test runner no longer fails every delivery); the delivery notes on CJK text and ASCII-only word patterns name only files the job wrote or changed.
- `EARENDEL_ACTOR_THINK_TOKENS=N` (off by default, for measurement) gives each job turn a reasoning allowance in the local sampler: the model closes its reasoning at N tokens and answers in the same call; a level the person chose is never capped.
- A request the engine refuses for its own content (a 4xx, or a 500 saying it could not parse the request) is not sent again unchanged; the turn fails at once and Arc continues, instead of the same refusal coming back.
- A turn may run up to 12 actions (was 4). A second program beside a page is mentioned in the delivery instead of being refused.
- An optional thinking budget, off by default like Claude Code's MAX_THINKING_TOKENS: `EARENDEL_THINKING_BUDGET=<tokens>` or `"thinking_budget": <tokens>` in developer settings caps the reasoning of job and chat turns that think. The model still answers in the same call.
- An optional smaller set of tools (`EARENDEL_TOOLSET=small`, or `"toolset": "small"` in developer settings) keeps the rest available on request.
- A routine whose job delivers is recorded as delivered, not as failed, and no longer suggests pausing the routine after three runs.
- Long project jobs keep working past about two thirds of the model's context: the older steps are folded once into a summary of the job's state (files written, last runs, plan, the person's corrections) instead of being replaced by "[N bytes elided]" placeholders, which a model could copy into a file.
- Explicit multi-file project requests can use the project workspace even when their input is a document. Requested project ZIPs appear first in chat. Conflicting writes in a single-document turn report which file was actually saved.

## 0.4.0-rc.4 to 0.4.0-rc.7 — 2026-12-03 to 2026-12-04

### 0.4.0 RC7 candidate

- A request for a multi-file project with a ZIP is routed to the project worker and delivers the requested archive once, at the top of the answer. Files written by another turn are reported as a conflict instead of being replayed.
- Project planning on Inkling 2 Mini starts in the answer channel and has a bounded reasoning allowance, so a structured plan no longer runs for half an hour before the first file.
- Generated programs keep stored identifiers and codes as text, so values such as `01` keep their leading zeros when they are written back.

### 0.4.0 RC6 candidate

- In Settings → Models → On the Mac, sort the library by recommendation, name or download size. Open the information button next to a model for its description, compatibility and license. Each row keeps the role and download controls aligned.
- When a project cannot start, the chat reports the reason returned by the host.

- Project jobs can start on Macs where the Open terminal uses Python from Apple’s developer tools.

### 0.4.0 RC5 candidate

- On first setup, a new chat proposes a local model that is ready to answer while the larger models download. The other roles remain in the picker. Saved model choices are preserved.
- In Files, a session without a project shows one empty state. A project has a larger search field and taller file rows. Opening a source brings up the editor and its Save action.
- Chat activity counts distinct files confirmed by the writing tool. A failed write followed by a successful retry counts once. Expand the activity to inspect both attempts.

### 0.4.0 RC4 candidate

- A text attachment opens in the Files code editor. A matching project file can be edited. Older attachments and attachments without a project path open read-only. The attachment pane keeps its width as the window is resized. An HTML source has an Open in browser action for playing it inside Earendel.
- Local model search, GGUF import, storage and transfer management now share the same page as model roles. A transfer in progress or being verified cannot be requested twice.
- Chat progress changes from waiting to writing when the host observes reply text. An interrupted stream settles with a failure notice.
- Cloud providers is the second page under Models. Settings search, the application menu, and saved provider destinations open that page. The provider list aligns the disclosure arrows and connection controls. Save sits beside the key field, with the key creation link directly below.

## 0.4.0-rc.3 — 2026-12-03

- The project selector appears below the message by default. Settings → Appearance → Chat can move it above the message.
- The + menu includes personal memory and web search toggles and a direct link to available tools. Active features show beside +.
- The project selector lists projects without scanning their files and inserts the selected reference in the draft.

## 0.4.0-rc.2 — 2026-12-02

- Arc chooses how to handle each chat message, including in older chats with a saved Project switch. The composer keeps project routing and tool counts out of the input row.
- Local model settings combine role selection, model compatibility, downloads and removal. Provider settings show model availability and prices returned by the provider.

- The job planner and actor receive the latest request separately from the project history. A follow-up can name a single download while keeping the rest of the project on disk.
- Canceling a cloud send returns the composer to the saved parent message so the next request can use the same project.

- The chat can attach a named project source when a person asks for a copy in English or Italian. An unclear condition can be answered in the chat before starting a project job.
- A saved attachment in the active chat can be downloaded again even when the selected Arc Heavy model is unavailable.

- Asking for a saved project source in a separate sentence can attach it directly. When a transfer includes an unclear condition, Arc asks whether to send the current file or change it first.

- After Stop, a new project instruction uses the current message and the existing workspace. An explicit request to resume can restore the interrupted brief and plan.
- Local handover now shares its decision between the cloud permission preview and the send path. A named standalone source can select its own language check and attachment in a mixed-language project.

- Opening a new session drops the pending tab selection for an earlier draft. A delayed response from that draft can no longer select the earlier conversation.

- Queued project replies distinguish the selected model from the model that has started answering. Chat tool menus label their group counts, and managed models only advertise Code Interpreter when available.

- Project replies describe a desktop or command-line interface when the project identifies one. If the interface is unspecified, Arc gives the launch command and calls the delivery a project.
- With a cloud model selected, sending a new project authorizes that job. For an existing folder the composer shows the provider and path and asks for confirmation unless the owner already granted project consent.

- Asking for the existing file after a successful delivery reuses the attachment from that chat. When several files match, Arc asks which one to send.

- The Projects window lists empty projects so their owner can grant or withdraw cloud consent before the first file is written. Saved project replies carry the model selected for the job.

- Text and document previews stop reading at the requested line limit, reducing temporary memory for large attachments.
- New developer jobs can choose their implementation when the request leaves it open, including graphical programs. The host selects finish checks from the project the actor wrote.

- Preparing the initial file list for a job uses fewer allocations, including for large projects.

- Command-line projects can use a toolchain outside the built-in profiles. Lua and Ruby projects check their original source, and the delivery records commands run in the project terminal.

- Cargo checks in the open terminal use the project’s Rust toolchain. When a debug executable exceeds the download budget, the job reports the build result, keeps the executable locally and delivers the Cargo project.

- Cloud fallback messages distinguish requests held on the Mac from attempted sends and HTTP replies. Chat headings refresh when a later tool round uses a different model for the same message.

- Projects select the model the memory policy can admit before opening the job stream. When a smaller model takes the job, the project reports the reason and names the model that did the work.

- Resuming an interrupted project avoids an extra copy of the reconstructed request and its contract.

- After stopping a job, asking for an existing file by name attaches its saved bytes from the same chat’s project. A duplicate filename prompts for a relative path.

- Preparing file attachments for a job uses less memory. The host and the job now share a single encoder for binary data.

- A named self-contained file requested at handover uses its own format for checks and chat delivery, including when a job was routed to Python.

- A small local model can answer ordinary chat and generation requests with the default output limit. The preflight reserves the same share of its context as the chat.

- Removing an optional model preserves base weights and shared model files used by other roles.

- Assigning a local GGUF to a role shows the same model title in the picker, job reasoning settings and chat replies.

- Chat keeps literal user data intact when fitting its context. Running jobs keep the person’s corrections visible when earlier tool steps drop out of the model’s window.

- The macOS packaging step stages five OpenCV libraries from pinned arm64 bottles. The codec inventory lists the matching executable sections for all 116 shipped libraries and the source archive supplies their source packages and build recipes.

- When a model has a measured reasoning floor at Off, a direct page uses its native effort setting. An implicit zero-token sampler budget could consume the whole turn before returning any content.
- File tools identify the bundled browser dependencies that Earendel can supply before project files exist. A direct HTML response can preserve a literal document supplied in the request with optional closing tags.

- English and Italian requests to send a delivered file again reuse its saved attachment in the same chat.

- Developer jobs can search the tools available in the current workspace and open a newly generated HTML report in the built-in browser during the same job. The journal records which tool names the actor actually received before each generation.
- Chat file delivery embeds supported pinned scripts into standalone HTML attachments. Downloading a page with the bundled Three.js library works outside the project folder. Existing attachment links continue to return their original bytes.

- A request can name an output file and the bundled library it uses. Standalone Python and PHP preview servers in Open and Protected terminals return a background handle so the project can use them immediately.
- A single local chat backend that validates the final prompt can accept a conversation whose byte estimate exceeds its budget. When a project alternates between two source versions, the job reports a relevant cached check and can continue its repair.

## 0.3.1-alpha — 2026-12-01

### Chat delivery and model selection

- A nested job-state lock now identifies both callers immediately. Validating long saved conversations no longer copies the message tree.
- Cloud replies show their answering model and provider above the message. A local fallback keeps its local model label.
- The same-chat delivery path can return an existing attachment in Project mode and after an interrupted edit. In the December 1 flight-game trial, “Just give me the file again” returned identical bytes but started a second job. See the [release notes](docs/releases/0.3.1-alpha.md#single-file-game-trial) for the tested revision.
- Standalone HTML generation shows the output filename while the model writes the page.
- The Rust job uses one definition for refusals from its image, recording and table readers, and typed reasons for invalid or over-quota questions to the person. Their JSON format is preserved.
- An active local project can select its assigned model on a single-model Mac. Settings preserves an alternative Heavy assignment across restart.
- An ordinary request for a video and matching audio file can deliver separate playable attachments.

### First start from an empty Mac (2026-12-01)
- The downloads come in this order: Arc Light, then the working model, then the documents and images models. The
  local package copy downloads only when Protected or Ask is turned on, and stops when the terminal goes back to Open;
  voice downloads only once the person chooses it. Settings › Security says what downloads, how big and why.
- A project sent while its model is still downloading runs on a model already on the Mac (Medium if there, else
  Light) and says so in its first line. It failed in 4.8 s before.
- A job that fails because its model is not on the Mac yet says so, with the download's state, instead of advising
  another model.
- The job's message names the stand-in model that runs it. In the trial on 20024a37 the label above the answer still
  named Arc Heavy.
- The setup's step lines follow the app's language in the window and in part of the log; some log lines are still
  Italian in an English install.
- Settings › Models' swap line and the sidebar's open and closed states follow the app's language.

### The Files panel edits project files (2026-11-30)
- Text and source files open in an editor (CodeMirror 6) with line numbers, colours, find, go to line, folding and
  line wrap; ⌘S or Save writes the file. Images, PDF, audio and video keep Quick Look; a binary file says so, and a
  file over 10 MB says it is too large.
- A save writes only an existing file inside the open chat's project. While a job of that chat runs, the editor is
  read-only and says so.
- An edit is not lost: leaving an edited file (another file, another chat, closing the tab, ⌘N, quitting) asks Save,
  Don't Save or Cancel on a sheet first; Save after the file changed on disk asks which version to keep; a file with
  mixed line endings opens read-only.
- Edit › Find… (⌘F), Find Next (⌘G), Find Previous (⇧⌘G) and Go to Line… (⌘L), and View › Wrap lines (⌥⌘Z), act on
  the editor and can be remapped in Settings › Shortcuts.
- Save writes back a file removed on disk under an unsaved edit, and the file stays open at the next refresh.
- The editor's line-number gutter and find panel follow the dark palette.

### The conversation shows Arc at work (2026-11-30)
- A running answer ends with one live line and a clock that say what Arc does now in plain words («Writing the
  plan…», «Comparing the plan with the request…», «Preparing the first step…», «Thinking…», «Running npm test…»).
  The line above the composer, the status bar and Background activity say the same.
- While the model writes a file, the live line names it («Writing md2html.py…»).
- Finished steps fold into closed grey lines by kind that say what was done («Read 2 files», «Ran 3 commands (1
  failed)», «Created main.py +3 −0»). Opened, they show the commands and output as plain text.
- Each reasoning block is one closed line («Thought for 33 seconds»); the brief's reasoning streams too, so a job's
  first minutes are no longer an empty message.
- Arc's short notes between steps show in the conversation.
- A chat answer's tool calls (a web search's results, a fetched page) are closed steps, not raw text in the message.
- The live line, the step lines and the page's own words follow the language of the request.
- No stray text caret above the live line. The window title follows the shown chat, and a new chat's header gets the
  job's title.
- The model's routing call uses a short prompt with a fixed answer format, which the engine keeps cached.
- Labels in the native windows read right in both languages, such as the undo and redo messages and the counts of
  copied and excluded files.

### Files made in the chat (2026-11-30)
- A `---`, `***` or `___` line in a document is a rule; a new page or slide comes only from a `[pagebreak]` line. A
  one-page invoice had come out on four pages.
- PowerPoint: the slides are the deck's repeated heading level, and a heading below it is a bold line on its slide.
  A slide's content shrinks and moves to two columns before anything continues on a slide titled «… (2)».
- Word, Excel and PowerPoint files are formatted for editing, and a PDF heading stays on the page with its text.
- A file named by what it is («a contact card», «a vCard», «a calendar invite») is made as that file, not as a web
  page.
- The person's saved details go into a file only when the request asks for theirs; otherwise the file has a
  placeholder such as «Your name».

### The Capabilities page says only what is true (2026-11-30)
- «Installed models» lists the engine's models on disk (`GET /earendel/downloads`) by the name and
  quantisation Settings › Models uses («Inkling 2 Mini · Q8_0»), with the slot each serves, the window
  the engine gives it and «in memory» for the loaded one. It listed `/api/tags`: the levels' caller
  names, a model not downloaded (Medium on request) and one context figure from the host for all.
- «Install packages» is unavailable at the Open terminal (the job is not offered it there) and says
  so; «Look at an image» is unavailable when the engine keeps one model in memory (jobs are not
  offered it then). Wording fixed: skill learning no longer claims work «Earendel verified», project
  commands no longer run «in the sandbox», a project is not a «controlled workspace», the English
  learn row names /forget, and the model engine is no longer called Ollama.
- At the Open terminal the job's opening says to try a program that acts on the person's own folders or files outside the project
  on a small sample folder made inside the project, never on the real ones, and to say in finish what
  ran and what did not (live 2026-11-30: a backup script ran on a real 40 GB folder).

### A finished job's answer is its result (2026-11-30)
- Founder: «a me interessa sempre il risultato in chat». A job's answer is now the thing made (a
  picture shown, a sound or video with its player, a document or the project's one file as its chip,
  the ZIP only for a project of several files), one or two sentences (what it is and, for a program,
  the one command), the facts to know before using it (a run that failed, a picture unchanged since the
  last delivery, a target no code can guarantee), then one closed line «What Arc did · N steps · time».
- Inside the line: how to run it from the project folder (the `cd`), Arc's own account, what ran and
  what came out, the model, the helpers, the project's ZIP as a link, the plan, each reasoning and each
  step with its command and output, the diffs and «Review or undo». Nothing of it is a tool-call or
  reasoning block any more, so Open WebUI draws no «Explored» lines in the conversation.
- In the app the line opens the job in the right-hand panel's activity (the same link as before); the
  panel reads the steps with their lines. Without the panel the line opens in place, closed by default.
- A document the request names («an SRT subtitle file») is handed over as a file; it was only in the ZIP.
- The open-terminal note («some commands ran in the Mac's open terminal») is in the details, not with
  the result.
- The job line's time runs from the request to the delivery.
- The one command the answer shows is a run that worked, with its arguments: never the bare file, a test run or a build/ sample; a long clean chain is quoted whole, also after a `&&`.
- A command Arc ran stays in the details, and the answer counts the ones that failed; no lone `cd` when the answer shows no command.
- finish says what Arc did not run, and the answer lists it among its facts.
- A delivery Arc did not finish still says what was made; the host's sentence of a limit delivery is dropped when nothing was delivered.
- A job that went quiet after its checks passed answers like any delivery.
- After Stop or an error, why the job ended and what to do next are above the closed line.
- Arc's account loses whole claim sentences, never the text after a file name's dot.
- A service's answer says how to start it and where it answers, once the job reached it; the details put the one setup command first (`npm install`, `pip install -r requirements.txt`, `cargo build`) when the project declares dependencies.
- A page job's answer has one «Open» that shows the page in the side panel's Browser tab.
- The host's page check measures page colour and A4 pagination, reports what it saw once before finish, and the delivery keeps the final page facts.
- A job's plan steps, summary and texts follow the language of the request.
- The kept Python is named only as a quoted command, with the packages installed there.
- «Review or undo» stays in sight for a change; a project that also made a picture keeps its ZIP; a picture a command wrote counts at finish.
- An interrupted project turn closes in its saved chat; a correction sent again while the job runs reaches it once.
- A picture, sound or video a job made is handed to the chat only when one was asked for; sample media made to try a
  program stay in the project.
- File names, paths and commands in an answer stay literal: underscores are no longer read as emphasis.
- A continuation answers in its own language, else the conversation's.
- Quitting during a job closes it like a Stop: the next start says that Earendel was closed while Arc was working.
  A Stop before any file was written says what to do next.
- «Go on and finish it» after a Stop or a quit continues in the same project.
- A request for a small command-line tool starts the job directly, and the start phases are named while the model loads.

### The side panel is one panel with tabs; the three toolbar toggles are back (2026-11-30)
- The title bar's right end shows again the toggles for the sessions column (⌃⌘S), the bottom
  section with the terminals (⌃⌘T) and the side panel (⌥⌘B), tinted while shown and remembered
  across launches (c685963c had replaced them with a single «+» menu).
- The side panel is one panel: each open section (Changes, Browser, Files, Terminal, Background
  activity) is a tab with its icon, switched in place and remembered; «+» lists every section with
  ⌥⌘1…⌥⌘5 (also in View, remappable), the changes' +added −removed and the open chat's running jobs;
  at the bar's right end clear (Terminal), expand to the whole width and hide.
- Changes: «before Arc's last job → now», one row per file with icon, name, folder, +N −M and an
  arrow that shows it in Files; a click opens its diff in place with line numbers and green and red
  bands, several at once, a search and «Collapse all».
- Files: the tree in a column on the right with a filter, the selected file's preview on the left at
  once, «Opened files appear here» before one is chosen.
- Background activity in the panel is the open chat's only: «Running N», a card per running job with
  its time and a square Stop, its steps folded in one line; «Finished N · K failed» opens the
  finished jobs. Arc Activity in the sidebar keeps every chat's work, over the chat again.
- The open session tabs and the shown one come back after quit and reopen.
- The «+» menu counts only the shown chat's changes and running jobs, read again each time it opens; previews stay put and the terminals have one home.
- A job's steps read as plain lines, without the code block's toolbar and gutters.
- A request shows as running in Background activity from the moment it is sent, with the title «Reading the request»
  while it is routed.
- Stop on the activity card stops the job the way the composer's Stop does, and the job's dialogs open on the window.

### The terminal is the Mac's own; installing a package is `npm install` (2026-11-30)
- Founder decision: no sandbox by default anywhere. The open level is the default for the app, the
  bench runner and every job test that names no level (the sandbox crate's own tests and the chat's
  sandbox keep Strict); Protected and Ask are fenced levels a person turns
  on in Settings › Security (`DEFAULT_LEVEL`, guarded by a test).
- At the open level the job's opening says in one passage that this is the Mac's own terminal with
  the network, lists the tools with their versions, and says to install with `npm install`,
  `pip install` in a venv the model makes, `cargo add`, and to run the project's own tests. It no
  longer mentions the offline mirror, `install_package` (not offered there), build/venv, leased ports,
  the proxy or the sandbox; the guides offline-packages and sandbox-rules are not offered, and five
  others read without their fence passages. The opening is shorter (system text 7,440 to 6,621 bytes).
- An install that finds no network is told where the local package copy is and how pip, npm and
  cargo read it.
- run_check at the open level runs the project's own commands: `cargo test` / `cargo build` on the
  project as it is (no checked copy, no refusal of build scripts or proc macros, no proxy),
  `npm test` when package.json has a test script (jest, vitest and mocha summaries are read), and
  pytest or unittest with the project's own venv (.venv, venv or build/venv).
- The fenced levels read byte for byte what they read before (pinned in
  host/crates/job/src/fixtures/fenced).
- At the open level a new Rust program is a Cargo package: the brief, the guides and the example run say so, and the delivery says `cargo run`.
- Nothing at the open level speaks of the fence any more: guides, tool descriptions, the builder's test notes and the brief's check name the project's own venv, `npm test`, `cargo run` and curl at a service's address, and the brief keeps steps that name npm or pip. The fenced levels read as before.
- At the open level a Python or Swift window app is delivered as an app with a window, opened with the project's single app bundle when there is one; a Python project with requirements gets the lines that make its venv.

### Arc's terminal is the person's own by default (2026-11-29)
- Founder decision: the open level is the default for a new install and for one that never chose a
  level (`earendel_sandbox::terminal::DEFAULT_LEVEL`, read by the host and mirrored in Settings ›
  Security, now listed first as «Open (default)»). A chosen Protected or Ask is written to
  arc-settings.json and kept; an earlier «Protected» choice left no key and reads as Open.
- At the open level a command gets the person's own shell environment (a login and interactive zsh
  asked once from the bare session variables: PATH from ~/.zprofile and ~/.zshrc, NVM_DIR, CARGO_HOME,
  SSL_CERT_FILE…), less the host's own variables and anything named like a key or token. Nothing of
  the host's comes before the person's PATH any more (no project venv, node_modules/.bin or host
  toolchain folders); Earendel's downloaded Node or Rust is appended after it. The host makes no venv
  of its own there, and the workspace's tools (what run_check starts) are the person's.
- A missing Node.js, Rust or Apple's command line tools at a job's start is a question card in the
  chat («<Tool> is not installed on this Mac. Download it?», with what and from where). Yes downloads
  the pinned Node.js through `earendel-engine fetch-tool node`, runs the official rustup installer, or
  opens macOS's own `xcode-select --install` and waits for clang; the job then continues. No, «Decidi
  tu» or no answer stops it with one sentence. While the engine is already downloading the same
  toolchain the job waits for it instead of asking. At the open level a Mac whose only python3 is
  Apple's installer stub reports Python missing, so a Python job offers Apple's tools. The bench runner keeps its protected default and
  its old error.

### The chat needs no Docker, and the Docker path left the repository (2026-11-29)
- The chat runs only inside the app (Open WebUI from the bundle, SQLite and Chroma, the host's own web
  search). `docker-compose.yml`, the Docker toolchain image, the Docker stack's backup, restore and
  check scripts, the SearXNG settings template and the `earendel-setup` subcommands only those
  scripts used are gone. `EARENDEL_CHAT=docker` now stops setup with one sentence saying the chat
  runs inside the app.
- An install from before 0.3.1 still gets its conversations: with Docker open they are read from the
  running Postgres (read-only) and brought into the chat. If the old chat container
  `earendel-open-webui` holds the chat's port, it is stopped before the chat starts; only after the
  import succeeded is it set not to restart, so it never takes the port again. Nothing asks the
  person to stop it by hand.
  Postgres, Qdrant and SearXNG containers and every volume are never touched. Without Docker the app
  says where the conversations are and offers to bring them over later.
- Restoring a native backup keeps the project files and stops only the services it recorded (2026-11-30).
- An archive made by 0.3.0 (GnuPG, `.tar.gpg`) is recognised before anything changes; the restore says in Italian and English how to recover it on a Mac with 0.3.0 and Docker, and that settings, attachments and document indexes stay in the 0.3.0 installation (2026-11-30).

### Tools download what they need from official sources (2026-11-29)
- On a Mac without Node or Rust, Earendel downloads the pinned official builds after setup (nodejs.org
  24.19.0, 27 MB; static.rust-lang.org 1.97.1, 205 MB, only rustc, cargo and the standard library), checks
  their SHA-256 and uses them for jobs by default. The chat, Settings › Capabilities and the downloads chip
  say how far each download is; Apple's command line tools, which only the person can install, are named
  with `xcode-select --install`.

### Default models of the first alpha (2026-11-29)
- Capability first, speed never decides: each catalog model carries a capability rank and its measured costs,
  and the engine makes the working model the most capable that fits with at least a 64K window (16-24 GB
  Gemma 4 E4B, 32 GB Gemma 4 12B, 48 GB Gemma 4 12B beside Gemma 4 E4B, 64 GB Inkling 2 Mini alone, 96 GB and
  more Inkling 2 Mini beside Gemma 4 E4B). Medium is Qwen3.8 27B; Gemma 4 26B-A4B, Qwen3.6 35B-A3B and Gemma 4
  12B are alternatives. Light stays beside the working model wherever both fit.
- Settings › Models lists every catalog model for the Mac, most capable first, with quantisation, window,
  memory, disk and whether Arc Light fits beside it; those that do not fit are listed as needing a larger Mac.
- The reasoning level picked in the chat or in Settings reaches the job for Qwen3.8 27B (low, medium, extra
  high; its file was taken for Qwen3.5) and Inkling 2 Mini (none to max).
- No time cap cuts a slow model: the job's hour (1.5 for a slow model) is gone, the brief and its check may
  write the model's whole window, a helper part has an hour by default, and a route waits 300 s.
- Light is Gemma 4 E4B Q8_0 with its MTP head, at 32K (6.0 GB): it routes 65 of 68 test requests with
  thinking off in 0.3 s, where Qwen3.5 4B routed 49-58 in 0.7-3.1 s.
- Heavy is Inkling 2 Mini Q8_0 at 256K (38.8 GB, about 24 tokens a second on an M2 Max): one-shot 3 of 3
  and 7 of 8 in an earlier round. It is the working model of a 64 GB Mac, alone; 16-48 GB Macs work on
  Gemma 4 E4B; from 96 GB Gemma 4 E4B stays beside Inkling 2 Mini (see above for 32-48 GB).
- Qwen3.6 35B-A3B, Heavy until now, stays a choice in Settings › Arc (its Q8_0 file; no Q4 offered).
- The first start downloads only the levels the memory plan uses: a 64 GB Mac no longer fetches Medium
  beside its working model.
- A routing call on a model that reasons even at its lowest level (Inkling 2 Mini at «none») gets room
  for that reasoning: as the only model it had lost 7 of 68 routes, cut at 320 tokens.
- Jobs, chat pins and fallback clients use Light's shipped window; the router keeps UTF-8 history and file previews within it (2026-11-30).
- The engine reserves the working Medium before the optional documents model, counts a large prompt against the window that serves it, and tokenizes custom templates and long message lists before generation (2026-11-30).
- Dense attachment pages stay navigable on small Macs (2026-11-30).
- The router and the job read the memory mode from the engine's /api/tags; a job offers view_image only when the vision model can load (2026-11-30).

### First alpha's guided test: voice and the new chat's level (2026-11-27)
- Dictation works with what WebKit records since macOS 27 (Opus in WebM): the engine moves the Opus packets
  into CAF, which macOS decodes, instead of answering «unsupported audio format».
- The chat's default reading voice follows the app's language (Heart in English, Sara in Italian); a voice
  picked in Settings › Voice is now really used (it was ignored by the chat) and stays when the language changes.
- A new chat proposes the level the Mac works on (Medium on 64 GB), not Arc Heavy.
- Arc's voice in the chat reports each sentence (played, ended, refused, error) to `voice.log`.
- A web page a job delivers opens beside the chat and runs, scripts and sound included, with no click. The
  chat's browser is a real browser: address bar, back, forward, reload, any site and link, its own data kept
  between launches, and «Import cookies from Chrome/Brave…» (one site or all; macOS asks for the Keychain).
- A correction sent while a job is being admitted no longer loses the job's message: the delivery reaches the
  chat.
- A job's message is one stream in the order things happened: each reasoning, folded once done, then the
  actions it led to. The plan is brought back to the model until its steps tick.
- In the English app a job's rows are English; a stopped job is listed as stopped, not running.
- The Settings window's ✕ closes it.
- A globe in the toolbar opens and closes the chat's browser at any time.
- Settings › Models: Light, Medium and Heavy are three separate blocks (larger heading, what the level is for,
  the model in use first); each model sits under the level the engine's catalog gives it (Gemma 4 26B-A4B under
  Medium); descriptions and badges in English.
- A delivered web page is presented as a web page (where it opens), not as a Terminal program; Arc's account keeps
  its paragraphs and lists; a failed run says its error once; «What I planned» in English.
- A job's steps arrive with a short fade (none with Reduce Motion).
- Settings › Providers: a ChatGPT account connected without the plan permission shows Reconnect and Disconnect.
- Reading aloud starts on a 64 GB Mac working on Medium (a voice server needs about 1 GB, not a model's margin);
  a refused voice request is said in words in the chat, not «External: 503».
- While Arc works the chat stays at the bottom unless the person scrolls up, and does not jump back up.
- A job's chat header shows the chat's title, not «New Chat».
- The voice conversation keeps listening after its first answer in a new chat; a microphone closed under the
  call is said in the overlay instead of «Listening…».
- An answer stopped before its first word says so instead of staying empty; the reasoning shows no
  `<|channel>` marker; a step without input or output opens on nothing, not on empty boxes.

### The person chooses how open Arc's terminal is (2026-11-27)
- Settings › Security › Arc's terminal, three levels. **Protected** (the default): a job's commands run in a
  normal terminal inside the project folder (`cargo`, `pip`, `pytest`, `npm`, `npx`, `git`, one Python, writes
  anywhere in the project) and stay closed outside it (no network but the loopback test ports, nothing read or
  written outside the project, no `/tmp`). **Ask**: the same, and a command that goes outside is a card in the
  chat; with a yes that one command runs open. **Open**: the Mac's own terminal, no sandbox, after one warning;
  the delivery says commands ran without protections.
- «Review or undo» lists and undoes the files a command created or changed, pictures and data files included
  (up to 32 MB each; not hidden files, nor `node_modules/`, `target/` and venvs), and «Download» holds them.
- «Ask» has no «Always allow»: what goes outside the project is asked each time.
- `cargo build`, `cargo test`, `cargo run` typed as commands are cargo itself (crates from the offline mirror);
  `pip install NAME` installs into the project's Python; a build or an install may take ten minutes.
- A command that stops at the wall is told what the wall is; a failed install names the library that is missing.
- A cargo package with crates is no longer checked with rustc alone after each write.

### Fresh install on Medium, English then Italian (2026-11-26, evening)
- A wish («I'd like…», «vorrei…», «mi serve…») always reaches the routing model: it is never settled as a chat
  by its words when the routing model is out of memory.
- Data work that draws a chart stays a script; a library names its language; a project that keeps its data in a
  JSON, CSV or TXT file is a program, not the delivery of that file.
- A job's call runs again after another command or an install succeeded; two edits that miss a file open its
  whole rewrite; an edit already applied is said to be done; a question with a default never stops a job.
- `pip install` typed as a command is sent to `install_package`; job commands have `dd`; pytest leaves no cache
  folders in the project.
- Build: the package check asks for the voice weights only when they ship inside the app.
- With the routing model out of memory only a question (a question mark) is settled as a chat; everything else
  is decided by the model.
- First start also downloads the npm and cargo mirrors (after Python, before the voice); a job is told which
  libraries are missing right now and why.
- The setup no longer takes Earendel's own chat for another program holding port 47322.
- One missed edit is enough for the whole rewrite to be taken; the Node libraries have a name in the downloads.
- A message the person sends while the finishing turn is generating is applied before the delivery.

### Live test of f72833bb in English (2026-11-26)
- `check_web` says what each canvas draws, in words a text-only model can read: the share of one flat colour,
  where the paint lies, drawing calls that land beyond the canvas edges, the part outside the window, controls no
  scrolling reaches. Facts, never a refusal.
- A question from another chat while a job runs waits its turn in the engine: the job's slot is saved first (it
  no longer re-reads its whole prompt), and the chat says Arc is finishing a step of other work.
- Helpers are started only when the split pays: at least two pieces a helper can build alone, and either room to
  build them at once or a large plan; the piece that owns the entry point stays with the main builder.
- The delivery quotes only a run the person can repeat: never a file the job deleted (delete_file says so once),
  never the default command when its file does not exist.
- Jobs: `mktemp`, `uname`, `which` and `getconf` in the shell; a refused whole rewrite is bounded (once under
  6 KB, three times above); a passing shell test counts as a pass; a run that cannot listen names
  `EARENDEL_TEST_PORTS`; Node jobs may use express, jest and vitest from the offline mirror; a request to make
  something is never «only run the tests»; a page the contract chose is briefed as a page.
- English: the questions before a job, the setup window, the model rail and the Settings switches no longer show
  Italian; a test fails on a missing translation; checks never write the person's language file.
- OCR: the limit covers Vision's cold start (300 s), and a page whose OCR failed says so.

- Impostazioni › Fornitori and the chat's model selector show the official OpenAI (also ChatGPT) and Anthropic logos instead of monograms (founder decision 2026-11-25; sources and SHA-256 in `packaging/provider-icons/SOURCES.md`). xAI keeps its monogram: its logo download is behind a bot check. «Budget giornaliero» › «Altro…» no longer squeezes «Salva» to a sliver at the row's edge.
### Default models: three Q8_0 levels with MTP (founder, 2026-11-25)
- Arc's levels ship the ranking of docs/models/classifica-2026-11-25.md: Light Qwen3.5 4B Q8_0 with its MTP
  head at 32K (in place of Qwen3.5 9B Q4_K_M), Medium Gemma 4 26B-A4B Q8_0 with its MTP head at 256K (in
  place of Qwen3.8 27B Q4_K_M), Heavy Qwen3.6 35B-A3B Q8_0 with its built-in MTP at 256K (in place of the
  coding Q4_K_M). Light and Medium come from Hugging Face at a pinned commit with their separate MTP head
  (`spec-draft-model`), checked by size and SHA-256 and kept beside the offers' downloads; Heavy is the
  registry's `qwen3.6:35b-a3b-mtp-q8_0` (manifest c61138a7). The Q8_0 levels load at ubatch 128, where their
  memory was measured, with the producer's sampling. The names callers use (`qwen3.5:9b`, `qwen3.8:27b`,
  `qwen3.6:35b-coding`) are unchanged, and the old sources still find their level.
- Impostazioni › Arc keeps the previous defaults as choices: Qwen3.5 9B (Light), Qwen3.8 27B (Medium), Qwen3.6
  35B-A3B Q4_K_M (Heavy), with Flint 40B and Inkling 2 Mini Q8_0 for Heavy; the new defaults are listed as
  Arc's own models. The coding Q4_K_M build was only on the Ollama registry and is not offered.
- Light and Medium have no image projector of their own: the chat's photo filter now passes a photo sent to
  them to the vision model (qwen3-vl:8b) and only Heavy sees it directly. The chat budgets Light's prompt at
  its 32K (27,648 tokens). A 256K Light offer's memory badge counts Light's 256K margin, and a level's card
  reads «Q8_0» from a Hugging Face file name.
- Chat: a short plain question (no code, maths or several steps) in a chat without attachments, images or a delivered project answers without hidden reasoning when the person has not chosen a level; until now it reasoned 128 tokens first, 3.0 s before every first word on Light.

- Offline packages for developer jobs: `scripts/offline-packages.sh` fills `offline-packages/` in the app data. It holds a crate mirror (bevy, macroquad, minifb, pixels/winit, egui/eframe, serde, clap, tokio, reqwest, rand, regex, chrono, rayon, image, csv and their dependencies, 828 crates), Python wheels for 3.12 and 3.15 (pygame, numpy, pandas, matplotlib, pillow, flask, requests, pytest) and an npm cache (express, jest, vitest). Everything is pinned with checksums and the licences are checked. The new skill `offline-packages` tells Arc which lines to write. Jobs can use these libraries once the sandbox opens them.

- Python and Node libraries now work in developer jobs without internet. `python3 -m venv build/venv && pip install pandas` and `npm install --prefix build express` install from the local mirror inside the sandbox, and `install_package` does the same. A name that is not in the mirror gets a plain answer with the closest names. The wheelhouse adds fastapi, uvicorn, pydantic, httpx, rich, beautifulsoup4 and PyYAML. The npm set adds ws, commander, chalk, yargs, typescript, lodash, dayjs and csv-parse. Creating a venv in a job failed at ensurepip; it now works.

- Local development branch: verified-job web previews and HTML exports can include the pinned Three.js r128 classic build and its matching OrbitControls. The authored page stays editable at its original size.

### Local development jobs
- Learned skills come from what the person did with a delivery. A job waits until their next message in that chat (or a thumb): a correction declines it, kept in `declined/`, and anything else queues it for drafting. The host no longer judges a job "verified".
- A role file can name a separate MTP head with `"draft": "/path/mtp-<model>.gguf"`, so Light and Medium can run with their heads. The engine checks that the head reads as GGUF, has the model's architecture and declares an MTP layer. It counts the head's size in the level's memory and passes it to llama-server as `spec-type = draft-mtp` plus `spec-draft-model`.
- The Python value, exception and chat-call types the job modules share (`Fut`, `PyFail`, `pyv`, `Chat`…) moved from the reviewer `developer_review_v2.rs` to `pyshared.rs`.
- While a project job runs: a plain question in another chat is answered as before; a second project job in another chat waits in line and its chat says its position (Stop ends the wait); a message in the job's own chat goes to the running job, which reads it at its next model turn, and the chat says so at once (Open WebUI no longer holds it in its queue).
- A correction sent right after a Stop waits for the stopped job to end, then starts, instead of being refused.
- At a Stop the host builds, syntax-checks and tests what was written so far (at most 30 s) and the chat lists what ran and what came out, or says nothing was written.
- A check or command that fails again with the same output apart from the numbers that change from run to run (times, line numbers, ports) says which earlier turn failed that way, so edits that did not reach the cause stop there; when the output shows a wait (a timeout line, failing tests that each last as long as one another) it says what did not come. A refused repeated call now shows the earlier output instead of only its exit code.
- Cosa ho imparato: what the person says after a delivery (or a thumb in the chat) becomes that job's outcome. A correction becomes a lesson, a confirmed delivery a recipe, each with the job's journal lines; similar later jobs (same runtime and type) get at most three of them in their context, and the Memoria page lists them with Elimina.
- No verdict (founder decision 2026-11-25): the host no longer writes an acceptance contract, runs a checker or a model review, or labels a delivery «verificato» or «con riserve». `finish` runs the build, syntax check, the project's tests and the page check, allows one edit for a real error, and delivers at once. The chat lists what ran (the host's checks and Arc's last run per file, with exit code and an output excerpt), or says that nothing was run. Notifications, Routines and Artefatti say «Consegnato».
- An iteration on the same project changes the files it already had with apply_edit instead of rewriting them whole.
- Finish checks that guess a form or an intention (ASCII-only word patterns, an unused data helper, foreign script in comments, a window not observed, data written in the working folder, a program not run on the person's file) no longer refuse the work: the delivery lists them under «Da guardare quando lo provi». A job that stops before delivery ships the project as `progetto.zip` and says why it stopped and what the last checks gave.
- On a project that already has files, the brief quotes their signatures and never names a class or function that is neither in the request nor in the files; a file the project already had is changed with apply_edit, not rewritten, from the first write.
- A request to make a program, game, app, page, tool or script always becomes a project with files, whatever the wording; a correction in a chat that has a project continues that project.
- With no language or technology named, a game, animation, visualization or simulation is delivered as one offline HTML page.
- Rust projects may use crates from the offline mirror; `cargo build`, `cargo test` and `cargo run` work in a job; a project with a Cargo.toml is always built with cargo, and a failed build shows its errors before its warnings.
- Stop in the chat reaches a running project job and ends the model's turn in progress.
- A follow-up changes the file the person was told to open; a second version of the same request in another language is refused; an existing long file is changed with edits, not rewritten whole without a reason.
- Each build serves its interface under its own address, so the app never runs an earlier build's interface; a job no longer unloads and reloads Heavy just to gain room.
- A page check accepts the step names models write (press a key without a target, wait) and reports which numbers on the page changed by themselves.
- Removed the acceptance contract, the checker, the acceptance examples and their oracle, and the verdict labels (about 5,000 lines).
- Rust projects may use Cargo when the package has no dependencies and no build.rs: `cargo build` and `cargo test` run offline in the sandbox with their own CARGO_HOME, and the program is `build/app`.
- check_web returns the page text before the steps and after each step; a vision model that failed is not waited for again in the same job.
- A program's own data file stays where the person runs it, and the sandbox note says how to try it from build/try.
- End of every job (one rule for checks, acceptance, tests and review): the work goes back to the model only for a defect the host observed and the model can fix, once, never with a detail already given, within the time it took to reach its first finish, and answered with an edit, not a rewrite. Anything else is delivered at once as «non verificato» with the reason, including a review that runs out of time. Every refusal is recorded in the job journal with its stage and reason.
- Work whose checks all passed when the host ran them at finish is delivered verified without a model review. A mismatch only the model judge saw no longer sends work back.
- The acceptance check runs the program actually delivered when its command names a guessed script (`<file>.py`, `script.js`), and never takes a data file the job delivered for the program's output.
- A delivered HTTP server is checked by starting it on a local port (`PORT`), sending the requests a person would send, and stopping it.
- The browser check runs a page's animation frames with the display off or the screen locked.
- Node test runs end when the tests end, even if a test leaves a server open (they hung until the timeout).
- The data helper reports a missing table file («file non trovato») instead of reading its name as data.
- Contract checks name controls in the request's own words and language; the contract records which model wrote it.
- A control the request names counts only as a whole word: a check clicking «1» is not the page's defect because the request says «16 carte».
- A level's own model file («Usa per») can keep its MTP layer with `"mtp": true` when the file has one.
- The host's browser check now runs the page's animation frames (it ran none before, so a page whose loop threw passed), can hold keys, drag on a control or on the page's drawing and wait, and records the page before and after each step. A step can name a value it watches and how it must change; the host compares the numbers itself. A page nobody used is never «Verificato».
- A page meant to work offline that takes scripts, modules or stylesheets from the internet is refused, with the address named and a way out; a request that asks for an online library is not.
- Each model turn of a developer job is journaled with the prompt tokens it read and those reused from the cache.
- An HTML page that the chat's router sent to «create a file» goes to the project job, which can open it in the browser.
- New standalone HTML jobs can write the complete page on the first generation and pass it to the browser checks. Existing projects and jobs with attachments keep their normal tools.
- Single-page requests deliver the HTML directly and the native job opens the delivered file in WebKit. Explicit static data requests are checked on their own output file.
- Static jobs receive the writable artifact path before generation, and the chat gives opening instructions for the file in the delivered archive. A project reply lost from the saved chat can be restored on its original branch.
- Final review shares a time limit and an output-token budget across its steps. When the budget runs out, the project keeps its sources and reports an incomplete review.

- Explicit HTML pages skip the native desktop observation step. CLI jobs that request JSON output accept equivalent object key orders. The chat model picker now finishes updating its keyboard shortcuts after a selection.
- The job's model reads file text, command output, search matches and web results as raw text with their metadata beside them, no longer as JSON strings with escapes (2026-11-30).
- A change to a project of one file or to a picture starts without the host's brief; a continued page keeps it (2026-11-30).
### Model engine: two fixes from the first live «one»
- A short chat question about what a line of code prints or returns reasons at the deepest level: code is
  known by its shape too (a call, brackets beside an assignment), and predicting output counts as steps.
  Before, such a question got 128 tokens of reasoning and Qwen3.6 35B got the output wrong.
- Heavy's slots fit in what macOS can give back without swap (free, file-backed and purgeable pages), not
  only in its looser «available» figure: inactive app memory and another project's wired VM no longer buy
  slots that end in swap.
- In «one» a job opening no longer unloads and reloads Heavy for room no Light left.
- In «one» Light never loads, not even for the classifier while Heavy waits for memory at the start: the
  request goes to Heavy, or is refused with Heavy's numbers.
- Prompt cache when a job turns reasoning off and on again: with models whose template writes that switch
  before the messages (Inkling 2 Mini, Qwen3.8 27B), the turn with reasoning is restored from disk, not read
  again from the start.
- A level using another file («Usa per») gets the slots its own size allows: Inkling 2 Mini Q8_0 as Heavy no
  longer waits for good at the start («needs 48.5 GB including the margin, macOS has 46.2 free»).
- When Heavy is not ready at the start, the preparation screen says why and that it loads by itself.
- A saved chat cache is restored only into the model that saved it: no more «Unable to restore slot» after
  Heavy's file changed.
- «Usa per» and the inspection of a file measure the room with this Mac's models' budget (`memory_reserve_gb`),
  as the plan and Impostazioni already did: a 42.1 GB Heavy file fits a 45 GB budget.
- An answer given by another model than the one asked (with its «rispondo con …» note) names the model that
  gave it, so a job's record can tell who answered.
- With one model in memory, the level asked replaces an idle level that is loaded, and a level that answered in
  another's place does not keep its extra slots once idle.
### Bench: Aider polyglot through Earendel's own job
- `bench/leaderboards/aider_polyglot.py` runs aider's polyglot exercises through `earendel-job-runner`
  (offline, hidden tests, aider's request text and two tries) and writes aider's result files and
  leaderboard row, plus Earendel's accepted-only rate and false accepts. A dry run with a fake runner
  is in `scripts/check.sh`. Research and run plan: `docs/leaderboards.md`.

### final29 · 0.3.1-rc1
- The macOS candidate brings the chat approval cards, provider settings and model picker together with the final28r fixes, the updated llama.cpp engine and model memory modes in one build.

### Model engine: one model in memory (`memory_mode`)
- `model-engine.json` takes `memory_mode`: `two` (today's default, Light beside the working level), `one` (only
  the working level, with the whole memory budget, so it fits at 256K in Q8) or `auto`. With one model the
  classifier is the loaded level without thinking, after the fixed rules; each route's time is in the log.
  No settings page yet.

### Model engine: llama.cpp b12649, Inkling 2 Mini as a Heavy choice
- The app carries llama.cpp b12649 (was b11960; MIT, checksum pinned): it runs Thinking Machines' Inkling 2 Mini.
- «Usa per» measures a file with llama-server itself and gives it the largest context that fits; it no longer
  guesses a new model's memory from its shape. A level's context setting bounds its file too.
- Inkling 2 Mini is in Impostazioni › Fornitori › Arc as a Heavy alternative (not recommended): more often right
  on single programs, 2.5–4 times slower, 96K of context at most on 64 GB.
- «Pensa: no» now also turns reasoning off for models whose template reads `reasoning_effort`.

### Fixes from the final28r live inventory (live check on final28s pending)
- «Concisa» asks for at most 40 words: «at most 3 sentences» gave three long ones (66 words against 72).
- Agenti: a helper's Ferma names its goal, so helpers of one role (builder parts) are told apart, also by VoiceOver.
- A command the sandbox refuses («Operation not permitted») says, also for a plain command, that commands write only
  in build/ and that a binary file (an image) is copied inside build/: a job had spent 29 minutes re-encoding a
  picture to put it in the project.
- Chat routing: a short tag in brackets before a question, a frequency question («ogni quanti…?») and «mi fai
  vedere / fammi sapere…» on an attached table go to the chat by rule, without the 15-20 s of the classifier.
- The acceptance checker no longer invents a program (`python3 main.py`) for a request that asks for none (copy,
  rename or arrange files): such a request is kind none, and its job can finish.
- Memoria: with ten proposals already waiting, «ricorda che…» now says in the chat why nothing was proposed (it
  went only to the log, and the answer claimed it had been recorded).

### Chat: Arc's questions and approvals are cards inside the chat
- A job's question (`ask_person`), a command waiting for approval and a write to a connected service no
  longer open a native sheet: the card is drawn in the chat, under the last turn, with its options or
  Nega / Consenti una volta / Consenti sempre as buttons. A question also has a free field: the person's own
  words reach the job (`POST /earendel/questions/<id>` with `{"text"}`). Once answered, the card leaves one
  line («Hai scelto …», «Negato …», «Tempo scaduto», «Troppo tardi»). A card for another chat shows as a line
  above the composer with Apri; the chat on screen never changes by itself.
- The card runs in its own JavaScript world and closed shadow root, answers only real clicks, and the app
  sends the answer with its own token: the host's routes stay closed to web pages.
- The journal keeps the person's answer to `ask_person` (H-047 could not see it).

### Fornitori, Modelli and the model selector (t3code-inspired, founder approval 2026-11-23)
- Impostazioni › Fornitori is one page of cards: Questo Mac, ChatGPT (plan), Anthropic, OpenAI, xAI (key), a
  compatible endpoint, then the cloud switch and budget. Account, Chiavi API and Endpoint personalizzati are
  gone as pages; their rows live in the cards.
- Impostazioni › Modelli: Sul Mac (Arc's models, the old Fornitori › Arc), Nel cloud (the chosen cloud
  models), Sotto-agenti, Riserva. «Modelli di Arc…» opens Modelli › Sul Mac, «Modelli cloud…» Fornitori.
- The chat's selector: short model names, an icon per provider (generic monograms; a small cloud marks the
  models whose messages leave the Mac), provider tags; around Open WebUI's menu a rail of providers, ⌘1…⌘9
  while it is open and the cloud's spend today. Open WebUI's search and keys are unchanged.
- No provider logo: none of the brand pages read (OpenAI, Anthropic, xAI, Mistral, Qwen, IBM, Z.ai) allows
  it without asking (output/t3code-design/proposta.md §4).

### Live inventory: every control of the app checked on the real app
- `tests/live/inventory.py` runs one live check per row of the control inventory (817 rows, parts A–H), records
  PASS/FAIL/NOT_RUN/CHANGED/BLOCKED with evidence, cancels what a row leaves open, and resumes where a person
  interrupted it. A dry run writes under `output/live/inventory/dry/`, never over the live results.

### Chat: a project job stops from the composer's own Stop
- While the host runs a job for the open chat, the composer's send button shows as Open WebUI's Stop, in the same
  place and look as while an answer streams, named «Arresta il lavoro di Arc». The floating red pill is gone.

### Chat: a «/» command as a new session's first message works (second part)
- final28p: the chat the host creates for it was refused by Open WebUI (422) because the request had no JSON
  content type; it now carries one.

### Routine: cards follow an action at once
- After Esegui ora, Metti in pausa or Salva the cards changed only once the list of projects had answered, so a
  card lagged or showed its old state. The routines are now read at once; the project names follow when they come.

### Recording a shortcut no longer opens Quick Entry
- While Impostazioni › Scorciatoie (or the Quick Entry setting) waited for a new combination, the global Quick
  Entry key still answered and opened its panel. It is now off while a combination is recorded and back right
  after.

### Aiuto opens with its shortcut on an Italian keyboard
- ⇧⌘/ did not open Aiuto on the Italian layout, where that key types «-» and «_». Aiuto now answers ⌘? by the
  character (⇧⌘' on an Italian keyboard, ⇧⌘/ on a US one) and the ⇧⌘ «/» key position on any layout.

### Finestra lists Agenti, Aiuto, Progetti and Verifica
- The Finestra menu listed only Impostazioni: the other windows are panels, which macOS leaves out of the Window
  menu. A shown panel now lists itself by its title and leaves when hidden or closed.

### Voice: the microphone closes when the call ends or the chat changes
- After «Termina» and ⌘N the voice log had no «stop»: the microphone closed only when the chat page stopped the
  exact track it had been given. Every open microphone now also closes when the call's button leaves the page,
  when another chat opens and when the page is hidden, with one «stop» in the log.

### Chat: an attached video is read again
- A .mov attached to a chat was uploaded but never read, and Arc said it could not open videos. The chat's
  database had kept an empty list of transcribed uploads from its first start, and a saved value wins over the
  app's setting, so videos were stored without being read. The host now writes the list (recordings and
  videos) into that database at every start, with or without the voice package.

### Chat: a mean from a table's verified figures is no longer refused
- Monthly means on a small CSV ended «Non sono riuscito a interrogare la tabella»: no query had run and the means
  were not among the exact figures. A mean that is a verified sum over its verified row count (in the exact
  figures or in a query's row) now passes, and the exact figures tell the model to call query_table for an
  average or a monthly figure they do not list.

### Chat: a table that cannot be read says why, also for a calculation question
- A sum asked on a damaged .xlsx answered «Non ho un calcolo verificato…»: the calculator's refusal replaced the
  table's own answer, «Non riesco a preparare la tabella: …». A turn on an attached table now keeps that answer.

### Impostazioni › Chat › Personalità changes the answers
- Concisa, Calorosa, Didattica and Tecnica gave practically the same answer as «Come sempre» (80-83 words, the
  same text): one «Tono: …» line among the system message's first lines was ignored. Each personality is now
  one concrete instruction (Concisa: at most 3 sentences; Calorosa: an encouraging opening and an offer of help;
  Didattica: numbered steps and an example; Tecnica: exact technical terms, no analogies) at the end of the
  person's message, and the last of a job's context lines.

### Sidebar: one session row lights up at a time
- Scrolling the session list under a still pointer left several rows highlighted at once: a row got the
  pointer's arrival and never its departure. A new hover now clears the previous one, and a scroll checks where
  the pointer is, so at most one row shows hover beside the selected one.

### Voice: hear a voice before choosing it
- Impostazioni › Voce › Lettura ad alta voce: «Ascolta» beside the Voce menu reads one sentence in
  the chosen Kokoro voice, in that voice's language, through the engine's `/v1/audio/speech` (the
  route the chat's read-aloud uses), also with «Leggi le risposte ad alta voce» off. A spinner while
  it is made, «Ferma» stops it, and picking another voice plays it at once. When the voice engine
  does not answer or the Mac's memory is short, the row says why (the engine's own message).

### Impostazioni › Fornitori › Arc: which model each level uses, and the others by role
- «Arc oggi usa»: three cards side by side, Arc Light, Medium and Heavy, each with the model's name from the
  engine (`title` in `/earendel/downloads`, «Qwen3.6 35B-A3B coding»), size and context, its state (in memoria,
  scaricato, da scaricare) and «Cambia», which scrolls to that level's models.
- «Altri modelli, divisi per ruolo»: the catalog under «Per Arc Light / Medium / Heavy» with the size range of
  each group. The level comes from the catalog's data by one rule (`arcTier`: under 10 GB Light; mixture of
  experts or made for code Heavy; the dense rest Medium), checked in SettingsCheck.
- Each row says what its action does: «In uso come Medium», «Usa come Light», «Scarica e usa come Heavy» (it
  asks first, with the GB; once verified the level uses it). The «Usa per…» menu is gone; another level is a
  secondary «…» beside a downloaded model.

### Voice: a new orb, a ring of light that lies on the window
- The call's orb was a field of particles inside a dark disc, and it spun. It is now a single ring of light in
  space colours (cyan, blue, indigo, a warm edge) with no disc, so it lies on the window in dark and light
  themes. It bends slowly in 3D; its states (resting, listening, thinking, speaking) are shapes the same ring
  eases into, never crossfades. It answers the voice with a fast-rising, slowly falling envelope and a pulse on
  each syllable, warms to amber while Arc speaks and turns violet while it thinks. 30 frames a second at most,
  only while the call is visible; with Reduce Motion one still frame per state.

### Chat: a «/» command works as the first message of a new session
- /learn, /guide, /approva, /dimentica and the other commands failed at once («Server connection failed») when
  they opened a new session: a new chat has no id until Open WebUI handles the message, and the host answers
  these commands itself, so it refused a chat it could not find. The host now creates the chat first, with the
  message and the place of its answer, then answers as in an existing chat.

### Terminals: a tab not shown is not read aloud
- A terminal in a tab that was not shown still offered its screen to accessibility, so VoiceOver could read
  another shell than the one on screen. Only the shown terminal is an accessibility element now.

### Attività di Arc: the state and project filters hold
- While a job ran, the page redrew every second and rebuilt both «Mostra» menus each time, so a choice made in
  an open menu was lost: «In corso» listed jobs of every state, a project kept the others' headings. The menus
  now change only when their items do, and the filter bar stays in place across refreshes.

### Routine: «Ogni N ore» shows the hours it will use
- Typing 200 and Invio scheduled the routine every 168 hours while the field still read 200. The field now
  shows the value the schedule uses (1 to 168).

### Chat: a turn still calling tools is not stopped at 45 s
- A question in a project session ended «scaduta dopo 45 s: Arc aveva usato 1 strumenti»: the 45 s limit of a
  short answer was renewed only while the visible answer grew, so a turn busy with tools ran out. Each new tool
  call now gives it its limit again, up to the same ceiling as a long answer (600 s). One tool reads
  «1 strumento» («1 tool» in English).

### Comandi di Arc: a cancelled job leaves «IN CORSO»
- A job cancelled or stopped by its deadline stayed «Al lavoro» in IN CORSO with its timer counting, while its
  state file said «cancelled»: the cancel drops the job before it closes its row. The row now ends with the job
  in every state («Fermato», or failed on the deadline), so «Lavori di questa sessione» shows it ended.

### Presentation: Rifai then Salva keeps a hand-made window layout
- A layout that is none of Semplice, Sviluppo and Concentrato read as Semplice in «Rivedi la presentazione»,
  and Salva wrote Semplice over it. It now stays unless the person picks a layout.

### Presentation: Rifai then Salva no longer turns dictation off
- «Rivedi la presentazione» took the voice answer from read-aloud alone and Salva wrote it to dictation too:
  with read-aloud off, Rifai and Salva without changes switched Quick Entry's microphone off. An unchanged
  voice answer now leaves both settings as they were; a changed one sets both, as before.

### App: «Ultima copia» shows the backup just made
- Impostazioni › Memoria e copia kept the previous copy's date after «Fai una copia» ended; the row was
  written only when Impostazioni loaded. The finished backup now rewrites it.

### App: Progetti, an import and Verifica no longer lose access after many openings
- Each opening of Progetti (and an import, and Verifica) signed in to the chat again; after a few, Open WebUI
  refused the sign-in (429, 27 times in the night inventory) and the window showed «Accesso nativo ai progetti
  non disponibile» on every button. They now use the chat's own token and sign in only when it has none yet.

### Live suite: real pointer actions in --foreground
- The live driver can now drag, double-click, right-click, middle-click and click with ⇧/⌘/⌥, at
  screen points or at a point of an element's frame (also on a display above the main one, at
  negative y). These are real HID events, used only with `--foreground` after the idle check, and
  the person is checked again after each one. Inventory rows A-038, A-039, A-044, A-045, A-076,
  A-077…A-082, A-091, A-095 and A-096, BLOCKED before for lack of a pointer, now use them (NOT_RUN
  without `--foreground`).

### Mail, calendars, contacts, old documents, ePub, archives and data files
- Arc reads `.eml` and `.mbox` (headers, body, attachments listed), `.ics` (events in time order),
  `.vcf` (one line per contact), `.doc`/`.rtf`/`.odt`/`.webarchive` through macOS's textutil, ePub by
  chapter, and `.zip`/`.tar.gz` (listing plus the readable members, links and paths outside the
  archive never opened, a 64 MB inflate budget) in jobs (`read_file`) and in chat.
- `query_table` answers from JSON, JSON Lines, Parquet and SQLite files too, read-only, with the same
  card and exact totals as a CSV (docs/design/file-readers.md §6).
- A file named by what it is (a calendar, contacts or subtitles file) or by its kind (a text file, a picture, a sound, a video, an ICO icon) is that file, never a page or an interface (2026-11-30).
- A PDF the chat makes has its headings as its outline, a contents heading with the real contents and page numbers, tables that fill the page they are the content of, and a short note after such a table on the same page (2026-11-30).
- Attached documents keep page fields, footnotes and slide order; PDF form fields and adjacent table cells read as printed; an unreadable scan page is recovered with the Vision recognizer without replacing readable text (2026-11-30).
- Jobs read encoded tables and attached images, with errors that say what to do; several attachments share one document context counted in UTF-8 bytes; sheets without a heading are named from the workbook's title or content (2026-11-30).
- A routed file turn keeps write_file after the language reminder; an English calendar correction needs a whole day; the delivered project is kept across edits and a new build is told apart from a change (2026-11-30).
- The chat shows the latest attachment chip of a revision, the saved title, the pending tool in the compact status line and each tool name decoded once; its instructions and counts read in both languages (2026-11-30).

### Memory: llama-server no longer keeps a second copy of chats in RAM
- Live suites final28b–28l grew swap by 3–5 GB each with nothing failing. Heavy's llama-server held
  7.6 GiB of heap (6.5 swapped) beside the 25.35 GB the memory plan counts: llama-server's RAM
  prompt cache (8192 MiB per model by default) and 32 context checkpoints per slot. The engine
  already saves chats to disk, so the preset now sets `cache-ram = 0` and `ctx-checkpoints = 8`.

### A chat request the model's template refuses is logged by its shape
- Live final28l: a follow-up on a 120 KB document failed once with «No user query found in
  messages.» (Qwen 3.6's template found no user question); its chat was deleted, and the same
  scenario kept for study answered both turns. The engine now logs each message's role and content
  kind and length (never its text) when llama-server's template refuses a request. A test checks
  that the chat filter keeps a question the template accepts for first turns and follow-ups, with a
  document, a table and an image.

### Table answers: each figure checked against its row, its label and its currency
- Live final28k: an open «insight» answer quoted single invoices as clients' totals over 90 days,
  wrote a USD amount with €, and said «lunedì 3 novembre» for a Tuesday. The guard now checks a
  figure next to a client, agent or region against a result row holding both, from a grouping (a
  row-level result only when the sentence says it is a single document), and against the row's
  currency; a wrong weekday next to a date is named under any answer. Open questions get one more
  reminder (one query per figure, grouped as the sentence says), and the date line lists the coming
  seven days with their weekdays.

### Saved answers keep their line breaks
- Live final28j: every saved chat answer had lost its newlines, so a markdown table reopened as one
  line of pipes (it streamed correctly). The host re-published an accepted answer with the prose it
  compares, whose whitespace is collapsed (`recall.rs` `apply_decision`, `view::visible`); it now
  publishes the text as written (`published_text`). The table guard appends its notes without
  touching the model's text.

### Tables: amounts in different currencies are never summed together silently
- Live final28j: every «in euro» question on a ledger with EUR and USD summed both and called the
  result EUR. A column whose values are currencies is marked in the card («never add up amounts of
  different currencies; filter or group by this column»), the tool's description and the table
  reminder say so, and a SUM or AVG that neither filters nor groups by such a column carries the
  warning «somma di valute diverse», which the chat adds to the answer when the model leaves it out.
- Date columns read «date (dd/mm/yyyy in the file)» and the card says to compare with DATE
  'yyyy-mm-dd'; a query that compares a date with text gets that hint in its error.

### Tables: the model is reminded to query, and a table that cannot be prepared says why
- Live final28i, a 120,000-row synthetic ledger: the table was prepared (card in 2 s, right rows and
  clients), but on follow-ups Heavy wrote totals without calling query_table («3.969.968,08 €»
  against a true 2.959.459.212,91) and the guard replaced them with its refusal. On a table turn a
  short reminder now ends the person's own message (the rows are not here; call query_table for
  every figure); the guard keeps the tool calls in the saved answer when it rewrites it.
- A table the host cannot prepare leaves «table not prepared: <reason>» in the host's and the
  chat's logs, and the person reads «Non riesco a preparare la tabella: <motivo>» with no figure.
- The end-to-end check runs the same ledger (same generator and seed) and asserts every answer of
  its truth.json by SQL against the extraction date.

### Tables answered exactly, in chat and jobs: CSV, Excel and XML
- Live final28h: with a real ledger attached, every `query_table` call answered «no table attached»
  (Open WebUI's tools read only items of type "file", and the filter had replaced the table's item
  with its card), the follow-up went to run_command and ranked single invoices as client totals, and
  the card's client count was an estimate. Fixed: the card's item keeps the file id for the tools; a
  question on attached tables is the chat by rule (any wording, CSV, Excel or XML; a noun that names
  the attachment is not a request), and a classifier's run_command on tables only becomes the chat;
  distinct counts are exact.
- XML exports are tables: the outermost repeated element is a row, attributes and nested fields are
  columns, a list inside each record (an invoice's lines) is a table of its own joined by `_record`.
- A guard on figures: an answer about an attached table may quote only numbers a query, the card or
  the exact figures gave. Without any query result the answer says plainly that the table could not
  be queried and gives no figure; figures no query gave are named in a note.
- `tests/test_big_tables_end_to_end.py` drives four fixtures (ledger, large CSV, two-sheet workbook,
  XML) through the real routing, filter, chat tool, host route and outlet without a model;
  `tests/live/BIG_TABLES.md` lists ten questions per fixture for the live run.

### Recordings, videos and scanned PDFs: Arc reads them on the Mac
- Audio (mp3, m4a, wav, aac, flac, aiff, caf): decoded by macOS's AVFoundation, cut into pieces of
  at most two minutes at quiet moments and transcribed by the bundled whisper.cpp; the transcript
  has a time on every line and the language spoken (docs/design/file-readers.md).
- Video (mp4, mov, m4v): its sound the same way plus up to eight keyframes taken where the picture
  changes, each described by the local vision model, in time order with the speech. No ffmpeg.
- Scanned PDFs: a page without a text layer is read by macOS Vision's OCR (Italian and English) and
  says so in its header; `view_image` adds the image's exact text.
- Jobs: `read_file` on an attached or project recording or video returns the transcript by page
  (attachments up to 512 MB); chat: an uploaded recording or video is stored as the host's transcript
  (`POST /earendel/media`) and a scanned PDF's empty pages are OCRed. A file is read once (cache by
  its hash in Application Support/Earendel/media).
- New Swift helper `earendel-media` (AVFoundation, Vision, PDFKit only), built and signed with the
  app; the engine's `/v1/audio/transcriptions` gives segments with times and the language for
  `response_format=verbose_json` (dictation unchanged).

### CSV and spreadsheets of any size: Arc answers by queries, never by reading or indexing them
- New table engine in the host (`earendel-tables`, docs/design/big-tables.md): DuckDB (MIT, compiled
  in, no extension, nothing downloaded) prepares a CSV/TSV or a workbook (.xlsx, .xls, .ods through
  calamine) once into a typed copy in Application Support/Earendel/tables, with exact decimals and
  real dates, and answers one read-only SQL query in milliseconds. Measured on a generated 2-million
  -row, 369 MB invoice ledger: first card 16.2 s, then group-by, top-N and overdue >90 days about
  25 ms each, totals exact to the cent.
- Italian files read as they are: ";" and decimal commas with thousands dots, dd/mm/yyyy dates, BOM,
  Windows-1252, title lines above the header, unnamed columns, codes with leading zeros kept as text,
  several sheets, a header under merged cells.
- Jobs: `query_table {path, sql?, limit?}` in the shared tool table, so local and cloud models and
  the reading subagents get it; without `sql` it returns the table's card (columns, types, ranges,
  first rows), with `sql` the capped result and the total row count.
- Chat: an attached table larger than 24,000 characters (any workbook) goes as the host's card, and
  the chat's `query_table` asks the host over every row; the query is shown as a status line. Open
  WebUI stores and indexes only a table's first lines (CSV and Excel loaders in serve.py), so no
  answer waits for row-by-row embedding. A small CSV still goes whole with its exact figures.
- Safety: queries run on a read-only copy with external access off and the configuration locked (no
  file reads or writes, no ATTACH, no INSTALL), with time and memory limits; the chat route takes only
  files in the chat's uploads folder and the host's local key; a workbook is inflated under a real
  byte budget and streamed cell by cell.

### A large table in chat answers in seconds, from Earendel's exact figures
- Live final28f: a 174 KB receivables CSV (874 rows, 18 columns) and a question on what is still to
  collect, overdue and over 90 days: no answer after ten minutes. Being over 24,000 characters the
  table was not sent as its own text, and Open WebUI's «column: value» copy (361,605 characters) went
  whole: 177,615 tokens for Heavy to read while the documents model indexed the same rows on the CPU.
- Now any CSV or TSV goes as its own text: whole up to 24,000 characters, otherwise its header and
  first rows (about 6,000 characters) with the row count, beside the exact figures Earendel computes.
  Open WebUI's copy and its index are never read for a table, so indexing no longer delays the answer.
- `search_document` takes `where` for tables: conditions such as «Ritardo > 90» or «Scadenza < oggi»
  (numbers, dates dd/mm/yyyy or yyyy-mm-dd, values), and sums the kept rows exactly; such a result
  shows five rows. The figures note tells the model to use it for a total it does not list.
- Table figures for a few MB take seconds (one pass per group instead of one per key).
- The chat filter reads an attached file only when the person asking may read it (owner, admin, or
  Open WebUI's shared access): it puts a table's text in the prompt itself, outside Open WebUI's own
  check of the file item.

### Voice: Arc hears the person while a job runs, and says why when it cannot
- Live final28e (12:55–13:00, a job on Heavy, swap ~25 of 26.6 GB): every voice chunk was refused,
  «voice: transcription not started (1.5 GB needed, 0.0 GB available)», and the chat showed «Error
  transcribing chunk: External: 503, message='Service Unavailable', url=…». The transcriber and the
  speech server are now judged by the chat models' rule: macOS's own figure while swap is steady, the
  strict one while it grows. Without room a request waits up to 15 s, then is refused with a sentence
  in the app's language («Arc non riesce ad ascoltare adesso: la memoria del Mac è piena…»). Open WebUI
  now shows that sentence: it read the engine's message after aiohttp had already released the body
  (scripts/patch_open_webui.py).

### Job: a command cut short by its background server's end no longer cancels the job
- Live final28d («somma-web»): the server started in the background ended while a `sleep 3` ran beside it;
  the sandbox stops that command before releasing the server's ports, and reported it as cancelled, so the
  whole job ended «annullata» after 4 min 44 s with nobody pressing Stop. That command now fails with
  reason `background_ended` and the job goes on; only Stop, the job's own end or quitting the app cancel it.

### Chat: several questions on an attached document are routed without the classifier
- Live final28d: three questions on a 120 KB attached text followed by «Rispondi in tre righe.» waited
  14.3 s for the classifier under heavy swap, because the rules settled only one question. Now several
  questions on attached documents, with sentences that only shape or read the answer («Rispondi in tre
  righe.», «Spiega…»), go straight to the chat. Any other sentence, a work word, or a table, log, image
  or code file still goes to the classifier.

### Live suite: each step reads its own request, also after the host prunes its event log
- In run rd213 the suite missed a CSV answer the host had recorded (request f445ca7a, done in
  9.8 s) and waited 300 s: the host rewrites events.jsonl every 60 s once it holds events older than
  24 h, and the suite kept reading from a byte offset into the old file. It now notices the rewrite
  and reads the new file by time from its mark. Each step follows its own request by id, skipping
  ones claimed by an earlier step, and waits for any request of the run still running before it
  starts. When the host has a step's request and its end but the suite missed it, the step is
  UNSEEN (the app answered, the suite did not see it) instead of FAIL or BLOCKED.

### Chat: a question on an attached document routes in one quick call
- Every turn with an attachment waited for a second, thinking classifier call (13-15 s on a 120 KB
  text in final28c). On text documents (PDF, Word, text, Markdown) a message with no work word and no
  other sign of work now keeps the quick «chat». Tables, logs, images and code, and any request to
  make, run, change or save something, are still decided with thinking.

### Job: a server started in the background is reachable from the next command
- Live final28c («somma-web»): the model started its server in the background on port 8080 and every
  request to it failed with «Operation not permitted»; it concluded that the sandbox has no network and
  verified only with unit tests. Each run gets three loopback ports of its own (`$EARENDEL_TEST_PORTS`)
  and nothing told the model; a later command was refused while the background one ran, and would have
  had other ports. Now the background command's result lists its ports, and one `run_command` may run
  beside it and connect to them, while its sweep leaves the server alone. Checks and a second background
  command still wait. The run_command text names the ports instead of «No network».
- A background command now has its own stream in the job's journal, written when it ends, under the call
  that started it. Before, it had none, and `streams/1.log` (the journal's first command, a refused
  `mkdir`) was easy to take for background command 1.

### Chat: the classifier reads at most 3,000 characters of a long message
- A text pasted whole into a message went whole to the classifier (126 KB for a 120 KB text); it now
  reads the first 2,000 and last 1,000 characters (7 KB). An attachment never reached it: its requests
  stay at 4.5-6.3 KB for a 120 KB attached text. The 13-15 s routes on attachments seen in final28c
  come from the thinking confirmation that every turn with an attachment gets, not from its size.

### Voice: the plain microphone is lifted to where the call hears it, and the call writes its numbers
- Live final28e: three calls, still no transcription. Apple's voice processing took 2.2 s to start and
  the page gave up on it after 1.5 s; the plain capture then ran 35 s on the Universal Audio interface
  without Open WebUI hearing a word. Without automatic gain a low preamp gives a voice under the gate's
  −60 dBFS and Open WebUI's −55 dB. Now the processing gets 3.5 s; without it the gate opens down to
  −80 dBFS and a gain (up to +60 dB) brings the voice to about −26 dBFS; once the processed stream was
  dead, later calls ask for the plain microphone at once.
- The page sends the call's numbers once a second (input name, level, floor, gain, what it passes on,
  gate, retry, dead stream) to the app, which writes them to Application Support/Earendel/voice.log
  (VoiceLog.swift, bounded to 512 KB plus one older file). Numbers only, never what was said.

### Voice: the call hears the microphone, and Arc's orb moves with it
- Live final28c: the voice call listened forever and never answered. WebKit captured a Universal Audio
  interface through Apple's voice processing, which gave the page digital silence (uplink −119.8 dB), so
  Open WebUI never sent a word. A dead microphone stream is now asked for again without voice
  processing; if it is still silent the call says so («Il microfono non manda suono…»). A gate passes the
  voice and gives silence between words, so a sentence ends after 2 s even with fans running; without
  voice processing the microphone closes while Arc speaks.
- The call's Arc logo is now the site's field of light (earendel.io): the Earendel symbol in particles
  when idle, a cold Einstein ring that swells and trembles with the microphone while listening, a fast
  turning ring while Arc thinks, an amber ring that ripples with Arc's voice while it speaks. WebGL, at
  most 30 frames a second and only while the call is open and visible; with Reduce Motion one still
  frame per state.

### Engine: a document's pieces wait for swap to settle instead of being refused in a loop
- Live final28b (07:01, swap 20.9 of 20.5 GB): every piece of a long document asked for the documents
  model and was refused on the spot («servono 0,0 GB, ne restano 0,0»), dozens of identical engine.log
  lines within seconds. The pieces now reach the memory decision one at a time and, while swap grows,
  wait for it with growing pauses (at most two growth windows, then one refusal for the document). On the
  CPU the documents model is judged by its own size (3.8 GB), so with room by the strict figure it loads
  at once. engine.log writes the memory notes in English whatever the app's language.

### Chat: routing never runs on Heavy's chat slot while Light has yielded
- Live final28b: with Heavy first, Light had yielded its room, so the engine gave the classifier's
  requests to Heavy. On a long document chat, each route took 12-13 s (a quick call and a thinking one)
  and pushed the conversation out of Heavy's only slot. When `/api/ps` shows Light away and a chat
  model loaded, a turn that asks for no work now goes to the chat by its words (`route_source:
  keyword`, a few ms). A request with a word of making, changing, saving or a program still asks the
  model. With Light loaded, nothing changes.

### Chat: reading an attached document ahead is off by default
- Live final28a (05:15): attached, waited 75 s, asked. The prewarm read the document's 28,236 tokens
  in 70.4 s, but the question shared none of them (its tools differed from the prewarm's) and read
  28,825 again: first text at 74.67 s against 48 s without. The prewarm now runs only with
  `"prewarm_documents": true` in arc-settings.json. The engine logs the tools of a prewarm and of a
  question that finds other tools in its slot, to find the difference in the next live test.

### Chat: an answer about an attached table is no longer erased while it streams
- Live final27y: «Dal file allegato utenze-r093e.csv: quanto ho speso in totale per ogni anno? Dammi i tre
  totali.» went to the chat by rule, Heavy wrote 104 tokens (82 when asked again), and the chat showed
  «Arc ha terminato senza scrivere una risposta». The chat filter's stream step dropped every word: it
  judged the question a request for a .csv file («Dammi» plus the attached file's name), on Open WebUI's
  body after the files step, where the host's chat route no longer matched the text. The stream now uses
  the inlet's verdict on the body as sent, and the keyword rule leaves out the attached files' names and
  the words that point at them («il file allegato»).

### Chat: the prewarm reads while the file is indexed, with the person's own settings
- Live final27z (04:48): attached, waited 75 s, asked; the question still read 28,819 tokens cold
  (first text 48.48 s). The prewarm waited «for the engine» the whole time because the documents
  model was indexing the same file on the CPU, and the question then stopped it as «another start»:
  its settings were the defaults (no tools), because the saved ones were keyed by the login token,
  new at every app start. Indexing no longer counts as work a prewarm yields to, the settings are
  found by the Open WebUI user id, and a stopping request logs where its start parted (tools or
  which message).

### Chat: a long attached text goes whole while its index is still being built
- Live final27y (04:27): a 118.5 KB text asked about 95 s after the upload got only its first pages,
  and the model searched an index not built yet until «Tool-call limit reached (6 iterations)». On
  final27o the embedding model was refused at once, so the file was marked failed and went whole;
  since the memory changes it loads, and indexing that text took 47 s to 14 minutes. Open WebUI
  stores the text before it indexes it: a text that fits now goes whole whatever its status, and
  the prewarm reads it as soon as it is stored instead of waiting for the index.
- A question that opens with a preposition («in che anno…?», «da quale città…?», «in which year…?»)
  about an attached document is settled by the rules, not after 18.49 s of the classifier.

### Chat: a total over a CSV the message names is settled by the rules; an empty reply is asked once more
- Live final27w: «Dal file allegato utenze-r093e.csv: quanto ho speso in totale per ogni anno?» waited
  15.88 s for the classifier, because naming the attached table («file», «allegato», a name.ext) counted
  as asking for a file. Only words that ask for a file to keep (scarica, salva, Excel…) now block the
  table rule, and the keyword rule is asked again without the attached names. A file's name is also
  read from `file.filename` or `file.meta.name`. A program over the table still goes to the classifier.
- The same turn then failed 14 s later with «Arc ha terminato senza scrivere una risposta»: Heavy wrote
  4 tokens and stopped before any tool. A reply that closes empty before any tool, with time left, is
  now asked once more in the same message; a second empty close, or one after tools, still fails at once.

### Memory: swap growth no longer holds a job, and Heavy steps down between a job's turns
- Live final27v: a job waited for Heavy with 36.4 GB free because swap had grown 0.9 GB in the
  minute before, then Heavy loaded with two slots and ran 11 minutes under held pressure before it
  went back to one. Swap growth now stops only a load the strict figure cannot hold with the margin;
  a load while swap grows takes one slot; under held pressure a busy Heavy unloads as soon as its
  running requests end, and new requests wait for it and find it at one slot.
- Log line: `memory pressure held N s: <id> goes to one slot once its running requests end; new ones
  wait for it`, then `<id> unloaded N s after held pressure called for it, once its requests ended`.

### The first upload after the app starts is read ahead too
- Live final27v: the prewarm was skipped («no local chat settings of this login yet») because the
  settings it copies come from a chat request seen since the host started. They are now also kept
  in `prewarm-settings.json` (by a hash of the login, never its token, 0600); with none, the prewarm
  uses the chat model the person last used (Heavy if none) and Open WebUI's own tools.
- Log lines: host `prewarm of <file>: starts, with <model> and the settings of …`, engine
  `prewarm <model>: starts reading …`, `read N of M prompt tokens … in S s`, and on the question
  `cache <model> slot S: reused C of P prompt tokens from the prewarm`.

### Security review of the 2026-11-02 changes (docs/security/review-2026-11-02.md)
- A cloud model no longer gets the past-sessions search: its results (other chats, journals of
  projects without cloud consent) would have left the Mac. `write_file` stays.
- `@file` in a chat on a cloud model sends the file's text only when the project has cloud consent;
  otherwise the chat says why it was not read.
- The live suite keeps the person's saved pasteboard in a private folder and removes it after.

### A job waits while the engine loads its model; read-only answers come without an archive
- A developer job no longer fails in seconds when the engine answers 503 because the model is still
  loading or waits for memory: it asks again every 10 s, for at most 10 minutes. The engine's words are
  kept with any refused request.
- A question about the project's code or a request to only run it answers with the person's last message
  as its request, in the chat, with the files and lines it found; no archive is attached, also on failure.

### A developer job no longer pays minutes for answers it throws away
- The review's thinking steps (trace, judge) stop when their thinking passes 24 000 bytes before
  any answer, and the step is then asked without thinking, as it already was after the cap. On
  2026-11-02 four of ten traces and one of eight judges thought to the 8000/11 000-token cap
  (up to five minutes) before being discarded. A step that ran out once is asked without thinking
  for the rest of the job. The contract has its own 2500-token cap: every finished contract was
  under 600 tokens, and three of nine ran to 8000.
- The lost time is now recorded: `thinking_lost_ms` on a fallback's metrics, `elapsed_s` on a
  failed contract. Breakdown and expected savings (≈ 900 s over the eight jobs of 11-02, 2–5
  minutes in each affected job) are in `docs/design/job-time.md`.

### The checker no longer refuses a correct program over the judge's copying slip
- A judge's "it matches" counts when the words and numbers of its quote appear in that order in the
  output; a punctuation slip in copying no longer turns a match into `not_matched`. A match the
  judge cannot quote at all is reported as not compared (`not_judged`, the delivery stays with
  reservations) instead of blocking with a text the program never printed. On 2026-11-03 the
  quote `"Luigi,` (for `"Luigi",`) blocked a correct CSV-to-JSON program twice, and Arc spent
  41 of the job's 47 minutes rewriting separator detection that already worked.
- A contract check that runs the program on a test file it does not give (`test_*.py`,
  `*_test.go`, `tests/...`) is dropped: it could only end in "file not found".
- The checker's history row keeps every problem Arc was told, and a turn stopped at the thinking
  budget records its `elapsed_s` (six such turns, ≈ 140 s each, were invisible).

### A job can change data on a connected service, with your yes for each call
- New job tool `connector_write {connector, tool, arguments}`, offered when a connected service has
  a write tool the person ticked: the app's connector card shows exactly that call in the job's
  chat, and the job waits for the answer within its deadline. Every job write asks, even with
  «scrivi senza chiedere» on for the chat; a no or an expired card is a result. At most 10 writes a
  job. `connector_read` stays read-only.

### First start: honest progress, English throughout, Indietro during Modifica
- La presentazione: «Indietro» during a «Modifica» from the summary is shown and goes back to the
  summary with the earlier answer (colour, theme and window too); before it stayed on «9 di 9».
- The setup screen and la presentazione are in English when Earendel is: Arc's questions, the
  summary, the layout names, the step states, the eyebrow, and every line mac-setup.sh,
  prepare-models and the engine write (translated on the screen by `setupText`); sizes and speeds
  use the language's separators («3,200 of 6,550 MB», «21.3 MB/s»).
- A download without bytes for 15 s says «Fermo da N s», and after 30 s that the connection is the
  cause, instead of «Misuro la velocità…» and a macOS request. Below 1 MB/s the speed is in KB/s.
- A resumed download says «Riprendo da N MB già scaricati…» and never counts the partial file read
  back from the disk as speed. The hint says that quitting keeps the partial download.
- prepare-models: the start of a download says «Chiedo al registro l’elenco dei file…», not
  «Verifica e installazione…»; a disk too small says how much is left; Arc Light that does not fit
  in memory says to quit the apps using the most memory, without «si carica da solo» beside «Premi Riprova».
- Checks: FirstRunCheck.swift (tests/test_first_run.py) runs every first-start scenario in Italian
  and English; OnboardingCheck runs in English too; PNGs with EARENDEL_FIRST_RUN_RENDER and
  EARENDEL_ONBOARDING_RENDER.
- Earendel starts beside other model servers and names who holds an occupied port, also when macOS hides the listener; a busy host port gets one direct instruction; memory pressure is attributed to the largest resident process (2026-11-30).
- Every helper follows its own app bundle, and a start ends stale helpers of another build (2026-11-30).

### The host speaks English
- With Impostazioni › Generale › Lingua on English, the texts the host writes are in English: chat
  notices (expired, cancelled, failed, no verified calculation, attachments), chat commands, memory
  waits and stand-ins («Arc Heavy is waiting for the Mac to free memory…»), cloud answers and errors
  («Answer from … the conversation left the Mac»), ChatGPT sign-in, checker verdicts and the
  «I will consider it done if» contract, project deliveries and failures, live plan and changed-file
  cards, capabilities rows, memory tool results, routine schedules, the cloud models in the chat's
  selector, engine settings errors. 441 texts.
- The model engine follows the language too: it runs as its own process and had not read it, so
  its cloud, memory and fallback notes stayed Italian. Cloud budget refusals and the notes of cloud
  projects are now in English as well.
- One table for the whole host: the new crate `earendel-i18n` (`tr`, `trf!`, keyed by the Italian
  text exactly as written); Italian output is unchanged byte for byte. A test fails when a text
  handed to `tr`/`trf!` has no English, when an entry is no longer used, or when a finished file gains
  an untranslated Italian text.
- Arc answers in English when the request's language is unclear and Earendel is in English, now
  also where the host itself asks the model (answers from files, the chat router).
- Still Italian: connectors, setup and first run, engine catalog, sandbox refusals, REA reports,
  job tool results (docs/i18n.md lists them per file).

### Release notes and a user guide for 0.3.1
- docs/releases/0.3.1.md (English and Italian): what changed for a person, requirements, known
  limits with the live test's numbers. docs/guide/en.md and docs/guide/it.md: install to uninstall.
  README's intro and quick start describe the app as it is now; docs/user-guide.md is kept as history.
- README, SECURITY, CONTRIBUTING, architecture, the chat guide, ROADMAP «Now» and docs/releases/0.3.1-alpha.md say what the 30 November trials showed and what was not tried (2026-11-30).
- The third-party inventory matches the signed alpha's payload (fpdf2 2.9.0, fonttools 4.68.0 with six native extensions, the renamed web checker); the voice weights downloaded later are no longer listed as shipped; a test checks that every shipped wheel and payload file has an entry (2026-11-30).

### A question about the project's code reads the project, changes nothing
- In a chat that has a project, a request to find or show its code («trova in quali file e righe…»,
  «dove viene letto il file CSV nel progetto?», «mostrami la funzione che…») now continues the
  project by rule, without the classifier. The job's contract marks it run-only, so it reads and
  searches (read_file, search_files) and edits no file. «senza cambiare nulla» no longer counts as
  a request to change. A question about code that computes something («in quali righe si calcola
  la media») is no longer taken as a calculation (live final27s: «Non ho un calcolo verificato»).

### The status bar and «IN CORSO» agree on a chat answer
- `GET /earendel/agents` adds `chat`: the caller's live chat turns without a job, the same turns the
  status bar counts as «Arc al lavoro»; Attività di Arc and the panel's «Comandi di Arc» list them in
  «IN CORSO» («Arc · Risponde in chat · <step>»), so the panel no longer says «Arc non sta
  lavorando.» while the bar says Arc works. A settled turn leaves both; engine background work
  (slot save, primer, prewarm) never counted for either.

### An attached document is read while the person types the question
- As soon as Open WebUI has processed an attached text (8 to 160 KB, the size that goes whole), the
  host sends Open WebUI the question-to-be with an invisible mark for the question, using the
  person's last chat settings; Open WebUI builds the same prompt start the question will have (the
  document in the system message, the tools) and the engine reads it into the model's slot without
  writing anything (`n_predict` 0). The question then reuses it: llama-server parts the two prompts
  at the first user message, where it keeps a checkpoint.
- The prewarm waits while any model answers or a job is open; a question on the same start waits for
  it, any other request stops it; removing the file, a newer upload or closing the window cancels it.
  The engine logs `prewarm <model>: read N of M prompt tokens …` and, on the question,
  `cache <model> slot S: reused C of P prompt tokens from the prewarm`.
- While a long prompt is read the status line under the message says «Arc legge il documento: 12.000
  di 29.000 token», from llama-server's progress (`return_progress`, engine `GET /earendel/reading`).

### Memory: one rule for every model, checked by a simulator
- Every memory decision (who loads, who leaves, who answers) is now one pure policy
  (`engine/src/policy.rs`, docs/design/memory-plan.md), run by the engine and by a deterministic
  simulator over recorded memory timelines with six invariants checked on every step.
- Nothing loads into swap: Light no longer loads whatever macOS reads (it yields and Heavy answers),
  a preload of Medium that does not fit is refused with the reason, and idle models are not unloaded
  for a load that would not fit anyway.
- With the founder's apps open Light yields before it loads instead of loading and leaving a moment
  later; its classifier calls go to the chat model loaded in its place, never sending away the
  person's Medium; Light comes back only beside a loaded Heavy.
- Every load counts macOS's own free figure (`memory_pressure`) while swap is steady, the strict one
  while it grows: under compile load Heavy no longer waits with half the Mac free (final27r).
- Room must hold for two minutes before a load counts on it: «Riavvia ora» no longer lets the
  engine load Light into the memory the restarting app frees for a moment (final27s: swap +5.9 GB).
- What the engine frees itself counts at once: a job that unloads Light and Heavy to bring Heavy back
  with two slots no longer waits two minutes for the readings taken before (final27u: 2 min 15 s for
  a 13 s answer).
- Notes say what decided: «lo swap è cresciuto di N GB» when growth refused, and after 10 minutes a
  waiting Heavy's note stops saying «aspetta» and says the resident answers until memory frees.

### Live suite: the app driven in the background, checked on real outcomes
- `tests/live/run.sh [--quick]` drives a running Earendel.app through accessibility and key events
  posted to its pid only (never the pointer or the keyboard): start without Ollama, first text,
  ⌘N, model selector, CSV yearly totals, long text with planted facts and the follow-up's cache,
  terminal echo/Stop/exit, rename and delete, Quick Entry (`--hid-hotkey`), Settings pages,
  English and back with «Riavvia ora», swap. Answers are generated per run and never shown to the
  model; only «[prova]» sessions are touched and deleted. Dated report in `output/live/`.
- `tests/test_live_suite.py` (in check.sh) covers the known answers, number reading, the delete
  guard and a dry run that calls no tool.

### Arc searches the project's files and reads long files by lines
- New job tool `search_files {pattern?, glob?}` for every job model, local and cloud, and for every
  subagent kind (explore included): file paths by glob, or matching lines as `path:line: text`, at
  most 50 lines with the total. Read-only, inside the project (docs/design/tool-parity.md G1).
- `read_file` takes `from_line` and `lines`: the middle of a file over 32 KiB, lost before, can be
  read; a cut whole-file read says how (G2). Capacità lists «Cercare nei file».
- New job tool `view_image {path, question?}`: an image under build/ (a `check_web` screenshot, a
  chart the program wrote, an attached photo) is described by the Mac's vision model (qwen3-vl),
  the same answer for every job model, text-only and cloud; the image stays on the Mac (G3).
  Capacità lists «Guardare un'immagine».
- A line-range read never returns more than the read limit, even for one very long line.
- Background commands: `run_command` with `background: "true"` starts a shell line in the same
  sandbox and approval as any command and returns an id; `command_status {id, stop?}` gives what it
  printed since the last call and, once ended, its exit code. Files can be read, searched and
  written meanwhile; another run waits for it (the sandbox runs one at a time). It stops after 10
  minutes, at finish and at the job's end. Shell jobs only; subagents cannot start one (G4).
  Sandbox: `Workspace::command_runner` (a twin on the shared run state) and live output (`exec::Live`).
- A job can ask the person: `ask_person {question, options}` (2 or 3 options) shows a card in the
  app like a command approval, in the job's chat, with «Decidi tu» first; the job waits within the
  approval wait (Impostazioni › Sicurezza) and an unanswered card counts as «Decidi tu». At most 3
  questions a job; offered only in the app's jobs (never the bench). Host route `/earendel/questions`;
  Capacità row «Chiedere a te»; English strings in en.lproj (G5).
- New job tool `notebook_edit {path, cell, mode, source?, cell_type?}`: replace, insert or delete one
  cell of a project notebook by number; valid nbformat through the guarded writer, stale outputs
  dropped, the cells listed back (G6).

### ChatGPT plan chats use Arc's tools
- `chatgpt_tools` is on by default: proven live on 2026-11-02 with GPT-6.1 Sol (two web-search calls,
  answer with its source, no error). Set it false in `cloud.json` to send no tools.

### A request to only run or check the project changes no file
- «Esegui i test e dimmi se passano», «controlla se il progetto compila», «lancia i test e riassumi i
  risultati» (also from a routine) run the tests or the build and report: no file tool, no brief or
  acceptance contract, no change checks or review at the end. A failure is reported with a proposed
  fix that is not applied. Requests to fix, change or create still edit.

### The chat never offers an Ollama download
- Searching the chat's model selector no longer shows «Scarica "…"» labelled «Ollama» (live
  final27o): the page gets no Ollama version, which is what draws that row, and a model pull never
  leaves the page. Earendel does not download through Ollama.

### A cloud call without reported usage is never free
- When a provider answers but reports no token counts (live final27o: every Grok call was recorded
  at 0 tokens and $0, outside the daily budget), Earendel counts one token per 3 bytes each way at
  the provider's highest known price, adds it to the day's budget and marks the egress record
  `usage_estimated`. Reported usage (xAI's per-chunk object, OpenAI's final chunk, Anthropic's
  events) is still counted exactly.

### A question about an attached document skips the router's thinking pass
- A short question about attached documents (text, PDF, Word, Markdown, tables), or a «Riassumi…»,
  that asks for nothing to be built, run, changed or saved is now settled as chat by the rules,
  follow-ups included (live final27o: 12.58 s and 11.28 s of classifier thinking before such
  answers). Code files, notebooks, images and requests like «crea un programma che legge questo
  file» or «correggi questo codice» still go to the classifier.

### Minor wording fixes from the final27 live test
- Italian chat: the attachment chip («Rimuovi il file»), the sources button («Mostra o nascondi 1
  fonte»), the search modal's hints and «Scegli una sessione da vedere in anteprima» (it came out as
  «Seleziona a conversation…» through a looser pattern; the most specific pattern now wins) and the
  page landmarks («Vai al contenuto principale», «Conversazione») read in Italian.
- English app: the status bar («Arc ready · Light + Heavy», «Arc is working», loading and download
  texts, «Data leaving the Mac for the cloud») and the sidebar rows' states («Work delivered», «The
  work failed or was interrupted») follow the language; they were always Italian.
- Answers from a table's figures quote each figure as it is (live: «ha superato gli 872,03 €» for a
  total of exactly 872,03).
- A ChatGPT plan model gets its record in the chat's selector as soon as the status bar sees it
  (live: the chat header showed «cloud/chatgpt/gpt-6.1-terra»). Its models arrive after the
  sign-in, so the sync after a key or setting change never saw them.
- With a cloud model chosen, Arc's first instruction names it: «Sei Arc, che in questa chat usa
  Grok 4.7 di xAI.» instead of «Sei Arc su questo Mac.» (live: «Ciao. Sono Arc, non Grok.»).
- Chiavi API: under «Usa i modelli cloud» the row says whether the cloud is on also after a
  provider's switch, a key or the budget («xAI spento. Modelli cloud: accesi.»); «Chiave rimossa dal
  Portachiavi.» and «Budget salvato.» now have their English.

### A long text attachment reaches the model whole
- Once indexed, an attached document up to 160 KB (about 50 thousand tokens) now goes to the model
  whole whatever the question; before, a pointed question on anything above 24 KB got three
  retrieved pieces. Larger documents are searched, and the answer now always starts by saying it
  read only parts. A turn with an attached file tells the model never to ask for it again (live
  final27m: «Allega il file… oppure copia e incolla il contenuto»).

### Projects on cloud models, with consent per folder
- Progetti › «Consenti il cloud…» shows the project's folder and asks before letting a cloud model
  work on it; «Ritira il consenso cloud» takes it back. The consent lives in the project's
  `.earendel/cloud.json` and holds only for that folder.
- A project request in a chat set to a cloud model runs on that model when the project has consent
  and the day's budget holds the job's estimate (turns × 20,000 in and 800 out at its prices);
  otherwise on Arc's model, and the delivery says why and which folder would have left the Mac.
  Before, such a request was refused («modello locale non disponibile») or silently ran locally.
- The engine holds a job's estimate (`POST /earendel/cloud/job`, admin): other models cannot spend
  it, the job's own calls draw from it, and it is released when the job ends. Each call still writes
  its own egress record.

### ChatGPT plan: Arc's tools behind a switch (off)
- With `"chatgpt_tools": true` in `cloud.json`, a chat on a ChatGPT plan model sends Open WebUI's tools
  as OpenAI's preview limits ask and Codex CLI does: one `additional_tools` item with a `functions`
  namespace. A finished `function_call` comes back as a tool call; earlier calls and results go as
  `function_call` / `function_call_output` items instead of text. Off by default until a live call
  proves the format (docs/design/cloud-tools.md §6).

### Cloud models get Arc's tools in the chat
- A cloud model's record in the chat (written after «Collega» or a key change) now carries Arc's own
  tool fields: web search on from the first message, `write_file` and the sessions search, and only
  web, files and time among Open WebUI's built-in tools. Before, every built-in category (memory,
  notes, channels…) went to the provider and web search started off (live final27l, Grok).
- Tests with Open WebUI's real request shape: `search_web` reaches Anthropic, OpenAI and xAI in each
  one's format, the call comes back with its id, and the result pairs with it on the next turn.

### Chiavi API: «Crea una chiave…» for each provider
- Anthropic, OpenAI and xAI each have a «Nuova chiave» row whose «Crea una chiave…» opens that
  provider's own API-key page in the browser (URLs in one table, verified on the providers' docs on
  2026-11-02). Fornitori › Account: the ChatGPT plan's note now sits under the group that holds the
  ChatGPT row (Collegati once connected), not always under Altri fornitori.

### A total over an attached table starts at once
- The rule that sends such a question straight to the chat now also holds when the file comes, as
  it does in the app, inside the message itself (live final27k: the message's own file counted as
  an image, and the classifier still took 10.2 s).
- With the reasoning level on «auto», an answer from the table figures no longer thinks first
  (about 2 s on Heavy); a level the person chose still applies.

### Faster totals over an attached table
- A short question asking for a total, sum, count or average, with only CSV/TSV files attached and
  nothing to make or save, goes to the chat by rule: no classifier and no thinking confirmation
  (live final27j: 10.5 s before the answer started).
- The model answers from the figures the chat filter computed, without calling `search_document`
  (it called it three times, and the results made a second prompt of about 2,750 tokens), and the
  table reaches it as its own CSV text instead of Open WebUI's longer "column: value" lines.

### Totals of an attached table come from Earendel, not from the model
- When a CSV or TSV is attached, the chat filter computes its exact figures itself and gives them to
  the model: the total of each numeric column over all rows, by year of a date column, by each
  column with few values, and by year and such a column. No tool call is needed (live final27g:
  Light added 18 of 24 amounts in prose and gave three wrong yearly totals). Labels from the table
  reach the system message only when they are short plain words.
- `response_verified` in the diagnostics is now true only when something checked the result (a
  verified file, command result or project); a text answer, arithmetic included, never is.

### Sums over an attached table are computed, not guessed
- The chat's `search_document` now gives, for a CSV or TSV, the exact sum of every numeric column
  over all the rows it found, not only those shown («totals», decimal commas and thousands dots
  read as written). A column's name («importo») takes every row, filtered by `also` (a year).
  Live final27f: «Quanto ho speso in totale per ogni anno?» searched «importo» with each year, found
  no row, and the answer gave three totals about 400 € too low as «calcolato dai dati del file».
- When nothing is found, the tool says that no total was computed and lists the columns.

### Cloud models stay in the chat's selector after a restart
- The start-up pinning (earendel-setup `pin-chat-models`) read a cloud model's `format` and `family`
  at the top of the engine's `/api/tags` entry, where the engine puts them under `details`: it saw no
  cloud model and turned every listed `cloud/*` record off, so the selector showed only Arc Light,
  Medium and Heavy until a cloud setting was saved again (final27f). It now reads `details`.
- «Usa i modelli cloud» says whether it is on («Accesi: …» / «Spenti: …») instead of «Spenti finché
  non li accendi.» in both states; a failed save keeps its error visible.

### Cloud chats start without the local classifier
- A turn sent to a cloud model is the chat at once when nothing in it points to other work (no
  attachment or image, no project of this chat, no request to change files, keyword rules say chat):
  the local classifier is no longer asked (live final27d, Claude Haiku: it added 1.1-3.5 s, once
  16.8 s, before answers the cloud gave in 1-5.5 s). With a sign of other work it is asked once,
  without the thinking confirmation. The free rules still apply first; project mode is unchanged.
- A follow-up that opens like a project continuation («Ok, …», «Continua») but stays ordinary chat
  no longer ends the request's diagnostics early: `terminal partial` came before `forward` and the
  turn's real end was never written.

### Developer job: tool results capped, newer steps give way before the context is too large
- Every tool message in the developer job and its sub-agents is cut to 128 KiB (head and tail, with
  the omitted bytes and a request to read in smaller parts), a safety net under the per-tool caps.
- When the newest steps alone no longer fit the view, they are shortened and then omitted too, oldest
  first, the newest kept whole, before the job ends with `project_context_too_large`.
- docs/design/job-context.md: what the loop does with long contexts, measured on past jobs, and
  which ds4-agent mechanisms were not adopted and why.

### Memory plan: the models Arc needs stay loaded
- Choosing Arc Medium while Heavy is loaded alone now gives Medium even when the strict memory reading
  is low: an explicit choice also counts macOS's own estimate while swap is not growing. The note shown
  when Medium still cannot load gives the numbers that decided it.
- Choosing Arc Medium gets Arc Medium: a chat that names it unloads the idle Heavy (logged «unloaded
  explicitly»), loads Medium and answers; Heavy comes back when Medium leaves. Only when Medium cannot
  fit even then does a resident answer, with a note that says so.
- Verifica Earendel no longer refuses to start because swap is almost full. It starts when the
  larger of the engine's reading and macOS's own estimate covers the 2.1 GB it needs, and it waits
  only while swap is growing (more than 0.5 GB in the last minute, now in `/earendel/machine` as
  `swap_growth_gb`). The window shows the run's state in words («finita», «in corso», «interrotta»).
- The engine keeps a memory plan (docs/design/memory-plan.md): the models' budget is the Mac less a
  reserve for macOS, Docker and the apps (`memory_reserve_gb` in model-engine.json; default 40 %, at
  least 16 GB: 41.2 GB on 64 GiB). Light and Heavy at the slots that fit (two on 64 GiB), and the
  documents model when it fits too, are resident: they never unload to make room for another model,
  and they come back by the budget whatever macOS reads at that moment (final27d: Heavy and Light
  unloaded each other).
- A chat for Arc Medium or Immagini that does not fit beside them is answered by Arc Heavy (or Arc
  Light) with a note in Italian saying why; the documents model waits with the reason. Choosing a
  model with a preload is explicit: it may unload Heavy, logged, never Light.
- Heavy loads only when it fits beside Light in the memory macOS has free at that moment (final27f:
  Heavy loaded with 25.9 GB available, Light then with 7.6, swap +6 GB at start). Until then Light
  answers for it with a note («Arc Heavy aspetta che il Mac liberi memoria…»), and Heavy loads by
  itself once there is room. What counts as free includes file pages macOS can drop without swap
  (final27g: Heavy waited for good with «free 64 %»), less the loaded models' weights; swap growing
  in the last minute keeps it waiting. The note and engine.log give the same numbers.
- When Light and Heavy do not both fit (final27h: the person's apps take about 18 GB), Heavy stays
  and Light yields its room once, logged; the router's classifier runs on Heavy meanwhile, and Light
  comes back by itself when there is room beside Heavy. Startup accepts that as ready («Arc Heavy
  pronto.», with the reason) instead of stopping at step 3 (final27i).
- The router no longer evicts by count (`--models-max 0`). Light's weights are locked in memory
  (`load-mode = mmap+mlock`, `mlock_light: false` turns it off); a load that fails with the lock is
  tried once more without it.

### The engine's slot cache learns from ds4
- One `cache miss` line in engine.log after an answer that read its prompt again: tokens reused and
  read, what the slot held, the messages shared and why (cold, other chat, tools changed, message N
  changed, same messages with fewer tokens). Counts and roles only; `EARENDEL_SLOTS_DEBUG=1` makes
  llama-server log the tokens around the divergence.
- A long prompt cut before its answer (time limit, caller gone) keeps what it read in the slot and
  is saved when another chat takes it, at unload or after the idle time.
- Anchors: the system and tools of short prompts (the router's, short chats') are saved once per
  model and restored into an empty slot; with no file of its own, a chat takes the saved file
  sharing its longest start.
- A saved slot is restored only into a load with the slot count it was saved with (llama-server
  refuses another: `n_stream mismatch`); a file it refuses is removed instead of tried on every
  request. Anchors keep at most half of the slot budget and count half their age against chats, so
  a recent long chat is no longer pushed out by many old anchors.

### Earendel in English
- Impostazioni › Generale › «Lingua / Language»: Italiano, English or «Come il Mac» (the first of
  the Mac's languages that is Italian or English, else Italian; the default). An install that had
  chosen a chat language keeps it. The chat reloads in the new language at once; windows and menus
  change when Earendel restarts («Riavvia ora»). Italian texts are unchanged.
- The native app in English: every window, menu, setting, tooltip, accessibility label, alert,
  notification and the help window (≈1,430 texts in packaging/en.lproj/Localizable.strings, keyed
  by the Italian; `L("…")` in packaging/L10n.swift). The chat page's own words in English too
  (loader.js, en.lproj/Loader.strings); Open WebUI shows its own English.
- The host's status lines in the chat follow the language (host/crates/host/src/language.rs); in
  English Arc answers in English when a message does not show its language (one line in the chat
  filter). The rest of the host's texts are still Italian: docs/i18n.md lists them.
- «Riavvia ora» quits the old copy too (live final27g: it hung in terminate with two copies running):
  the quit began inside a main-queue block, so the quit reply, also sent through the main queue,
  could never run; both now go through the run loop (Relaunch.onMain).
- «Riavvia ora» opens Earendel again: the new copy is asked of LaunchServices before the quit and
  waits for the old one to be gone (live final27f: it quit and never reopened, because its waiter
  was a child process, which launchd ends with the app; packaging/Relaunch.swift).
- tests/test_i18n.py fails when a text of the app or the chat page has no English, when an entry is
  unused or takes other values, or when an Italian text is left outside `L(…)`.

### Words read as ASCII letters only
- The developer job's finish check `ascii_words` now also refuses `[a-zA-Z0-9]+` (digits or «_»
  beside the ASCII letters), `\w` under `re.ASCII` and `in string.ascii_letters` (live final27d:
  «perché perché» counted as «perch 2», «È è» lost). A class with digits that checks a whole name
  (`fullmatch`, `/^[a-z0-9-]+$/`) is still left alone.

### Sotto-agenti, not aiutanti
- Every text a person reads now calls Arc's subagents «sotto-agenti» (founder, 2026-11-02: «dove si
  parla di sotto-agente scrivi sotto-agente»; «agente» stays for Arc and agents in general):
  Impostazioni › Modelli › Sotto-agenti, the delivery's «Sotto-agenti:» line, the Agenti panel's queue
  note, the job card, Aiuto, the Ferma tooltip and the chat's tool label «Un sotto-agente». The
  delegate tool and the builder note say «subagent» to the model.

### Chiavi API: a saved key turns its provider on
- While «Usa i modelli cloud» is off, each provider's «Attivo» row says to turn it on first, at the
  top of the page (that switch stays the one gate); with it on, a provider without a key says to
  save the key first. «Salva chiave» and
  «Rimuovi» are whole at the window's least width (the field moved under the row's words).
- Claude Opus 4.5/4.6/4.7 priced from Anthropic's page ($5 / $25), and dated ids such as
  `claude-haiku-4-5-20251001` match the table: no more «prezzo prudente» at Fable's price. Each
  part of a model's detail line ends with its full stop (live final27d).

### Chat replies closed without text
- A reply Open WebUI closes with no visible text and no tool still running now ends at once with
  «Arc ha terminato senza scrivere una risposta…» (and how many tools ran), instead of waiting until
  the turn limit and saying only «scaduta» (live final27c: 100 s of empty wait on a small CSV).
  A turn that expires after tools ran says how many ran and that no answer was written.

### Terminal shortcut
- Vista › Mostra o nascondi il terminale is ⌃⌘T by default (was ⌃`): on an Italian keyboard ` needs
  ⌥, so ⌃` could not be pressed (live on final27c). A key chosen in Impostazioni › Scorciatoie stays.

### Web answers in the chat
- Each search and each page read shows a status line at once («Cerco in rete…», «Leggo 2 pagine…»;
  fixed words, no query or address), closed when the answer starts.
- One answer reads at most two pages of 4000 characters (was: any number of 8000); after two pages
  fetch_url is no longer offered. Derived from the final26 timeline:
  docs/measurements/2026-11-final26-web-timing.md.
- A request to look something up on the web («guarda in rete», «cerca online», «search the web»)
  always thinks, and its automatic level is at least «basso»: Heavy searched nothing and named a
  source it never opened when such a request had thinking off (live final27).
- The host sends the classifier's prompt to Arc Light once at its start, so the first question of
  a session no longer waits about 3 s for Light to read it (live final27: first word at 10.3 s).
- After a developer job, the host gives Arc Light the classifier's prompt again once the engine
  has loaded Light back, so the next question does not wait for Light to read it.
- A developer job no longer takes away Arc Heavy's «kept in memory»: its 30-minute keep ended it,
  so after the job the first question unloaded Heavy to load Light and then loaded Heavy again for
  the answer (live final27d: first word at 14.1 s instead of 7). When the last job ends, the host
  now loads Light beside the kept Heavy at once and gives it the classifier's prompt.
### One memory: Earendel's Memoria
- Open WebUI's own memory is really off now (setup no longer turns it back on; Arc's models have no
  add_memory). The chat proposes an entry on the Memoria page with the new `ricorda` tool, and «D'ora
  in poi tieni a mente che …» and similar lead-ins are recognised as requests to remember.
- What Open WebUI had kept becomes proposals on the Memoria page once; its rows are left in place.

### Impostazioni for final26
- The window takes the work window's size less 50 pt a side (at least 1100 × 760), with a ✕ at the
  top right and a centred column up to 860 pt wide. Fornitori › Arc and Account follow a catalog's
  list grammar: groups with a symbol, rows without cards, coloured badges (Ci sta sul tuo Mac,
  Troppo grande, Contesto, Vede le immagini, Consigliato), «Motore locale» with the bundled
  llama.cpp's version (the engine's `/earendel/machine` says it), «Questo Mac» on one line, one
  action per model (Scarica · size, Annulla · %, Usa per… with the level to choose). Account:
  Esegui i modelli in locale, Collegati, «Collega un altro fornitore», «Hai una chiave API?».
  Chiavi API's key field is the app's own secure field.
- Rimuovi on Fornitori › Arc: a trash beside every downloaded model (never on Arc's own levels).
  It asks with the name and the GB freed. A level using the model goes back to Arc's own first, at
  once or after the work in progress. The engine (`POST /earendel/models/remove`) deletes only what
  it downloaded under `<models>/offers/`. A file added from the Mac only leaves the list; its file
  stays. «Questo Mac» shows the disk's free space.
- Fornitori, as four pages: Account (sign-in with a subscription; Anthropic and xAI only by API key),
  Chiavi API (Collega), Endpoint personalizzati (an OpenAI-compatible server, free on this Mac) and
  Arc: «Questo Mac», a catalog of equivalents verified on Hugging Face (size, SHA-256, licence) with
  badges from this Mac's memory, Scarica with resume and SHA-256 check, «Usa per Light/Medium/Heavy»
  (the engine measures the file and changes the level at once when no job or turn runs on it, otherwise as soon as it ends; saved for the next start too), Trova altri modelli and your own GGUF.
### Continua con ChatGPT
- Impostazioni › Fornitori › Account (`ProviderAccountsView`, mounted by ai/final26-settings): «ChatGPT (Plus/Pro)» with Continua con
  ChatGPT / Scollega and its state; Anthropic explains that Claude needs an API key; xAI is marked not
  available. The chat's model menu lists the plan's models under «Nel cloud · ChatGPT».
- OpenAI's documented flow for open-source local apps: PKCE in the system browser, callback on
  127.0.0.1, dynamic client registration, ID token checked, tokens only in the Keychain through the
  engine, refresh before expiry, revocation on Scollega, models from `/v1/models`, answers from the
  Responses API. Same switch, egress record and local fallback as the API keys; the plan's limit
  replaces the dollar budget. Requirements and how they are met: docs/chatgpt-sign-in.md.
### Impostazioni for final26
- Modelli di Arc: each local model as the engine has it (name, quantization, size, context, slots,
  file); the separate Arc Heavy window is gone, Heavy downloads like the others.
- Aiutanti: helpers in parallel (never above the memory), steps, minutes and thinking per helper.
- Nel cloud: key, Collega, the provider's models with prices from a table verified on the official
  pages (2026-11-01), a switch per model, budget 1 / 5 / 20 $ or another; no typed names or prices.
- The chat's model selector: «Sul Mac» (Arc's models) and «Nel cloud» (provider, «esce dal Mac»).
- One confirmation card for commands and connector writes, in the chat that asked, with a notification.
- Prova notifica reads macOS's permission and says what blocks the notification.
### Impostazioni v2
- A fixed-size window with one page per subsection, Impostazioni's own controls (switch, pills, menu,
  field, pill buttons) instead of macOS's, and rows whose control sits in a fixed column so the words
  wrap in one place. Quick Entry is two rows. The search field has the focus when the window opens.
- Tema: Sistema, Chiaro or Scuro above a gallery of 11 themes with a preview: Earendel, Notte, Carta,
  Ardesia, and free palettes with a licence file (Catppuccin, Solarized, Everforest, Nord, Rosé Pine,
  Tokyo Night, One), each light and dark, AA everywhere; the chat's whole grey scale and the native
  pages follow the theme.
- Connettori, Memoria and App collegate use the same own controls (tool lists as small labelled
  switches, the token field, link buttons); the terminal's variables are a styled text area; the
  sessions sidebar follows the theme.
- One «Ingrandisci» in the View menu; ⌘W closes the window in front, not a chat tab under
  Impostazioni; Esporta and Importa are no longer side by side at 4 pt.

### final26: layout Sviluppo, terminal, composer menus
- Layout Sviluppo puts the terminals at the window's bottom, across its whole width, under sessions,
  chat and files: the height drags and is remembered, ⌃` opens and closes it (Vista › Mostra il
  terminale, in Scorciatoie too), its tabs are the shells and Comandi di Arc. The other layouts keep
  the terminals under the files in the panel.
- The project panel opens narrower (280 pt, at least 240); saved widths stay as they were.
- The terminal's tabs, "+" and Stop never draw over one another; each tab is as wide as its title.
- The terminal shows the symbols of zsh themes: JetBrains Mono Nerd Font comes with the app (OFL 1.1),
  any Nerd Font installed on the Mac can be chosen in Impostazioni › Spazio di lavoro › Terminale ›
  Carattere del terminale (with a preview of the prompt), and a glyph a font lacks comes from the Nerd
  Font.
- In the Prodotto view tools are named in words ("Ha usato: Ricerca sul web").
- The Ragionamento menu is an opaque layer above everything, opens above the composer, closes with Esc
  or a click outside, and names its levels in words (Rapido, Equilibrato, Accurato, Profondo) with
  the tokens as the detail.
- The composer's "+" menu keeps only what works in the app, named for what it does: Allega un file dal
  Mac, Allega una pagina web (indirizzo), Allega un'altra chat.
- Ingrandisci, Rimpicciolisci and Dimensione reale act by their own step, whatever key they have.
- Rinomina and Elimina of a session: in the sidebar's menu, a tab's menu and Vista; Elimina always asks.
- The keys drawn in the sidebar follow the shortcuts chosen in Scorciatoie.
- Ferma in Agenti and in Attività di Arc asks first.
- The «Progetto» pill holds for the open session only; a new chat starts with it off.
- Verifica Earendel stops refreshing when its window closes.
- The terminal's shells are hung up when the app quits.
- New menus Finestra (Riduci a icona, Zoom, Porta tutto in primo piano, the open windows) and Aiuto
  (Aiuto di Earendel ⌘?, a native window; Rivedi la presentazione; Scorciatoie da tastiera).
### Continua con ChatGPT
- Impostazioni › Account (today inside Modelli › Nel cloud): «ChatGPT (Plus/Pro)» with Continua con
  ChatGPT / Scollega and its state; Anthropic explains that Claude needs an API key; xAI is marked not
  available. The chat's model menu lists the plan's models under «Nel cloud · ChatGPT».
- OpenAI's documented flow for open-source local apps: PKCE in the system browser, callback on
  127.0.0.1, dynamic client registration, ID token checked, tokens only in the Keychain through the
  engine, refresh before expiry, revocation on Scollega, models from `/v1/models`, answers from the
  Responses API. Same switch, egress record and local fallback as the API keys; the plan's limit
  replaces the dollar budget. Requirements and how they are met: docs/chatgpt-sign-in.md.

### La presentazione
- A first meeting with Arc after the installation, as a conversation over the chat: name and how Arc
  calls you, accent (Aspetto's dots, applied at once), theme, Arc's language, what you do and want from
  Earendel, your projects folder and, with the voice package, reading aloud and dictation. After the
  theme, the window layout (Semplice, Sviluppo, Concentrato, each drawn as a small window, applied to
  the window's own columns and panel; the same choice is in Impostazioni › Aspetto › Finestra) and «Collega le tue app»: only after a yes, the names of the
  installed apps and of git, gh and docker suggest which of Earendel's connectors to link; a tile opens
  the existing Connettori flow. Continua on every step, Salta always visible, then an editable summary.
- The questions are written by the app; the model only greets in one short line, and a fixed line
  stands in when no model is loaded. Salta saves nothing.
- The answers go to the settings and to the personal memory as confirmed entries; Impostazioni ›
  Generale › Rifai la presentazione edits the same entries. The projects folder is where Progetti
  locali opens its import picker. Docs: docs/onboarding.md.- Fixes from the final25 live test: the chat under the presentation is hidden and every click, scroll
  or key meant for it is dropped (a click had reached a chat suggestion that wrote a file); colour,
  theme and layout show while they are chosen (the window applied only the saved look), and Salta puts
  them back; the apps step keeps Sì and No, the answer marked, after Indietro and Modifica.

### Impostazioni complete
- New sections: Notifiche (five kinds, each with its switch, and Prova notifica), Scorciatoie (every
  menu key remappable, with search, conflicts and Ripristina tutte), Chat (Arc's tone, time zone),
  Sessioni (auto-archive of idle chats, archived list with Ripristina, folder for new projects),
  Spazio di lavoro (work folder, git repositories to import, terminal variables), Sicurezza (approval
  wait for connector writes, Oscura i segreti before cloud models), Voce (dictation on/off, key,
  language, maximum length, read aloud, Kokoro voice); Modelli › Riserva e aiutanti; Avanzate ›
  Limiti di Arc (steps, retries, file read, command output).
- The host reads `arc-settings.json` per job and request; without it nothing changes.
- Approvazione dei comandi: Mai (default, as before), Solo rischiosi (advised) or Sempre. A
  deterministic classifier reads each command (safe, risky: deletes, moves, overwrites; blocked: not
  available in the sandbox); a job or a chat command waits for the card Consenti / Nega / Consenti
  sempre on the work window; no answer in the chosen wait is Nega. «Consenti sempre» never leaves
  the Mac (no export, no import).
### Connectors to apps on this Mac: Unity
- «App sul Mac» offers Unity (MCP for Unity 10.3.0, CoplayDev, MIT) when a Unity editor is installed.
  The person picks a project (the ones Unity Hub knows, or a folder); the plan for that project says
  what is downloaded (the package and the server's 71 Python packages, each with its SHA-256), where
  it is written, and the one line added to the project's Packages/manifest.json, copied aside first.
  «Aggiungi a un altro progetto…» repeats it for another project; «Disinstalla» takes the line out of
  each project and deletes the connector's folder.
- The server runs with Earendel's Python under `sandbox-exec`, its own packages only, its home in its
  work folder, network only to Unity's bridge ports on 127.0.0.1 (6400–6499); its telemetry is off.
- Arc finds objects and reads the console at once (reads Earendel checked in the pinned source; clearing the console is asked); scene, asset and script changes and any C# or
  menu item wait for the person's yes; the cloud asset generators are never offered.

### Connectors to apps on this Mac: Blender
- The Connettori page has a section «App sul Mac». Blender appears there when it is installed; Unity
  and Unreal Engine are named, with their connectors still to come. `GET /earendel/connectors/apps`
  says which of the three are installed, for the first meeting with Arc.
- «Installa il connettore» first shows what it will do: download Blender Lab's official MCP server and
  add-on v1.0.3 and docutils 0.23, each checked against its SHA-256; write the server under
  Application Support/Earendel/connectors/blender; run Blender in the background to install and enable
  the add-on. The host installs only with the token of the plan the person confirmed. «Disinstalla»
  removes the add-on from Blender and the folder.
- The server runs with Earendel's Python under `sandbox-exec`: it reads only its files and Python's,
  writes only its work folder and connects only to Blender on 127.0.0.1:9876.
- Arc reads the scene at once; every change, and every piece of Python to run in Blender, is shown in
  the confirmation card and runs only after the person's yes. There is no "writes without asking" for
  an app, and a project job may only read.

### Each changed file as a card in the chat
- Under Arc's answer (and while it works) every file it changed has a card: the file's name, +N −M in
  green and red, a button to open and close it, removed lines on red, added on green, context around
  them, old and new line numbers; a long diff shows its first lines and "Mostra tutto". The card
  "N file cambiati · Rivedi o annulla" stays as it was, under the cards.
- The host writes one ```diff block per file (still a highlighted diff anywhere Open WebUI shows it);
  the app's page script draws the card, from text only, never markup.

### Impostazioni › Aspetto
- A new section with a live preview (sidebar, Arc's message, code block, filled button): theme
  (Sistema, Chiaro, Scuro), accent (Earendel, Indaco, Salvia, Prugna, Grafite, all AA in both themes),
  interface font (SF Pro, SF Pro Rounded, New York, Avenir Next, Charter), interface scale (90–175 %,
  ⌘+ ⌘− ⌘0 in View) and chat text size (85–150 %),
  chat line spacing, code font and size, density, message width, reasoning open by default, reduced
  motion (also following the Mac's setting). Every choice applies at once to the native views and to
  the open chat, through a style element the app injects (no change to Open WebUI's bundle, no
  reload); the reasoning choice is Open WebUI's own "expand details", saved through its route.
- The theme is a gallery of three cards with a preview. Tool calls read as Prodotto (what Arc used)
  or Tecnica (with input and output); the cards of changed files are open, closed or hidden. loader.js
  reads both from the page, live.
- View › Aspetto now applies the theme without reloading the chat.
- Esporta, Importa and Ripristina carry the new keys; every row is in the settings search.

### Search in past sessions
- Arc can look up what was said or done in another session: the `cerca_sessioni` tool searches the
  person's past chats and job journals word by word (SQLite FTS5 with BM25, no model). It gives at most
  three sessions with short passages, routine sessions last, and reads one session whole only when asked
  for by its id. The chat it is asked from is left out.
- The connectors and the session search now reach the chat also on an existing install: at every start
  the host merges Earendel's tool servers into the list Open WebUI saved (which wins over the environment),
  keeping any server the person added.
- The sidebar's search finds sessions by what was said in them, not only by title or project; the passage
  that matched shows on hover.
- The index is its own file (`session-index.sqlite3`, 0600) and follows its sources incrementally: a chat
  is read again only when Open WebUI changed it, a journal only when it grew. Open WebUI's database is
  opened read-only. Measured on 3001 chats (60 000 messages) and 300 jobs, release build: search 38 ms
  median, 68 ms slowest; a refresh with nothing new 6 ms; first build 2.6 s.

### Quick Entry
- A small panel over any app, opened by a global shortcut (⌃⌥Spazio by default): a field, the session
  to write to (a new one or one of the eight most recent) and Invio. The text goes through the chat
  window the way a person sends it: the session opens like "+" or a sidebar row, the text goes in the
  chat's own box and the page's send button sends it. A draft already in that box is never touched;
  a failure keeps the text and reopens the panel, also when the answer comes after Esc closed it.
- Impostazioni › Generale › Quick Entry: on/off, a new combination (click, then press it) and
  Ripristina. A combination is refused, with the reason, when it lacks ⌘, ⌃ or ⌥, when macOS uses it
  (read from the system's shortcuts), when an Earendel menu command uses it, or when another app has
  registered it; the previous one stays active.
- The panel has a hidden microphone and a `dictate` hook for the dictation of `ai/voice`.
### Fixed
- The status bar shows the chat's project (the one the host reads for its turns), and a click on it
  opens Annulla questo lavoro.
- The Ragionamento menu stays inside the window: above its button when there is room, otherwise
  below, moved in from the edge, scrolling in a short window.
- Reopening the sidebar shares the window's width with the panel instead of asking for more.
- A session's title is always one line in the sidebar and the tabs, cut with "…", whatever it holds
  (line breaks included).
- The work window always fits the screen: a frame saved too wide comes back inside it, and the window
  can be made as narrow as its minimum (760 pt); the columns and the pages give way, and the project
  panel steps aside when even the narrowest columns do not fit.
- Dragging a column edge no longer grows the window past the screen: the project panel, the
  terminal tabs, Comandi di Arc, Attività di Arc, Capacità and Memoria give way in a narrow column.

### Impostazioni, ridisegnate con un sistema grafico scritto
- One look for every section (rules in `docs/ui-settings.md`, parts in `SettingsKit.swift`): rows with
  title and description on the left and one control on the right, switches for on/off, groups with a
  header in a card, empty and error states with an icon, dangerous actions in red that ask first.
- The sidebar shows the open section's subsections; a breadcrumb says where you are
  (Impostazioni › Modelli › Nel cloud); ⌘F or ⌘K searches every setting and opens it, flashing the row.
- Esporta, Importa and Ripristina i predefiniti at the bottom of the sidebar: a JSON of the app's own
  choices, never keys or passwords; import and reset ask first.
- Modelli cloud is rebuilt from the same rows; removing a key asks first.
### The work shows in the chat: plan, diffs, clocks and the files changed
- Arc's plan heads the message while it works (done, in progress, to do; one step in progress at a
  time) and stays folded above the answer. It never leaves Arc's context: an update_plan call is not
  shortened, and once its exchange is dropped the drop note carries the latest plan.
- Each change's step shows its diff and its lines added and removed ("modifica main.py (+12 −3)"),
  from the journal's copies of the file before and after the call (each new version is now copied to
  the blob store too).
- Each step row has its start and end; over the steps one line says what they did by kind ("Legge 3
  file, esegue 5 comandi (1 fallito)"), in the past with the time taken once the work is done.
- Under the answer a card counts the files the job changed with +/− and links to «Rivedi o
  annulla», which opens the existing Annulla questo lavoro flow on the chat's project.
### Connector tools behind a search, one tick per tool
- The chat no longer receives every tool of the connected services. It gets their names and two
  tools: `cerca_strumenti` answers with the schemas of the tools that fit, and `usa_strumento` runs
  one of them. Confirmation cards, sandbox and egress journal are unchanged. With GitHub connected
  (46 tools), every turn's prompt costs 447 tokens instead of 14 727 (Qwen tokenizer,
  docs/measurements/deferred-connector-tools.md).
- The Connettori page has a tick for each tool of a connected service. Reads start on and writes
  start off. A tool that is off is never offered to the chat or to a job, and is never run.
- A call that leaves out a required parameter gets the tool's schema back without reaching the
  service.

### One Impostazioni window
- Impostazioni (⌘, or the sidebar) is one window with seven sections: Generale (chat language,
  notifications, keep the Mac awake, avatars), Modelli (Light, Medium and Heavy with their state, Heavy's
  download, and the cloud models), Progetti, Connessioni (Connettori and App collegate), Memoria e copia,
  Diagnostica (Verifica Earendel, runtime diagnostics) and Avanzate.
- The Earendel menu keeps its entries; each opens its section. The separate Modelli cloud and App
  collegate windows are gone: their pages are sections now.
- "Usa il motore di sviluppo precedente" is "Sviluppo con un piano per giro" in Avanzate: the Rust host
  still runs that engine when developer-settings.json says "plan". Saving it keeps the file's other keys.
### The work window: session tabs, resizable columns, files and terminal at hand
- Open sessions are tabs above the chat, in the title bar: a click shows one, `+` or ⌘N opens a new
  session, ⌘W closes the shown tab, ⌃⇥ moves between them. The sidebar keeps the full list.
- The sidebar, the chat and the new project panel resize by dragging their edges; the widths are
  remembered, and a narrow window shrinks the panel first, then the sidebar.
- The project panel (button at the title bar's right end, ⌥⌘B, now in both views) shows the
  session's project folder as a read-only tree (Quick Look, open, reveal in the Finder) and, below,
  «Comandi di Arc» for this session, with Ferma, and real shells in the project folder (opened with
  +) with Stop.
- The sidebar's «Terminale» is now «Attività di Arc»: what Arc did in every session, grouped by
  project, each job with its state, date, duration, helpers and steps in plain words ("Ha eseguito i
  test: 22 passati"); the raw command opens on request, the work in progress is on top with Ferma,
  and a job opens its chat.
- The sessions list has a filter menu: group by date or by project, order by activity or title,
  filter by state, show archived sessions, fold all, mark all as read. A right click on a session
  pins, unpins, archives or restores it.
### Voice
- Dictation in the chat and in Quick Entry, Italian and English: the spoken text goes into the field
  and is never sent by itself. Voice conversation: Arc answers aloud, and speaking over it stops it.
- All on this Mac: whisper.cpp large-v3-turbo transcribes (Neural Engine encoder, about 0.6 s per
  sentence), Kokoro speaks (first sentence in about 0.9 s). Both start when first used and stop
  after five minutes without use; they never take the GPU from the chat models.
- macOS asks once for the microphone; only the chat and Quick Entry use it.

### Light and Heavy stay loaded together without swapping
- One memory budget for every model loaded at the same time: 60 % of the Mac's memory, at least 16 GB
  left for macOS, Docker and the apps. Heavy gets the slots that fit after Light (two on 64 GB, each
  with 256K of context) instead of three that swapped the Mac.
- A model that does not fit unloads the idlest idle one first; Light and Heavy are loaded again once
  nothing runs and they fit, instead of waiting for the next question after Medium.
- Heavy's slots follow the memory macOS has available when it loads (Docker, Chrome and other apps
  included): two when they fit, otherwise one, always with 256K of context. With one, helpers wait in
  turn and the Agenti panel says "aiutanti in coda: memoria del Mac occupata". `/api/ps` shows the
  memory each model really takes.
- Cloud models: xAI (Grok) beside Anthropic and OpenAI, with the same gate (key in the macOS
  Keychain, daily budget, outgoing log, local fallback). Grok 4.7 and Grok 4.3 come priced; prompts
  of 200k tokens or more count at xAI's double rate.
- The engine watches macOS's memory pressure: held at "warn" or worse for 30 s, an idle Heavy with
  two slots is unloaded and comes back with one for the session; every Heavy load logs what it read.
- The cap of four tool rounds per turn counts only the chat's web searches, never a developer job's
  tools.
- A routine's text names its project as context: a question in a routine is answered in the chat
  and never becomes a job on the project.
- A job on an existing project runs the tests the project already had before and at finish (within
  three times their measured time): failing, Arc is told why and the job is not verified.
- Builders write unittest tests in their check's folder; a check that finds no tests, or tries
  pytest, says so; the check's output tail stays in the journal.
- The Routine page shows a saved routine at once, its list is never an earlier cached answer (after
  Salva or Metti in pausa), and the preview follows the time typed.
- A job that changed nothing (an answer about the project) is not held to a program's checks.
- The documents model runs on the CPU, outside the GPU budget: it never makes Heavy unload again,
  and one decision about memory is taken at a time (a document's pieces unloaded Heavy nineteen
  times). A big kept model never unloads for a smaller one.
- Open WebUI's own memories are off; Earendel's Memoria keeps what the person says, and a proposed
  memory gets "Ricordo in attesa di conferma nella pagina Memoria." under the answer.
- Step lines in the chat show apostrophes, not "&#x27;".
- Ragionamento in the composer, beside the model: on or off, and Minimo, Basso, Medio or Alto (up to
  128, 384, 768 or 1536 thinking tokens), saved per chat; a new chat starts from the last choice. Alto
  is today's ceiling and the default.
- The OBIETTIVO/REQUISITI card no longer lists the same requirement twice when two checks share it.
- Memory: the fixed budget (60 % of RAM, at least 16 GB free) is always a ceiling beside macOS's
  reading, and the documents model unloads two minutes after its last use.
- A memory only proposed with "ricorda che" is said to wait for confirmation on the Memoria page.
- A request that rules out writing code stays in the chat; a question about the latest release of
  something never runs a local program; a failed command is always followed by an answer.
- Web answers: after one or two searches the chat reads the best page and answers, saying what is
  uncertain; after four rounds of tool calls in a turn the model answers without tools.
- The host starts the helpers itself: after the brief, each piece (one module with its tests, with a
  check the host can run) gets its builder in the first turn, within the engine's slots, and Arc
  integrates from the second turn. The journal records the plan as soon as the brief is ready.
- The engine saves a chat's slot only when needed (another chat takes it, an unload, ten idle
  minutes) instead of after every answer (2.9 GB of Heavy each time); the folder holds 6 GiB at most.
- Helpers get real pieces: the brief asks for one module with its own tests per piece, and a brief
  split as all the code against all the tests is sent back once to be split by module.
- The checker finds the expected text in the file a test command writes (`-o`, `--output`, or other
  text files it leaves in its folder), not only on the screen.
- Heavy's slots and making room read macOS's own estimate of available memory (file cache
  included), and count Light before Heavy even before Light is loaded: final13's 302 s start.
- Cloud prices have tiers by prompt length: from a threshold, both prices times a factor. Claude
  Haiku 5.5 costs five times over 100,000 prompt tokens and Grok twice from 200,000; a model added by
  hand may carry its own tier (optional threshold and factor in the window).
- Modelli cloud window: every provider has "Aggiungi modello" and a link to its official price page,
  where names and prices are copied from.
- Documents attached to a chat are always searched again (embedded and the relevant pieces
  retrieved): setup no longer turns on Open WebUI's bypass and switches it off where it was on.
- Loading a model, the documents one included, unloads another only when the memory macOS has
  available now cannot hold it, not by a fixed reserve.
- The documents model is served at 4096 tokens instead of 40960 (3.8 GB instead of 18.4): the
  chat's chunks are at most 1000 characters.

- Avatars: one for the person (initials or an image) and one for Arc (the Earendel circle, the
  default, or particles), in the logo palette, chosen in Impostazioni (⌘,). Arc's shows beside its
  answers and on Agenti, the person's on the sidebar's Impostazioni row and as their Open WebUI
  profile image.
- Memoria: a sidebar page with what Arc knows about the person (`/earendel/memory`, ai/personal-memory):
  the entries, editable and removable, the proposals to confirm, a field to add one, the characters
  used of 1,500, and the switch for models outside this Mac.
- @ references in the composer: "@" and a few letters list the chat's project files (from the host,
  `/earendel/chat-files`, the same project the turn reads them from); picking one writes "@path"
  into the message as text, without attaching the file.
- Terminale: a sidebar page with the commands Arc runs, read live from the jobs' journals, with
  their exit and output, and the work in the background from `/earendel/agents`, each with Ferma.
- Cloud models, off by default (docs/design/cloud-models.md §7). In Impostazioni → Modelli cloud the person:
  - turns them on;
  - saves an Anthropic or OpenAI key, which goes to the macOS Keychain and nowhere else;
  - sets a daily budget in dollars.
  
  Each chat then chooses "Sul Mac" or a cloud model from the status bar's chip, which shows today's spending and "Dati in uscita dal Mac" while a request is out. Every cloud answer starts by saying it left the Mac. When the cloud is off, has no key, is over budget or fails before answering, Arc answers on the Mac and says why. Projects stay on the Mac.
  
  Each call writes one line to `cloud-egress.jsonl` (bytes, tokens, cost, request id; never content or key). Written and tested against fake providers, not yet compiled or run.
- Connectors: Earendel is an MCP client of GitHub, Linear, Jira e Confluence, Sentry and Notion
  (docs/design/connectors.md), with a Connettori page in the sidebar.
  - The Rust host talks to each vendor's official MCP server directly: GitHub's local server over stdio
    (personal access token, filtered environment), the others over Streamable HTTP with OAuth 2.1
    (protected-resource and server metadata, dynamic registration, PKCE S256, `resource`, refresh at the
    issuer only).
  - Off by default. Credentials only in the Keychain (`it.formray.earendel.connector`); settings hold
    no secret; one `egress` line per call (service, tool, bytes, duration), never content or token.
  - Read-only tools run at once. Any other tool is a write: a job never runs one, and the chat's first
    write to a service waits for the person's Consenti on the page.
  - The chat reaches them through one MCP server on the task module (`/earendel/mcp/connectors`,
    registered in Open WebUI with a local key; it lists nothing until a service is connected), a job
    through `connector_read`, offered only when a service is connected (the bench's tools are unchanged).
  - GitHub's server is installed from the page: github-mcp-server v2.0.3 (MIT) from its official
    release, archive SHA-256 pinned in `connectors/install.rs`, only the program and its licence kept,
    with a receipt.
  - A local server runs under `sandbox-exec` (deny by default; its own folder only) and reaches the
    network only through a host proxy that tunnels `CONNECT` to its service's hosts (api.github.com,
    uploads.github.com) and refuses private addresses.
  - A write needs the person's yes for that exact call (service, tool, arguments, shown on the card),
    once; "Modifiche permesse senza chiedere" stays a separate switch. OAuth endpoints must be https.
  - Every call is a line of the status stack ("Linear · get_issue · riuscito"): the chat's, through
    the chat id Open WebUI sends, and the job's. After a job reads from a service it has no web tools.
- Web previews show the page's console: the project preview and a new live preview of a web page Arc
  delivered (Artefatti → Anteprima dal vivo). The host serves a snapshot of the page's project on a
  private 127.0.0.1 port (`check_web`'s server); the page runs with its scripts, every load outside that
  origin is blocked, nothing is stored, and log, warnings, errors, uncaught exceptions and rejected
  promises appear under it. The snapshot server answers only its own Host and under a secret path.
- Earendel can be reached from other programs on this Mac (docs/external-clients.md). Not compiled
  or run yet.
  - `earendel-host mcp` became a full MCP server: chat with Arc (model choice), questions about a
    document, projects (start, continue, correct, status), artifacts, routines, the agents' status
    and stop. It speaks stdio or streamable HTTP on 127.0.0.1 (`--http`), and MCP revisions
    2025-11-25, 2025-06-18 and 2025-03-26.
  - `earendel-host acp` is an Agent Client Protocol agent (protocol version 1) for Zed and
    JetBrains. Each prompt runs the developer job on a staging copy of the editor's folder. Only a
    result Earendel accepted is proposed, file by file, as a diff with the editor's permission
    request, and it is written through the editor.
  - Every external client gets its own token. The app asks the person the first time (Consenti /
    Non consentire). The host keeps only the token's hash; a gateway lets the token reach only the
    chat, documents, sessions, artifacts, routines, agents and stop.
- Arc learns from a source: in the chat, `/learn` followed by a folder or a file on the Mac (a manual,
  a datasheet, notes) reads its text and PDF, Word, PowerPoint, Excel and notebook files. Once
  Earendel is free, Arc drafts a skill from them. The draft is checked like the ones learned from
  jobs: no paths, none of the request's words, no bench text. Arc uses it only after you have
  read it (`/guide NOME`) and approved it (`/approva NOME`), and after the existing bench
  promotion. Arc then reads it as untrusted reference material, not as instructions. `/guide` lists the learned skills, `/guide NOME` shows one in full, and `/dimentica NOME` deletes
  one. Only the signed-in person can run these commands, from the chat itself. A draft from a
  document that carries shell commands is refused. Capacità
  shows the new row "Imparare da un manuale", which follows the skill-learning switch.
  - `mcp pair --name NAME` and `mcp --name NAME` share one saved token per name. A client paired by
    hand is found by the stdio server, with no second request. `pair` prints the stdio and HTTP
    configurations ready to paste.
  - Earendel › App collegate… lists the approved clients (connected on, last used) with Revoca,
    and the requests still waiting with their code, Consenti and Non consentire.
- Earendel is Rust: the app no longer ships the frozen Python host (42 of its 54 .py files are gone)
  and `EARENDEL_HOST=python` selects nothing.
  - The setup runs through `earendel-setup setup-runner`. The resident model is
    `earendel-host resident hold`. Model preparation and chat pins use `earendel-setup` under
    either engine.
  - The diagnostics and verification exports are `earendel-host diagnostics export` and
    `earendel-host verification export`.
  - The host's revision is its own bytes plus the chat's plug-in sources (`earendel-host revision`).
  - The Docker backend, Python-only and off by default, is no longer available (subagents run in
    Rust: `developer_subagent.rs`).
  - What Python is left, and why: docs/rust-migration/python-inventory.md.
  - The last host-side Python is gone too. mac-setup.sh starts the host and the embedded engine with
    `earendel-setup mac-setup spawn-detached`, which replaces its two `python3` heredocs. The Docker
    stack's backup.sh, restore.sh and check-backup.sh call `earendel-setup` (`backup-state`,
    `backup-extract`, `check-backup`, `backup-stage`) instead of Python. The only Python the app
    runs now is the chat's.
- search_document no longer hides the end of a long result: it always returns the first and the last
  line found, says in words which lines it showed out of how many and how to ask for the rest, takes
  `offset` and `last`, and lists every line found compactly when that fits. Asked for the highest
  section, the chat had answered 59 instead of 60 because only the first 60 of 61 lines were shown (final7).
- On an Italian request the status stack's Requisiti no longer lists the brief's English requirements
  ("The script must accept…") before the Italian acceptance contract arrives; the goal falls back to the
  brief's English goal only when the person can read it (final7, screenshot 21).
- The time shown for a new session's first message sits where the host's status line appears, under
  Arc's name, in the same type, and gives way to it in place; it was left of Arc's logo (final7).
- A request that asks for helpers no longer becomes a requirement of the program (brief rule); `delegate`
  says it is the helpers a person asks for; the delivery says from the job's record which helpers worked,
  or "Aiutanti: nessuno" when the request asked for them and none ran.

### Spreadsheets with ";" and decimal commas are summed right in chat

- A CSV that separates fields with ";" and writes amounts as "79,50" was read as comma-separated, so
  every amount was split in two and a sum came out wrong (456,10 € instead of 458,75 €). The chat now
  detects the separator (";", ",", tab, "|"), keeps decimal commas and thousands dots as written, and
  `search_document` answers from the file's own rows with their cells by column. Files attached
  before this fix are read correctly too.

### Engine and chat logs keep earlier runs

- `llama-server.log` keeps up to five earlier runs (`.1` to `.5`, about 50 MB in all, the previous run
  always): a start moves the current log aside, a crash restart within one run does not. The chat's
  `open-webui.log` follows the same rule when it passes 10 MB, instead of keeping a single `.1`. These
  logs are never written through a link.

### Answers can no longer run away

- Every answer from the built-in engine is bounded. When the caller sets no length (the chat does
  not), an answer stops at 16,384 tokens, of which at most 12,288 are thinking, or after 15 minutes,
  and ends with "Risposta interrotta: troppo lunga.". Arc's jobs keep the bounds they set themselves
  (at most 32,768).
- When the chat's Stop is pressed, or any caller goes away, the engine stops generating at once and
  frees the model, streamed or not (before, a whole-answer request kept generating: 78,000 tokens over
  38 minutes on 2026-10-30). The same holds for the OpenAI-style path.
- When a model's own server stops (its port closed while the engine still listed it as loaded), the
  next request reloads it and is answered, instead of every request failing until Earendel restarts.
  At most three reloads per model in ten minutes; then the error says to restart Earendel.

- Subagents on by default for the Rust host's developer jobs: Arc is offered `delegate`; Capacità →
  "Sotto-agenti" turns it off (`"delegate": false` in developer-settings.json). Web search stays on.
  The bench and the Python host keep it off.

### The chat knows today's date and keeps a long document cached after a tool call

- Open WebUI sends the call after a tool result without the model's system prompt, so a turn with a tool
  read a long document again. Arc's instructions now travel in each request, first in its system message,
  with today's date; on Light the call after a tool now recomputes 34 tokens instead of 13,342.
- The chat model is told the date (and can ask Open WebUI's time tool for the time); the app's project
  jobs get the local date, time and time zone.
- When every attachment is a small text file, the router is told that the chat reads it whole; it now
  answers in chat instead of writing a command the host would not run.

### Agenti panel: Arc's subagents, live, each with Ferma

- `GET /earendel/agents` and `POST /earendel/agents/{id}/stop` on the Rust host: the running job
  and its subagents (role, goal, model, state, time, last journal step, outcome); finished ones of
  the session stay listed. Stopping a subagent ends only it: Arc reads "fermato dalla persona" and
  goes on.
- Native "Agenti" panel (`packaging/AgentsPanel.swift`) from the sidebar and from the status
  stack; logo colours, AA contrast, empty state "Nessun agente al lavoro".

### Capacità page in the native app

- A new sidebar row, "Capacità", opens a page that lists Arc's tools in six groups (files, code,
  web, vision and media, memory and skills, agents). Each row says where the tool works, whether
  it needs the internet and its state on this Mac, with the reason when it is unavailable (for
  example a missing toolchain, or dictation still being verified). The installed models are listed
  with their context window.
- The host serves it from `GET /earendel/capabilities`, built next to the real tool registry. The
  only switch is skill learning, which already had a setting. Web search stays on and has no switch.

### Routines: requests that repeat on a project

- A new "Routine" page, under "Nuova sessione" in the sidebar: save a request on a project and
  choose when Arc repeats it (every day, Monday to Friday, one day a week, or every few hours, at a
  24-hour time). The list shows the next run, the last outcome and the history; each routine can be
  run now, paused, edited or deleted.
- Each run is a new session sent the way you send a request, so it gets the same checks, the same
  "verificato" or "con riserve" label and the usual notification when it ends. Runs wait for any job
  in progress and go one at a time. A run missed while the Mac slept or Earendel was closed runs once
  at the next start, marked "in ritardo".
- Routines are kept in the project (`.earendel/routines.json`) and work offline. Rust host only.

### Fixes

- Progetti → Ricetta… reached a 404: the recipe routes were missing from the host's route list. A test
  now checks that every route the host answers is listed.

### Live test fixes: progress, one journal per job, Stop always available

- A project chat's line ("Progetto: … · Tempo trascorso …") now refreshes every second from the
  moment the job exists. Before, it stayed at "preparo gli strumenti · 0:00" while the job prepared
  (2.5 minutes in the 2026-10-30 live test), because the live view started refreshing only with the
  model's first round. Whatever ends the job, the live view stops before the final message.
- One request writes one journal. The host builds a project job twice (once to validate the request,
  once to run it), and both used to open a journal: two `job_start` 30 ms apart with the same
  `request_sha256`. Only one job ran. The journal now opens when the job runs.
- The window keeps its own "Arresta il lavoro di Arc" button visible for as long as the open chat has
  a project job running (the chat's Stop goes away once the host takes the job over). It stops through
  the chat's stop route, with the window and the login the host checks. New
  `GET /earendel/running` (login and window required): the chats where this window and account have a
  job running.

### Chat chrome (live test on final5)

- The first message of a new session shows "Tempo trascorso" from the send (final6 retest: nothing for ~9 s).
  The host routes a message before Open WebUI creates the chat, so it had no chat to post its line to;
  `loader.js` now draws the same routing line in the answer's box until the host's line takes over.
- The chat header is solid in the page colour; messages no longer scroll under the title, and a hairline appears
  once they do. The strip under the title bar takes the page colour (#ffffff / #171717, `chat.css` and
  `EarendelPalette.page`), so no grey-blue band shows at the top of the window.
- "Tempo trascorso" counts from the moment the message reaches Arc, not from the end of routing (Rust host:
  `Host::sent_set` / `sent_take`).
- The + menu and the chat page read in Italian: `loader.js` translates the 150 strings Open WebUI 0.11.4's it-IT
  file leaves empty in the chat component ("Attach Notes" is now "Allega note"); the header's "Nuova chat" reads "Nuova sessione", as in the sidebar.

### Sidebar

- Nuova sessione, Agenti, Artefatti, Capacità and Routine form one column of 36 pt rows, 2 pt apart and 8 pt above the search.
  Nuova sessione is the primary action (accent icon, medium title, ⌘N keycaps); the places below it have a muted
  icon and a regular title, with the same 20 pt icon box and title line.
- The app's colours now come from the final logo (`assets/brand/final/brand.json`): Night #081321, Ice #C7E6F3,
  Paper #F2F5F7. The accent (icons, section labels, focus ring) is #1f5f7a in light, Ice's hue at 30 % lightness,
  and Ice in dark; the selected conversation has an Ice wash; filled buttons are Night in light and Ice in dark.
  Copper and petrol are gone from the native views, `loader.js` and `chat.css`.
- The conversations column collapses the macOS way: the sidebar.left button beside the traffic lights, ⌃⌘S and
  Vista > Nascondi/Mostra barra laterale. It slides out in 0.22 s (no animation with reduced motion), the chat
  takes the full width, and the choice is remembered across launches.
- "Nuova sessione" (was "Nuova conversazione", in the sidebar and the Vista menu) is a 36 pt row with an accent icon, the ⌘N shortcut as two keycaps, hover and pressed fills.
  Search is a quiet 32 pt field with room between the magnifier and the text, an AA placeholder, a clear button,
  Escape to clear and a petrol focus ring. Section labels start with a small static ring of particles and are followed by a faint rule, conversation rows are
  taller, the selected one has a soft petrol wash. The sidebar is 260 pt wide (was 240) so the row fits
  (`packaging/SidebarControls.swift`, checked by `tests/test_sidebar.py`).

### Progressive start (EAR-132)

- The work window opens as soon as Arc Light is ready; the other models download in the background (embedded engine).
  The status bar shows a chip with the model downloading, its percentage, speed and time left (or paused, queued,
  retrying with the engine's reason), opens the list of every model, and offers Pausa/Riprendi through the host's
  `POST /earendel/downloads/pause|resume` (hidden when the host answers 404, as with Ollama). A notification says when a
  model becomes usable. Data: `GET /earendel/status` → `downloads`; logic in `packaging/Downloads.swift`.

### First-start screen (design EAR-131-UX01)

- Every window and panel (work window, Arc Heavy, Progetti, Verifica) is made by `WindowChrome`, with the transparent title
  bar; a test fails on a window made any other way.
- The bottom bar follows the snapshot: the Sfondo picker is a translucent pill with an icon and a colour dot per sky and a
  sliding selection (immediate with reduced motion), a radio group for VoiceOver and the arrow keys; pause is an icon
  with a tooltip; Movimento ridotto is a toggle with an icon; the diagnostics line is a caption with a lock.
- Earendel's palette replaces the system blue: copper (#9a5530 light, #dba480 dark) and petrol (#1d6670, #7fc4cd), AA on
  every background, in the native views, the chat page (chat.css) and loader.js. Every font is one point larger.
- Fixed: the logo and the tagline could be drawn over the first steps. The steps column had an ambiguous height and
  the stacks only set minimum spacing, and a window shorter than the column broke required constraints. The column now
  has exact spacing (14 / 60 / 29 / 52 pt, top padding clamp(58, 9.5 % of the height, 120)), its width never resizes
  the window, and a short window scrolls the column below the title bar instead of squeezing it.
- The window has no visible title bar. The sky runs to the top edge behind the traffic lights, which stay visible and
  usable, and the top area drags the window. Text and controls start below the bar. The work window does the same: the
  sidebar and the right column run to the top, and the chat page and the file preview start below the bar.
- The setup window follows the design approved on 2026-10-16. It keeps the Earendel identity and shows five steps: Questo Mac,
  Motore AI, Modelli, La tua chat and Ricerca web. The sky behind it is Nebulosa by default, with Polvere stellare as the
  other choice. The sky is the prototype's shader ported to Metal and compiled at runtime. Switching skies crossfades
  in 0.9 s and the choice is remembered. Pause and reduced motion (the system setting or the box on the screen) give a
  static sky and an immediate switch. Without Metal the sky is a static gradient. Contract: docs/design/setup-screen.md.
- A model download shows its name, MB done of the total, the percentage from the engine's measured bytes, and the
  speed and time remaining measured from successive byte counts.
- Errors show what happened with a Riprova button and, when saved, the diagnostic report. The background controls
  never change progress or errors.
- Setup checks web search with an empty query to the host, so nothing is sent to the network. Switched off or
  unavailable is a warning; the chat still opens.

### The chat runs without Docker

- Open WebUI 0.11.4 and its Python dependencies (241, pinned by hash) are inside the app;
  `earendel-host` starts it on 127.0.0.1:47322, restarts it when it stops, writes
  `open-webui.log`, and stops it with itself. Chats, documents and settings live in SQLite and
  Chroma under `~/Library/Application Support/Earendel/open-webui/`. Nothing is downloaded at the
  first launch for the chat.
- The chat runs from the app without asking Docker: setup no longer runs `docker ps` or
  `docker inspect` to choose. `EARENDEL_CHAT=docker` or the Python host keeps the old stack. Fresh
  chats: Docker's data is not migrated.
- Setup never downloads or installs Docker Desktop or the Ollama app. When Docker is chosen but
  missing, or Ollama is chosen in `model-engine.json` but missing, setup stops and says so. An app
  whose chat bundle is missing stops instead of falling back to Docker.
- If another program holds the chat port 47322 (the old `earendel-open-webui` container restarts on
  its own), the host does not start the chat onto it and never proxies to it. The window and setup
  show who holds the port.
- Backup from the menu without Docker or gpg (`earendel-setup backup native|verify|extract`):
  - copies the chat's SQLite and Chroma files (consistent snapshots), uploads, projects and settings;
  - encrypts with AES-256-GCM, chunked so a damaged or cut archive is refused;
  - keeps the 14 newest archives.
- Arc Heavy's panel under the embedded engine asks nothing of the Ollama registry and offers
  "Prepara" instead of an Ollama download.
- `earendel-setup pin-chat-models` writes the native chat's SQLite file and never runs `docker exec`.
- Open WebUI's community sharing is off.
- The pinned Whisper speech model (`Systran/faster-whisper-base`, MIT, ebe41f70) is bundled beside
  the chat. The microphone stays hidden while the bundle's PyAV 19 breaks faster-whisper 1.2.1.
- Web search: Open WebUI's external engine when the built-in search provides its address and key,
  SearXNG when `EARENDEL_SEARXNG_QUERY_URL` is set, otherwise off.
- Measured: 8 s to a warm chat, 16 s the first time, about 750 MB in one process; the bundle adds
  2.3 GB to the app.

### A follow-up question keeps the attached document and the earlier reasoning

- The engine asks Qwen's template to keep earlier turns' reasoning (`preserve_thinking`): before,
  every answer before the last question lost its thinking.
- Open WebUI puts an attachment's text in the system message (`RAG_SYSTEM_CONTEXT`), not in the
  latest question: the document no longer moves at each turn, so each prompt starts with the
  previous one and llama-server reuses its cache instead of rereading the whole document.
- Titles, tags and follow-up suggestions run on Arc Light (`TASK_MODEL`), so they no longer take
  Heavy's only slot after every answer.
- A follow-up question on an attached document thinks for at most 128 tokens, then answers: the
  first word in about 8 s instead of 27-78 s (measured with Heavy on a 74K-token document; same
  answers). The first question on a document keeps its full thinking.
- Counting in an attached document uses the text, not the model's eye: the chat's tools gain
  `search_document` (exact occurrences, case ignored by default, an optional second text on the
  same line, the lines found), and Arc's system prompt sends counts, lists and sums there.
- The engine saves a chat's slot after each answer (`--slot-save-path`, one file per chat start,
  16 GiB at most) and restores it before that chat's next question when the model served another
  chat in between or the engine restarted.

### Fixes from the 0.3.1-rc1 trial in the app

- A command on an attached CSV or text file is written knowing the file's first lines, so it uses
  the real separator and column names instead of guessing them.
- A delivered script is checked under its real name: the acceptance checker no longer reports
  "con riserve" because the contract guessed a different file name.
- A command's printed brackets and dollar signs show as text, not as a formula.
- A question about a long attachment gets the time to read it before the first word (a 212 KB
  register was cut off after 130 s).
- Writing a project's id (as "Copia nome per la chat" gives it) continues that project.
- A command Arc may not run no longer ends in "Non ho eseguito": in a project chat a change goes to
  the project, a question is answered in the chat.
- Project chats are named after their first request instead of "Progetto locale".
- The delivery message gives the command to run a Python or Node program and says what Arc
  changed; the file-reading helper is delivered only when the program uses it, and numbers with a
  decimal comma are read with it.
- The Scarica button next to an attachment keeps its own size.
- Every model (Light, Medium, Heavy) works with a 256K context, in the chat and in projects.
- "What does it print with these numbers?" runs the delivered program on the numbers you wrote.
- A small CSV or text file is read exactly as it is: decimal commas are no longer lost.
- A chat answer stops after a few tool calls instead of looping.
- A target no program can guarantee (for example a win rate against a person) is said plainly in
  the brief and with the result, together with what will be measured instead.
- Checks run a program with a missing file (it must say so clearly, not crash) and run a program
  that renames or rewrites files twice (the second run must change nothing).

### Arc Heavy reads up to 256K tokens

- Heavy (`qwen3.6:35b-coding`) now works with a 262,144-token context in projects and in the chat,
  instead of 64K in projects and 32K in the chat. Light and Medium are unchanged until they are measured.
- A project's working view grows with it (576 KiB instead of 144 KiB), and a turn with a view larger
  than 144 KiB gets the time to read it (measured: 107,565 tokens took 545 s).

### Web search without Docker, for the chat and for Arc's projects

- The host searches the web itself: DuckDuckGo by default (no key), your SearXNG when you configure
  one, Brave or Tavily only if you add your own key in `web-search.json`. When one provider fails or
  is rate-limited the next one answers, and the result says which one did.
- Arc's projects can now search and read web pages (documentation, versions, error messages,
  datasheets); the pages read are listed as "Fonti web" in the delivery.
- Pages come back as readable text with their source address, after redirects, bounded; PDFs and
  images are described, never dumped. Local and private addresses are never read.
- Searches and pages are kept in a local cache: repeating one is instant, and without a network the
  cached answer is given with its date. Without a network and without a cache, the answer says so.
- The chat can use the same search: `POST /earendel/web/search` speaks Open WebUI's "external" engine
  contract, with a key the host makes and keeps on this Mac, so the SearXNG container is no longer
  needed. Without a network the chat gets no results instead of an error, and the host's log says why.

### Models without the Ollama app (opt-in, not the default yet)

- The app carries llama.cpp's own server (release b11960, MIT, checksum pinned, signed with the app).
  With `{"engine": "embedded"}` in `model-engine.json` Earendel starts it itself, behind the same
  local address Ollama used, so the chat, projects and photos work without the Ollama app.
- It reuses the models already downloaded by Ollama, by checksum and without touching them, and
  downloads only what is missing (the photo model), checking every file.
- Ollama remains the default until measurements and real use show the new engine is as good.
### Arc tells you when a job ends, and the Mac stays awake meanwhile

- When a project job ends, macOS shows its outcome: "Progetto verificato", "Consegnato con riserve" or
  "Lavoro non riuscito" (a job you stopped yourself is not announced). The words follow the delivery's
  own headline. Clicking the notification opens that chat. Earendel asks for permission when the first
  job starts.
- While Arc works the app keeps the Mac from idle sleep (the display may still turn off). The hold
  ends with the work, after about 15 s without an answer from the host, or when the app quits or
  crashes (macOS drops it with the process).
- Both are on by default and can be turned off in the Earendel menu.
- Host: the task module keeps the last 20 finished project jobs and lists them on
  `GET /earendel/jobs` (local login required; only jobs whose chat Open WebUI shows the caller). The Python rollback host has no such list: with it the
  Mac still stays awake, but no notification is shown.
### Arc keeps a journal of each job, and its last job can be undone

- Every project job of the Rust host writes a journal in the project's host folder: what Arc is about
  to do before each change or command (saved to disk first), then what happened, file fingerprints,
  each command with its exit code and output, and each check.
- The files of the project before each job are kept, so the host can show what the last job changed,
  file by file with its differences, and bring the project back to before it. It refuses, touching
  nothing, when one of those files was changed afterwards outside Arc. Endpoints only: the window
  that shows them comes next. `earendel-host journal inspect <file>` reads a journal.
### A workspace around the chat: conversations, status bar, work in progress

- A sidebar lists your conversations with a dot computed by Earendel: working, waiting for your
  answer, not successful, something new to read, delivered. Pinned ones first (⇧-click to pin),
  then by day; "Cerca…" filters titles and project names. Open WebUI's own sidebar is hidden
  (Vista > Usa la barra laterale di Open WebUI brings it back).
- A status bar says "Arc pronto · Heavy" when a model is in memory, "Arc · modello non caricato" or
  "Motore non raggiungibile" otherwise, and shows loading or download text only while it happens.
  It replaces the Heavy mark beside the model selector (S4 defect 3).
- While Arc works, a stack right above the composer shows the goal, the checks it will use to judge
  the result with their outcome, and the current step; a ridge folds it, per chat. It disappears
  when the work ends. Long reasoning and step blocks now scroll inside themselves (S4 defect 4).
- Vista > Semplice / Avanzata changes what you see, not what Arc can do. Avanzata adds the project
  under each conversation, the check counts and a timer, and a right column (File, Revisione,
  Terminale) closed until you open it; its contents arrive with the action journal. Vista > Aspetto:
  Sistema, Chiaro, Scuro.
### Arc sees compiler errors as soon as it writes a file

- After each file Arc writes or edits in a project, the Rust host checks it with the compiler
  already on the Mac (Rust, Python, C/C++, Swift) and returns the errors with the write, so a
  type error costs no extra build. Offline, sandboxed, at most 15 seconds; a slower check is
  skipped and named. `EARENDEL_WRITE_DIAGNOSTICS=off` turns it off.
### Imported projects get a recipe

- When you import a folder in Progetti, Earendel reads its own files (Cargo.toml, pyproject.toml or
  requirements.txt, package.json, Makefile, CMakeLists.txt, Package.swift, go.mod, `scripts/check.sh`,
  README, AGENTS.md, CLAUDE.md) and writes how to build, test and run it into the copy:
  `.earendel/recipe.json` and a readable `.earendel/RECIPE.md`. No model is involved.
- When a needed tool is not installed, the recipe says so by name; it never swaps in a command that
  merely runs. Declared Rust and Python dependencies that are not in this Mac's cargo cache or
  installed Python are named too, since offline build and test cannot succeed without them.
- Arc's mandatory checks on an imported project are the recipe's build and test commands, run offline
  in the sandbox on a fresh copy of the sources; Arc can also run them while it works.
- Progetti → Ricetta… shows the recipe and lets you change the commands.
- Rust host only: with `EARENDEL_HOST=python` imported projects keep the previous checks.
### Earendel opens the web pages Arc builds

- A web page Arc writes (index.html with its CSS and JavaScript) is opened by Earendel in the Mac's
  own WebKit, off screen and offline: nothing outside the page's local address can load. Earendel clicks
  buttons by their name, types into fields, and reads what the page shows, its errors and a screenshot.
- Arc can do the same while working (`check_web`, only in web projects), and the final check before
  "Progetto verificato" uses it: a page whose button throws an error or does nothing is delivered with
  reservations. Rust host only.
### Arc's builds no longer need Homebrew or rustup (M2, groundwork)

- New `scripts/prepare_toolchains.py` installs a pinned toolchain pack (Node 24.19.0, Rust 1.97.1 with
  only rustc, cargo and the standard library, ffmpeg 9.0.2) into
  `~/Library/Application Support/Earendel/toolchains`, online or `--offline` from a kit folder. Every
  archive is checked against its pinned SHA-256 before extraction; nothing downloaded is executed.
- The Rust host takes `node`, `rustc`, `cargo`, `ffmpeg` and `ffprobe` from that pack before `PATH`,
  and the sandbox may read the pack's folders. Without a pack nothing changes.
- Inventory of every external resource Earendel needs, and the offline installer design:
  `docs/offline/dependencies.md`, `docs/offline/installer.md`.
### Subagents on the Rust host

- `delegate` (Arc hands one focused question to a helper with a fresh, short context) now runs on
  the Rust host too. It stays off by default, as in Python; `bench/run.py --delegate` turns it on
  for measurements on either host.
- Security (Rust host): a second Open WebUI account can no longer read or stop another account's
  work. `GET /earendel/verification` shows a run's status and report only to the account that
  started it (others see `{"state": "busy"}`). `POST /earendel/verification/activity` and `/stop`
  are refused for other accounts while a run is in progress. `POST /earendel/stop` now needs the
  local login and stops a window only for the account whose turns and previews run in it. The app
  sends the login with its quit request. The Python rollback host keeps the old behaviour.

### Fixes found while merging 0.3.1

- The native chat keeps every model at 262144 tokens. Each start used to write 32768 back into the
  chat's models (the SQLite path wrote the profile's old default), undoing what pin-chat-models had set.
- 256K is the minimum for every service, fallbacks included: structured calls, the review, vision,
  the resident model, the setup profile (`EARENDEL_NUM_CTX=262144`), in both hosts.
- The plan and review prompt budget follows the 262144 context (257,024 bytes instead of 27,648): a
  project more than three times the old budget reaches the reviewer whole.
- The engine, the host, its chat and the resident-model monitor stop with the app (about 10 s after
  Quit). Heavy is the chat default whenever it is listed.

- The turn counter shows past round 12 and names its real limit ("tentativo 13 di 80"): progress
  metadata capped round and limit at 12 in both hosts.
- The Rust host delivers again after the in-chat progress change: its live view did not answer the
  delivery's `note` and `answer_blocks`, so every finished project ended with an internal error.

### "Progetto verificato" now means Arc tried it as you would

- Before writing code Arc lists 2-4 checks it will use to judge the result ("given this input, you see
  this"), shown under "Ecco cosa preparo", so a misreading can be corrected early.
- At the end an independent checker, which sees neither the code nor Arc's own tests, runs the program
  the way you would (your attached file when there is one) and also checks that the output exists,
  follows its input and survives a small change to it.
- The delivery says "Progetto verificato" only when that checker saw every check pass; otherwise it says
  "Consegnato con riserve" and why. The wording is written by Earendel, never by the model.
- Bench: each run records whether the delivery was labelled verified, and the report gives the
  false-accept rate (labelled verified, rejected by the hidden verifier). New task
  `sw-timesheet-hours-python`.

### Window apps keep their data when opened from the Finder

- An app opened from the Finder starts in `/`, so a file saved by a relative name was never kept,
  while Arc's own tests passed in the project folder. The Rust host now starts tests and window
  runs in an empty folder of their own and stops a program that leaves data there; window apps get
  `earendel_macos::data_dir` (`~/Library/Application Support/<name>`) and tests `test_dir`.
### Projects read attached documents (branch ai/031-document-reading)

- A project request can come with a PDF datasheet, a Word or PowerPoint file, an Excel workbook or
  a Jupyter notebook: Arc reads its text page by page (sheets, slides and cells with their outputs)
  and uses the values in the program, offline. Before, a PDF was only "a binary file" for Arc.
- A datasheet or manual is something to read, so Arc no longer has to run the program on it; a
  workbook is still treated as the program's data.
- Documents up to 16 MB are read (copies in the project stay limited to 1 MB). A damaged or
  hostile file is read in a separate process that is stopped after 30 seconds.

### Chat answers for calculations, attachments and commands (0.3.1, branch ai/031-chat-attachments)

- A calculation asked in words with more words around it ("…e fammi vedere i passaggi") is computed
  and verified on the Mac; a result of several operations is shown with its steps.
- Questions about what an attached PDF, text file or image says or shows are answered in the chat,
  where the attachment is read and images are seen by the vision model, instead of a command that
  failed for missing Python modules.
- A command run on your files answers with what it printed; the command itself is a detail you can
  open, and the chat is named after your request instead of "Comando".
- `./scripts/backup.sh`, `check-backup.sh` and `restore.sh` find the chat's files wherever the
  running chat keeps them, also when run from the repository; the app's own backup no longer stops
  on a missing version file.
### A correction changes the project it corrects

- A follow-up in a chat that already has a delivered project changes that project, even after a
  question or a command in between; only "annulla", "lascia perdere" or "non modificare" end it, and
  a request for a new program starts one. The correction keeps the project's language: a Rust
  converter is no longer rewritten as a new `main.py`.
- A project name copied with "Copia nome per la chat" (`progetto-…`) and pasted in a new chat
  selects that project.
- "Progetti locali" lists the projects Arc made, not only imported folders.
- A command in a chat with a delivered program gets that program's current sources in `progetto/`
  next to the original attachments in `in/`: "che numero stampa adesso?" runs the corrected script.

## 0.3.0 — 2026-10-29: the host runs in Rust

### Earendel's engine is now the Rust host

- The task module on 127.0.0.1:47321, the developer job, its tools, the acceptance step and the
  review run in `earendel-host`, built from `host/` (cargo workspace) and signed inside the app with
  its data migration runner `earendel-migrate`. Same routes, same data in Application Support.
- Measured before the switch, on the same commit: tests 1,276 of 1,415 proven on the Rust host
  (90.2 %; 87.9 % without credit for natively proven tests that fail with the Python ports, 81.3 %
  green with Rust reached in one run); bench parity on 15 Heavy tasks (Rust 10 PASS, Python 8); review
  agreement within Python's own repeat noise; 25 native-chat rows, no failure caused by Rust.
- Rollback without reinstalling: quit Earendel, then `open --env EARENDEL_HOST=python
  /Applications/Earendel.app`. The Python host is in the bundle, unchanged, on the same data; the next
  normal launch returns to Rust.
- Not in Rust yet, Python only and off by default: subagents and the Docker backend.

### Tests no longer write into your diagnostics

- Running the test suite from a checkout could add fake events to the app's local runtime diagnostics.
  `scripts/check.sh` now runs with its own temporary home folder, and the diagnostics store refuses the
  real Earendel folder whenever it runs under tests.

### Commands no longer fail at random under load

- A sandboxed command that had finished could come back as `process_unavailable` on a busy Mac
  (macOS answers the final process-group kill with EPERM when nothing is left in the group). The
  host now treats that as done, so the command keeps its output and exit code.

### Bench: what a capable model achieves inside Earendel

- `bench/tools/claude_actor.py` runs a bench task with a Claude agent in Arc's place, through the app's own job, with no tool
  but the bridge's `show`, `reply` and `write_gaps`; the hidden verifier judges the result, and an automatic audit of the
  agent's session marks any other tool use `invalid`. `bench/tools/claude_matrix.py` sets it next to Heavy and Medium.

### Earendel and the Hermes Agent ecosystem (research, development tools)

- `scripts/earendel_mcp.py`: Earendel as an MCP tool. An agent such as Hermes Agent can ask
  Earendel to build a program and get back whether Earendel's own checks accepted it. Malformed
  client lines get errors and never stop the server. Not yet in the app.
- `scripts/skill_candidates.py`: community skills (agentskills / Hermes format) enter only as
  quarantined candidates, with source, hash and licence recorded. They pass blocking checks
  (licence, length, no network or foreign tools, no bench text, also when disguised with invisible
  or look-alike characters) and reach Arc only through measured promotion.
- `scripts/skill_usage.py`: which skills Arc reads and whether those jobs were verified. Archiving
  is only ever suggested.

### Arc's workshop tells the truth and has the tools real work needs

- What Arc reads before coding (the brief) no longer contradicts the request: no `cargo` commands
  where only rustc exists, no rule cut mid-word, exact texts copied from the request, and items a
  check finds contradicting the request are removed (each one recorded).
- Arc's terminal now expands `*` patterns and has `sh`, as its description says.
- Arc's guidance and the code review agree: where the request fixes a file format, the request
  wins; tolerance the request leaves open is no longer rejected as unrequested.
- Clearer feedback: a build says when it had no warnings and counts them; a too-long final summary
  is refused with its length; watching a window app reports the window size and what the app's own
  screen capture really saw, and a swatch's border is not counted as a swatch.
- A slower model (Medium) gets more time: its brief may take 7 minutes instead of 4, and a project that
  it writes below 15 tokens a second may run 90 minutes instead of 60. Every job records where its time
  went. A failed check of the request's example now shows the exact command run and the error printed.
- Arc can learn: after a project the app itself verified by running it, a short step may draft a
  reusable skill (rules ported from Hermes Agent, MIT). The app refuses drafts that carry the person's
  data, file paths or benchmark text; a draft becomes part of what Arc reads only after the benchmark
  shows it does not make Arc worse, and skills that do not help are archived, never deleted.
- New abilities: delete a project file, run a test on the files as they were before the last change
  (to see a regression test fail on the old code), and the built program is rebuilt before it runs
  when the source changed.
### Preparing to train and to compare models (M1.21, development tools only)

- `training/build_dataset.py` collects Arc's verified bench trajectories (job delivered and hidden
  verifier passed) in Earendel's exact tool format, with a quality filter, deduplication and a
  held-out split by task; transcripts written by Claude agents are excluded. First build: 14
  trajectories (10 train, 4 held-out).
- `training/to_chat_samples.py`, `training/next_call_eval.py` and `training/with_tinker_key.sh`
  prepare per-turn samples, measure a fine-tune pilot offline, and load a Tinker key from the
  gitignored `.ops/` without printing it. `.ops/` is now ignored by git.
- `bench/tools/run_profile.py` profiles bench runs to find failure clusters;
  `bench/tools/mac128_campaign.sh` measures large models unattended on the 128 GB Mac.
- `tests/review_evaluation.py` accepts any installed reviewer model.
- `scripts/model_roles.py` says which model takes which role on a given Mac, from macOS's GPU
  memory limit, measured speed and the licence (not yet used by the app).

### Arc can use a terminal inside its projects (M1.20)

- Inside a project Arc can now run ordinary terminal command lines (`ls`, `cat`, `grep`, pipes,
  `2>&1 | tail`, here-documents) instead of being refused and losing a step each time. They run
  in the same closed box as before: no network, nothing outside the project readable, writes only
  in the project's `build/` folder, and no access to the clipboard, notifications or other apps.

### Startup and long chat answers

- Startup calls Light (and Medium) ready only after it answers a short question correctly, not just
  after it loads: a model that loads but cannot write an answer now stops startup with Ollama's
  reason ("Arc Light si è caricato ma non risponde"), instead of failing on the first chat message.
- Startup no longer stops with "Arc Light non risulta pronto" when another program using Ollama
  takes the memory right after Light has loaded. Light counts as ready once it has loaded; the
  setup text says which model Ollama holds now and that Light reloads on the first reply. A load
  error, a missing model or an unreachable Ollama still stop startup, now with Ollama's own reason.
- A chat answer that is still being written is no longer cut at a fixed 45 or 120 seconds: each
  time the visible text grows it gets more time, up to 10 minutes.
- When an answer does run out of time, the text written so far stays in the chat, followed by
  "Risposta incompleta", instead of being replaced by "Questa richiesta è scaduta". When Arc was
  still reasoning and had written nothing, the message says so and for how long.

### A correction reaches the program it is about (0.2.14)

- When you correct a program Arc just delivered ("works, but the months are in English"), the
  message now goes back to that project, even with your file still attached. In 0.2.13 it could
  be answered as plain chat and time out.
- A request for a program on a file you attach ("here is the guest list, write me a program that…")
  starts the project instead of being answered in the chat.
- A correction in your own words ("the numbers are right, but…") continues the same project, also
  after Earendel or the Mac restarts.
- Mentioning the folder you will use the program on no longer stops the request.
- When you correct a program, Arc first sees what it printed on your file before, and Earendel
  checks word by word that the correction does not lose names or values you did not ask to change.
- The final review checks the program against what you wrote, not against the system's own reading
  of it, which could add rules you never gave.
- Earendel starts its background module faster: the app ships precompiled Python (0.37 s → 0.07 s of CPU,
  first reply in 90 ms instead of 400 ms). The build now refuses an app whose precompiled Python is
  missing or out of date, and no longer ships 5.8 MiB of it for pip, which Earendel never runs.

### Arc remembers a project between messages (M1.16)

- Each project keeps a short note (`ARC.md`, at most 2 KB, in the project's private folder).
  When a program is delivered, Earendel writes what it knows: Arc's summary, the command last run
  on your file with its first output lines, and the review's verdict. Arc may add a few lines of its
  own. Every follow-up message you send is added under "corrections so far". When you write again
  about the same project, Arc reads the note first. The note is never reviewed or exported.
- Earendel remembers your language and, for Italian, decimal commas and dd/mm/yyyy dates, so the
  programs Arc writes show numbers and dates the way you read them.

### Each command Arc runs in the sandbox starts faster

- Checking for leftover processes after each sandboxed command now takes a few milliseconds
  instead of 0.4 s, which is most of what such a command cost.

### Arc builds and checks a program on the file you attach (M1.13)

- A file attached to the message that asks for a program is copied into the project. Arc sees
  its first lines, must run the program on it before finishing, and the host runs it once more
  on a fresh copy: a program that crashes on the file or prints nothing is not delivered. The
  brief describes columns by meaning instead of guessing exact header names.

### Node programs read your files with the same tested reader as Python ones

- A Node project that reads your files now starts with `leggi_dati.js`, which finds columns such as
  "Pagato da" by meaning and reads decimal commas, dates and durations exactly as `leggi_dati.py`
  does; both now also read exports whose lines end with a bare carriage return.

### Arc tries its program on the same data written the way real files differ (M1.12)

- A new tool, `try_input_variants`, reruns a program that reads files on copies of a sample that
  are written differently (separator, decimal comma, date and duration formats, BOM, Windows line
  endings, blank lines, header case, column order, an extra column) and shows each output that
  changes, such as a pace of 6:29 becoming 642:42 when a duration is written as 33:42.

### Arc starts the server it built and sends it real requests

- Tests and commands get a few private local ports, so a server can be started and checked with
  real requests before delivery; nothing outside this Mac can reach them.

### Arc runs what it built before calling it done (M1.9)

- A test run counts only when the test runner reports how many tests ran and that none failed;
  a silent or empty run no longer passes.
- Before the review, Arc runs a command-line program on the examples in your request and on
  extra cases from an independent reading of it; a wrong answer sends the work back for a fix.

### The review no longer loops on requirements it never looked at

- A review that covered too few requirements is repeated once and never rejects work just because
  a requirement was not looked at; a third attempt to finish unchanged work gets a clear stop.

### Spec first: Arc says what it understood before building (M1.8)

- Before writing any code, a project request becomes a short brief: the goal, the numbered
  requirements, how you will use it, the constraints and how to check it works. The chat shows
  it as "Ho capito così: …" and the final message keeps it. Your original request is always kept
  next to it and wins where they differ.
- Arc asks you something only when the answer changes what gets built; otherwise it states the
  default it will use. Your reply continues the same request.

### The tool loop is the default developer engine (M1.3)

- Project requests now always use the engine that works in small steps (reads, writes, runs the
  checks) with a requirement-by-requirement review, done by Arc Heavy when installed. The old
  engine stays available with the menu item **"Usa il motore di sviluppo precedente"** (the
  "Sviluppo sperimentale" item is gone) until the bench shows it is no longer needed.
  Migrations and read-only verification keep the old engine.

### Project tools in the sandbox (M1.4)

- Project work can now run installed programs (Python, Node, the Rust compiler, and ffmpeg and
  ffprobe when installed) inside the same sandbox as builds and tests: no network, writes only
  in the project's `build/` folder. Programs and their tests may call these programs, so media
  tools can be built and tested; anything still running from a project after a check is
  stopped. Installing packages is not possible yet (local mirror, M2) and says so.
- Arc Bench: first media task (`sys-video-clips-python`), checked with ffprobe and decoded frames.
- In the chat, Arc can now run one of these programs directly on your attachments: "converti questo
  video", "estrai l'audio", "quante righe ha questo CSV" take seconds instead of a project. The files
  are copied into a private folder of that chat (your originals are never touched), the program runs
  without network, and every result file comes back as a verified attachment; the reply reports the
  real outcome and what the program printed.
- Arc Bench: two chat-side tasks (a video converted with ffmpeg, a CSV counted), each checked on the
  real output files.

- Arc Bench v1: 30 tasks across software, machine learning, systems and hardware interfaces
  (levels 1–4, 15 in the quick tier), each with a hidden real-world verifier proven on a correct
  and a deliberately broken solution; shared verifier jail `bench/tools/verify_lib.py` and
  `bench/AUTHORING.md`. The Kohonen screen-colour task gets a stricter v2.

### Arc Heavy runs on the stable engine (M1.7)

- Arc Heavy now installs as GGUF weights (llama.cpp engine) under the same name. Its MLX build
  crashed during long job sequences on this Mac. At the next start Earendel replaces an
  installed MLX Heavy automatically; if that fails, Light and Medium stay usable and "Scarica
  Arc Heavy" retries. Measured: 2 hours of Heavy jobs without an engine error; about the same
  speed on short prompts, about 2.5 times slower at 20k tokens.

### The chat decides with the model, not with keywords (M1.0)

- Every chat message first goes to the model you selected (Light, Medium or Heavy) with three
  tools: **start_project** starts the project job, **create_file** creates an attachment,
  **reply** answers in the chat or asks a short question when the request is unclear. The
  keyword rules that misread "…defenders che non permettoo la modifica" as "do not modify"
  no longer decide anything; their opinion is only logged to flag mismatches.
- New **Progetto** button at the top of the message box: when on, the message always starts
  the project job.
- The progress line now sits just above the message box and shows, on every path, what is
  happening ("Arc legge la richiesta e sceglie cosa fare", file and project phases), the
  elapsed time, and which path was chosen and by whom.
- Measured on 105 + 52 requests (`bench/routing/`, `docs/research/m1-0-routing/`).
- Tests: no test reaches a live model (`EARENDEL_AGENT_OFF` in `scripts/check.sh`).

### Arc Bench runner (M1.1)

- Arc Bench runner (`bench/run.py`): sends a task's request through the developer job the app
  would run (same job class, reviewer, sandbox and time limit), then the task's hidden verifier;
  one JSONL line per run, evidence in `output/bench/<date>/`; serial, refuses uncommitted code.
  `bench/report.py` prints pass rate and frontier per domain × model × loop and false PASS.
- u05 (Python MLP) gets a real-world verifier, proven on a reference and a broken solution; its
  sandbox lets model code run only Python (no other programs, no Apple Events).
- Tests no longer read the app's real engine setting (`check.sh` was red once the tool loop was
  switched on in the app).
- Correction: the SDK's screen capture does include the app's own window (re-measured); the
  0.1.26 note's "host defect" was wrong, and U04's failure was the generated app's. The SDK is
  unchanged. Audit lines in `bench/results.jsonl` can now correct earlier audits.

## 0.1.26 — test build: experimental developer engine (opt-in)

- New menu item **"Sviluppo sperimentale: strumenti e revisione v2"**, off by default. When
  on, a project request uses the tool loop (the model reads, writes, edits and runs the
  checks in small steps) and reviewer v2 (requirement-by-requirement static review, done by
  Arc Heavy when installed). Build, tests, packaging and the Desktop copy stay Earendel's.
  Migrations and read-only verification keep the current engine. Measured: certified correct
  U04 on Medium and Heavy and U05 on Medium; 20–40 minutes per project
  (`docs/research/ear-104-developer-actor-2026-10/`).
- Current engine: when tests are missing, the correction now says where the host looks
  (`tests/test_*.py` for Python, `*.test.js` for Node).
- Developer tooling (not in the app): external agents get a 32k context limit and the model
  proxy refuses larger prompts, after Goose's 83k-token prompts crashed the Heavy engine.

### Project operating system for any AI (no app behavior change)

- New AGENTS.md (operating manual), ROADMAP.md by measured capability (M0–M9, goal 2027-10),
  docs/LEARNINGS.md (project memory), docs/PROGRESS.md, docs/architecture.md, docs/user-guide.md,
  session prompts in docs/prompts/ (universal `continue.md` plus one per milestone).
- Arc Bench (`bench/`): domains as the primary axis, difficulty levels 1–5, real-world (L3)
  verification required for anything runnable; seed tasks U03–U05 and recorded results.
- SDK probe mode (`EARENDEL_PROBE*`) records what native apps draw and injects keys, for
  real-world verifiers; `bench/tools/screen_truth.swift` puts known patterns on the real screen
  and measures them with ScreenCaptureKit. First L3 run found a host defect: the SDK's capture
  misses the app's own window.
- `scripts/check.sh` runs every suite with an explicitly chosen Python and Node.
- Codex-era roadmap, AGENTS, planning, validation and session hub archived under
  `docs/archive/codex-2026/`; release notes moved to `docs/releases/`.

## 0.1.25 — local developer jobs actually run on Apple M1/M2

Root causes of the month-long failure of the first real Rust request
("small Rust desktop app with a neural network counting screen colors in real time"):

- **Inference engine crash.** Ollama 0.40.3's MLX runner panics mid-generation on the
  M2 Max for both Arc models (`Maximum threads per threadgroup is 896 but requested 960`;
  `cache: offset N exceeds N-1 stored keys`); with 0.40.5 Light still stalls 10 min.
  Earendel now installs the GGUF `q4_K_M` weights of Arc Light/Medium under the same
  pinned names and replaces existing MLX weights at the next start.
- **No screen access.** `earendel_macos.rs` gains `ScreenSampler` (background capture of the
  main display, never blocking the UI) and `capture_screen`, CoreGraphics only, no crates.
- **Request misclassified.** Visible Rust software ("mostri", "schermo", "tempo reale",
  "desktop") is now a native window app; "mettere sul desktop" requests the Desktop copy.
- **Impossible time limits.** 900 s per generation and 3600 s per job (were 420/900):
  a local 27B writes ~8 tokens/s, one complete file takes 5-7 minutes.
- **Desktop delivery.** The verified, signed app is copied to the Desktop when asked.
- **Review checks the request.** The static review rejects programs that drop an explicit
  requirement (named technique, real-time behavior).

Verified on this Mac: the exact request produces, on Arc Medium, a project that builds,
passes its tests, opens a native window and counts the screen's colors (2423 observed).
Not yet achieved: a meaningful neural network within the 12-round limit on Medium.

## Unreleased — R01 progress correction, qualification open

- Human pilot0.1.24 failed on Medium developer after317873ms/12attempts with no build/test started. Preserve software qualification separately; stream error-field handling and retry classification require diagnosis. Prepare factual handoff and Claude takeover prompt; R01 remains open, baseline0.1.21 unchanged.

- Candidate0.1.24:932/932 complete host checks and932/932 external exact-final-ZIP checks, four JavaScript regressions, isolated diagnostics and unchanged bundle/import provenance. Developer ID signing, accepted notarization/staple/Gatekeeper verified after software use. Prepared a byte-exact guided-pilot copy, preserving user data/models and the installed0.1.23. Native recovery/core3/defaultREA/offline/post-use gates and stable delivery remain open. Removed349642752B allocated-observed owned expanded copies/cache after proof/identity/holder checks; this is not net APFS reclaimed space.

- Show observed developer generation/check/review/export phases, attempt, cumulative check outcomes, elapsed time and age of actual model data. Keep waiting distinct from received data; prevent stale polling from reviving an ended request. Persist a compact allowlisted progress snapshot on Stop without model/source/chat contents. Software verification is separate from native qualification; the pilot timeout and unverified generated program remain open.

## Unreleased — 0.1.23 candidate qualification, REA experimental

- Qualify signed/notarized0.1.23 ZIP with926/926 extracted-bundle tests, preserve failed fixture harness run; verify complete encrypted backup by actual isolated PG/Qdrant restore. Reset only authorized Earendel state/models for human clean-install pilot, start allowlisted live monitor and compact owned disposables. Native/core3/offline/post-use and stable delivery remain open. Pilot evidence.

- Bundle the explicit pinned REA preparer with its Skill and assert required resources; label experimental limitations in the project panel, exported report and instructions without changing model prose. No implicit REA tool download.
- Add the shared static JavaScript/Electron capability `rea.static.feature/1.0.0`. **Progetti locali… → Analizza staticamente…** collects a question about the imported project; the target is never launched, built or modified.
- Prepare pinned local Node24.19.0/REA6.5.0 resources explicitly, with integrity, lock, licenses and helper provenance checks. Missing prerequisites fail honestly without fetching tools or models during a job.
- Reuse authenticated jobs, owned Stop/cleanup and verified attachments for a ZIP with original Evidence and selected source excerpts. Eight explanation branches preserve model prose and ranges; Light now generates them jointly, Medium keeps independent requests. One selection/trace, at most nine sequential calls and900s, no semantic host repair or previous-answer feedback. Bind primary source identities through verified metadata while preserving static authority and unknowns.
- Scope native navigation-error recovery to the main chat. Cancelled/completed downloads release their provisional preview and allow another Save; ordinary file previews remain available. Track owned child processes with PID/start-token/UID/executable checks.
- Persist authenticated rejected-input turns in an existing chat before the same HTTP400, preserving parent links, attachments and idempotent replay. Native rejection→first valid TXT→app reopening is verified separately for Light/Medium; transport capture limitations remain in the dossier.
- Keep complete source bytes and original evidence while omitting duplicated overview and semantic-operation metadata from model input with an explicit non-absence notice. The complete validated operation view stays in report/private audit metadata. Bind effective controls and request identities before await; ordinary/default requests remain unchanged.
- Current REA Light uses non-thinking selection and one non-thinking structured response for all eight relations; Medium keeps independent non-thinking requests. The last change clarifies that required literal values must remain in prose. Earlier thinking/time-out experiments are preserved in the validation dossier.
- BUILD38:203 software checks and926/926 external bundled tests pass. Native first recovery produces a complete ZIP, but two strict semantic reviews fail three of eight relations, including a false consumer-property claim; owned expanded bundles and five private Docker objects have been removed after proof retention. Stop, Cancel→Save byte equality and four-node history reopening pass only in their recorded scope. Medium not run under the unchanged Light-first gate. Validation dossier. Distributed0.1.21/protected0.1.22 unchanged; no new version delivered. The user accepts progression with REA experimental and all explanation defects open in I02; R01 now qualifies the updated package and a genuine clean-install/model-download pilot on this Mac.

## Unreleased — EAR-102 bounded developer workflow locally verified

- Close the R02 campaign by explicit user exception after Quick15/15 and Extended48/48; retain unrun native/developer/offline/post-use gates as NOT RUN, no complete qualification/delivery. Select EAR-104 bounded REA scoping and prepare a structured new-session prompt; stable0.1.21 preserved. Decision.

- Verify receiving-Mac Extended report48/48 in441.314s, matching Quick environment and final-ZIP build/fixture; three Stop/recovery and30/90/180s idle-recovery cycles pass, cleanup released. Retain native/developer/offline/post-use gates; next native literal TXT Save/viewer check. No service changes/build/delivery or temporary resources. Evidence.

- Inspect user-supplied receiving-Mac Quick report:15/15 PASS in37.006s, Stop/first recovery and cleanup released; bind diagnostic build and fixture to unchanged final0.1.22 ZIP. Record actual runtime/model differences; Extended/native/developer/offline/post-use gates remain open. No build, service operation, temporary resource or delivery. Evidence.

- Prepare then remove task-owned Parallels/Linux/private-provider fixtures after user selects an existing second Mac. Supply unchanged0.1.22 candidate for private testing; user confirms startup, exact runtime/native reports still pending. Remove both VMs, restore image, cloned models and tool archives; keep shared services/baseline0.1.21 intact. Evidence.

- Record the user-required REA integration as foundational shared skill/tool capability EAR-104, with pinned upstream reference, bounded static-analysis proposal, dependencies and measurable acceptance. Documentation only; current candidate/runtime and EAR-102-R02 priority unchanged. Requirement.

- Run the unchanged0.1.22 candidate in a restrictive macOS sandbox: observe native startup/setup-denial UI and local diagnostics, normal quit, unchanged1,725-entry bundle/ZIP and valid signature/staple/Gatekeeper afterward. Full native workflows remain blocked by shared setup/11434 paths; no inference, service changes or delivery. Remove owned expanded app/temporaries; preserve stable0.1.21 and all37 prior archives. Native evidence.

- Prepare unopened0.1.22 candidate under revised EAR-102-R02 P1: Docker-isolated portable452PASS/64skip, HOST759/759 and extracted-bundle759/759, actual import/resource provenance, signed/notarized Accepted and pre-use integrity. Declare developer prerequisites/candidate status; final native/post-use gates and delivery remain separate. Clean task-owned containers/temp/harness/bundle duplicates; retain one ZIP+SHA, compact evidence and all prior releases/shared services. Dossier.

- Activate EAR-102-R02 and record the environment prerequisite blocker before build/inference: stock native setup can mutate shared resources, no prepared isolated macOS environment identified. Preserve shared services and all37 archive hashes; no candidate or new release. Preflight.

- Complete EAR-102-R01 candidate preparation documentation: source/provenance inventory, historical DEV availability gap, final-ZIP import/native/security gates, evidence reuse, prerequisites and declared limits. Preserve all37 release archive hashes and distributed0.1.21; R02 remains a queued proposal requiring activation. No application build, inference or release. Contract.

- Add an offline session/prompt HTML generated from ROADMAP.md, with next-session copy, deferred scoping prompts, searchable catalog and linked progress evidence. Make regeneration/freshness verification part of every session closure; app baseline unchanged.

- Complete authorized cleanup: remove 173 verified unused duplicate bundles/source copies/caches, retain releases and reconstructible proof, and close obsolete test apps/listeners/containers. Observe 6.43 GiB net APFS availability increase; shared services and protected primary work preserved. Evidence.

- Reject unfinished unchanged writable proposals that repeat already completed passing canonical checks in the same job. Effective edits, new checks and final verification remain fresh; readonly, migration and interrupted batches are excluded. Report correction limits accurately when observed build/tests passed. Native efficacy/release pending.

- After a completed negative independent reconsideration on unchanged writable source/check identity, require actual source repair before repeating checks. Preserve first critic disagreement, readonly verification and pending/timeout distinctions; never treat a model concern as host test failure or supply arbitrary feature changes. Native efficacy/release pending.

- Reject unfinished source repairs that make no effective change after a source-bound static concern, before repeating build/tests. Keep completed-plan bounded reconsideration for mistaken reviewers and read-only verification. Use host command identity for review-progress checks so Rust entrypoint aliases cannot reopen unchanged review. Native efficacy/release remain pending.

- Recognize the current immutable Earendel graphics library in imported Rust GUI projects only after an exact byte comparison with the bundled host tool. Bind its identity before worker execution, preserve application sources and different library versions, and return a specific context-size error before generation when admission still overflows. Native acceptance and release remain pending.

- Clarify static-review control flow: honor guards and early returns, identify reachable expected/actual behavior differences with input preconditions and first divergent branch, and name unresolved conditions. Preserve negative verdicts, independent review and host/native acceptance; model efficacy remains unverified.

- Deduplicate admitted Rust default and explicit entrypoint checks by their complete host-owned command sequence. Keep build/test and different files distinct; invalid inputs retain original rejection. No model, SDK or lifecycle-budget change.

- Respect an explicitly requested repair representation: complete files for requested rewrites or coupled repairs, exact edits for local changes. Remove the unconditional small-edit preference; retain full-file fallback authority, unchanged-source and SDK guards, read-only verification and current limits. Native efficacy is still unverified.

- After repeated host-observed unchanged-source refusals with failed mandatory checks, request complete repaired application files. Retain refusal of identical sources, full source/error context, immutable support, read-only verification and existing model/job limits. Native model efficacy remains a separate acceptance gate.

- Close bounded D01 usable native Light/Medium source/build/save/basic-use/continued-change acceptance under the user-approved declared-defects criterion. Preserve the failed optional timer improvement and historical game edge cases; this is not a universal generation or new-release claim. Completion audit.

- Close bounded D02 frontend and D03 backend acceptance locally: visible forms/loading/error/API integration, produced API/seed repair, copied-data migration/compatibility/rollback/recovery, native source Save and prepared isolated offline workflow. Preserve failed attempts and the unchanged distributed0.1.21; bounded Rust/Desktop basic-use acceptance also verified2026-10-11; declared generated-program defects and distribution remain separate.

- Keep static review focused on concrete source behavior when a request also asks for host checks. Unreported execution evidence remains unknown; preserve independent negative verdicts and separate host/native acceptance. Preserve the existing complete-context margin in the compact reconsideration view.

- Describe successful project verification using observed checks: claim build only after a successful Rust/Cargo build, and avoid claiming newly created sources for an existing project. Preserve migration, review and save limitations.

- Verify existing Node/Python projects without rewriting sources when the current request explicitly preserves every source byte. Constrain the plan to checks and independently reject writes before publication; keep real tests, SQL staging and separate review. Missing sources or existing migration SQL produce a specific prerequisite response. Ordinary creation/repair and Rust remain unchanged; fresh native efficacy is pending.

- Preserve the full post-review repair context when Python checks pass and the static reviewer raises a concern. Project only exact successful verbose unittest output into counts and its raw hash; keep unknown/skipped/failed output and special edit advice unchanged.

- Keep bounded Node/Python review reconsideration available for large projects by rendering known protocol text and explicit UTF-8 claim excerpts with hashes and omission counts. Preserve all source/request/data/fingerprint fields, full host history and the independent verdict; ordinary review, Rust, custom contracts and existing limits remain unchanged.

- Keep complete repair context after an unchanged-source refusal by compacting repeated generic instructions. Preserve the exact refusal, failed checks, all source/request bytes, meaningful-test requirements and existing context/job limits; specific edit and review diagnoses retain their advice.

- Retain a job's observed file/edit collision through later valid-but-failing repair rounds. Keep its exclusive representation grammar in compact contexts and the missing-edit fallback, while preserving ordinary mixed plans, original diagnostics, all checks and execution limits.

- Deduplicate equivalent Node/Python test selections by their resolved command inputs. A single-file default suite shares one execution with the same explicit file; a multi-file suite remains distinct. Preserve failed checks, full raw outputs and execution authority; record check paths in new job histories for reproducible diagnosis.

- Preserve compact repair input after a rejected plan, keeping its exact error and previous checks. After a duplicate path refusal, constrain the next model plan to files or edits. Show bounded source-bound Python traceback causes and locations instead of losing them in log excerpts; retain complete raw output, hashes, failure state and existing limits.

- Add a final complete-source framing fallback for oversized Node/Python actor and static-review input. Preserve source/request hashes and host authority, retain full check/proof/prerequisite records, and omit only recognized Rust-specific prerequisites from the Node/Python model view. Keep the Rust prompt, budgets and oversized-input refusal; native Medium efficacy remains a separate check.

- Remove absolute executable path length from the final actor fallback by reporting the same host-selected tool availability. Retain complete host paths in generation provenance; preserve full sources, request, other prerequisites, history, runtime selection and unchanged context margin checks.

- Permit one bounded independent reconsideration of an unchanged-source actor rebuttal after successful checks. Bind Node host execution facts to the reviewer, retain full source/request and all negative reports, and keep a fresh verdict mandatory before verified export or copied-data promotion. Guide standard-library synthetic SQLite tests while preserving API assertions; no model training or budget change.

- Select actor instructions for the current local runtime: Node/Python omit only Rust-specific guidance, while Rust retains the original prompt. Add a last-resort, source-bound compact representation of successful SQLite/Node check feedback; keep full history, request/source/API/schema, negative review and failed checks. Budgets and execution authority remain unchanged.

- Report the actual terminal context overflow, generation timeout or total deadline even after a static-review concern. Preserve the concern, failed receipt and incomplete-source recovery; no success or verified-executable claim.

- Return closed SQLite error categories and validated engine code/name to the developer actor so failed migrations have useful feedback without exposing messages, row values or paths. Document table rebuilds for required columns without defaults, retain explicit migration tools during final actor verification, and accept trailing SQL comments while rejecting unfinished statements.

- Clarify the native busy-project notice for copied-data operations, including rollback; the refusal still preserves current data while a developer job is running.

- Bind explicitly requested SQLite migrations to the authenticated native-selected project copy. Add native copy/status/confirmed rollback controls, schema-only job/review context, mandatory physical staging, and one final promotion after reviewed sources and byte-verified upload. Preserve migration receipts and truthful notices after late cancellation/publication errors; archive replay never reruns SQL. Host/source checks and native qualification remain distinct.

- Add host-owned copied SQLite data, physical sandbox migration stages, source-bound final promotion, immutable previous versions and rollback/publication recovery. Preserve originals; exclude data from source ZIPs and deny generated code access to copied data. Foundation locally tested; native selection and model-generated migration remain open.

- Preserve usable failed-job work as a separately labelled incomplete source ZIP, excluding all build/executable/app/internal output. Keep the failed outcome, verify stored/retrieved bytes, preserve cancellation/owned-upload cleanup and replay the same stored snapshot without inference. Failure finalization is bounded separately from the unchanged model/job deadline.
- Correct DEV qualification procedure to inherit bytecode-disabled environment in subprocesses; retain the previously drifted Selector bundle and its invalid seal as failed evidence. No stable distribution or model-training change.

- Keep an explicit development request selected when it includes a secondary instruction to preserve a literal source file. Accept complete preservation clauses followed by another recognized constraint, including “non modificare server.mjs e non installare dipendenze”, while retaining the following negation checks. Retain the full request/hash and reject leading negation, conflicting edits, discussion and cancellation; stop inherited follow-up authorization at a cancelled user ancestor.

- Guide Node frontend work through small complete source batches, retaining the full requested behavior and meaningful tests before final verification. This does not change model settings or deadlines; native efficacy remains a separate gate.

- Execute an imported/generated Node `server.mjs` handler on a retained, sandboxed host-owned listener and connect the native frontend preview to its actual API. Bound startup, requests, responses and lifetime; stop/reap the owned process on Stop or source/capability change. Preserve original project files and report missing runtime/backend prerequisites truthfully.
- Serialize preview startup with developer edits so a late-starting API cannot race source writes; retain cleanup authority after failed startup and verify HTTP validation/error, Stop and first recovery on an actual copied project. Native/full generated-role qualification remains open.

- Add native local-project selection, bounded atomic source copying with original/secret preservation, account-bound project metadata and an isolated frontend preview. Serve actual local API requests only through a live host-owned listener capability; native preview uses a separate cookie store and no chat bridge. Stop previews before source edits, on window Stop and host shutdown.
- Check actual JavaScript modules in imported projects instead of requiring a synthetic `main.js` entry. Native UI and complete Frontend/API acceptance remain open; this is development-only progress.

- Route explicit Rust/Frontend/Backend project requests to an authenticated host job with actual source, compiler/test feedback, bounded correction and verified ZIP storage; keep source-only file exports and the accepted HTML prototype route.
- Add controlled local workspaces, actual macOS sandbox probes, private process environments, runtime child-process denial, cancellation cleanup and compiled Mach-O app packaging. Cargo remains disabled because untrusted build scripts can escape process-group cleanup.
- Read bounded streamed developer plans with complete-response validation and safe phase metrics; retain timeout observations. Bind follow-up projects and immutable prepared support to authenticated user-branch receipts; preserve old sources. Correct the AppKit activation guard for an already-Regular process.
- Add compact actual Rust compiler diagnostics and a tested neutral callback example for new graphical projects. Preserve every failed proposal and keep model-default-thinking experiments separate from production settings.
- Add precise private schema-error feedback and adaptive compiler summaries with explicit omissions; keep complete application sources and the user's brief unchanged.
- Preserve actual compiler/test feedback when a later plan or atomic source change is rejected; distinguish rejected creation from repair of existing sources.
- Allow multiple disjoint edits on the same original source hash, with overlap/alias/stale-hash checks, combined limits and one atomic write per file.
- Reject empty or byte-identical source repairs after failed checks; preserve actual compiler feedback and supply a host-derived iteration. Successful unchanged verification still reruns mandatory checks.
- Restrict Python/Node test network access to internal host-owned TCP listener leases; deny network by default and revoke owned leases on Stop. Actual frontend/backend API integration remains open.
- Bind native task/chat Stop requests to the originating window. Native cancellation and the first source-only recovery request pass in the separate DEV; exact .rs export and Cancel/Desktop Save are observed.
- Close the owned native task activity only after process/upload cleanup, an idle authenticated chat and acknowledged completion; automatic-failure closure and first source-only recovery pass in the separate DEV.
- Report bounded precise overlap and literal-edit failures; retain real compiler/tests and request complete-file repairs after repeated missing literals. Keep independent behavior and native game acceptance separate from model-authored tests.
- Clarify actual GUI key/tick ordering and require relevant event-order and finite-capacity checks; this adds runtime facts and generic guidance, with effectiveness still subject to independent model/native proof.
- Review generated behavior separately before export with a read-only model report bound to the current source/request/support. Preserve actual check results during repair and reject stale/incomplete reviews; model review is separate from behavioral/native acceptance.
- Avoid repeating the full repair directive when a complete-source context exceeds its existing guard; retain the directive at the end, all source/request/API bytes and unchanged job deadlines.
- Compact oversized repair contexts only after established reductions fail: preserve complete sources, request, API and final action, retain full diagnostic/review records and source binding. Require static review to trace conflicting pending inputs through validation; JSON verdict remains authoritative and separate from observed acceptance.
- Stop repeated unchanged actor/review cycles after an actor opportunity and actual checks, retaining unresolved model concern and actor disagreement without exporting or forcing arbitrary edits. Bind this gate to the current job/input/model/profile/check identities; report completed review separately from incomplete review.
- Require actual application-source creation for empty projects through the model schema and an independent host guard before checks; exclude immutable support and blank files, retain real compiler feedback and report when build/tests never started. Existing verification and read-only review remain unchanged.
- Keep graphical Snake, native Desktop save and full Frontend/Backend acceptance open. This implementation is in an isolated development worktree; distributed 0.1.21 remains unchanged.

## Unreleased — EAR-102 first frontend increment

- Add explicit brief-to-local-prototype skill with trusted catalog/form/FAQ renderer, immutable explicit title/filename, strict design schema, canonical authenticated artifact verification and closed diagnostics.
- Reuse owned file lifecycle, native chosen-destination download, cancellation and replay; preserve literal TXT and generic file behavior.
- Keep distributed 0.1.21 unchanged; native/backend/offline qualification is recorded separately before any completion claim.

## 0.1.21 — 2026-10-09 · EAR-101 completed

- Add `document.text.export@1.0.0`: one literal UTF-8 block, validated filename/limits, authenticated server-bound writer input and exact downloaded-byte verification before publication. Preserve tabs, blank lines, Unicode, replay and cancellation.
- Correlate completion with the current provider attempt; a second empty completion fails after the one permitted correction. Narrow only this skill's resolved writer schema to its bound no-argument contract; generic file exports retain their schema.
- Bind Scarica and TXT preview to the owning message/file ID. Read real TXT bytes in the local viewer and prevent late responses/errors from replacing another preview.
- Reduce the stale attachment cache from 30 to 4 seconds. Residual UI wait remains measured separately from processing; no five-second appearance guarantee.
- Keep Arc Heavy beside the selector/voice controls on one bounded composer row; verify sidebar open/closed and panel open/close without Heavy inference or download.
- Copy literal_input.py into installed support and refresh loader/assets on an existing-stack startup.
- Deliver signed/notarized after 134 host/external-bundled tests, 42/42 backend with frozen source equivalence, final native exact TXT saves/viewers/Cancel/Stop/first recovery/errors/reopen/PDF/chat/typing, quick 15/15 and extended 48/48. Repeated N07 uses a prepared isolated backend with external access denied and existing local Ollama reachable; host internet remains available.
- Post-use signature/ticket/Gatekeeper pass, all 1,711 files/bytecode unchanged and all previous ZIPs preserved. Manual replacement; another-Mac and fresh-offline-installation verification pending. Historical PDF compositing and residual Scarica delay remain limits. [Release](docs/releases/release-0.1.21.md), repair history and final proof.

## 0.1.20 — 2026-09-28 · EAR-006 completed

- Keep the requested output format when explicitly introduced document content mentions other formats.
- Store the same fallback MIME type as the file receipt when an extension has no registered media type; fixes valid Markdown attachments rejected by verification.
- Frozen v2 comparisons: development 81/90 → 90/90 and reserved 18/30 → 30/30, no regression or model/parameter change; failed v1 trials preserved.
- Delivered signed/notarized after 103 host/final-bundled tests, native PDF/Markdown/Cancel/Save/Medium/Stop/typing recovery, quick 15/15, extended 48/48 and unchanged post-use bundle with accepted Gatekeeper. Prior ZIPs preserved; receiving-Mac and historical layout limits remain separate. [Release evidence](docs/releases/release-0.1.20.md).

## 0.1.19 — 2026-09-26 · EAR-005 completed

- Arc Heavy availability beside the model selector and access to the existing optional download panel.
- Observed inventory/residency, manifest-based download size with explicit disk margin, per-part progress, process ownership and interruption/retry.
- Missing or unobservable Heavy is refused before provider dispatch; no automatic selection or load after installation.
- Delivered signed/notarized after 101 host/final-bundled tests, native Heavy partial/cached pull/Stop/retry and real inventory, 48/48 extended, 15/15 quick, native Medium/Light/PDF/download/Stop/recovery and post-use integrity. Personal models and 0.1.18 preserved; known layout and receiving-Mac limits remain. [Release evidence](docs/releases/release-0.1.19.md).

## 0.1.18 — 2026-09-26 · EAR-004 completed

- Add native quick/extended selection, 48-case versioned extended schedule with three repetitions, bounded idle/resume observations and existing scoped Stop protections.
- Export per-case/model/outcome timing samples, counts and spread, suite/configuration fingerprints and allowlisted resource observations, including partial runs. Different idle durations are kept separate; no pooled heterogeneous benchmark.
- Delivered signed/notarized after 94 host/final-bundled tests, native-started extended 48/48 and quick 15/15, scoped Stop/typing/recovery, actual exports/PDF/download and post-use signature/Gatekeeper. Known blank-window/preview-until-resize remains unfixed; receiving-Mac verification stays separate. See [release evidence](docs/releases/release-0.1.18.md).


## 0.1.17 — 2026-09-25 · EAR-003 completed

- Add native “Verifica Earendel” quick-run controls, active case/progress/elapsed time, scoped Stop, readable report and partial/final ZIP export.
- Add a versioned synthetic suite through the actual application backend with deterministic structured-answer, PDF structure/text, CSV/byte/hash, replay, image, model-switch and cancellation/recovery checks.
- Add single-run admission and user-activity interruption, memory guards, bounded case/run budgets, short test-request residency leases and explicit incomplete/unavailable outcomes. Reports correlate EAR-002 events by run, retain observed timings/counts/spread, and exclude conversation/document contents.
- Backend checks require no Accessibility permission. Native rendering/download and receiving-Mac evidence remain separate; the observed background-startup blank-window behavior is not claimed fixed. Delivered after 87 host/final-bundled tests, a real 15/15 native-started quick run, native Stop/export/busy/typing/PDF/download checks and signature/Gatekeeper after use. See [release evidence](docs/releases/release-0.1.17.md).

## 0.1.16 — 2026-09-25 · EAR-002 completed

- Publish accepted ordinary replies after provider shutdown with deterministic final text-block identities, so the native chat remounts blocks left empty during streaming. Preserve reasoning, tool receipts, attachments and usage without another generation or duplicate message.
- Check cancellation before publishing and surface publication failures as failed requests. Added regression coverage for preservation, stable replay, cancellation and failed publication; 71 host and 71 final-bundled tests passed.
- Recognize explicit PDF creation with “con queste istruzioni” / “with the following instructions” as a file action, preserving negated and how-to discussion guards. Found during the mandatory native first-action PDF check.

- Delivered signed/notarized ZIP after native first-action PDF/download, ordinary chat, Stop/recovery, local diagnostic archive inspection and signature/Gatekeeper after use. Prior ZIPs preserved; receiving-Mac verification remains separate. See docs/releases/release-0.1.16.md.

## 0.1.15 — EAR-002 (delivered with known limitation)

- Added private, correlated runtime lifecycle/tool/timing events with 24-hour / 4 MiB retention.
- Added native local diagnostics export with JSON/CSV and readable summary, including partial and cancelled requests. No conversation contents or automatic transmission.
- Separated service availability, downloaded/resident model and response-policy verification; unsupported metrics remain unobservable.
- Delivered on 2026-09-25 at explicit user request after disclosure: native ordinary-response rendering gate failed (also reproduced on preserved 0.1.14); root cause unestablished. Automated/export/signing gates passed. EAR-002 remains incomplete; 0.1.14 ZIP preserved for rollback. See docs/releases/release-0.1.15.md.

## [Unreleased]

- Docs: Codex's handoff of 2026-11-24, the Heavy candidates' ranking at 256K, the founder's decisions on tiers,
  contexts, Q8/MTP and RAM-adaptive model choice, and a new next-session prompt (`docs/archive/prompts-2026-11/next-session-2026-11-24b.md`).
- Memoria: a short profile of who the person is and how they work, read by every chat (system message,
  after the date) and every job (`<person>`). Only the person's words go in: "salva in memoria che …"
  or the Memoria page; "ricorda che …" and model suggestions wait for confirmation. Capped at 1,500
  characters, never sent off this Mac unless allowed. Host routes under `/earendel/memory`.
- "@path" in a chat names a file of the chat's delivered project: the chat answer reads its text,
  documents included, and a project job gets it as an input. Links, hidden files, files over 1 MB and
  binary files are not read, and the person is told which and why.
- Artefatti lists only what a job delivered: the delivery's ZIP files and the output the request
  names, recorded in the `verified_build` receipt (`delivered`). Older receipts show the sources and
  the built program only; the model's scratch files and the checker's folders under build/ never
  appear (final6: job 10's test fixtures were listed).

- Acceptance by execution compares literally only outputs the request itself states: a spec example
  whose output is not written in the request, or is empty, is dropped (live test on final5: a made-up
  «Mancano 0 giorni…» and, after a correction, an empty output blocked a correct `scadenza.py` up to
  six times and ended "con riserve"). The reservation the person reads is now plain Italian.
- The checker reads the output file the request names, also for a terminal program, and runs such a
  program in a folder of its own under build/ with a copy of its sources and inputs, so it can write
  the file next to itself (request 10: riepilogo.csv compared on stdout, exit 1 from the read-only
  project folder). Expected texts the request does not state are dropped and the check is judged on
  its sentence; the contract model gets today's date for inputs that depend on it.

- Artifacts page in the native app (sidebar row "Artefatti"): programs, files, images, documents and
  web pages from jobs the host delivered (`verified_build` receipts, never chat text), with kind,
  size, date, project and link back to the chat, the host's verification label, tabs by kind,
  search, open, reveal in Finder, copy to the Desktop and a preview (image, text, PDF, still HTML).
  Host: `GET /earendel/artifacts`, `GET /earendel/artifacts/{id}/content`,
  `POST /earendel/artifacts/{id}/desktop`, all through `O_NOFOLLOW` descriptors.

- 0.2.0 candidate (2026-10-20): the developer loop reasons with the model card's sampling, plans, reads skills, breaks repeat loops, runs its program with input, starts servers on leased test ports, watches window apps (`observe_app`, known screen) before delivery; reviewer v2 no longer rejects untraced requirements. See docs/releases/release-0.2.0.md.

- Historical scoping (2026-09-29): froze the EAR-101 literal TXT contract and acceptance card without runtime/release authorization. Its later implementation/delivery is recorded under 0.1.21 above.

- Require a ROADMAP.md update in the same change set before every task closure, including status, date, evidence, delivery state and next task; incomplete work remains the next task.

- Record the product purpose: useful everyday, technical and creative work without internet after local preparation. Preserve hardware/engineering and transferable offline-resource requirements as future work; no runtime capability or offline certification added.

- Make ROADMAP.md the authoritative ordered backlog and session handoff; add stable task IDs and repository agent instructions. Split reliability work into bounded outcomes, put the observed PDF defect first, and subordinate creative/reliability specifications. Preserve exact prior plans, map every prior workstream to stable IDs and record skill-system/role requirements. Deferred work remains planned, not discarded. Documentation-only change; no new app release.

- Record the user-confirmed second-Mac installation/first answer and the PDF false-completion report. Define the next bounded work: portable verification, local runtime diagnostics, verified file actions and visible optional Heavy. Keep updates manual; centralized updates and fine-tuning remain later work. This entry documents the plan, not shipped runtime changes.

## 0.1.14 - 2026-09-24

- Require an explicit file-action contract and a structured write_file receipt, authorized download, matching metadata and byte hash before publishing a successful conclusion. Hide unverified model prose while the file action runs.
- Recover a missing tool once in the same user turn; report a truthful failure if no artifact can be verified. Reuse the artifact across duplicate calls and completed-message replays. Preserve receipts when publishing or repairing attachment metadata.
- Resolve follow-up file requests from their conversation branch, distinguish explanations/negations from creation, and keep saving to the Mac explicit through Scarica.
- EAR-001 validation and delivery status: see ROADMAP.md and docs/archive/codex-2026/validation/ear-001/observations.md.

## 0.1.13 - 2026-09-24

- Fix first installation on macOS when hdiutil returns a binary plist: parse captured bytes rather than a non-seekable pipe. Mount into an owned temporary directory, preserve downloaded installers on mount failure, and resume HTTP downloads where supported.
- Replace the setup console with a native Night/Ice preparation view: five phases, actual download percentages and rates, animated unknown-duration loading, elapsed time, expandable technical details and retry.
- Record local setup events and service state; automatically export a redacted diagnostic ZIP on setup failure with a Show report action. No telemetry is sent off the Mac.
- Verify 48 tests on host and final bundled Python, the official Ollama DMG mount/signature, native error-report recovery and the notarized final app. Receiving-Mac acceptance remains pending.

## 0.1.12 - 2026-09-24

- Download Light and Medium automatically, with document/image models, on both fresh installs and launches with services already running. Heavy stays optional and can be downloaded from the native app menu, interrupted, and retried.
- Show structured download progress, memory loading, actual readiness and recoverable errors. Preserve partial model downloads and verify installed state before continuing.
- Preload Light and Medium where memory permits, verify real Ollama residency, and fall back visibly to Light when it does not. Keep chat models resident with explicit request parameters. Remove periodic preloads and model-switch side requests that could compete with chat inference.
- Include the resident policy in the module revision so upgrades do not keep running the old policy from an earlier bundle.

## 0.1.11 - 2026-09-24

- Include a pinned and signed CPython runtime; a receiving Mac no longer needs a developer Python installation.
- Download only Light, embedding and vision at first launch; show installed chat models only. Use a smaller context and one model slot below 32 GiB RAM.
- Finish setup before showing the chat, preserve developer checkouts when reusing a running stack, and stop setup downloads on window close. Reopening retries incomplete setup. Parse DMG mount paths with spaces correctly. Leave Docker terms to the recipient.
- Correct the empty/duplicated arithmetic response: keep visible structured output and saved text consistent, publish completed results to the window, and avoid pre-filling an active stream. Serialize provider shutdown before the final result, bypass unnecessary search/memory/tool work for arithmetic, and use the question as the initial title.
- Disable automatic follow-up, tag and title generations and background memory review. A native reopening test found a post-answer generation occupying Ollama for nearly three minutes and causing the next short request to time out. Existing memories and chat history are retained.
- Add a repeatable notarization/stapling and final-ZIP packaging command. Never silently fall back to ad-hoc signing for a distributable build.

- Record which creative capabilities are already on this Mac and which are still absent from the running chat. Homebrew FFmpeg 9.0.2 can edit and encode, including VideoToolbox, and cannot draw text; `rsvg-convert` can. A four-second proof reel decoded cleanly. Stopping FFmpeg left a playable file shorter than the request. Open WebUI 0.11.4 is the newest release and was not upgraded. No media job was added to the installed app.

- Choose reasoning from the request. Extraction and a tool action do not open a trace; analysis does, with a time limit, a progress line, and a cancellation that stops the work. Exact arithmetic is evaluated by a deterministic calculator, and a number that does not match that result is not accepted. A failed or expired request is reported as such.

- Add an Italian product plan for eight prioritized creative capabilities, including prerequisites, proposed tools/skills, completion criteria and compatibility checks for replacing Light/Medium/Heavy chat models. Link the plan from the README and roadmap; implementation remains pending.

- Document the planned video capabilities and two repository skill specifications: local editing/animation of existing materials first, optional model-generated scenes later. Define runtime responsibilities and delivery checks; no video runtime or chat integration is enabled by this documentation change.

## 0.1.10 - 2026-09-24

- The signed app no longer writes Python bytecode inside its own bundle. On 0.1.9 the first launch added `__pycache__` and Gatekeeper then reported a sealed resource missing or invalid.

## 0.1.9 - 2026-09-24

- An attached document is read as full text, so the chat does not spend a generation searching it. On the sample PDF the code `48291` was the whole answer.
- Document questions do not open a thinking trace. That trace was running for minutes with an empty answer.
- When the request asks for an exact text, Arc writes that text and stops.
- Arc Light sends `think: false`. Five replies of `42`, with search enabled, started in 0.13–0.17 seconds and finished in 0.19–0.24 seconds. With thinking left on, the same reply was still waiting at 3 seconds. A three-step calculation, `(8 + 14) * 5 / 2`, was wrong without the trace and `55` after 26 seconds with it. Arc Medium and Arc Heavy keep that trace. The long file prompt also turned the word `scuro` into `Scur`; the shorter prompt keeps `scuro`.

## 0.1.8 - 2026-09-23

A long chat answers without spending the turn on a summary.

- The model is no longer asked to compress the history. On a synthetic chat of about 110,000 characters that pass took 28 seconds, and the whole turn 62 seconds, to reply `NORD-17`.
- The outgoing request does not drop prose by keyword. Only consecutive identical sentences are collapsed, with an explicit count. Code, tool exchanges, and images stay intact. A request that still does not fit is refused in words; the saved chat is not cut. The bound is UTF-8 bytes, which overestimates tokens.
- The same history then answered `NORD-17` in 2.2, 2.3, and 5.5 seconds.
- Unused tool schemas are not sent. A short reply's prompt dropped from about 5,400 tokens to 623. The first prefill of that shorter prompt was 1.3 seconds.
- A profile that still named `qwen3.5:4b` is moved to `qwen3.5:9b`.
- The completion request through the local module is no longer cut off at 20 seconds.

- A ready chat is recognized from the status JSON, including when the boolean is written with a space. Two identical sends start one generation. Two simultaneous saves of the same file store it once. Cancelling the save releases the reservation, so the next attempt can create the file.
- The task module ends a turn when there is a visible answer and no tool call still open. "42" and "Sì." finish. A sentence is not treated as proof that a tool succeeded. One recall runs per chat message. Stop cancels that recall and is still forwarded to the chat. Each chat read and completion has its own timeout. The status page reports whether the chat behind the module is up.
- Startup no longer treats a live module as a ready chat. It also checks the chat and Ollama, and it says so when the model menu could not be updated. The task module is restarted if it crashes.
- The Mac package now includes the resident model and the backup scripts. The window does not place the session token on any page except the local chat, and it does not follow a redirect or a scripted navigation away from that chat.
- Photo reading no longer blocks the chat's event loop. The same image is sent once, the question goes with it, and a failure says whether time ran out, the vision model did not answer, or the answer was empty.
- The resident model is loaded with an empty request. It is not asked to generate a token every minute. Closing the window returns chat models to the five-minute idle timer.
- A repeated `write_file` for the same message, name, and bytes stores the file once.
- Backup archives are checked for links and unsafe paths before they are extracted. GnuPG and Python 3 are required and reported when they are missing.
- The compose default model name is `qwen3.5:9b`.
- The Mac app icon is the final wave: ice on night.
- Deliver the final Earendel identity (`final-1`): refined asymmetric wave, fixed vector lettering and proportions, Night/Ice/Paper palette, one-color alternatives, app-icon artwork and a downloadable kit. Preserve the initial pre-beta integration; final runtime asset adoption is pending.
- Designate the asymmetric wave as Earendel's pre-beta logo, and show that mark in the chat. Light surfaces use the black symbol. Dark surfaces, including the dark sidebar and the dark loading screen, use the white symbol. The name beside it is `earendel`. Formray's company mark is separate.
- The chat context is 32768 tokens. 8192 rejected a turn that carried a photo and web search results. The cap stays well under the 256k window that reserved about 42 GB. The photo reader and the editor keep a smaller window.
- Opening the window warms `qwen3.5:9b` and keeps that model loaded until the window closes. A photo uses a second slot, so the chat model stays. Choosing another chat model replaces it. `qwen3.5:4b` is no longer a chat model.

## 0.1.7 - 2026-09-23

The chat finishes the turn on this Mac, without a click in the page.

- A module on this Mac sits in front of the chat, on port 47321. The window talks to it, and it talks to the local chat. Port 3000 stays free.
- The chat can show its own name. Open WebUI's license allows that while fewer than fifty people use it.
- It recalls the model until the reply has a sentence for the user and no tool left to run. A stop inside the thought, or after a tool such as web search, is not the end of the turn.
- Each step is written to a log on this Mac. There is a ceiling.
- The page no longer clicks Continue while that module is running.

## 0.1.6 - 2026-09-23

The window signs in on its own, speaks English and Italian, can back up the chat, can look at a photo, remembers a few things, and asks where to save a file.

- The window does not read the browser's cookies. It signs in with the account already stored on this Mac, and keeps that session.
- The menu offers English and Italiano. Arc answers in the language of the message. The three suggestions under the greeting follow that language.
- Backup, in the menu, pauses the chat, writes one archive, and opens the chat again. The latest archive is named before it starts.
- An attached photo is read by `qwen3-vl:8b` through Ollama, then the chat model answers. The vision model is not in the menu, and it is released as soon as the photo is read. Context stays at 8192. One model is loaded at a time.
- Web search asks five engines, not the whole default list.
- Web search starts on in every chat. It can be turned off there.
- Arc can keep a few memories in Postgres on this Mac.
- Scarica asks where to save the file.
- The app is signed with the founder's Developer ID (`G82L8GHKMW`). Apple prints that certificate as Giuseppe Albrizio.
- Apple accepted the notarization and the ticket is stapled to the app. Gatekeeper accepts it.

## 0.1.5 - 2026-09-23

Double-click opens the chat in an Earendel window.

- The window is the same local chat. Accounts, documents, and vectors stay where they are. Ollama stays on the Mac, outside Docker, with context capped at 8192 and one chat model loaded.
- A file asked of Arc is downloaded from that window. Scarica, beside the file, saves it.

## 0.1.4 - 2026-09-22

Arc can create a file in the chat.

- Asking for a file puts it on the reply. It can be opened there and downloaded.
- Scarica sits beside the file. That saves it. Opening a PDF only shows it.
- Text, Markdown, CSV, HTML, code, and JSON are the text itself. PDF, Word, and spreadsheets are real files, built from the text Arc passes in.

## 0.1.3 - 2026-09-22

Chats, documents, and the database can be backed up and restored on this Mac.

- The chat menu is `qwen3.5:4b`, `qwen3.8:27b`, and `qwen3.6:35b-coding`. Continue uses the same models through Ollama on this Mac.
- `scripts/backup.sh` pauses the chat, writes one encrypted archive, and opens the chat again. The archive holds a Postgres dump, a JSON export of the chats, the uploaded files, and the Qdrant volume.
- Ollama's models stay where they are. The archive stays on this Mac.
- `scripts/restore.sh --yes` puts an archive back, after a safety copy.
- `scripts/check-backup.sh` restores an archive onto empty Postgres and Qdrant and checks accounts, chats, files, and vectors.
- `scripts/install-backup.sh` repeats the backup every night at 03:15, when the Mac is awake, and keeps fourteen archives.

## 0.1.2 - 2026-09-22

Documents can be asked about, and web search stays on this Mac.

- An attached file is embedded with `qwen3-embedding:4b` into Qdrant. A one-page PDF was asked for a code that exists only in that file, and the answer cited it.
- SearXNG runs beside the other containers, with no published port and no external API key.
- Search uses the short results, so a question does not download and embed every page.
- `scripts/check-web.sh` checks that a search returns links.

## 0.1.1 - 2026-09-22

One file to send to another Mac. Double-click installs what is missing and opens the chat.

- `./scripts/build-mac-app.sh` builds `dist/Earendel-0.1.1.zip` (Earendel.app and Italian instructions).
- The first launch installs Docker Desktop and Ollama when they are absent, downloads `qwen3:4b` and `qwen3-embedding:4b`, and opens the browser.
- A new account's email and password are shown once. They are also saved in `primo-accesso.txt`, mode 600.
- If Earendel is already running, the same double-click only opens the chat.
- macOS still asks for the computer password once, because installing Docker needs an administrator.

## 0.1.0 - 2026-09-22

Local chat on one Mac. Ollama runs natively. Open WebUI, Postgres, and Qdrant run in Docker.

- Accounts and chats live in Postgres and survive a container restart.
- Signup closes after the first admin account.
- Document vectors go to Qdrant. The embedding model is `qwen3-embedding:4b`.
- The default chat model is `qwen3:4b`, with context capped at 8192 tokens.
- `scripts/first-run.sh` installs Ollama if it is missing, downloads the two models, and starts the containers.
- Secrets and the `data/` directory stay out of git.
- No GitHub remote. Versioning is local, tagged `v0.1.0`.

- EAR-102 D01: require actual nonempty repairs, safely combine disjoint edits against one source hash, and acknowledge authenticated task activity closure after cleanup. Recovered Medium builds/packages, but native Snake turn/body-history fails; task and fresh/native acceptance remain open.
