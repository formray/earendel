# 0.6.0 shell: the checks that need full-screen control

These checks run on the trunk's signed build, with Giuseppe at the Mac. He gives «Consenti» for full-screen
control at that moment, not before. The background tools cannot do them. They cannot type into the shell's
web view, and they cannot press any key (LEARNINGS 2026-12-05). There is no model inference in any of
these checks.

Prepare a local page: `python3 -m http.server 47498 --bind 127.0.0.1`, serving `a.html` (red frame, title
«Pagina A», a link to `b.html`) and `b.html` (green frame, title «Pagina B»). Watch the shell's stderr log
throughout. It never shows a cookie value or a password.

## 1. Quick Entry: ⌃⌥K, typing, sending

| Step | What is done | What must be seen |
|---|---|---|
| 1.1 | Settings › General › Quick Entry: switch on, record ⌃⌥K (click the field, press the keys). | The field shows ⌃⌥K. The log shows «control+option+40 registered (status 0)». |
| 1.2 | Record ⌥⌘Space. | It is refused with «⌥⌘Spazio è già una scorciatoia di macOS…» and ⌃⌥K stays. |
| 1.3 | Record a key of the shell's own menu (e.g. ⇧⌘N). | It is refused with the menu entry's name and ⌃⌥K stays. |
| 1.4 | In Finder (Earendel in the background), press ⌃⌥K. | The log shows «shortcut pressed». A 640×156 panel opens on the screen with the pointer, centred, near the top, above every window. It shows the new-session choice, the recent sessions (up to 8) and an empty field with the focus. |
| 1.5 | Press ⌃⌥K again. | The panel closes and Finder is the active app again. |
| 1.6 | Open it, type «Ciao dal pannello», Esc. | The panel closes. Opening it again shows the text still there. |
| 1.7 | Open it, choose «new session», press Enter. | The ticker runs, then the panel hides. The main window opens the new conversation, with the message as the person's first turn. The engine is stopped or fake, so the conversation shows the usual «model engine isn't running» line, not a crash. |
| 1.8 | Open it, choose a recent session, send «secondo». | That conversation opens with «secondo» at the end. |
| 1.9 | With the host stopped (or the services banner up), send. | The panel stays open with the text and a line that says why. No double send. |
| 1.10 | Switch Quick Entry off in Settings and press ⌃⌥K. | Nothing opens and no «shortcut pressed» line appears. Switching it on again brings ⌃⌥K back. |
| 1.11 | Record the dictation key and press it. | It is stored. The microphone is not shown in this shell (known difference, no inference). |

Watch for, and write down if it happens: on opening, the panel makes Earendel active. Note whether the main
window comes to the front with it, because the Swift panel did not activate.

## 2. Browser view on screen

| Step | What is done | What must be seen |
|---|---|---|
| 2.1 | View › Panel: Browser. Type `127.0.0.1:47498/a.html` in the address field, Return. | The red frame fills the panel's page area exactly, with no gap and no overlap with the toolbar or the chat. The address shows the URL and the tab shows «Pagina A». |
| 2.2 | Click «vai a B». | The green page appears, ← is enabled, the title is «Pagina B». |
| 2.3 | ← then →. | A, then B. The arrows enable and disable as in any browser. |
| 2.4 | ↻ | The same page reloads. |
| 2.5 | Drag the divider between chat and panel; resize the window; View › Zoom in and out. | The view follows the panel's rectangle at every size and scale, never drawn over the chat. |
| 2.6 | Switch the panel tab to Files, then back to Browser. | The view hides and comes back on the same page. |
| 2.7 | ✕ | The view goes away and the page hears `earendel:browser-closed`. |
| 2.8 | In a chat with a delivered HTML file, open it in the Browser. | The page runs (script included). ↻ plays it again. |
| 2.9 | Artifacts › a preview with `console.log` (opened with `console: true`). | Its console lines reach the page's console list. Cookies of the normal view are not visible there. |
| 2.10 | Quit and relaunch, then open the Browser. | A cookie set by a site in 2.x is still there (the Swift app's store). |

## 3. importCookies (N6.5)

Fixture: no real cookie of Giuseppe's is touched. In Chrome, open `http://127.0.0.1:47498/a.html` and run
`document.cookie = "session=abc123; max-age=86400"` in its console (not HttpOnly). Quit Chrome so the cookie
reaches its database on disk. Check the row with
`sqlite3 ~/Library/Application\ Support/Google/Chrome/Default/Cookies "select host_key,name from cookies where host_key='127.0.0.1'"`.
Use a copy if Chrome keeps it locked.

| Step | What is done | What must be seen |
|---|---|---|
| 3.1 | Browser on `127.0.0.1:47498/a.html`. Toolbar «…» › Import cookies from Chrome › «Only 127.0.0.1». | A sheet over the main window: «Importa i cookie da Google Chrome», «solo i cookie di 127.0.0.1», «Importa» and «Annulla». |
| 3.2 | «Importa» | The macOS Keychain prompt for «Chrome Safe Storage» appears. Giuseppe answers «Consenti». |
| 3.3 | Right after | The panel says «1 cookies imported.». The view reloads. In the console of a preview of the same origin, or with a page that prints `document.cookie`, `session=abc123` is visible. The log shows «1 cookies imported from Google Chrome (127.0.0.1)» and no value. |
| 3.4 | Import again, «Annulla» in the sheet. | «The cookies were not imported.» No Keychain prompt. The log says the person did not import. |
| 3.5 | Import again, «Rifiuta» in the Keychain prompt. | «The cookies were not imported.» The log says the Keychain item could not be read. |
| 3.6 | Import cookies from Brave (Brave absent on this Mac). | «The cookies were not imported.» and no sheet. The log says Brave is not on this Mac. |
| 3.7 | Close the Browser. Import from Chrome «Every site», then open `127.0.0.1:47498/a.html`. | The count covers every live cookie. The cookie is there on the first load, because the import fills the store even with no view open. |
| 3.8 | With an Artifacts preview (console view) showing, import. | The count is right. The preview does not show the cookies (it is isolated), but the normal view does. This case did not exist in the Swift app. |

Differences from the Swift import, reported to the trunk (6c's page), not fixed here:
- In Swift the person typed any site, prefilled with the open page's host. The page offers only the open site
  or every site.
- Swift listed only the browsers on the Mac. The page always shows Chrome and Brave, and an absent one
  rejects.
- Swift said «Portachiavi non disponibile» when the Keychain refused. The page has one failure text for every
  case.

## 3b. Keys and the Edit menu (checklist-050 §9, §8.2)

Background control cannot press keys, and the Edit actions need the app in front (LEARNINGS 2026-12-05). With the
0.6 window in front, on a chat with text in the composer, press each default key once and see its effect:
- **9.1–9.3:** ⌘, (Settings), ⌘H, then the Dock icon, ⌘Q last of all. Then ⌘Z ⌘⇧Z ⌘X ⌘C ⌘V ⌘A in the composer.
  Save the clipboard first and put it back after: ⌘X and ⌘C replace it.
- **9.4:** ⌘F ⌘G ⌘⇧G ⌘L in the Files editor, on a file of the test project.
- **9.5–9.8:** ⌘N, ⌘W, ⌃⇥ and ⌃⇧⇥ (with two tabs), ⌘1 and ⌘2, ⌃⌘S, ⌥⌘B, ⌃⌘T, ⌥⌘1…⌥⌘5.
- **9.9:** ⌘=, ⌘− and ⌘0. The menu shows Zoom In as ⌘* on the Italian layout, where 0.5 shows ⌘=. Press ⌘= and ⌘+
  and record which zooms.
- **9.10–9.13:** ⌥⌘Z in Files, ⌘M, ⌘? (shown as ⌘⇧' on the Italian layout), ⌘D in Quick Entry.
- **9.14:** ⌃⌥Space from another app (§1 covers the panel).
- **9.15:** ⌘K opens Search chats.
Do the whole list in English, then again in Italian.

## 3c. Still to try on screen (after the 2026-12-05 slot)

Run only one 0.6 copy: every copy registers ⌃⌥Space, and one press opens all their panels.
- Zoom In by ⌘= and by ⌘+ (Help ⌘?, Quit and Keep Windows ⌥⌘Q with ⌥ held), on «Italian - Pro».
- Quick Entry over a hidden Earendel (⌘H, then ⌃⌥Space): the panel alone; Esc leaves Earendel hidden; a send shows
  the main window with the conversation.
- Recording ⌃⌥K (1.1–1.3), then 1.5, 1.6, 1.8.
- Browser view (§2), cookie import (§3).
- ⌘W, ⌃⇥ and ⌃⇧⇥ with two tabs, ⌥⌘Z and the Files keys (9.4, 9.10), ⌘D in Quick Entry.
- The whole of §3b again in Italian.

## 4. Measurements against 0.5.0

Never on `/Applications/Earendel.app` or Giuseppe's real profile, which holds private chats (coordinator,
2026-12-05).

**Isolation:** three variables together, all on the test home (its `models` linked inside), plus a bundle id of
its own for any copy that keeps an installed app's id.
- **The variables:** `HOME`, `CFFIXED_USER_HOME` and `EARENDEL_SUPPORT_DIR`.
- **`HOME` alone:** the 0.5.0's `scripts/mac-setup.sh` fixes `SUPPORT="${HOME}/Library/Application Support/Earendel"`,
  and the 0.6 shell gives setup `EARENDEL_ROOT` from `HOME`. But the Swift app still rewrites `language` and
  `onboarding-seen` in the real home (coordinator, rc.1).
- **WebKit, Caches, HTTPStorages:** without `CFFIXED_USER_HOME` they go to the real `~/Library` under the bundle
  id. With it they went under the test home (0.6 Dev Shell, 2026-12-05).
- **Preferences:** `CFFIXED_USER_HOME` does not redirect them. UserDefaults go through cfprefsd to the real
  `~/Library/Preferences/<id>.plist`.
  - An rc.1 copy with id `com.formray.earendel`, run with all three variables, rewrote Giuseppe's real
    `com.formray.earendel.plist` twice: an empty tab, then two test chats that exist only in the test home
    (coordinator, 2026-12-05, 20:12 and 20:15). The test home had no `Library/Preferences` at all.
  - So **a copy that keeps an installed app's id gets its own id**: set `CFBundleIdentifier` in its `Info.plist`
    (e.g. `com.formray.earendel.measure050`), then re-sign ad hoc with `codesign --force --deep -s -`.
  - Do the same for the 0.6 signed build's copy (`com.formray.earendel.measure060`), so the shell's real domain
    stays clean for when Giuseppe installs it, and both copies have the same signature kind.
  - The 0.6 Dev Shell's earlier pass does not prove anything about preferences: it runs under its own id
    (`com.formray.earendel.shell.dev`), and wrote none in that run.

**0.6 only.** Also set `EARENDEL_SHELL_SWIFT_DOMAIN` to a test domain. Otherwise the carry-over reads Giuseppe's
real Swift preferences into the test data: they are private, and the two apps would not start from the same
settings.

**Ports.**
- The 0.5.0's host port 47321 is fixed in its code. So measure the 0.5.0 only when nothing else listens on
  47321, and after its launch check that the listener on 47321 is the copy's own host (its path in the `try-`
  folder). Otherwise the copy talks to the real host and its chats.
- The engine moves with `EARENDEL_ENGINE_PORT`.
- The 0.6 shell moves the host, the engine and the chat with `EARENDEL_SHELL_PORT`, `EARENDEL_ENGINE_PORT` and
  `EARENDEL_SHELL_CHAT_PORT`.

**Copies.**
- **0.5.0:** an APFS copy (`cp -c -R`) of `/Volumes/M2 990 PRO/Earendel-builds/gate-050-35c3caec8/Earendel.app`
  in a `try-` folder of the measuring session, with its own id and an ad hoc signature (above).
- **0.6:** the trunk's signed build, copied and re-signed the same way.
- **Afterwards:** the measurement ids' preferences are the measuring session's own disposables.

**Before measuring, prove the isolation:**
- snapshot the real profile's files (`Application Support/Earendel` and every `com.formray.earendel*` under
  `~/Library/Preferences`, `WebKit`, `Caches`, `HTTPStorages`) with their mtime and size;
- read the real domains' content, not only their mtime: `defaults export com.formray.earendel -` (and
  `com.formray.earendel.shell`), plus the SHA-256 of each `.plist` file (cfprefsd writes it later, so read both
  again a few seconds after the app quits);
- run each app once;
- compare: nothing may change, neither file nor domain content.

Another session's app, or the real services, running at the same time change those files too. Measure when
none runs, or name each changed file's writer.

**Runs.** The same seeded test data for both. One app at a time, never two using the model together: check
the engine's `/api/ps` first. Three runs each, keep the median.

What is measured:
- **Cold start to a usable chat:** from `open` to the composer accepting text.
- **Opening a chat:** from clicking a session in the sidebar to its last message drawn.
- **Memory at rest after 60 s:** the app's own process plus its WebKit helpers (`footprint` for each),
  and the bundle size.
