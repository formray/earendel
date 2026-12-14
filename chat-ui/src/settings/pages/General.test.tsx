import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { setPref, usePrefs } from "../prefs";
import { General } from "./General";

const host = (language: "it" | "en") => useStore.setState({ settings: { language, appearance: "dark", tool_calls: "technical", voice: { enabled: false, interruption: true }, web_search_default: false, params: {}, variables: {}, person: { name: "", call_name: "", about: "" }, onboarding_seen: true } satisfies Settings });

beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
});

describe("General › Language", () => {
  const checked = () => screen.getAllByRole("radio").find((r) => r.getAttribute("aria-checked") === "true")?.textContent;

  it("shows the host's language when an import or another window changed it", () => {
    setPref("EarendelLanguage", "it");
    host("en");
    render(<General sub={0} title="Language" />);
    expect(checked()).toBe("English");
  });

  it("keeps «Like the Mac» while the host speaks the Mac's language", () => {
    setPref("EarendelLanguage", "system");
    host(navigator.language.toLowerCase().startsWith("it") ? "it" : "en");
    render(<General sub={0} title="Language" />);
    expect(checked()).toBe("Like the Mac");
  });

  it("says menus and the chat change at once, and only the Mac's own panels wait for a restart (B6)", () => {
    cleanup();
    // rc.12 walk: Italian changed the chat and the menu bar at once while the page said they change at restart.
    setPref("EarendelLanguage", "en");
    host("en");
    render(<General sub={0} title="Language" />);
    fireEvent.click(screen.getByRole("radio", { name: "Italiano" }));
    const page = document.body.textContent ?? "";
    expect(page).not.toMatch(/menus change when Earendel restarts/i);
    expect(page).toContain("Changed now: the chat and the menus. The Mac’s own panels (Open, Save, About) follow when Earendel restarts.");
  });
});
