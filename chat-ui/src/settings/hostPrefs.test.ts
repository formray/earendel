import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import type { ChatEvent } from "@/contract";

// B.4 (session 2's a77599c5b, protocol 1.21.0): the sixteen choices the shell and the host read without this page
// live in GET/PATCH /chat/v1/preferences; the rest stays in the browser's storage. A PATCH answers the whole
// Preferences; a refusal is `400 invalid` with the reason, and nothing of the change is kept.

const host = vi.hoisted(() => ({
  saved: {} as Record<string, unknown>,
  sent: [] as [string, string, unknown][],
  refuse: null as ApiError | null,
  missing: false,
  down: 0,
  follow: null as ((e: ChatEvent) => void) | null,
}));
const DEFAULTS = {
  notifyWhenArcFinishes: true, "EarendelNotify.approval": false, "EarendelNotify.needsAnswer": false, "EarendelNotify.replyReady": true,
  "EarendelNotify.failed": true, "EarendelNotify.background": true, keepMacAwakeWhileArcWorks: true, EarendelShortcuts: {},
  EarendelAutoArchiveDays: 0, EarendelWorkFolder: "", EarendelRepoRoots: [], EarendelRepoExcludes: ["node_modules", ".build", "build", "target", "Library", ".Trash"],
  EarendelVoiceDictation: true, EarendelVoiceLanguage: "auto", EarendelVoiceMaxSeconds: 0, EarendelTerminalEnv: "",
};
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  api: () => ({
    request: async (method: string, path: string, body?: unknown) => {
      host.sent.push([method, path, body]);
      if (host.missing) throw new ApiError(404, "not_found", "not found");
      if (host.down > 0 && host.down--) throw new TypeError("Failed to fetch");
      if (method === "PATCH" && host.refuse) throw host.refuse;
      if (method === "PATCH") host.saved = { ...host.saved, ...(body as object) };
      return host.saved;
    },
  }),
  followAppEvents: (listener: (e: ChatEvent) => void) => {
    host.follow = listener;
    return () => {};
  },
}));

const { HOST_KEYS, loadHostPrefs, pref, resetHostPrefs, setPref, usePrefs, writeHostPrefs } = await import("./prefs");
const copy = () => JSON.parse(localStorage.getItem("earendel.prefs") ?? "{}");

beforeEach(() => {
  localStorage.clear();
  host.saved = { ...DEFAULTS };
  host.sent = [];
  host.refuse = null;
  host.missing = false;
  host.down = 0;
  usePrefs.setState({ values: {}, host: "waiting" });
  usePrefs.getState().load();
});

describe("the choices the host keeps", () => {
  it("are the sixteen of the B.4 list, the terminal's variables among them", () => {
    expect(HOST_KEYS).toHaveLength(16);
    expect(HOST_KEYS).toContain("EarendelTerminalEnv");
    expect(HOST_KEYS).not.toContain("EarendelTheme");
  });

  it("come from the host, and none of them stays in the browser's storage", async () => {
    localStorage.setItem("earendel.prefs", JSON.stringify({ EarendelNotify_x: 1, "EarendelNotify.approval": true, EarendelDensity: "compact" }));
    usePrefs.getState().load();
    expect(usePrefs.getState().values).toEqual({ EarendelDensity: "compact" });
    host.saved = { ...DEFAULTS, EarendelAutoArchiveDays: 14 };
    await loadHostPrefs();
    expect(usePrefs.getState().host).toBe("ready");
    expect(pref("EarendelAutoArchiveDays")).toBe(14);
    expect(pref("EarendelDensity")).toBe("compact");
    setPref("EarendelDensity", "comfortable");
    expect(JSON.parse(localStorage.getItem("earendel.prefs")!)).toEqual({});
  });

  it("are written one key at a time, shown at once and then as the host answered", async () => {
    await loadHostPrefs();
    expect(setPref("EarendelVoiceMaxSeconds", 60)).toBe(true);
    expect(pref("EarendelVoiceMaxSeconds")).toBe(60);
    await vi.waitFor(() => expect(host.sent.at(-1)).toEqual(["PATCH", "/preferences", { EarendelVoiceMaxSeconds: 60 }]));
    expect(pref("EarendelVoiceMaxSeconds")).toBe(60);
    expect(localStorage.getItem("earendel.prefs") ?? "{}").not.toContain("EarendelVoiceMaxSeconds");
  });

  it("go back to what they were when the host refuses, with its reason", async () => {
    host.saved = { ...DEFAULTS, EarendelTerminalEnv: "JAVA_HOME=/opt/java" };
    await loadHostPrefs();
    host.refuse = new ApiError(400, "invalid", "EarendelTerminalEnv: API_KEY looks like a secret: keys are not kept here");
    const r = await writeHostPrefs({ EarendelTerminalEnv: "API_KEY=x" });
    expect(r).toEqual({ ok: false, reason: "EarendelTerminalEnv: API_KEY looks like a secret: keys are not kept here" });
    expect(pref("EarendelTerminalEnv")).toBe("JAVA_HOME=/opt/java");
  });

  it("show every value the host keeps, up to its own limits", async () => {
    const env = Array.from({ length: 12 }, (_, i) => `NOTE_${i}=${"x".repeat(990)}`).join("\n");
    const folder = "/" + "f".repeat(2000);
    const roots = Array.from({ length: 200 }, (_, i) => `/Volumes/R${i}`);
    host.saved = { ...DEFAULTS, EarendelTerminalEnv: env, EarendelWorkFolder: folder, EarendelRepoRoots: roots };
    await loadHostPrefs();
    expect(pref("EarendelTerminalEnv")).toBe(env);
    expect(pref("EarendelWorkFolder")).toBe(folder);
    expect(pref("EarendelRepoRoots")).toEqual(roots);
  });

  it("follow a change made elsewhere (preferences.updated)", async () => {
    await loadHostPrefs();
    host.follow?.({ type: "preferences.updated", data: { ...DEFAULTS, keepMacAwakeWhileArcWorks: false }, seq: 9, at: 1 } as unknown as ChatEvent);
    expect(pref("keepMacAwakeWhileArcWorks")).toBe(false);
  });

  it("are not changed, nor shown as saved, when the host does not have the route", async () => {
    host.missing = true;
    await loadHostPrefs();
    expect(usePrefs.getState().host).toBe("missing");
    host.sent = [];
    expect(setPref("EarendelAutoArchiveDays", 30)).toBe(false);
    expect(pref("EarendelAutoArchiveDays")).toBe(0);
    expect(host.sent).toEqual([]);
  });

  it("are asked again when the host did not answer, and only a missing route says it cannot keep them", async () => {
    vi.useFakeTimers();
    try {
      usePrefs.setState({ host: "waiting" });
      host.down = 1;
      await loadHostPrefs();
      expect(usePrefs.getState().host).toBe("waiting");
      await vi.advanceTimersByTimeAsync(5000);
      expect(usePrefs.getState().host).toBe("ready");
    } finally {
      vi.useRealTimers();
    }
  });
});

// The rest of the page's choices (the look, the layout, Quick Entry…) move to the host as its next minors carry them
// (the coordinator, 2026-12-04). A key is the host's once its answer carries it; until then it stays this window's.
// A copy stays in the browser's storage so the first paint has the person's look.
describe("the page's other choices", () => {
  it("stay this window's while the host's answer does not carry them", async () => {
    await loadHostPrefs();
    host.sent = [];
    expect(setPref("EarendelTheme", "nord")).toBe(true);
    expect(pref("EarendelTheme")).toBe("nord");
    expect(copy()).toEqual({ EarendelTheme: "nord" });
    expect(host.sent).toEqual([]);
  });

  it("are the host's once it carries them: its value wins over the copy, which follows it", async () => {
    localStorage.setItem("earendel.prefs", JSON.stringify({ EarendelTheme: "nord", EarendelDensity: "compact" }));
    usePrefs.getState().load();
    expect(pref("EarendelTheme")).toBe("nord");
    host.saved = { ...DEFAULTS, EarendelTheme: "carta" };
    await loadHostPrefs();
    expect(pref("EarendelTheme")).toBe("carta");
    expect(pref("EarendelDensity")).toBe("compact");
    expect(copy()).toEqual({ EarendelTheme: "carta", EarendelDensity: "compact" });
    host.sent = [];
    expect(setPref("EarendelTheme", "one")).toBe(true);
    await vi.waitFor(() => expect(host.sent).toEqual([["PATCH", "/preferences", { EarendelTheme: "one" }]]));
    expect(copy()).toEqual({ EarendelTheme: "one", EarendelDensity: "compact" });
    host.follow?.({ type: "preferences.updated", data: { ...DEFAULTS, EarendelTheme: "nord" }, seq: 9, at: 1 } as unknown as ChatEvent);
    expect(pref("EarendelTheme")).toBe("nord");
    expect(copy().EarendelTheme).toBe("nord");
  });

  it("can be chosen before the host answers, and that choice goes to it", async () => {
    host.saved = { ...DEFAULTS, EarendelTheme: "carta", EarendelDensity: "compact" };
    expect(setPref("EarendelTheme", "one")).toBe(true);
    expect(pref("EarendelTheme")).toBe("one");
    await loadHostPrefs();
    expect(pref("EarendelTheme")).toBe("one");
    expect(pref("EarendelDensity")).toBe("compact");
    await vi.waitFor(() => expect(host.saved.EarendelTheme).toBe("one"));
    expect(host.sent.filter(([m]) => m === "PATCH")).toEqual([["PATCH", "/preferences", { EarendelTheme: "one" }]]);
  });

  it("go back, copy included, when the host refuses", async () => {
    host.saved = { ...DEFAULTS, EarendelTheme: "carta" };
    await loadHostPrefs();
    host.refuse = new ApiError(400, "invalid", "EarendelTheme: unknown theme");
    expect(await writeHostPrefs({ EarendelTheme: "nord" })).toEqual({ ok: false, reason: "EarendelTheme: unknown theme" });
    expect(pref("EarendelTheme")).toBe("carta");
    expect(copy()).toEqual({ EarendelTheme: "carta" });
  });

  it("stay this window's on a host without the route", async () => {
    host.missing = true;
    await loadHostPrefs();
    expect(setPref("EarendelTheme", "nord")).toBe(true);
    expect(pref("EarendelTheme")).toBe("nord");
    expect(copy()).toEqual({ EarendelTheme: "nord" });
  });

  it("are reset on the host only when it carries them", async () => {
    await loadHostPrefs();
    await resetHostPrefs();
    const first = host.sent.filter(([m]) => m === "PATCH").at(-1)![2] as Record<string, unknown>;
    expect(Object.keys(first)).toHaveLength(15);
    expect(first).not.toHaveProperty("EarendelTheme");
    host.saved = { ...DEFAULTS, EarendelTheme: "carta", settingsLastSection: "voice" };
    await loadHostPrefs();
    await resetHostPrefs();
    const second = host.sent.filter(([m]) => m === "PATCH").at(-1)![2] as Record<string, unknown>;
    expect(second).toMatchObject({ EarendelTheme: "earendel" });
    expect(second).not.toHaveProperty("settingsLastSection");
  });

  it("never include where the Settings window was left, even when a host carries it", async () => {
    host.saved = { ...DEFAULTS, settingsLastSection: "voice" };
    await loadHostPrefs();
    host.sent = [];
    setPref("settingsLastSection", "general");
    expect(pref("settingsLastSection")).toBe("general");
    expect(host.sent).toEqual([]);
  });
});
