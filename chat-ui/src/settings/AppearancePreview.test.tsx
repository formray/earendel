import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { setPref, usePrefs } from "./prefs";
import { SECTIONS, searchSettings } from "./registry";
import { SettingsWindow } from "./SettingsWindow";
import { useLook } from "./useLook";

const settings = { language: "en", appearance: "light", tool_calls: "technical", voice: {}, web_search_default: false, onboarding_seen: true, person: { name: "Ada", call_name: "", about: "" } } as unknown as Settings;

/** The window as the app draws it: the look applied to <html> by the app, Settings open at a page. */
function App({ sub }: { sub: number }) {
  useLook();
  return (
    <Tooltip.Provider>
      <SettingsWindow target={{ section: "appearance", sub }} onClose={() => undefined} />
    </Tooltip.Provider>
  );
}

const preview = () => screen.queryByRole("img", { name: "Example of a message from Arc with code" });
const pages = SECTIONS.find((s) => s.id === "appearance")!.subsections;
const root = () => document.documentElement.style;

beforeEach(async () => {
  // jsdom has no matchMedia; the Mac is in light mode here.
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => undefined, removeEventListener: () => undefined }));
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
  useStore.setState({ settings });
});
afterEach(cleanup);

describe("Settings › Appearance › the live preview", () => {
  it("is no page of its own: it sits at the top of the pages that change the chat, said to be an example", () => {
    expect(pages).not.toContain("Preview");
    for (const [sub, page] of pages.entries()) {
      render(<App sub={sub} />);
      const shown = ["Theme and color", "Text", "Code", "Density", "Chat"].includes(page);
      expect(!!preview(), page).toBe(shown);
      if (shown) expect(screen.getByText("Preview: this is how the chat looks with these settings")).toBeTruthy();
      cleanup();
    }
  });

  it("takes no click and no focus: a picture, not controls", () => {
    render(<App sub={0} />);
    const img = preview()!;
    expect(img.hasAttribute("inert")).toBe(true);
    expect(img.className).toContain("pointer-events-none");
    expect(img.querySelectorAll("button, a, input, select, textarea, [tabindex]")).toHaveLength(0);
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
  });

  it("follows the theme, light or dark and the scale at once, as the chat does", async () => {
    render(<App sub={0} />);
    const img = preview()!;
    // Drawn with the variables the chat uses, so whatever sets them shows in it.
    expect(img.className).toContain("bg-bg");
    expect(img.style.fontSize).toContain("var(--chat-text-scale");
    const light = root().getPropertyValue("--bg");
    expect(document.documentElement.dataset.theme).toBe("light");

    act(() => setPref("EarendelTheme", "nord"));
    const nord = root().getPropertyValue("--bg");
    expect(nord).not.toBe(light);
    await act(async () => useStore.setState({ settings: { ...settings, appearance: "dark" } }));
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(root().getPropertyValue("--bg")).not.toBe(nord);

    expect(root().getPropertyValue("--ui-scale")).toBe("1.1");
    act(() => setPref("EarendelInterfaceScale", 125));
    expect(root().getPropertyValue("--ui-scale")).toBe("1.25");
    // Still the same picture, in place: nothing to reopen to see the change.
    expect(preview()).toBe(img);
  });

  it("is found by search as «preview» or «anteprima», on Theme and color", () => {
    for (const word of ["preview", "anteprima"]) {
      const hit = searchSettings(word).find((i) => i.id === "appearancePreview");
      expect(hit && pages[hit.sub], word).toBe("Theme and color");
    }
    // From another page: the first result opens Theme and color, with the preview in sight (jsdom does not scroll).
    Element.prototype.scrollTo = () => undefined;
    Element.prototype.scrollIntoView = () => undefined;
    render(<App sub={5} />);
    const search = screen.getByRole("textbox", { name: "Search settings" });
    fireEvent.change(search, { target: { value: "anteprima" } });
    fireEvent.keyDown(search, { key: "Enter" });
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Theme and color");
    expect(preview()).not.toBeNull();
  });
});
