import { afterEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { fakeHost } from "@/pages/testing";
import { useStore } from "@/state/store";
import { emptyAnswers, type Answers } from "./model";
import { hostPerson } from "./host";
import { hostPrefsInTest } from "@/settings/hostPrefsInTest";

afterEach(() => vi.unstubAllGlobals());

const SAVED: Settings = {
  language: "en",
  appearance: "system",
  tool_calls: "default",
  voice: { enabled: false, voice: "alba", interruption: true },
  web_search_default: false, params: {}, variables: {},
  person: { name: "Ada", call_name: "Ady", about: "I build Mac apps.", projects_folder: "/Users/ada/Code" },
  onboarding_seen: true,
};

const person = () => hostPerson(useStore.getState().api!);
const answers = (over: Partial<Answers>): Answers => ({ ...emptyAnswers(), accent: "earendel", ...over });

describe("the presentation's person, language and voice on the host (contract 1.12.0, 1.13.0)", () => {
  it("starts from the person the host keeps, for a redo", async () => {
    fakeHost((m, p) => (m === "GET" && p === "/settings" ? [200, SAVED] : undefined));
    expect(await person().load()).toEqual({ name: "Ada", callName: "Ady", about: "I build Mac apps.", folder: "/Users/ada/Code", language: "en", voice: false });
  });

  it("a first start with no person and a language the presentation does not offer starts in English", async () => {
    fakeHost((m, p) => (m === "GET" && p === "/settings" ? [200, { ...SAVED, language: "de", person: { name: "", call_name: "", about: "" } }] : undefined));
    expect(await person().load()).toEqual({ name: "", callName: "", about: "", folder: null, language: "en", voice: false });
  });

  it("Save sends the answers in one POST /onboarding and passes on the memory lines the host could not write", async () => {
    let sent: unknown;
    const calls = fakeHost((m, p, body) => {
      if (m === "POST" && p === "/onboarding") return (sent = body), [200, { settings: SAVED, memory_failures: ["about: disk full"] }];
      return undefined;
    });
    const a = answers({ name: "  Ada  Lovelace ", callName: "Ady", about: "Builds\nMac apps", folder: "/Users/ada/Code", language: "it", voice: null });
    expect(await person().save(a, a)).toEqual({ memoryFailures: ["about: disk full"] });
    expect(sent).toEqual({ name: "Ada Lovelace", call_name: "Ady", about: "Builds Mac apps", projects_folder: "/Users/ada/Code", language: "it" });
    // No voice chosen: the voice settings stay as they are.
    expect(calls).toEqual(["POST /onboarding"]);
  });

  it("a voice answer that changed is written to the voice settings, keeping the voice and interruption", async () => {
    let patched: unknown;
    const calls = fakeHost((m, p, body) => {
      if (m === "POST" && p === "/onboarding") return [200, { settings: SAVED, memory_failures: [] }];
      if (m === "PATCH" && p === "/settings") return (patched = body), [200, SAVED];
      return undefined;
    });
    const start = answers({ name: "Ada", voice: false });
    expect(await person().save({ ...start, voice: true }, start)).toEqual({ memoryFailures: [] });
    expect(patched).toEqual({ voice: { enabled: true, voice: "alba", interruption: true } });
    expect(calls).toEqual(["POST /onboarding", "PATCH /settings"]);
  });

  it("a voice answer that changed also turns Quick Entry's dictation on or off, as 0.5's did", async () => {
    fakeHost((m, p) => {
      if (m === "POST" && p === "/onboarding") return [200, { settings: SAVED, memory_failures: [] }];
      if (m === "PATCH" && p === "/settings") return [200, SAVED];
      return undefined;
    });
    const host = await hostPrefsInTest({ EarendelVoiceDictation: true });
    const on = answers({ name: "Ada", voice: true });
    await person().save({ ...on, voice: false }, on);
    const off = answers({ name: "Ada", voice: false });
    await person().save({ ...off, voice: true }, off);
    // No voice answer: the person's own choice in Settings stays.
    await person().save(answers({ name: "Ada", voice: null }), answers({ name: "Ada", voice: null }));
    await vi.waitFor(() => expect(host.sent).toEqual([{ EarendelVoiceDictation: false }, { EarendelVoiceDictation: true }]));
  });

  it("a refused save is an error the presentation shows as not all saved", async () => {
    fakeHost((m, p) => (m === "POST" && p === "/onboarding" ? [400, { error: { code: "invalid", message: "name is empty" } }] : undefined));
    await expect(person().save(answers({ name: "Ada" }), answers({}))).rejects.toThrow();
  });

  it("Skip marks the presentation seen and changes nothing else", async () => {
    let patched: unknown;
    fakeHost((m, p, body) => (m === "PATCH" && p === "/settings" ? ((patched = body), [200, SAVED]) : undefined));
    await person().skip();
    expect(patched).toEqual({ onboarding_seen: true });
  });

  it("the greeting is the model's line only when a model said it; the host's fixed line is the one already shown", async () => {
    let asked: unknown;
    fakeHost((m, p, body) => (m === "POST" && p === "/onboarding/greeting" ? ((asked = body), [200, { greeting: "Welcome aboard, Ada.", from: "model" }]) : undefined));
    expect(await person().greeting()).toBe("Welcome aboard, Ada.");
    expect(asked).toEqual({});
    fakeHost((m, p) => (m === "POST" && p === "/onboarding/greeting" ? [200, { greeting: "Nice to meet you, Ada. I'm ready when you are.", from: "fixed" }] : undefined));
    expect(await person().greeting()).toBeNull();
  });
});
