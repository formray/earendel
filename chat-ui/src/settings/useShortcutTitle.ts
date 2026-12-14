import { usePref } from "./prefs";
import { comboTitle, current } from "./shortcuts";

/**
 * The keys of a menu command as the person set them in Settings › Shortcuts («⌘N»), for keycaps shown elsewhere
 * in the window (6a's sidebar). Null when the person turned the shortcut off or the id is not a menu command.
 * The same map (`EarendelShortcuts`) is what Settings gives the shell's menus through `setShortcuts`.
 */
export function useShortcutTitle(id: string): string | null {
  const combo = current(id, usePref("EarendelShortcuts"));
  return combo ? comboTitle(combo) : null;
}
