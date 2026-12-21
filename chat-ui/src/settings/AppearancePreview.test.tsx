import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { pref, setPref, usePrefs } from "./prefs";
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
  // The two static orb samples still register a visibility observer on mount.
  vi.stubGlobal("IntersectionObserver", class { observe = vi.fn(); disconnect = vi.fn(); });
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
  useStore.setState({ settings });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

describe("Settings › Appearance › the live preview", () => {
  it("switches accents and themes with arrow keys", async () => {
    render(<App sub={0} />);
    for (const [from, to] of [["Gold", "Custom"], ["Helix", "Caldera"]] as const) {
      const start = screen.getByRole("radio", { name: from });
      const next = screen.getByRole("radio", { name: to });
      fireEvent.click(start);
      start.focus();
      fireEvent.keyDown(start, { key: "ArrowRight" });
      await waitFor(() => expect(next.getAttribute("aria-checked")).toBe("true"));
      expect(document.activeElement).toBe(next);
      fireEvent.keyUp(next, { key: "ArrowRight" });
    }
  });

  it("keeps the light/dark mode while switching palettes and toggling contrast", () => {
    render(<App sub={0} />);
    const html = document.documentElement;
    for (const palette of ["Helix", "Caldera"]) {
      const tile = screen.getByRole("radio", { name: palette });
      expect(tile.dataset.palette).toBe(palette.toLowerCase());
      expect(tile.querySelector('[data-place="sample"] circle')).toBeTruthy();
      fireEvent.click(tile);
      expect(html.dataset.palette).toBe(tile.dataset.palette);
      expect(html.dataset.theme).toBe("light");
    }
    const toggle = screen.getByRole("switch", { name: "High contrast" });
    const normal = root().getPropertyValue("--edge");
    fireEvent.click(toggle);
    expect(html.dataset.highContrast).toBe("true");
    expect(root().getPropertyValue("--edge")).not.toBe(normal);
    fireEvent.click(toggle);
    expect(html.dataset.highContrast).toBe("false");
    expect(root().getPropertyValue("--edge")).toBe(normal);
    expect(html.dataset.palette).toBe("caldera");
  });

  it("previews valid hex edits, restores incomplete input and remembers the custom swatch", () => {
    render(<App sub={0} />);
    const field = screen.getByRole("textbox", { name: "Hex color" }) as HTMLInputElement;
    const picker = screen.getByLabelText("Choose a custom accent") as HTMLInputElement;
    const custom = screen.getByRole("radio", { name: "Custom" });
    expect(picker.type).toBe("color");
    expect(field.value).toBe("#7C5CFC");
    fireEvent.change(field, { target: { value: "4050af" } });
    expect(pref("EarendelCustomAccent")).toBe("#4050AF");
    expect(root().getPropertyValue("--accent")).toBe("#4050af");
    expect(custom.getAttribute("aria-checked")).toBe("true");
    fireEvent.change(field, { target: { value: "#123" } });
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(pref("EarendelCustomAccent")).toBe("#4050AF");
    fireEvent.blur(field);
    expect(field.value).toBe("#4050AF");
    fireEvent.click(screen.getByRole("radio", { name: "Gold" }));
    expect(custom.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(custom);
    expect(root().getPropertyValue("--accent")).toBe("#4050af");
    fireEvent.change(picker, { target: { value: "#ffffff" } });
    expect(field.value).toBe("#FFFFFF");
    expect(root().getPropertyValue("--accent")).not.toBe("#ffffff");
  });

  it("saves the custom choice and the color together on hosts that store both", async () => {
    const host = await hostPrefsInTest({ EarendelAccent: "plum", EarendelCustomAccent: "#ABCDEF" });
    render(<App sub={0} />);
    const picker = screen.getByLabelText("Choose a custom accent");
    await act(async () => fireEvent.change(picker, { target: { value: "#2c307f" } }));
    expect(host.sent).toEqual([{ EarendelAccent: "custom", EarendelCustomAccent: "#2C307F" }]);
  });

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
