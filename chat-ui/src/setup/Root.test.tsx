import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { installShellReceiver } from "@/frame/shell";
import { Root } from "./Root";

beforeAll(installShellReceiver);
beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: false, media: query, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  location.hash = "";
});

describe("the page's root at #/setup (served by the shell before any host runs)", () => {
  it("shows the setup screen, calls no host and keeps the lines the shell sent before it listened", () => {
    const fetch = vi.fn(() => Promise.reject(new Error("no host behind this origin")));
    vi.stubGlobal("fetch", fetch);
    const source = vi.fn();
    vi.stubGlobal("EventSource", source);
    location.hash = "#/setup";
    window.earendel?.setup?.(`EARENDEL_SETUP {"stage": "ollama", "phase": "active", "message": "Preparo il motore dei modelli."}`);
    render(<Root />);
    expect(screen.getByRole("region", { name: "Setup" }).textContent).toContain("Preparing the model engine.");
    act(() => window.earendel?.setup?.(`EARENDEL_SHELL {"state": "host-down"}`));
    expect(fetch).not.toHaveBeenCalled();
    expect(source).not.toHaveBeenCalled();
  });
});
