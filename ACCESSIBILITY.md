# Accessibility

Earendel is an agent harness for the Mac, in alpha. This page describes what the native app
supports today, as of 0.5.0-rc.1, and what is known not to work yet. It covers the
[native app](packaging/); the chat inside it is a web view.

## What the app supports

- **Light and dark.** Settings › Appearance › Light or dark: System follows the Mac, Light and
  Dark stay fixed. [Appearance settings](packaging/AppearanceSettings.swift)
- **Size.** Interface scale from 90 % to 175 % for the chat and the sidebar, with ⌘+, ⌘− and ⌘0
  (back to 100 %). Chat text from 85 % to 150 %, on top of the interface scale. Code size from
  12 to 18 points. Chat line spacing, density and message width can also be changed.
- **Motion.** Settings › Appearance › Motion › Reduce animations. The app also follows the Mac's
  own Reduce motion setting. Either one stops the chat's animations at once and turns its
  transitions off. Some native animations follow the same choice; not every one has been checked.
- **Accent colour.** With a palette from the gallery, a chosen accent is used only if it reaches a
  contrast ratio of 4.5:1 on every surface of that palette; otherwise the palette's own accent
  stays. [Palette](packaging/Palette.swift)
- **Keyboard.** The main commands have keyboard shortcuts in the menus. Settings › Shortcuts lets
  you search them by name or by key combination, change them, turn them off, and reset all of
  them. [Shortcuts](packaging/AppShortcuts.swift)
- **VoiceOver labels.** Many native controls without visible text, such as icon buttons, the project's
  file list and the terminal tabs, carry accessibility labels.

## Known limits

- The chat is a web view. Its labels, focus order and screen-reader behaviour have not been
  reviewed for this page.
- No complete pass with VoiceOver, or with the keyboard alone, has been recorded. Some controls
  may lack a label or be hard to reach without a pointer.
- The Settings window keeps a fixed text size; the interface scale does not apply to it.
- The app's own colours do not change with the Mac's Increase contrast or Differentiate without
  colour settings.
- Some palettes in the gallery are deliberately soft, with lower contrast between text and
  background.

## Reporting a barrier

Open an issue with what you were trying to do, what got in the way, the assistive technology or
Mac setting in use (VoiceOver, Zoom, Reduce motion, a keyboard-only setup), the Earendel version
(Earendel › About) and your macOS version. Barriers are treated as bugs.
