import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { renderPage } from "@/pages/testing";
import { emptyAnswers, type Answers } from "./model";
import { Onboarding } from "./Onboarding";
import type { OnboardingPorts } from "./ports";

afterEach(cleanup);

function ports(over: Partial<OnboardingPorts> = {}, start: Partial<Answers> = {}) {
  const p: OnboardingPorts = {
    home: "/Users/me",
    voice: false,
    accents: [{ id: "earendel", name: "Earendel", color: "#1f5f7a" }, { id: "sage", name: "Sage", color: "#2e6650" }],
    load: async () => ({ ...emptyAnswers(), accent: "earendel", language: "en", ...start }),
    preview: vi.fn(),
    restore: vi.fn(),
    save: vi.fn(async () => ({ memoryFailures: [] })),
    skip: vi.fn(async () => {}),
    greeting: async () => null,
    ...over,
  };
  return { p };
}

const go = () => fireEvent.click(screen.getByRole("button", { name: "Continue" }));

describe("the presentation", () => {
  it("walks the questions, saves the answers and their memory lines, then greets", async () => {
    const { p } = ports({ greeting: async () => "Welcome, Beppe." });
    const onClose = vi.fn();
    renderPage(<Onboarding ports={p} onClose={onClose} />);
    expect(await screen.findByText(/What’s your name/)).toBeTruthy();
    expect(screen.getByText("Introduction · 1 of 8")).toBeTruthy();
    go();
    expect(screen.getByText("Write your name to continue.")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Your name" }), { target: { value: "Beppe" } });
    go();
    expect(screen.getByText(/Pick a color/)).toBeTruthy();
    for (let i = 0; i < 7; i++) go();
    const summary = screen.getByRole("list", { name: "Summary" });
    expect(within(summary).getAllByRole("button", { name: /^Edit / })).toHaveLength(8);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Introduction complete");
    expect(p.save).toHaveBeenCalledWith(expect.objectContaining({ name: "Beppe", language: "en" }), expect.objectContaining({ name: "" }));
    expect(screen.queryByText(/Settings › Memory and backup/)).toBeNull();
    expect(await screen.findByText("Welcome, Beppe.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Start" }));
    expect(onClose).toHaveBeenCalled();
  });

  it("shows the fixed line when no model answers, and says where to find what memory did not keep", async () => {
    for (const save of [async () => ({ memoryFailures: ["about: memory_full"] }), async () => Promise.reject(new Error("down"))]) {
      const { p } = ports({ save }, { name: "Beppe" });
      renderPage(<Onboarding ports={p} onClose={() => {}} />);
      await screen.findByText(/What’s your name/);
      for (let i = 0; i < 8; i++) go();
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(await screen.findByText("Nice to meet you, Beppe. I'm ready when you are.")).toBeTruthy();
      expect(screen.getByText(/Settings › Memory and backup/)).toBeTruthy();
      cleanup();
    }
  });

  it("drags the window from its background, never from its controls", async () => {
    const { p } = ports();
    renderPage(<Onboarding ports={p} onClose={vi.fn()} />);
    await screen.findByText(/What’s your name/);
    expect(screen.getByRole("dialog").hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(screen.getByRole("button", { name: "Continue" }).hasAttribute("data-tauri-drag-region")).toBe(false);
    expect(screen.getByRole("textbox", { name: "Your name" }).hasAttribute("data-tauri-drag-region")).toBe(false);
  });

  it("Skip puts the look back and saves nothing", async () => {
    const { p } = ports();
    const onClose = vi.fn();
    renderPage(<Onboarding ports={p} onClose={onClose} />);
    fireEvent.click(await screen.findByRole("button", { name: "Skip" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(p.restore).toHaveBeenCalled();
    expect(p.skip).toHaveBeenCalled();
    expect(p.save).not.toHaveBeenCalled();
  });

  it("shows a colour at once, before anything is saved", async () => {
    const { p } = ports({}, { name: "Beppe" });
    renderPage(<Onboarding ports={p} onClose={() => {}} />);
    await screen.findByText(/What’s your name/);
    go();
    fireEvent.click(screen.getByRole("radio", { name: "Sage" }));
    expect(p.preview).toHaveBeenLastCalledWith({ accent: "sage", theme: "dark", layout: "simple" });
  });

  it("looks at the Mac's apps only after a yes, then suggests and opens a connector", async () => {
    const scanMac = vi.fn(async () => ({ apps: ["Notion"], tools: ["git"] }));
    const open = vi.fn();
    const list = async () => [{ id: "github", title: "GitHub", connected: false, state_text: "not connected" }, { id: "notion", title: "Notion", connected: false }, { id: "slack", title: "Slack", connected: false }];
    const { p } = ports({ scanMac, connectors: { list, open } }, { name: "Beppe" });
    renderPage(<Onboarding ports={p} onClose={() => {}} />);
    await screen.findByText(/What’s your name/);
    for (let i = 0; i < 4; i++) go();
    expect(screen.getByText(/connect the apps you use/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Yes, have a look" }));
    const tips = await screen.findByRole("list", { name: "Suggested" });
    expect(within(tips).getAllByRole("button").map((b) => b.textContent)).toEqual(["GitHub", "Notion"]);
    expect(scanMac).toHaveBeenCalledTimes(1);
    fireEvent.click(within(tips).getByRole("button", { name: "Connect GitHub, not connected" }));
    expect(open).toHaveBeenCalledWith("github");
  });

  it("does not look at anything when the apps question is passed", async () => {
    const scanMac = vi.fn(async () => ({ apps: [], tools: [] }));
    const { p } = ports({ scanMac }, { name: "Beppe" });
    renderPage(<Onboarding ports={p} onClose={() => {}} />);
    await screen.findByText(/What’s your name/);
    for (let i = 0; i < 5; i++) go();
    expect(screen.getByText(/Which language/)).toBeTruthy();
    expect(scanMac).not.toHaveBeenCalled();
  });

  it("asks in Italian when the app is in Italian", async () => {
    const { p } = ports();
    renderPage(<Onboarding ports={p} onClose={() => {}} />, "it");
    expect(await screen.findByText(/Come ti chiami/)).toBeTruthy();
    expect(screen.getByText("Presentazione · 1 di 8")).toBeTruthy();
  });
});
