import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { EarendelShell } from "@shell";
import { installShellReceiver } from "@/frame/shell";
import { pref, usePrefs } from "@/settings/prefs";
import { SetupScreen } from "./SetupScreen";

const LIGHT = `EARENDEL_MODEL {"stage": "models", "phase": "downloading", "message": "Scarico Arc Light…", "detail": "", "percent": 48.9, "label": "Arc Light", "done_bytes": 3200000000, "total_bytes": 6550000000}`;
const ERROR = `EARENDEL_SETUP {"stage": "models", "phase": "error", "message": "Preparazione dei modelli interrotta.", "detail": "Download di Arc Light non riuscito. Premi Riprova.", "percent": null}`;

/** A line as the shell hands it to the page (`window.earendel.setup`). */
const send = (line: string) => act(() => window.earendel?.setup?.(line));
const withShell = (members: Partial<EarendelShell>) => (window.earendelShell = members as EarendelShell);

/** Everything the setup part of the screen shows (SetupViewCheck `shown`). */
const progress = () => screen.getByRole("region", { name: "Setup" }).textContent;

beforeAll(installShellReceiver);
beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: false, media: query, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  // jsdom draws nothing: the sky is the static fallback, as on a Mac without WebGL.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete window.earendelShell;
});

describe("the first-start screen (SetupViewCheck)", () => {
  it("keeps its rows in place and says each new step word by word (founder, 2026-12-10)", () => {
    render(<SetupScreen languages={["en-US"]} />);
    const headline = () => document.querySelector("[data-setup-row=headline]") as HTMLElement;
    send(`EARENDEL_SETUP {"stage": "models", "phase": "loading", "message": "Loading Arc Heavy (Qwen4 35B-A3B) into memory…", "detail": "I load it and check that it answers a short question.", "percent": null}`);
    // The whole line for screen readers, and one animated word per word on screen.
    expect(screen.getByRole("heading", { level: 1 }).querySelector(".sr-only")?.textContent).toBe("Loading Arc Heavy (Qwen4 35B-A3B) into memory…");
    expect(headline().querySelectorAll(".intro-word")).toHaveLength(7);
    // Two lines kept for the headline and the download's row kept whether or not a download shows.
    expect(headline().className).toContain("min-h-[2.4em]");
    const progressRow = document.querySelector("[data-setup-row=progress]") as HTMLElement;
    expect(progressRow.className).toMatch(/min-h-\[\d+px\]/);
    send(LIGHT);
    expect(document.querySelector("[data-setup-row=progress]")).toBe(progressRow);
    expect(progressRow.querySelector("[role=progressbar]")).toBeTruthy();
  });

  it("speaks of the download only while one runs (founder, 2026-12-10)", () => {
    render(<SetupScreen languages={["it-IT"]} />);
    const hint = () => document.querySelector("[data-setup-row=hint]")?.textContent ?? "";
    send(LIGHT);
    expect(hint()).toContain("il download riprende da dove era arrivato");
    send(`EARENDEL_SETUP {"stage": "models", "phase": "loading", "message": "Carico Arc Heavy (Qwen4 35B-A3B) in memoria…", "percent": null}`);
    expect(hint()).not.toContain("download");
    expect(hint()).toContain("la preparazione riparte e tiene quello che è già scaricato");
  });

  it("follows the setup through the shell's lines: steps, bytes and the meter", () => {
    render(<SetupScreen languages={["it-IT"]} />);
    send(`EARENDEL_SETUP {"stage": "ollama", "phase": "active", "message": "Preparo il motore dei modelli."}`);
    send(LIGHT);
    expect(screen.getByText("PREPARAZIONE · 3 DI 5")).toBeTruthy();
    expect(screen.getByText("Arc Light · 3.200 di 6.550 MB")).toBeTruthy();
    expect(screen.getByText("48%")).toBeTruthy();
    const meter = screen.getByRole("progressbar", { name: "Download di Arc Light" });
    expect(meter.getAttribute("aria-valuetext")).toBe("48 per cento");
    const steps = within(screen.getByRole("list", { name: "Fasi di preparazione" })).getAllByRole("listitem");
    expect(steps.map((s) => s.getAttribute("aria-label"))).toEqual([
      "Passo 1 di 5, Questo Mac: fatto",
      "Passo 2 di 5, Motore AI: fatto",
      "Passo 3 di 5, Modelli: in corso",
      "Passo 4 di 5, La tua chat: da fare",
      "Passo 5 di 5, Ricerca web: da fare",
    ]);
  });

  it("Nebulosa by default; the switch changes the sky and is kept as today's EarendelSetupSky preference", () => {
    render(<SetupScreen languages={["en-US"]} />);
    expect((screen.getByRole("radio", { name: "Nebula" }) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: "Stardust" }));
    expect(pref("EarendelSetupSky")).toBe("polvere");
    expect(JSON.parse(localStorage.getItem("earendel.prefs") ?? "{}")).toMatchObject({ EarendelSetupSky: "polvere" });
    expect(screen.queryByText("STARDUST")).toBeNull();
    cleanup();
    usePrefs.getState().load();
    render(<SetupScreen languages={["en-US"]} />);
    expect((screen.getByRole("radio", { name: "Stardust" }) as HTMLInputElement).checked).toBe(true);
  });

  it("a saved sky that is not an option (Orbite) gives Nebulosa", () => {
    localStorage.setItem("earendel.prefs", JSON.stringify({ EarendelSetupSky: "orbite" }));
    usePrefs.getState().load();
    render(<SetupScreen languages={["en-US"]} />);
    expect((screen.getByRole("radio", { name: "Nebula" }) as HTMLInputElement).checked).toBe(true);
  });

  // Giuseppe on 0.6.0-rc.6 (2026-12-07): no «Background» caption, no pause, no «Reduced motion» box;
  // the system's Reduce motion still stills the sky.
  it("the sky selector stands alone: no caption, no pause, no reduced-motion box", () => {
    render(<SetupScreen languages={["en-US"]} />);
    expect(screen.queryByText("Background")).toBeNull();
    expect(screen.queryByRole("button", { name: "Pause background" })).toBeNull();
    expect(screen.queryByRole("checkbox", { name: "Reduced motion" })).toBeNull();
    expect(screen.getByRole("group", { name: "Background" })).toBeTruthy();
  });

  // Giuseppe on 0.6.0-rc.5 (2026-12-07): the sky's captions scattered the text; the controls stay, uncaptioned.
  it("the sky has no captions: no name and mood in the corner, no motion status, no footnotes; the sky selector stays", () => {
    render(<SetupScreen languages={["en-US"]} />);
    for (const caption of ["ANALOG NEBULA", "Static fallback background · animation not available", "Animated background", "Local diagnostics · nothing sent automatically", "Local rendering · no remote assets"]) {
      expect(screen.queryByText(caption)).toBeNull();
    }
    expect(screen.getByRole("radio", { name: "Nebula" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: "Stardust" })).toBeTruthy();
  });

  it("the fixed setup window drags from any empty part of the page; its controls and the details text do not (founder, 2026-12-07)", () => {
    const { container } = render(<SetupScreen languages={["en-US"]} />);
    expect((container.firstElementChild as HTMLElement).getAttribute("data-tauri-drag-region")).toBe("deep");
    fireEvent.click(screen.getByRole("button", { name: "Technical details" }));
    expect(container.querySelector("pre")!.getAttribute("data-tauri-drag-region")).toBe("false");
  });

  it("the sky selector is a pill-shaped segmented control", () => {
    render(<SetupScreen languages={["en-US"]} />);
    const group = screen.getByRole("group", { name: "Background" });
    expect(group.className).toContain("rounded-full");
    for (const radio of within(group).getAllByRole("radio")) {
      expect((radio.nextElementSibling as HTMLElement).className).toContain("rounded-full");
    }
  });

  it("the background controls leave the download and the error alone", () => {
    render(<SetupScreen languages={["en-US"]} />);
    send(LIGHT);
    const toggleEverything = () => {
      for (const name of ["Stardust", "Nebula", "Stardust"]) fireEvent.click(screen.getByRole("radio", { name }));
    };
    const downloading = progress();
    toggleEverything();
    expect(progress()).toBe(downloading);
    send(ERROR);
    const failure = progress();
    expect(failure).toContain("Setup stopped.");
    toggleEverything();
    expect(progress()).toBe(failure);
  });

  it("keeps Enter now accurate while a different model loads", () => {
    withShell({ enterNow: vi.fn(async () => undefined) });
    render(<SetupScreen languages={["en-US"]} />);
    send(LIGHT.replaceAll("Arc Light", "Arc Heavy"));
    const help = screen.getByRole("button", { name: "Enter now" }).title;
    expect(help).toMatch(/model/i);
    expect(help).not.toContain("Arc Light");
  });

  it("while the models download, Enter now opens the chat through the shell; never on an error", () => {
    const enterNow = vi.fn(async () => undefined);
    withShell({ enterNow });
    render(<SetupScreen languages={["en-US"]} />);
    expect(screen.queryByRole("button", { name: "Enter now" })).toBeNull();
    send(LIGHT);
    fireEvent.click(screen.getByRole("button", { name: "Enter now" }));
    expect(enterNow).toHaveBeenCalledOnce();
    send(ERROR);
    expect(screen.queryByRole("button", { name: "Enter now" })).toBeNull();
  });

  it("an error offers Try again, focused so Return presses it; it asks the shell and starts over", () => {
    const retrySetup = vi.fn(async () => undefined);
    withShell({ retrySetup });
    render(<SetupScreen languages={["en-US"]} />);
    send(LIGHT);
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    send(ERROR);
    const retry = screen.getByRole("button", { name: "Try again" });
    expect(document.activeElement).toBe(retry);
    expect(screen.getByText("ANOTHER ATTEMPT IS NEEDED")).toBeTruthy();
    fireEvent.click(retry);
    expect(retrySetup).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    expect(screen.getByText("Let’s set up Earendel.")).toBeTruthy();
  });

  it("the exit without success fails the screen; a report is shown in the Finder through the shell", () => {
    const revealInFinder = vi.fn(async () => undefined);
    withShell({ revealInFinder });
    render(<SetupScreen languages={["en-US"]} />);
    send(":exit 1");
    expect(screen.getByText("You can try again without losing the components already downloaded.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Show report" })).toBeNull();
    send(`EARENDEL_DIAGNOSTIC {"path": "/support/report.zip"}`);
    fireEvent.click(screen.getByRole("button", { name: "Show report" }));
    expect(revealInFinder).toHaveBeenCalledWith("/support/report.zip");
  });

  it("the technical details open and close, with the lines in the screen's language", () => {
    render(<SetupScreen languages={["en-US"]} />);
    send(`EARENDEL_DETAIL {"text": "Controllo questo Mac."}`);
    fireEvent.click(screen.getByRole("button", { name: "Technical details" }));
    expect(screen.getByText("Checking this Mac.", { selector: "pre" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Hide details" }));
    expect(screen.queryByText("Checking this Mac.", { selector: "pre" })).toBeNull();
  });

  it("speaks the Mac's language: Italian or English, English otherwise", () => {
    render(<SetupScreen languages={["fr-FR", "it-IT"]} />);
    expect(screen.getByText("Prepariamo Earendel.")).toBeTruthy();
    cleanup();
    render(<SetupScreen languages={["de-DE"]} />);
    expect(screen.getByText("Let’s set up Earendel.")).toBeTruthy();
  });

  it("the shell giving up on the host fails the screen with its reason", () => {
    render(<SetupScreen languages={["en-US"]} />);
    send(`EARENDEL_SETUP {"stage": "ready", "phase": "active"}`);
    send(":exit 0");
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    send(`EARENDEL_SHELL {"state": "gave-up", "reason": "The host did not answer in 2 minutes."}`);
    expect(screen.getByText("The host did not answer in 2 minutes.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  });

  it("the sky is decoration, not read aloud; the receiver goes away with the screen", () => {
    const { container, unmount } = render(<SetupScreen languages={["en-US"]} />);
    for (const c of container.querySelectorAll("canvas")) expect(c.closest("[aria-hidden]")).not.toBeNull();
    unmount();
    expect(() => window.earendel?.setup?.(":exit 1")).not.toThrow();
  });
});
