import { act, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { usePrefs } from "./prefs";
import { SettingsWindow } from "./SettingsWindow";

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

const person = { name: "Ada", call_name: "", about: "" };
const settings = { language: "en", appearance: "dark", tool_calls: "technical", voice: {}, web_search_default: false, onboarding_seen: true, person: { ...person, bio: "Old line." }, variables: {} } as unknown as Settings;

beforeEach(async () => {
  host.patches = [];
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
  useStore.setState({ settings });
});

const typeThenEsc = async (name: string, value: string) => {
  const onClose = vi.fn();
  render(
    <Tooltip.Provider>
      <SettingsWindow target={{ item: name.toLowerCase() }} onClose={onClose} />
    </Tooltip.Provider>,
  );
  const field = screen.getByRole("textbox", { name });
  act(() => field.focus());
  fireEvent.change(field, { target: { value } });
  await act(async () => fireEvent.keyDown(field, { key: "Escape", code: "Escape" }));
  expect(onClose).toHaveBeenCalled();
};

describe("a value typed and closed at once with Esc", () => {
  it("is saved, in a profile field", async () => {
    await typeThenEsc("Bio", "New line.");
    expect(host.patches).toEqual([{ person: { ...person, bio: "New line." } }]);
  });

  it("is saved, in the name", async () => {
    await typeThenEsc("Name", "Ada L.");
    expect(host.patches).toEqual([{ person: { ...person, bio: "Old line.", name: "Ada L." } }]);
  });
});
