import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Settings } from "@/contract";
import { runCommand } from "@/frame/shell";
import type { OnboardingPorts } from "@/onboarding/ports";
import { useStore } from "@/state/store";
import { OnboardingGate } from "./OnboardingGate";

// The presentation's three entry points (6a, 2026-12-04): the first launch (`settings.onboarding_seen` false),
// Settings › General › Redo and Help › Replay (both the `onboarding` command).

let given: OnboardingPorts | null = null;
vi.mock("./onboardingLook", () => ({ lookPort: () => ({ accents: [], current: () => ({ accent: "blue", theme: "system", layout: "simple" }), preview: () => {}, restore: () => {}, save: () => {} }) }));
vi.mock("@/onboarding/Onboarding", () => ({
  Onboarding: ({ ports, onClose }: { ports: OnboardingPorts; onClose: () => void }) => {
    given = ports;
    return (
      <div role="dialog" aria-label="Arc’s introduction">
        <button onClick={onClose}>Done</button>
      </div>
    );
  },
}));

const seen = (v: boolean) => useStore.setState({ api: { host: () => ({}) } as unknown as ChatApi, settings: { onboarding_seen: v } as Settings });
const shown = () => screen.queryByRole("dialog", { name: "Arc’s introduction" });

afterEach(() => {
  cleanup();
  given = null;
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("the presentation's entry points", () => {
  it("opens on the first launch and not again in this window once closed", () => {
    seen(false);
    render(<OnboardingGate />);
    expect(shown()).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(shown()).toBeNull();
  });

  it("stays open on the first launch when its save marks it seen, so its last step and Arc's greeting show (050-7.5)", () => {
    seen(false);
    render(<OnboardingGate />);
    act(() => void seen(true));
    expect(shown()).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(shown()).toBeNull();
  });

  it("opens again on the `onboarding` command, after it was seen", () => {
    seen(true);
    render(<OnboardingGate />);
    expect(shown()).toBeNull();
    act(() => void runCommand("onboarding"));
    expect(shown()).toBeTruthy();
  });

  it("asks the shell for a folder and the Mac's apps, and opens a connector on its page", async () => {
    const pickFiles = vi.fn(async () => ["/Users/me/Code"]);
    const scanMac = vi.fn(async () => ({ apps: ["Blender"], tools: [] }));
    (window as { earendelShell?: unknown }).earendelShell = { pickFiles, scanMac };
    seen(false);
    render(<OnboardingGate />);
    expect(await given!.pickFolder!()).toBe("/Users/me/Code");
    expect(pickFiles).toHaveBeenCalledWith({ directory: true });
    expect(await given!.scanMac!()).toEqual({ apps: ["Blender"], tools: [] });
    const opened = vi.fn();
    const { onCommand } = await import("@/frame/shell");
    const off = onCommand("open-page", opened);
    given!.connectors!.open("github");
    off();
    expect(opened).toHaveBeenCalledWith("connectors/github");
  });

  it("in a plain browser offers no folder picker and no scan", () => {
    seen(false);
    render(<OnboardingGate />);
    expect(given!.pickFolder).toBeUndefined();
    expect(given!.scanMac).toBeUndefined();
    expect(given!.home).toBe("");
  });

  it("takes the home folder and whether the voice is in the app from the shell (gap C.3)", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { info: vi.fn(async () => ({ home: "/Users/me", voice: false })) };
    seen(false);
    await act(async () => void render(<OnboardingGate />));
    expect(given!.home).toBe("/Users/me");
    expect(given!.voice).toBe(false);
  });
});
