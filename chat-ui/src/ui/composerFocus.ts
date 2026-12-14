/** Asks the open chat's message box for the keyboard (a window over the chat closed: Settings). */
export const COMPOSER_FOCUS_EVENT = "earendel:composer-focus";

export function focusComposer() {
  window.dispatchEvent(new Event(COMPOSER_FOCUS_EVENT));
}

/** The keyboard in `el` with the caret after its text, where a person goes on typing. */
export function focusAtEnd(el: HTMLTextAreaElement | null) {
  if (!el) return;
  el.focus();
  const end = el.value.length;
  el.setSelectionRange(end, end);
}
