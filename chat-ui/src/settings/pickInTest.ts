import { act, fireEvent, screen } from "@testing-library/react";

// Tests only: the kit's Select is Radix's listbox, not a native <select>. jsdom lacks the pointer capture
// and scrolling it calls, so these open it from the keyboard as a person can, then read or pick an option.

function jsdomGaps() {
  const p = Element.prototype as Partial<Element> & Record<string, unknown>;
  p.hasPointerCapture ??= () => false;
  p.releasePointerCapture ??= () => {};
  p.scrollIntoView ??= () => {};
}

async function open(name: string) {
  jsdomGaps();
  await act(async () => fireEvent.keyDown(screen.getByRole("combobox", { name }), { key: "Enter" }));
}

/** The options a Select offers, in order; the list is closed again afterwards. */
export async function optionsOf(name: string): Promise<string[]> {
  await open(name);
  const out = screen.getAllByRole("option").map((o) => o.textContent ?? "");
  await act(async () => fireEvent.keyDown(screen.getByRole("listbox"), { key: "Escape" }));
  return out;
}

/** Picks an option by its text. */
export async function pick(name: string, option: string | RegExp) {
  await open(name);
  await act(async () => fireEvent.click(screen.getByRole("option", { name: option })));
}
