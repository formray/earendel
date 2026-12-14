import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { Chat } from "./pages/Chat";
import { variablesSize, withVariable } from "./UserVariables";

const host = vi.hoisted(() => ({ patches: [] as unknown[] }));
vi.mock("@/state/store", async (real) => {
  const mod = await real<typeof import("@/state/store")>();
  return {
    ...mod,
    api: () => ({
      patchSettings: async (p: Record<string, unknown>) => {
        host.patches.push(p);
        return { ...mod.useStore.getState().settings, ...p };
      },
    }),
  };
});

const base = { language: "en", appearance: "dark", tool_calls: "technical", voice: {}, web_search_default: false, person: {}, onboarding_seen: true } as unknown as Settings;
const withVariables = (variables?: Record<string, string>) => useStore.setState({ settings: { ...base, ...(variables ? { variables } : {}) } as Settings });

beforeEach(() => {
  host.patches = [];
});
afterEach(cleanup);

describe("withVariable", () => {
  it("keeps a renamed key in its place, adds a new one last and removes one", () => {
    const m = { city: "Rome", team: "Arc" };
    expect(Object.keys(withVariable(m, "city", "town", "Rome") as object)).toEqual(["town", "team"]);
    expect(withVariable(m, null, "lang", "it")).toEqual({ city: "Rome", team: "Arc", lang: "it" });
    expect(withVariable(m, "city", null)).toEqual({ team: "Arc" });
  });

  it("refuses today's bad keys and the host's limits", () => {
    expect(withVariable({}, null, "City", "x")).toBe("Variable keys must use lowercase snake case.");
    expect(withVariable({}, null, "1st", "x")).toBe("Variable keys must use lowercase snake case.");
    expect(withVariable({ a: "1" }, null, "a", "2")).toBe("Variable keys must be unique.");
    expect(withVariable({}, null, "a", "x".repeat(20_001))).toBe("A value can be at most 20,000 characters.");
    const big = Object.fromEntries(Array.from({ length: 5 }, (_, i) => [`k${i}`, "x".repeat(19_999)]));
    expect(withVariable(big, null, "more", "x".repeat(100))).toBe("All variables together can be at most 100,000 characters.");
  });

  it("counts as the host does: a value by characters, the map as Python's json.dumps writes it", () => {
    // len(json.dumps(m)) in Python 3 for this map is 105; for {} it is 2.
    const m = { city: "Roma", quote: 'say "hi"\\ok', emoji: "caf\u00e9 \u{1F600}", tab: "a\tb\u0001\u007f" };
    expect(variablesSize(m)).toBe(105);
    expect(variablesSize({})).toBe(2);
    // An emoji is one character to the host's per-value limit, though two UTF-16 units here.
    const v = "\u{1F600}" + "x".repeat(19_999); // 20,001 UTF-16 units, 20,000 characters
    expect(withVariable({}, null, "a", v)).toEqual({ a: v });
    expect(withVariable({}, null, "a", v + "x")).toBe("A value can be at most 20,000 characters.");
    // Near the limit by keys and values alone, but over it once quoted and escaped.
    const near = { a: "\u00e9".repeat(19_990), b: "x".repeat(19_990) };
    expect(variablesSize(near)).toBeGreaterThan(100_000);
    expect(withVariable({ b: near.b }, null, "a", near.a)).toBe("All variables together can be at most 100,000 characters.");
  });
});

describe("Chat › User variables", () => {
  it("lists them with their count, says when there are none, and adds one", async () => {
    withVariables({});
    render(<Chat sub={4} title="User variables" />);
    expect(screen.getByText("User variables · 0")).toBeTruthy();
    expect(screen.getByText("No user variables configured.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    const dialog = screen.getByRole("dialog", { name: "Add User Variable" });
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Variable key" }), { target: { value: "My City" } });
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Variable value" }), { target: { value: "Rome" } });
    await act(async () => fireEvent.click(within(dialog).getByRole("button", { name: "Done" })));
    expect(within(dialog).getByRole("alert").textContent).toBe("Variable keys must use lowercase snake case.");
    expect(host.patches).toEqual([]);
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Variable key" }), { target: { value: " my_city " } });
    await act(async () => fireEvent.click(within(dialog).getByRole("button", { name: "Done" })));
    expect(host.patches).toEqual([{ variables: { my_city: "Rome" } }]);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("User variables · 1")).toBeTruthy();
    expect(screen.getByText("my_city")).toBeTruthy();
  });

  it("edits one in place and deletes one, sending the whole map each time", async () => {
    withVariables({ city: "Rome", team: "Arc" });
    render(<Chat sub={4} title="User variables" />);
    fireEvent.click(screen.getByRole("button", { name: "Edit city" }));
    let dialog = screen.getByRole("dialog", { name: "Edit User Variable" });
    expect((within(dialog).getByRole("textbox", { name: "Variable value" }) as HTMLTextAreaElement).value).toBe("Rome");
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Variable value" }), { target: { value: "Milan" } });
    await act(async () => fireEvent.click(within(dialog).getByRole("button", { name: "Done" })));
    fireEvent.click(screen.getByRole("button", { name: "Edit team" }));
    dialog = screen.getByRole("dialog", { name: "Edit User Variable" });
    await act(async () => fireEvent.click(within(dialog).getByRole("button", { name: "Delete" })));
    expect(host.patches).toEqual([{ variables: { city: "Milan", team: "Arc" } }, { variables: { city: "Milan" } }]);
  });

  it("Cancel changes nothing", () => {
    withVariables({ city: "Rome" });
    render(<Chat sub={4} title="User variables" />);
    fireEvent.click(screen.getByRole("button", { name: "Edit city" }));
    const dialog = screen.getByRole("dialog", { name: "Edit User Variable" });
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Variable value" }), { target: { value: "Milan" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(host.patches).toEqual([]);
    expect(screen.getByText("Rome")).toBeTruthy();
  });

  it("says so on a host without them", () => {
    withVariables();
    render(<Chat sub={4} title="User variables" />);
    expect(screen.getByRole("status").textContent).toContain("does not keep your variables yet");
    expect(screen.queryByRole("button", { name: "Add" })).toBeNull();
  });
});
