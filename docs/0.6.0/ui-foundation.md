# UI foundation (0.6.0): tokens, kit, frame, shell bridge

Owner: 6a (branch `claude/gallant-joliot-3610f1`; first commit `1276d2878`, layers and commands fixed in the next one). Every area builds on it; changes
stay compatible, and a breaking one is announced to 6b, 6c, 6d and 7 before it lands.
Reference page with every component in light and dark: run the dev server and open `/kit.html`
(development only, not in the build).

## Rules

- One way to do each thing: a control, a dialog, a list, a badge comes from `@/kit`; the window's
  parts from `@/frame`. If you need a shared component that is missing, build it in your branch with
  the kit's style and tell 6a, who moves it into the kit.
- Colours, type, radii, shadows and motion come from the tokens below, never from raw values, so
  Settings › Appearance (6b, `settings/look.ts`) restyles everything by setting CSS variables on `<html>`.
- Text: English is the key of `t()`, every string has Italian (`src/i18n/it.ts`; the i18n test fails
  otherwise). Sentence case everywhere: no all-caps labels.
- Keyboard: every control is reachable and shows `focus-ring`; Escape closes the topmost thing.
- One exception: 6d's setup screen (`src/setup/`) keeps today's first-start screen (EAR-131-UX01, on `main`
  in `7bcd39224`/`1ebdc1e48`) as it is, fixed palette and uppercase eyebrow included (confirmed by the
  coordinator). Nothing outside `src/setup/` follows it.
- Kit components take their size and width from their own props (`size`, `wide`, `width`), never from a
  `className` that would compete with their classes (`cx` only joins names).
- A count beside a label is its own word for screen readers ("All 3"): put a space before the count's `<span>`;
  the kit's `Chips` and `Tabs` do.

## Tokens (`src/index.css`)

| Kind | Names (Tailwind classes) |
|---|---|
| Colour | `bg` `panel` `raised` `line` `ink` `muted` `faint` `accent` `accent-soft` `fill` `on-fill` `on-bad` `ok` `warn` `bad` (`bg-panel`, `text-muted`, `border-line`…) |
| Type | `text-page` 20 · `text-title` 15 · `text-ui` 13.5 · `text-small` 12.5 · `text-caption` 11.5 (px, line heights set) |
| Radius | `rounded-chip` 4 < `rounded-control` 6 < `rounded-menu` 10 < `rounded-card` 12 < `rounded-dialog` 14 |
| Shadow | `shadow-raised` (controls, cards) and `shadow-pop` (menus, dialogs, toasts) |
| Motion | Durations `--motion-fast` 100 ms · `--motion-pop` 140 ms · `--motion-pop-out` 90 ms · `--motion-panel` 220 ms · `--motion-panel-out` 160 ms; curves `--ease-out-soft` (in) · `--ease-in-soft` (out). Rules in «Motion» below |
| Focus | `focus-ring` on any focusable element |
| Layers | 30 overlays inside a view (drop zone, the services banner) · 40/41 dialog overlay and panel · 50 popups (menus, select, popover) · 70 toast · 80 tooltip. A menu or select opened from a dialog sits above it; a dialog opened from another stacks by opening order. Use these values, never a new one. |
| Window | `--topbar` 52 px; `--traffic-inset` 92 px when the Tauri shell hosts the page, else 0. In the shell both are divided by the page zoom (`zoom()` at start, `earendel:zoom` after), so they stay 52 and 92 points on screen next to the native traffic lights. Use the variables, never 52 or 92 written out. |
| Set by Appearance | `--fill`, `--on-fill`, `--font-sans`, `--font-mono`, `--ui-scale`, `--chat-text-scale`, `--chat-line-height`, `--code-size` (defaults here) |

`fill` is the solid colour of primary buttons and switches; `accent` is for text, links and borders.

## Kit (`import { … } from "@/kit"`)

| Component | Use |
|---|---|
| `Button` (`variant` plain · primary · danger · quiet, `size` md 32 px · sm 28 px · xs 24 px; size comes only from `size`, never from `className`), `IconButton` (label = tooltip and name), `Tip` | actions |
| `Menu` (`trigger`, `align`), `MenuItem` (`shortcut`, `danger`, `disabled`), `MenuSeparator`, `MenuLabel`; `menuContent`/`menuItem` classes for Radix menus built by hand | menus |
| `Dialog` (`title`, `description`, `footer`, `width`, `tall`: up to 80 % of the window, only the content scrolls), `ConfirmDialog` (`title`, `text`, `action`, `cancel?`, `danger?`, `onConfirm` may be async, `onCancel?`, `onClose`), `NameDialog` | modal windows (`ConfirmDialog` is an `alertdialog`: Escape closes, no click outside) |
| `Input`, `TextArea`, `Field` (saves on blur or Return), `inputClass` | text |
| `Switch`, `Segmented`, `Chips` (with counts), `Select` (Radix, not the system pop-up; `wide` in a form: full width, inputs' height); options are `{ id, label, count? }` | choices |
| `Tabs` (`options` with counts; the caller renders the content) | tabs over a view |
| `Section` (`title`, `hint`, `action`), `List`, `ListRow` (`title`, `detail`, `leading`, control as children, `below`, `onClick`) | page and settings layout |
| `EmptyState`, `Notice` (bad · warn · plain, `action`), `Badge` (plain · ok · bad · warn · accent), `Kbd`, `GroupLabel`, `Spinner` | states |
| `Collapse` (`open`, `axis` x · y, `keep`), `motionReduced()`, `useSlideLock`, `lockedWidth`, `afterSlide`, `slidingNow` | a column or strip that slides open and closed (sidebar, side panel, terminal), and what sits beside it |

`@/ui/common` still exports the moved components under their old names, and keeps the formatting
helpers (`useNow`, `duration`, `bytes`, `when`, `dayName`, `copyText`).

## Motion (coordinator, 2026-12-04: «more fluidity»)

Motion answers an action and never holds it up: a click, typing or a shortcut works during any transition.
One set of values for the whole app, in `src/index.css`; never a duration or a curve written in a component.

- **Hover, press, a toggle.** Every `transition`, `transition-colors` or `transition-[…]` utility takes
  `--motion-fast` (100 ms) and `--ease-out-soft` by default: write no `duration-*`. Every button sinks to 96 % while
  held (base layer, whoever drew it); a button as wide as its column (`w-full`, `flex-1`) and an open menu's trigger
  stay flat. A button whose transition lists `scale` springs back.
- **Menus, popovers, selects, tooltips, dialogs.** Animated by attribute for every Radix one, whoever drew it: in
  with a fade and a 97 % scale in `--motion-pop` (a popper slides 4 px from its trigger's side), out in
  `--motion-pop-out`. Add nothing to a new one.
- **A column or a strip that opens and closes.** Wrap it in `Collapse` (`axis="y"` for a strip): its grid track goes
  0fr ↔ 1fr in `--motion-panel` / `--motion-panel-out`, what it holds keeps its own width (no text reflows while it
  moves), it takes no clicks while closing, and it unmounts once gone (`keep` keeps it mounted and hidden). Dragging
  its edge is not animated.
- **The column beside it.** A centred column (the messages, the composer) takes `maxWidth: lockedWidth(width)` and its
  frame `useSlideLock(ref)`: during a slide it holds the narrower of its widths before and after, so its lines break
  once, not on every frame. Whatever measures or redraws on resize (the message list's size, a terminal's columns)
  waits with `afterSlide(fn)` (`slidingNow()` says whether one runs).
- **A wait.** `appear-late` shows a spinner only past 300 ms, so a quick answer never blinks. A chat being opened
  keeps its title, controls and composer (from the chat list) while its history loads.
- **A message that arrives** while the chat is open fades in (`arrive`); the ones there on opening are drawn as is,
  and the list is never drawn again for it.
- **Reduced motion** (the Mac's setting or Settings › Appearance «Reduce animations»): every animation and transition
  is cut to nothing in CSS, and `Collapse` opens and closes at once (`motionReduced()`; `kit/Collapse.test.tsx`).

Verified 2026-12-04 in WebKit, 1024×760 with the sidebar and the side panel open on a 12-message chat (code, a table,
math), light and dark, each slide 5 times, with the Mac under heavy load (load average 10-70, another session's
inference): the chat's lines break once, never during a slide, and the sliding column keeps its own width. Of the
50-80 moving frames of each case, 0-8 took over 25 ms (worst 67 ms); a still page at the same time had none in 280
frames. Before the column lock and `afterSlide` the same run had the text reflowing on every frame and frames up to
190 ms. Typing during a slide reaches the composer; with reduced motion each opens or closes in one frame.

## Frame (`src/frame`)

```
┌ sidebar ┬──────────── main ────────────┬── panel ──┐
│ 52 px   │ TopBar 52 px (drags the window)│           │
│ chats   │ conversation or a page        │ Files …   │
├─────────┴───────────── bottom ──────────┴───────────┤
│ terminal strip                                       │
├──────────────────────── status ─────────────────────┤
│ ● engine line          (project)      chips · activity│ 24 px
└──────────────────────────────────────────────────────┘
```

- `Frame({ sidebar, main, panel, bottom, status })` in `App.tsx`; an empty slot takes no room.
- `FrameContext` / `useFrame()`: `{ sidebar, onShowSidebar, onToggleSidebar }`, for any view that needs it.
- `TopBar`: the main view's 52 px bar. It is the window's title bar in the shell (`data-tauri-drag-region`);
  with the sidebar hidden it leaves `--traffic-inset` and shows the Show-the-sidebar button itself. Plain
  text inside it gets `{...dragRegion}` so it drags too; buttons never do.
- `PageFrame({ title, actions, wide, aside, onBack, children })`: a page in the main view's place, with
  Back (and Escape) when `onBack` is given.
- `Toast`: `toast(text)` from `state/store.ts` shows it.

### The status bar (N4, `frame/StatusBar.tsx`)

- Left: the engine's dot and line from the host's `GET /earendel/status` (the route today's native bar
  reads: v1 has no models-in-memory); a click shows the engine and the models in memory by role. While the
  shown chat's answer runs, the line is that answer's live activity.
- `state/hostStatus.ts`: `useHostStatus((s) => s.status)` (undefined before the first reading, null when the
  host does not answer) and `refreshHostStatus()` after an action that changes it. `followHostStatus()`
  reads every 3 s while the page shows, once for every reader: a chip reads `status.downloads` or
  `status.cloud` from the store and never polls on its own.
- Items of other areas: the project and Undo (N4.4) right after the engine's popover; chips (cloud,
  downloads) at the start of the `data-slot="status-trailing"` group, in today's order: cloud, downloads,
  pause, then the activity text.
- `state/viewMode.ts`: `useViewMode()` (`simple` | `advanced`, commands `simple-view` ⌘1 and `advanced-view`
  ⌘2, N1.12). Advanced adds the answer's running time in the bar and each chat's project in the list.

### Add a page (6d's shape)

1. Its route is `#/<name>` (6d's `pages/route.ts`: `PAGES`, `usePage`, `openPage`, `backToChat`,
   `tabsOnRoute`); chats stay `#/c/<id>` (`state/route.ts`).
2. Render it in `App.tsx`'s main slot: `main={page ? <PageView name={page} /> : <ConversationView id={route} />}`.
3. The page itself returns `<PageFrame title=… onBack={backToChat}>`.

### Add a panel or the bottom strip (6c's shape)

`panel={<WorkspacePanel />}` and `bottom={<BottomTerminal />}` in `App.tsx`, each wrapped in `Collapse` inside its own
file (so it slides; see «Motion»); the panel reads
`useFrame()` for the sidebar instead of props. Toggles in the conversation's bar go inside `<TopBar>`,
as the first children of its `ml-auto` group (right-aligned, before New tab and the chat menu).

## Shell bridge (`src/frame/shell.ts`, types in `shell/bridge.d.ts`, session 7's file)

- `shell()` is `window.earendelShell` or `undefined` in a plain browser: every caller works without it.
  Use session 7's names (`openPath`, `revealInFinder`, `openExternal`, `pickFiles`, `saveFile`,
  `quickLook`, `notify`, `keepAwake`, `fonts`, `shortcuts`, `zoom`, `confirmChange`, `browser.*`).
- `onCommand(id, run)` registers what a command does (the shell's menus, `earendel:menu` events and the
  page's own keys all arrive there); it returns the unregister function for `useEffect`.
  `runCommand(id, arg?)` sends one. Ids: the bridge's `MenuCommand` plus `search`, `new-tab`, `open-page`.
  Handlers stack per id, newest first: the newest runs, and if it returns `false` the command passes to the
  next one. That is how a focused area takes a command only when it is its turn (`find`: the file viewer
  answers when it has focus, otherwise returns `false` and the conversation's find runs).
- `onBeforeQuit(guard)` (6c's unsaved files): `guard({ running })` resolves `"quit"` (it asked its own
  question and the person went on), `"cancel"` (stay) or `"ask"` (nothing of its own: the shell asks about
  running work). Guards are asked one at a time; the first `"cancel"` ends it, any `"quit"` wins over `"ask"`.
  `onSetup(receive)` (6d's setup page).
- The host's own `/earendel/...` routes: `api().host()` is the chat endpoint one level up (same token or
  cookie). A refusal is an `ApiError` whose `body` is the host's JSON, parsed, whatever its length.
- `windowId()` (`state/windowId.ts`): this tab's `X-Earendel-Window`, the one the Earendel check and the
  composer's typing ping send.
- The services banner (N3.6) is `frame/ServiceBanner.tsx`, drawn once by `App.tsx` (also over the start screen):
  the shell owns its words, its button and what the button does; nobody else listens to `earendel:services`.
- `shell/bridge.d.ts` is session 7's file, copied unchanged from its branch (last taken at `bf0d92959`). When 7 changes it,
  take its file whole (never edit the copy here); 7 tells 6a, and 6a re-takes it.
- Nobody assigns `window.earendel` or declares `Window.earendelShell` again: `installShellReceiver()` in
  `main.tsx` does it once, and the types come from `shell/bridge.d.ts` (a second declaration with
  other member names does not compile).

## Moving onto the foundation

`git merge-tree` of this branch with each branch as it was on 2026-12-04 (afternoon):

| Branch | Conflicts | Resolution |
|---|---|---|
| 6b `claude/060-ui-settings-e63112` | `App.tsx` (still at `3c7f125c5`) | Keep the frame; `onCommand("settings", (arg) => setSettings(targetOf(arg)))`; Sidebar's `onSettings` as yours; `useLook()` and `useAutoArchive()` in `useTheme` as yours; the Toast moved to `frame/Toast.tsx` with your `z-[70]`. |
| 6c `claude/060-ui-panels-6d3e4e` | none at `168753ebe` (already on the foundation); before that `App.tsx`, `ui/ConversationView.tsx` | `panel={<WorkspacePanel />}`, `bottom={<BottomTerminal />}` (sidebar from `useFrame()`; `toggle-sidebar` is already a frame command); `<WorkspaceToggles />` first in the `<TopBar>`'s `ml-auto` group. |
| 6d `claude/060-ui-pages-7fc1fb` | none at `1ffc7c854` (already on the foundation); before that `App.tsx` | `main={page ? <PageView name={page} /> : <ConversationView id={route} />}`; the tabs effect with `tabsOnRoute`; `onCommand("open-page", (a) => isPage(a) && openPage(a))` and `onCommand("help", () => openPage("help"))`. |
| 7 `claude/pensive-bardeen-6c2eec` | none at `9911623e0` (`shell/bridge.d.ts` re-taken) | — |

Then replace the local copies (one way for each thing):

| Session | Local | Foundation |
|---|---|---|
| 6b | `settings/controls.tsx` `Segmented`, `Select`, `Field` | same names in `@/kit` (same props) |
| 6b | `Toggle` | `Switch` (same props) |
| all | a hand-made dialog with its own overlay and z-index (Composer's small dialog was the last one here) | `Dialog` |
| 6b | `Badge` tones `neutral` · `good` · `warning` | `Badge` tones `plain` · `ok` · `warn` |
| 6b | `Confirm` | `ConfirmDialog` (same props) |
| 6b | `Problem` | `Notice tone="warn"` |
| 6b | `Page`, `Group`, `Row` | keep as the Settings layout, built on `Section`, `List`, `ListRow`; `HostMissing`, `NeedsApp` stay yours |
| 6b | `settings/shell.ts` | `shell()` from `@/frame/shell` |
| 6c | `workspace/Confirm.tsx` | `ConfirmDialog` (same props) |
| 6c | `workspace/shell.ts` | `shell()`, `onBeforeQuit` from `@/frame/shell` |
| 6d | `pages/kit.tsx` `FrameContext` | `FrameContext`/`useFrame` from `@/frame/Frame` (same fields, plus `onToggleSidebar`) |
| 6d | `PageFrame` | `@/frame/PageFrame` with `onBack={backToChat}` |
| 6d | `Section`, `List`, `EmptyState`, `Switch`, `Badge`, `Chips`, `Notice`, `inputClass` | same names in `@/kit` |
| 6d | `ConfirmDialog` `body`, `confirm` | `text`, `action`; `danger` is now off unless passed |
| 6d | `pages/shell.ts` (`open`, `reveal`, `openWindow`) | `shell()` with `openPath`, `revealInFinder`, `openExternal` |

## Verified (2026-12-04)

`npm run check`: lint with zero warnings, type check, 83 tests (new: `frame/shell.test.ts`). Production
build: only `index.html` and `assets` (the reference page stays out), z-index values 30, 40, 41, 50, 70, 80.
Reference page in headless WebKit, light and dark, no page errors.

Live in WebKit against an isolated host, 9 of 9:

- rename a chat through `NameDialog`;
- new folder (and Escape cancels it), rename and delete the folder;
- delete a chat through `ConfirmDialog` (Cancel, then Delete; the host answers 404 after);
- `window.earendel.command` with `new-chat`, `toggle-sidebar` (the Show button appears) and `stop`, plus `beforeQuit`;
- an `earendel:menu` event opening a chat;
- `⌃Tab`, `⌃⇧Tab`, `⌘⇧]` and `⌘⇧[` across two tabs;
- a toast at z 70;
- the reference dialog's Select and Menu drawn above it, with Escape closing the popup first and then the dialog.

With a shell object present: both bars are 52 px, the left inset is 104 px (92 + 12) with the sidebar hidden,
and `data-tauri-drag-region` is on the bars.

Screenshots are in `side-session-notes/local_67a0b25e…/s6a-foundation/` in the coordinator's notes folder:

- `kit-*`: the reference page;
- `shell-*`: the top bar in the shell;
- `app-{light,dark}-{cards,menu,settings}`: the app with job cards, the chat menu and Settings;
- `ctl-*`: the live checks above.
