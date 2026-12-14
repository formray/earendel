import { afterEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { fakeHost } from "@/pages/testing";
import { useStore } from "@/state/store";
import { onboardingPorts, type LookPort } from "./bind";

afterEach(() => vi.unstubAllGlobals());

const SAVED: Settings = { language: "it", appearance: "system", tool_calls: "default", voice: { enabled: true, interruption: false }, web_search_default: false, params: {}, variables: {}, person: { name: "Ada", call_name: "", about: "" }, onboarding_seen: false };

const look = (): LookPort => ({ accents: [], current: () => ({ accent: "sage", theme: "light", layout: "develop" }), preview: vi.fn(), restore: vi.fn(), save: vi.fn() });

describe("the presentation's ports in the app", () => {
  it("starts from 6b's look and the host's person; Save keeps the look and then the answers", async () => {
    const calls = fakeHost((m, p) => {
      if (m === "GET" && p === "/settings") return [200, SAVED];
      if (m === "POST" && p === "/onboarding") return [200, { settings: SAVED, memory_failures: [] }];
      return undefined;
    });
    const l = look();
    const ports = onboardingPorts(useStore.getState().api!, l, { home: "/Users/ada", voice: true });
    const start = await ports.load();
    expect(start).toMatchObject({ name: "Ada", accent: "sage", theme: "light", layout: "develop", language: "it", voice: true, folder: null, connected: [] });
    await ports.save({ ...start, accent: "earendel" }, start);
    expect(l.save).toHaveBeenCalledWith({ accent: "earendel", theme: "light", layout: "develop" });
    expect(calls).toEqual(["GET /settings", "POST /onboarding"]);
  });
});
