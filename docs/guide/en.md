# Earendel user guide

For the Earendel 0.4.0 candidate. [Italian quick guide](italiano.md) · [Candidate notes and trial results](../releases/0.4.0.md)

Earendel is a local agent harness: it runs an assistant called Arc on your Mac. Use chat to ask questions, read documents,
build programs or change files in a project. Arc can show the commands it ran and their output.
Open the delivered file and tell Arc in the same chat if you want changes. Cloud models are optional.

Labels below are the ones the app shows in English. Where a label is given with its Italian name in
brackets, the English text was not checked on screen.

## Contents

1. [Install](#install)
2. [First start and model download](#first-start-and-model-download)
3. [The window](#the-window)
4. [Chat](#chat)
5. [Attachments](#attachments)
6. [Projects and delivered files](#projects-and-delivered-files)
7. [Routines](#routines)
8. [Memory](#memory)
9. [Cloud models and what leaves the Mac](#cloud-models-and-what-leaves-the-mac)
10. [Cloud consent per project](#cloud-consent-per-project)
11. [Languages](#languages)
12. [Privacy and your data](#privacy-and-your-data)
13. [Troubleshooting](#troubleshooting)
14. [Uninstall](#uninstall)

## Install

You need an Apple Silicon Mac running macOS 14 or later. This alpha was tried on macOS 27 on a
64 GB M2 Max. Allow about 48 GB of free disk on that configuration. Memory decides
which models stay loaded: see [Memory and models](#memory-and-models).

1. Download the ZIP and its matching `.sha256` file from the [RC5 release](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.5). In the download folder run `shasum -a 256 -c Earendel-0.4.0-rc.5.zip.sha256` and check for `OK`.
2. Open the ZIP and drag `Earendel.app` to Applications.
3. Open Earendel. If macOS reports a problem, keep the exact message for your report.

Earendel needs nothing else installed: the chat, the model engine (llama.cpp) and web search are
inside the app. Arc's projects use the tools already on your Mac, as your own terminal finds them.
When a job needs Node.js, Rust or Apple's command line tools and they are missing, Arc asks in the
chat whether to download them, and continues after the install. Python projects use your Mac's own
python3; on a Mac with no Python but Apple's, Arc offers Apple's command line tools first.

## First start and model download

The first start shows a setup screen with five steps: This Mac, the AI engine, Models, Your chat and
Web search. It needs the internet once, to download the models:

| Default chat slot | Model | Approximate download |
|---|---|---:|
| Light | Gemma 4 E4B with its MTP weights | 8.1 GB |
| Medium | Qwen3.8 27B | 29.0 GB |
| Heavy | Inkling 2 Mini | 27.8 GB |

Setup downloads Light, then the working model selected for the Mac, followed by models for documents
and images. Other chat models download when selected. The measured first start on the 64 GB Mac
downloaded 44.6 GB. Settings › Models shows the assignments and available alternatives.

The work window opens as soon as Arc Light is ready. The remaining setup downloads continue in the
background: the status bar shows the model, its percentage, speed and time left, with Pause and
Resume. A notification tells you when a model becomes usable.

If a step fails, the screen says what happened and offers Try again.

Then Arc introduces itself and asks a few questions: your name, an accent colour, the theme, the
window layout, whether to suggest connectors for apps you use, Arc's language, what you work on, your
projects folder and, if voice is available, reading aloud and dictation. Skip saves nothing. You can
see it again from Help › See the introduction again.

### Memory and models

The automatic plan uses the Mac’s memory to select the working model and, when there is room,
a second chat model. The same model can handle both routing and the job.

| Unified memory | Working model | Other resident chat model |
|---|---|---|
| 16–24 GB | Gemma 4 E4B | None |
| 32 GB | Gemma 4 12B | None |
| 36 and 48 GB | Gemma 4 12B | Gemma 4 E4B |
| 64 GB | Inkling 2 Mini | None |
| 96 GB and above | Inkling 2 Mini | Gemma 4 E4B |

The 64 GB configuration ran on a physical Mac. The other rows describe the engine’s automatic
plan. Changing model assignments or memory mode in Settings can change what loads.

### Change or remove a local model

1. Open **Settings › Models › On the Mac**. In the Arc Light, Medium or Heavy row, click **Change** beside the current model. Choose **Show in library** for the full list and memory and context figures. Models that exceed this Mac’s memory budget are grouped separately.
2. Select an installed alternative to assign it to the role. For a new download, check the size in the confirmation and choose **Download and use**. The download section shows progress and file verification. Arc switches the role once the download has been verified.
3. Open **On disk** to see catalog models and their status. **Remove from the Mac** asks for confirmation before deleting an optional download. If the role is using it, Arc returns to its own model. Removal waits for any ongoing work on that model to finish. Entries marked **Managed by Arc** have no removal action.

## The window

- **Sidebar**: New session (⌘N), Agents, Artifacts, Capabilities, Routines, then your sessions.
  Search finds a session by what was said in it. The filter menu groups by date or project, sorts,
  filters by state and shows archived sessions. Right-click a session to open, pin, archive, rename
  or delete it.
- **Tabs**: open sessions are tabs above the chat. ⌘W closes the tab, ⌃Tab and ⌃⇧Tab move between
  tabs.
- **Project panel**: the button at the right of the title bar (⌥⌘B) shows the session's project
  files, Arc's commands with Stop, and real terminals in the project folder (open one with +).
  ⌃⌘T shows or hides the terminal.
- **Status bar**: which models are ready, downloads, spending on cloud models, and «Data leaving the
  Mac for the cloud» while a cloud request is out.
- **Layouts**: Simple, Development (terminal across the bottom) and Focused, in Settings ›
  Appearance › Window. View › Simple / Advanced changes how much detail you see, not what
  Arc can do.
- **Quick Entry**: ⌃⌥Space from any app opens a small panel. Pick a new session or a recent one,
  write, press Return. The shortcut can be changed in Settings › General.
- **Settings** (⌘,): one window with a search field (⌘F). Export, Import and Reset are at the bottom
  of its sidebar; the export never contains keys or passwords.
- **Arc Activity**: what Arc did in every session, by project, with each step in plain words.
- **Agents**: Arc's subagents at work, each with Stop.
- **Capabilities**: Arc's tools, where each works, whether it needs the internet, and its state on
  this Mac.

## Chat

Write and press Return. Arc decides whether the request is a chat answer, a calculation, a question
about an attachment, or work on a project, and shows a status line while it works.

- **Project selector position** defaults to **Below**. Choose **Above** in Settings › Appearance › Chat to move it. Both layouts use the same routing and models.
- **Auto · Project** opens the project list. Choosing a project adds its reference to your draft. Auto lets Arc choose from the request.
- **Personal memory** can be toggled for this chat in +. The notebook appears when it is on. Turning it off keeps previously saved memories. Choose Tools in the same menu to see what is available.
- **Model**: the selector lists «On the Mac» (Arc Light, Arc Medium, Arc Heavy) and, once you turn
  them on, «In the cloud». Settings › Models shows the model assigned to each local slot.
- **Reasoning**: beside the model. Automatic, or a fixed level: Quick, Balanced, Accurate, Deep.
  Saved per chat; a new chat starts from your last choice.
- **Web search**: available in the + menu. Ask «search the web for…»: a status line shows each
  search and each page read, and the answer names its source. Without a network,
  a search already made is answered from the cache with its date.
- **Calculations** asked in words are computed and checked on the Mac, with the steps.
- **Stop** lets you interrupt the answer.
- Under each answer: copy, and details of the run.
- **Voice**: dictation in the chat and in Quick Entry, Italian and English; the spoken text goes in
  the field and is never sent by itself. Arc can answer aloud; speaking over it stops it. All on the
  Mac. macOS asks once for the microphone.

## Attachments

Use + › Attach a file from the Mac, drag a file on the chat, or attach a web page or another chat
from the same menu.

- **Text documents** up to about 160 KB (about 50,000 tokens) reach the model whole. Larger ones are
  searched, and the answer says it read only parts.
- Reading starts while you type the question. The first question on a long document still takes
  time: in our test a 118 KB text gave its first words after 88 seconds, the next question after 12.
- **Tables** (CSV, TSV): totals, sums, counts and averages are computed by Earendel over every row,
  by year and by column, then explained by Arc. «;», «,», tab and «|» separators and decimal commas
  are read as written.
- **PDF, Word, PowerPoint, Excel, notebooks**: their text is read, page by page, sheet by sheet.
- **Images** are seen by the vision model on the Mac.
- A follow-up question keeps the document; you do not need to attach it again.

## Projects and delivered files

Importing a folder creates a project copy for Arc to work in. With the default Open terminal,
commands run with your account’s file permissions and network access. Settings › Security offers
the fenced Protected and Ask modes.

**Start a project**
- Ask for a program in the chat («write a script that…»): Arc makes a new project.
- Or import a folder: Settings › Projects › Open…, then Import folder…. Earendel copies it and reads
  how to build, test and run it from its own files (Cargo.toml, package.json, pyproject.toml,
  Makefile and others). Recipe… shows that recipe and lets you change it.
- To work on an imported project, choose **Copy name for the chat** and paste the name with your request. Arc uses the request and its chat history to decide when to start a project job. Ask for follow-up edits in the same chat.

**While Arc works**
- Above the composer: the goal and the current step.
- Arc's plan heads the message; each change shows its diff.
- With Settings › Security › Command approval set to «Only risky» (Solo rischiosi) or «Always», a
  command waits for your card: Allow, Deny or always allow (Consenti sempre). The default is «Never».
- Arc may ask you a question with two or three options; «Let Arc decide» is first, and no answer
  counts as that.
- The Mac stays awake while Arc works (the display may still turn off).

**The delivery**
- The delivery reports the files produced, commands run and their results. Download the file,
  open it and try it with your own input. Ask for changes in the same chat.
- Each changed file shows as a card with lines added and removed. «Review or undo», or Undo this
  job… in the Projects window, brings the project back to before the job. It refuses, touching
  nothing, if a file was changed afterwards outside Arc.
- A notification announces the outcome; clicking it opens the chat.

**Requests that change nothing**
- «Run the tests and tell me if they pass» or «check that it builds» runs and reports. A failure
  comes with a proposed fix that is not applied.
- «Find where the CSV is read» reads the project and answers.

Job duration depends on the request, the selected model and the available memory.

## Routines

A routine is a request Arc repeats on a project.

1. Sidebar › Routines › New routine. Start from one of the templates or write your own.
2. Choose the project, the request and when: every day, Monday to Friday, one day a week, or every
   few hours, at a 24-hour time.
3. Save.

The list shows the next run, the last outcome and the history. Each routine can be run now, paused,
edited or deleted. Each run is a new session with the usual job reporting and notification. Runs
wait for any job in progress and go one at a time. A run missed while the Mac slept or Earendel was
closed runs once at the next start, marked as late. Routines are saved in the project
(`.earendel/routines.json`) and work offline.

## Memory

Arc keeps a short memory of you on the Memory page (sidebar).

- Say «remember that I prefer short commit messages»: Arc proposes an entry and says it waits for
  your confirmation. On the Memory page, under TO CONFIRM, choose Confirm or Delete.
- Add, edit (Return saves, Esc cancels) and delete entries on the same page. The page shows how many
  of the 1,500 characters are used.
- A switch decides whether models outside this Mac may read your memory.

## Cloud models and what leaves the Mac

Cloud models are off until you turn them on. With them off, nothing you write leaves the Mac for a
model.

**Turn them on**
1. Open Settings › Models › Cloud providers. In the published RC3, open Settings › Providers.
2. Turn on «Use cloud models».
3. For Anthropic, OpenAI or xAI: «Create a key…» opens the provider's key page; paste the key and
   save. The key goes to the macOS Keychain and nowhere else. Choose which models appear.
4. To use a ChatGPT Plus/Pro plan, open the ChatGPT account controls and choose Continue with ChatGPT. The plan's
   own limit applies instead of a dollar budget.
5. Set a daily budget: $1, $5, $20 or another amount.

Then pick a cloud model in the chat's selector. The chat header names the model and says that it
leaves the Mac.

**What leaves the Mac in a cloud chat**
- Your messages and the conversation, Arc's instructions, and the text of attached documents.
- Your memory entries only if you allowed it on the Memory page.
- With Settings › Security › «Hide secrets» on, secrets are hidden before a cloud model sees them.
- Images are described by the Mac's own vision model when a job looks at them.
- Every call writes one line to `~/Library/Application Support/Earendel/cloud-egress.jsonl`:
  provider, bytes, tokens, cost and request id. Never the content or the key.

**Costs and the budget**
- Measured: a short answer from Claude Haiku 5.5 about $0.0003; a web search answer $0.0012; a whole
  project job $0.0095.
- When the budget is spent, the key is missing or the provider fails before answering, Arc answers
  on the Mac and says why.
- A call whose provider reports no usage is estimated at the highest known price.

## Cloud consent per project

Select the cloud model in the chat. For a new empty project, Send authorizes that model to receive the request and files produced during that job. For an existing folder, review the path shown in the composer before sending. If admission refuses the selected provider or budget, the chat reports the reason.

Settings › Projects › Open… lets you inspect project folders and manage a standing cloud permission. Use it when you want to grant or withdraw continuing access to a folder. The chat can authorize a single job directly.

## Languages

Settings › General › Language / Language: Italiano, English, or Same as the Mac (the first of the
Mac's languages that is Italian or English, otherwise Italian).

The chat changes at once. Windows and menus change when Earendel restarts: press Restart now. Arc
answers in the language you write in. In English, some texts from Arc's work (job cards,
Capabilities rows, model badges, connectors) are still Italian.

## Privacy and your data

Earendel runs on your Mac. What goes out, and only then:

- **Model downloads** come from pinned Hugging Face files for the default chat models and from
  Ollama’s registry for the image and document models. The app runs them through its bundled engine.
- **Web search**: your search goes to DuckDuckGo (or to a SearXNG, Brave or Tavily you configure),
  and the pages Arc reads are fetched from their sites. Local and private addresses are never read.
- **Cloud models**: only when you turn them on, as described above.
- **Connectors** (GitHub, Linear, Jira and Confluence, Sentry, Notion): only when you connect one.
  Reads run at once; every write waits for your yes on that exact call.

Your data lives in `~/Library/Application Support/Earendel`: chats and documents (`open-webui/`),
projects, memory, settings, models (`models/`), logs and backups. Keys and tokens are in the macOS
Keychain.

**Backup**: Settings › Memory and backup (Memoria e copia) › Backup copies the chat, projects and
settings into an encrypted archive (AES-256-GCM) in `Earendel/backups`; the 14 newest are kept.
The key is `Earendel/backup.key`: without it an archive cannot be opened, so keep a copy of both if
you move to another Mac. Restoring is not yet in the app.

## Troubleshooting

**The setup stops at a step.** Read what the screen says and press Try again. If it stops at Models
saying the engine does not keep a model in memory, quit apps that use a lot of memory and
retry.

**Conversations from an older Earendel.** Earendel before 0.3.1 ran its chat in Docker. With Docker
Desktop running, the app stops the old chat container (`earendel-open-webui`) if it holds the
chat's port, starts its own chat, brings those conversations over and then turns the old container
off for good. If that fails, the old container stays stopped until the next start, which tries
again. Without Docker open, the
app says where the conversations are and offers to do it once Docker is up; nothing is lost.
Attached files and document vectors stay in the old install's folder. Earendel itself needs no
Docker.

**The chat does not start and the window names another program on port 47322.** Another program
holds the chat's port. Quit the program the window names and press Try again.

**The engine does not start.** Earendel tries local ports starting at 11434 and records the one it
uses in `~/Library/Application Support/Earendel/engine-port`. Check the setup error and the engine
logs listed below. Another program can use 11434 while Earendel uses the next available port.

**A note says Arc Heavy is waiting for memory.** Another model answers meanwhile. Heavy loads
by itself once there is room; quitting large apps makes room sooner.

**Answers are slow.** Check the Mac's swap (Activity Monitor › Memory). In our tests heavy swap made
a PDF question take 107 seconds. Quit apps you do not need. The first question on a long document
is always slower than the next.

**Arc ends without writing an answer.** The chat says so and how many tools ran. Ask again, or
rephrase. An answer stopped at its length limit says that it was interrupted as too long.

**A notification does not arrive.** Settings › Notifications › Test notification says what blocks
it, usually macOS's permission for Earendel.

**A shortcut does not work.** Settings › Shortcuts (Scorciatoie) shows every key and lets you change
it. The terminal is ⌃⌘T. Quick Entry refuses a combination macOS or another app already uses, and
says so.

**Something else.** Two tools help:
- Settings › Diagnostics › Verify Earendel…: a quick or extended self-test on synthetic files, with a
  report you can export. It needs Earendel visible on screen.
- Settings › Diagnostics › Export runtime diagnostics (24 hours)…: a file to send with a report.

Logs are in `~/Library/Application Support/Earendel`: `engine.log`, `engine/llama-server.log`
(with the five previous runs) and `open-webui.log`.

## Uninstall

1. Quit Earendel (⌘Q). The engine and the models stop within about 10 seconds.
2. Move `Earendel.app` from Applications to the Trash.
3. To remove your data too, move `~/Library/Application Support/Earendel` to the Trash. It holds your
   chats, projects, memory, backups and the downloaded models. Keep `backups/` and `backup.key`
   elsewhere first if you may want them.
4. Settings: `~/Library/Preferences/com.formray.earendel.plist`.
5. Keys: in Keychain Access, search for `it.formray.earendel` and delete the entries for cloud keys
   (`it.formray.earendel.cloud`) and connectors (`it.formray.earendel.connector`).
6. If you used developer scripts from the source, check `~/Library/LaunchAgents` for files starting
   with `com.formray.earendel`.

Removing the Earendel support folder also removes the imported project copies. Your original folders remain in their original locations.
