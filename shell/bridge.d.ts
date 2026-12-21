// The one bridge between the Tauri shell and the web UI (0.6.0). One module, typed here; nothing else
// passes between the two. Two directions:
// - page → shell: `window.earendelShell`, defined by the shell before the page's own scripts, only on
//   the host's origin (http://127.0.0.1:<port>, http://localhost:<port>) and the shell's own pages
//   (tauri://localhost). In a plain browser it is undefined: the UI must work without it.
// - shell → page: `window.earendel`, defined by the page (6a owns the object; each area adds its own
//   receiver), plus `earendel:*` DOM events for streams.
// Members marked «built» exist in the shell today (shell/app/src/{main,bridge,menu}.rs); the others are
// agreed with the UI sessions (rows of docs/0.5.0/native-app-inventory.md in brackets) and built next.
// Source of truth for names: this file. A change here is agreed with the session that uses it.

export interface ShellInfo {
  version: string;
  platform: "macos";
  /** The host's origin, e.g. "http://127.0.0.1:47321". */
  host: string;
  /** Where the page was loaded from: "host", "placeholder" or "override". */
  chat: string | null;
  /** The person's home folder (show paths under it as `~/…`; gap C.3). */
  home: string;
  /** Read Aloud's voice is in the app (`Resources/voice/voice.json`): the presentation's voice step
   * shows only then, as in the Swift app. False outside a bundle. */
  voice: boolean;
}

export interface PickOptions {
  multiple?: boolean;
  /** Folders instead of files. */
  directory?: boolean;
  title?: string;
  /** Folder the panel opens in. */
  start?: string;
  /** e.g. [{ name: "GGUF model", extensions: ["gguf"] }]. */
  filters?: { name: string; extensions: string[] }[];
}

export interface SaveOptions {
  title?: string;
  defaultName: string;
  filters?: { name: string; extensions: string[] }[];
  /** UTF-8 text written to the chosen file. */
  text: string;
  /** Where the panel opens: the Downloads folder (a chat's export, as 0.5's downloads); else the Mac's last folder. */
  start?: "downloads";
}

export interface Rect { x: number; y: number; width: number; height: number }

/** What the native browser view reports (N6.3). */
export interface BrowserState {
  url: string;
  title: string;
  canGoBack: boolean;
  canGoForward: boolean;
  loading: boolean;
}

/** «built» The native browser web view placed over the Browser panel (6c draws the panel and its toolbar):
 * a second web view in the main window (shell/app/src/browser.rs), on the Swift app's own data store (cookies
 * and storage kept between launches, apart from the chat's). Only http and https open; a link that asks for a
 * new window opens in the same view; mailto: and other schemes go to the Mac. `console: true` makes an
 * isolated view (nothing kept) whose console lines and uncaught errors come as `earendel:browser-console`;
 * opening the other kind replaces the view and reports the old one closed. */
export interface ShellBrowser {
  /** Opens a URL; `console: true` is the isolated preview with console lines (N6.4, N8.6). */
  open(url: string, options?: { console?: boolean }): Promise<void>;
  /** A delivered HTML attachment shown as a page (ChatBrowser.openAttachment). */
  openHtml(html: string, name: string): Promise<void>;
  back(): Promise<void>;
  forward(): Promise<void>;
  reload(): Promise<void>;
  close(): Promise<void>;
  /** Where the view sits, in CSS pixels of the page (getBoundingClientRect: WebKit's already include the
   * body's zoom, so the interface scale needs nothing more); null hides it (panel tab hidden). */
  setBounds(rect: Rect | null): Promise<void>;
  /** «built» Imports the cookies of Chrome or Brave into this view's store (N6.5, the Swift app's import):
   * the shell asks the person first in a sheet (which browser, `domain` only or every site), macOS asks for
   * the «… Safe Storage» Keychain item, expired cookies are left out, an open page reloads. Resolves with the
   * count; rejects when the person cancels, the browser is not on this Mac or the Keychain refuses. */
  importCookies(browser: "chrome" | "brave", domain?: string): Promise<number>;
}

/** Why `setShortcuts` refused a map: `id` is the entry, `other` the shortcut that already has the key. */
export interface ShortcutRefusal {
  id: string;
  reason: "unknown-id" | "invalid" | "no-modifier" | "taken" | "quick-entry" | "system" | "unwritable";
  other?: string;
}

export interface EarendelShell {
  readonly version: string;
  readonly platform: "macos";
  /** «built» The chat's session token, read from the file at each call. */
  token(): Promise<string>;
  /** «built» */
  info(): Promise<ShellInfo>;
  /** «built» The native open panel as a sheet; absolute paths, [] when
   * cancelled (N8.3, N12.14, N12.16, N12.22, N11.4). */
  pickFiles(options?: PickOptions): Promise<string[]>;
  /** «built» The native save panel; resolves with the path written, or null when cancelled (N12.6). */
  saveFile(options: SaveOptions): Promise<string | null>;
  /** «built» Save As for an attachment. Only the native panel picks a path. Cancelling returns null. */
  saveAttachment(id: string): Promise<"saved" | "exists" | null>;
  /** «built» Shows the file or folder in Finder; rejects when it does not exist (N5.3, N6.9). */
  revealInFinder(path: string): Promise<void>;
  /** «built» Opens the file with its default app (N5.3, N6.9). */
  openPath(path: string): Promise<void>;
  /** «built» Quick Look of a file (N6.9). */
  quickLook(path: string): Promise<void>;
  /** «built» http, https and mailto only. */
  openExternal(url: string): Promise<void>;
  /** «built» The page's own system notification; a click brings the window to the front and calls
   * `window.earendel.command("open-conversation", conversation)` (N10.2). Arc's own notifications
   * (a job's end, an approval, a question) are posted by the shell itself from the host's app stream
   * under the switches below (N10.1): the page does not post them. */
  notify(n: { title: string; body?: string; conversation?: string }): Promise<void>;
  /** «built» Whether macOS lets Earendel notify (N10.3); never shows the system prompt. */
  notificationPermission(): Promise<"granted" | "denied" | "not-determined">;
  /** «built» System Settings › Notifications at Earendel. */
  openNotificationSettings(): Promise<void>;
  /** «built» Whether macOS lets Earendel use other apps (Accessibility) and see the screen (Screen Recording),
   * for Arc's use_app; never shows a dialog. */
  appPermissions(): Promise<{ accessibility: boolean; screen_recording: boolean }>;
  /** «built» Asks macOS for what is missing from the app itself (its dialogs add Earendel to both lists),
   * then opens System Settings at the first one still missing. The shell also asks by itself when a job
   * needs use_app and a permission is missing (2026-12-10). */
  askAppPermissions(): Promise<{ accessibility: boolean; screen_recording: boolean }>;
  /** «built» (shape proposed to 6b) The person's switches (Settings › Notifications: the main one and one
   * per kind; today's keys notifyWhenArcFinishes and EarendelNotify.*). Call at start and on every change;
   * the shell keeps a copy with today's defaults (on; approval and needsAnswer off). With a 1.21 host the
   * shell also reads them from `/preferences` when the stream connects and on every `preferences.updated`:
   * not needed with a 1.21 host: 6b's page no longer calls it (7a7849a75). A call still sets the shell's
   * copy until the host's next change. */
  setNotificationPrefs(p: { enabled: boolean; approval: boolean; needsAnswer: boolean; replyReady: boolean; failed: boolean; background: boolean }): Promise<void>;
  /** «built» (shape proposed to 6b) «Test notification» as today (`postTest`): asks macOS when never asked,
   * reads the alert style, sends the test notice and checks it reached the Notification Centre. `text` is
   * the sentence to show, in the app's language; `reason` macOS's own words for `failed`. */
  testNotification(): Promise<{ result: "shown" | "denied" | "silent" | "not-delivered" | "failed"; text: string; reason?: string }>;
  /** «built» Installed font families; `monospaced` for code and terminal (Nerd Fonts first) (N12.8, N6.16). */
  fonts(options?: { monospaced?: boolean }): Promise<string[]>;
  /** «built» Keeps the Mac awake (N3.7); the page calls it from the setting and while Arc works. */
  keepAwake(on: boolean): Promise<void>;
  /** «built» Relaunches the app after the quit sequence, e.g. after a language change (N12.2). */
  relaunch(): Promise<void>;
  /** «built» Runs setup again after a failure (the setup page's Try again, N11.1); the shell then sends
   * the new run's lines from the start. Refused from the host's page (http): only the setup page asks it. */
  retrySetup(): Promise<void>;
  /** «built» Opens the chat while setup keeps downloading the models (the setup page's «Enter now»,
   * founder 2026-12-07); setup's end then leaves the open chat alone. Refused from the host's page. */
  enterNow(): Promise<void>;
  /** «built» The banner over the chat now (N3.6), null when none: for a page that loads after it was
   * raised. Changes come as `earendel:services`. The shell decides everything (when, what restarts). */
  services(): Promise<ServiceBanner | null>;
  /** «built» The banner's button was pressed: the shell reloads the chat, restarts the services or tries
   * again, from what it knows now (N3.6; replaces the proposed `restartServices`). */
  servicePressed(): Promise<void>;
  /** «built» Menu shortcuts the person changed: id → accelerator ("CmdOrCtrl+Shift+N"), "" for none;
   * a missing id keeps its default. Ids are the Swift app's (newSession, closeTab, settings, panelFiles,
   * zoomIn, toggleWrap, help, dictation…; list and defaults in shell/core/src/shortcuts.rs `DEFAULTS`)
   * plus attachFiles (⌘O), stop (⌘.) and reload (⌘R) (N1.25). */
  shortcuts(): Promise<Record<string, string>>;
  /** «built» Stores the whole map and rebuilds the menus; rejects with a `ShortcutRefusal` and stores
   * nothing when one entry cannot be used. Also writes it to the host's `/preferences` EarendelShortcuts
   * in the Swift app's form (key codes, the page never handles them); a change there from any client
   * reaches the menus through `preferences.updated`. Function keys F1-F20, as on a Mac. */
  setShortcuts(map: Record<string, string>): Promise<void>;
  /** «built» A shortcut recorder starts (`true`) or stops (`false`) listening (Settings › Shortcuts,
   * Quick Entry's key, the dictation key). While any listens the menus carry no keys, so every
   * combination reaches the recorder; Quick Entry's global key will be off too (Swift's pause, D-063).
   * Calls are counted (two starts need two stops); a page that loads again listens to nothing.
   * The recorder must still call `preventDefault()` on the key it records: it stops right after, and
   * WebKit offers an unhandled key to the menu only once the page has seen it, when the keys are back. */
  recordingShortcut(on: boolean): Promise<void>;
  /** «built» The interface scale in percent: 90, 100, 110, 125, 150 or 175 (View › Zoom, N12.7): the host's
   * `/preferences` EarendelInterfaceScale, 110 when unset or unreadable. One scale, the page's (2026-12-04): the
   * webview's own zoom stays at 1, and View › Zoom In / Out / Actual Size (⌘+ ⌘− ⌘0, Actual Size = 110) step this
   * preference, so the page draws the change on `preferences.updated` as for Settings › Appearance. */
  zoom(): Promise<number>;
  /** «built» Sets it in `/preferences`; rejects for any other value or when the host refuses. Also sent as
   * `earendel:zoom`. Settings can PATCH `/preferences` itself instead: the result is the same. */
  setZoom(percent: number): Promise<void>;
  /** «built» Quick Entry from any app and its keys (N9.1, N9.3, N9.4): `shortcut` and `dictationShortcut` in
   * the host's form ("control+option+49"; "" is ⌃⌥Space). The shell registers the global key (Carbon, as the
   * Swift app did) or turns it off. Refused, with nothing changed and the previous key still active, when
   * the key is Esc, has no ⌘, ⌃ or ⌥ (function keys alone are fine), is macOS's own (System Settings ›
   * Keyboard › Shortcuts), one of the menus' keys, or another app's: `conflict` is the sentence to show,
   * in the app's language; `{ok: false}` without it for a value that is not a shortcut. Turning it off
   * always works. The page stores `EarendelQuickEntryEnabled` / `EarendelQuickEntryShortcut` in
   * `/preferences` after `ok`; at launch the shell registers what `/preferences` holds. The panel is the
   * shell's own (a small window over every app: a field, the session, Return, Esc); it sends through the
   * host's v1 chat (a new session takes Arc's defaults) and then gives the page `open-conversation`. */
  setQuickEntry(q: { enabled: boolean; shortcut: string; dictationShortcut?: string }): Promise<{ ok: boolean; conflict?: string }>;
  /** «built» Settings › Memory and backup › Back up now (N12.27): the shell asks in a sheet as the Swift
   * app did (what is copied, what is not: `earendel-setup backup left-out`, the latest copy), then runs
   * `earendel-setup backup native` (it can take minutes: show «Copying…» / «Copia in corso…» meanwhile).
   * Resolves null when the person said no; else `title` and `detail` in the app's language for the page
   * to show («Backup finished: <name>», files not copied, or setup's reason), `path` the archive. Rejects
   * while another sheet, backup or restore is open, or outside a bundle without a setup program. */
  backup(): Promise<{ ok: boolean; title: string; detail: string; path: string | null } | null>;
  /** «built» Settings › Memory and backup › Restore (N12.27): native from start to end, because setup
   * stops the host and the chat under the page: the panel (the copies' folder), a 0.3.0 `.tar.gpg`
   * explained, the question (with «Arc is still working» when it is), the key of another Mac when the
   * copy needs it, and the outcome. Resolves "cancelled", "failed" (the shell told the person why; the
   * services come back) or "restored" (the app then quits and opens again on the copy). Show
   * «Restoring…» / «Ripristino in corso…» while it is pending. Rejects as `backup` does. */
  restoreBackup(): Promise<"cancelled" | "failed" | "restored">;
  /** «built» The newest copy's file name in `~/Library/Application Support/Earendel/backups`
   * (`.earendel-backup` or `.gpg`, newest modification), null when there is none: «Latest copy: <name>»
   * / «No copy yet.», read on open and after `backup()` ends. `backup()`'s question says it too. */
  latestBackup(): Promise<string | null>;
  /** «built» Settings › Diagnostics › Export (N12.28): a save panel («Earendel-runtime-<UTC time>.zip»,
   * the Swift panel's line), then `earendel-host diagnostics export --destination …` writes the last 24
   * hours of runtime diagnostics (partial and cancelled requests included; no conversations or
   * documents). Resolves null when the person cancelled, `{ok: false}` when the host could not write it
   * (the Swift app then said «Export failed» / «Check the folder's space and permissions, then try again.
   * The previous file was not replaced.»; on success «Diagnostics exported» / «Local archive saved. You
   * can inspect it before sharing.»: the page says these). */
  exportDiagnostics(): Promise<{ ok: boolean; path: string } | null>;
  /** «built» Verification › Show report (N13.1, gap V.1): opens the run's `LEGGIMI.txt` from
   * `~/Library/Application Support/Earendel/Verification/<runId>/` with its default app. Resolves false
   * when that run has no readable report; rejects for an id that is not 32 lowercase hex digits. */
  openVerificationReport(runId: string): Promise<boolean>;
  /** «built» Verification › Export report (N13.1, gap V.1): a save panel («Earendel-verifica-<8>.zip»),
   * then `earendel-host verification export --run-id … --destination …` writes the archive (results,
   * cases.csv, LEGGIMI.txt and the run's diagnostics; no conversations or documents). Resolves null when
   * the person cancelled, `{ok: false}` when the host could not write it (the Swift app then said
   * «Export failed» / «Choose a writable folder and try again»; on success «Report exported» / «Local
   * archive saved. You can inspect it before sharing.»: the page says these). Rejects for a bad id. */
  exportVerification(runId: string): Promise<{ ok: boolean; path: string } | null>;
  /** «built» Verification › Free memory (N13.2): the engine's `POST /earendel/models/unload-idle`,
   * sent by the shell (the page cannot reach the engine). Rejects when the engine does not answer. */
  freeMemory(): Promise<{ status: number; answer: unknown }>;
  /** «built» Connected apps (MCP / ACP clients, N12.25): approving, revoking and binding stay native (the
   * host refuses them from any page, 403 `origin`). The page lists clients with `GET /earendel/clients`
   * (the chat's session) and calls this from its buttons: the shell reads the client from the host's own
   * list with its key, asks in a sheet with the host's name, kind and pairing code (never the page's
   * `name`, which is only logged when it differs) and answers the host with the key. Resolves true when
   * done, false when the person said no or the host does not know the id. Rejects for an id that is
   * not letters, digits, `-` or `_`, an action other than approve/revoke, while another sheet is open,
   * or when the host was not started by the shell. New requests are asked by the shell itself (every
   * 5 s, as the Swift app did): the page only sees them change state in its list. Built on chat
   * protocol 1.15 (S2's 901e0a199). */
  manageClient(action: "approve" | "revoke", clientId: string, name: string): Promise<boolean>;
  /** «built» Apps and tools found on the Mac, only after the person said yes (N11.5): app names in /Applications,
   * /Applications/Utilities and ~/Applications without `.app`, sorted; which of git, gh and docker are installed. */
  scanMac(): Promise<{ apps: string[]; tools: string[] }>;
  /** «built» Loosening Arc's limits (more always-allowed commands, a lower terminal level, less strict
   * approval) is confirmed by the person in a native dialog (N12.31, agreed with session 2). The page
   * sends its PATCH as usual; the host applies a tightening at once (200) and holds a loosening, answering
   * 409 `{error: {code: "needs_confirmation"}, change_id, expires_at}`. The page then calls this: the shell reads the held
   * change from the host with its in-memory key, shows the host's own description (never the page's),
   * and on yes confirms it to the host. Resolves true when applied, false when the person declined or the
   * change expired (one use, 2 minutes). It guards against a page, not against the model's own commands
   * at the open terminal level (the Protected level is for that).
   * Built on chat protocol 1.15.0 (§4.6): the shell starts `earendel-host` itself with a per-launch key
   * on fd 3 and never opens the chat on a host it did not start. Rejects for an id that is not letters,
   * digits, `-` or `_`, while another confirmation is open, when the host was not started by the shell
   * (development with a stand-in) or refuses the key. */
  confirmChange(changeId: string): Promise<boolean>;
  browser: ShellBrowser;
}

/** Menu commands (shell → page): `window.earendel.command(id, arg?)`, else the `earendel:menu` event.
 * The page decides what each does. */
export type MenuCommand =
  | "new-chat" // ⌘N
  | "stop" // ⌘.
  | "close-tab" // ⌘W
  | "rename-session"
  | "delete-session"
  | "next-tab" // ⌃⇥
  | "previous-tab" // ⌃⇧⇥
  | "simple-view" // ⌘1
  | "advanced-view" // ⌘2
  | "settings" // ⌘, ; arg: a Settings item id from the Earendel menu ("backup", "cloud", …: the page opens its section and inner page), or a section id
  | "find" // ⌘F; the page decides by focus (conversation search or the editor's find)
  | "toggle-sidebar" // ⌃⌘S
  | "toggle-panel" // ⌥⌘B
  | "toggle-terminal" // ⌃⌘T
  | "panel" // ⌥⌘1…5; arg: "changes" | "browser" | "files" | "terminal" | "background"
  | "appearance" // arg: "system" | "light" | "dark"
  | "editor-find-next" // ⌘G
  | "editor-find-previous" // ⇧⌘G
  | "editor-go-to-line" // ⌘L
  | "editor-wrap" // ⌥⌘Z
  | "open-conversation" // arg: conversation id (notification click, Quick Entry)
  | "onboarding" // Help › Replay the presentation; Settings › redo it
  | "help"; // ⌘?

/** The line over the chat while a service behind it is down or being restarted (N3.6): the Swift
 * app's ServiceBanner. `text` is in the app's language; `buttonTitle` too («Reload the chat», «Restart
 * services», «Try again»); `busy` shows a spinner. The button calls `servicePressed()`. */
export interface ServiceBanner {
  text: string;
  button: "reloadChat" | "restartServices" | "retry" | null;
  buttonTitle: string | null;
  busy: boolean;
}

declare global {
  interface Window {
    earendelShell?: EarendelShell;
    earendel?: {
      command?(id: MenuCommand, arg?: string): void;
      /** First start (6d's setup page, served by the shell from Resources/chat-ui before the host
       * runs): every stdout line of `earendel-setup setup-runner`, raw ("EARENDEL_SETUP {json}",
       * "EARENDEL_MODEL …", "EARENDEL_HEARTBEAT …", "EARENDEL_DETAIL …", "EARENDEL_DIAGNOSTIC …"), then
       * ":exit <code>", then the shell's own "EARENDEL_SHELL {json}" lines while it waits for the host
       * (`{state, reason?}`: host-down, not-answering, no-token, waiting with the host's reason, ready,
       * or gave-up with the reason the person reads when the shell stops waiting; then the page shows
       * Try again → `earendelShell.retrySetup()`). On ready, and as soon as the host answers even with a reason (waiting: no model, engine down, as the
       * Swift app opens the chat once it answers), the shell opens the host's page, which shows what is
       * missing. Heartbeats are not replayed on reload, and a step line replaces the previous line of the
       * same stage and phase in the replay. Retry: `earendelShell.retrySetup()`. */
      setup?(line: string): void;
      /** «built» Asked before the app quits, not on Restart now (N6.11, Swift `quitAlert`): the page asks its
       * own question when it has one (unsaved editor files; with `running`, it also says, as Swift does, that
       * the running job stops). Resolve "quit" (the person went on: the shell asks nothing more), "cancel"
       * (stay), or "ask" (nothing of the page's own: the shell asks «Arc is still working» itself when work
       * runs). The older boolean shape still works: false cancels, true is "ask". It must start within 2 s;
       * then the shell waits as long as the person takes. */
      beforeQuit?(o: { running: boolean }): Promise<"quit" | "cancel" | "ask" | boolean>;
    };
  }
  interface WindowEventMap {
    /** A menu item or its shortcut, when the page has no `earendel.command`. */
    "earendel:menu": CustomEvent<{ id: MenuCommand; arg?: string }>;
    /** File → Attach Files… (⌘O) asks the composer to open its own file picker. */
    "earendel:pick-files": CustomEvent<null>;
    /** A drop inside the conversation supplies the actual files to the composer. */
    "earendel:files": CustomEvent<File[]>;
    /** The interface scale changed through the shell (View › Zoom or `setZoom`), after the host stored it;
     * `preferences.updated` carries it too. */
    "earendel:zoom": CustomEvent<{ percent: number }>;
    /** «built» The services banner (N3.6): show it, or null to hide it. */
    "earendel:services": CustomEvent<ServiceBanner | null>;
    /** A download the web view saved into ~/Downloads. */
    "earendel:download": CustomEvent<{ url: string; success: boolean }>;
    /** The native browser view's state (after every navigation). */
    "earendel:browser": CustomEvent<BrowserState>;
    /** The native browser view closed (the page's `close()`, the person, or a new `open` replacing a
     * preview): its last URL, so the page can stop what served it (artifacts' live preview). */
    "earendel:browser-closed": CustomEvent<{ url: string }>;
    /** A console line of the preview opened with `console: true`. */
    "earendel:browser-console": CustomEvent<{ level: string; text: string }>;
  }
}

// Notes for the UI:
// - Setup page (6d): with a built chat in Resources/chat-ui the window opens first on
//   earendel://localhost/earendel/chat/index.html#/setup, served by the shell (same files and paths as the
//   host serves), so it shows before the host runs; `earendelShell` is defined there too. While it shows,
//   menu commands are dropped, not held for the chat (the app's page has no host behind it). Lines sent before
//   `window.earendel.setup` exists wait in the shell's queue; the page's `setup` must keep lines that
//   arrive before its screen subscribes. On each load of the setup page (⌘R) the shell replays the run.
// - Loading (contract 1.1.0 §2.1): the shell asks POST /session/ticket with the bearer header and loads
//   http://127.0.0.1:<port><path>; the host sets the cookie and redirects to /earendel/chat/.
// - Title bar: no system title bar. The page's top 52 points are the title bar: mark it
//   `data-tauri-drag-region` and leave its first 92 points free for the traffic lights.
// - Typing reaches the page as written: smart dashes and quotes are off in the web view.
// - Drag-and-drop and <input type=file> are the web view's own: the page gets File objects.
// - Links: another origin, window.open or target=_blank open in the default browser.
// - Zoom (⌘= ⌘- ⌘0), Reload (⌘R), Edit (undo, cut, copy, paste, select all) and Quit are the shell's.
// - Copy path: the web clipboard is enough; no bridge call.
