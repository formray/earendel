/**
 * WebKit (the Mac's web view, Safari) does not focus a button, a tab or a switch when it is clicked: focus
 * falls to the page, so a control's own keys (a shortcut recorder) never arrive and a window's keys (⌘F and
 * Esc in Settings) are not reached either (6c, rc.1 rows 10.1 and 10.16). Here a clicked control takes the
 * focus the way Chrome and Firefox give it, once for every control.
 *
 * Only when focus fell nowhere (the page) or to an element around the control: a click whose handler moved
 * focus elsewhere on purpose (a menu or a dialog that opened, a field it focused) keeps that focus.
 */
const CONTROL =
  'button, [role="button"], [role="tab"], [role="switch"], [role="checkbox"], [role="radio"], [role="menuitem"], summary, a[href], input[type="checkbox"], input[type="radio"]';

export function focusClickedControl(e: MouseEvent) {
  const target = e.target instanceof Element ? e.target : null;
  const control = target?.closest<HTMLElement>(CONTROL);
  if (!control || !control.isConnected) return;
  if (control.matches(":disabled") || control.getAttribute("aria-disabled") === "true") return;
  const at = document.activeElement;
  if (at === control) return;
  const fellNowhere = !at || at === document.body || at === document.documentElement;
  if (!fellNowhere && !(at.contains(control) && !isTextEntry(at))) return;
  // Focus given by a click draws no ring (index.css), until the focus moves on (B4).
  control.setAttribute("data-click-focus", "");
  control.addEventListener("blur", () => control.removeAttribute("data-click-focus"), { once: true });
  control.focus({ preventScroll: true });
}

const isTextEntry = (el: Element) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el as HTMLElement).isContentEditable;

let installed = false;

/** In the capture phase, before the control's own click handler: that handler then sees it focused. */
export function installFocusOnClick() {
  if (installed) return;
  installed = true;
  document.addEventListener("click", focusClickedControl, true);
}
