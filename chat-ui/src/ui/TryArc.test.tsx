import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { emptyApp } from "@/state/app";
import { clearDraftChoice, useDraftChoice } from "@/state/choice";
import { useStore } from "@/state/store";
import { examples } from "./tryArcExamples";
import { ConversationView } from "./ConversationView";

const send = vi.fn();
function setup() {
  clearDraftChoice();
  useStore.setState({
    api: { send, activity: async () => ({}), host: () => ({ request: async () => ({}) }) } as unknown as ChatApi,
    models: { models: (["light","medium","heavy"] as const).map((slot, i) => ({
      slot, id: "local-" + slot, name: ["Gemma","Inkling","Muse"][i]!, available: i !== 1, reasoning: [], vision:false, cloud:false,
    })), default:"local-light" },
    app:emptyApp(), activeId:null, conv:null, convError:undefined,
  });
  render(<Tooltip.Provider><ConversationView id={null} /></Tooltip.Provider>);
  return screen.getByRole("textbox") as HTMLTextAreaElement;
}

afterEach(() => {
  cleanup(); localStorage.clear(); sessionStorage.clear(); clearDraftChoice();
  expect(send).not.toHaveBeenCalled();
});
function open() {
  fireEvent.click(screen.getByRole("button", {name:"Try with Arc"}));
  return within(screen.getByRole("dialog",{name:"Try with Arc"}));
}

it("leaves the welcome unchanged until opened and never downloads a missing level", () => {
  const box = setup();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(within(screen.getByRole("region",{name:"Suggested"})).getAllByRole("button")).toHaveLength(3);
  const win = open();
  fireEvent.click(win.getByRole("button",{name:"Medium"}));
  fireEvent.click(win.getByRole("button",{name:"The festival sound desk"}));
  expect((win.getByRole("button",{name:"Draft with Medium"}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(win.getByRole("button",{name:"Close"}));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(useDraftChoice.getState().model).toBeNull();
  expect(box.value).toBe("");
});

it("prepares only the selected editable example, using the explicitly named local model", () => {
  const box = setup();
  const win = open();
  fireEvent.click(win.getByRole("button",{name:"Heavy"}));
  fireEvent.click(win.getByRole("button",{name:"Keeper of the lighthouse"}));
  expect(win.getByText("Arc on this Mac · Muse")).toBeTruthy();
  expect(box.value).toBe("");
  fireEvent.click(win.getByRole("button",{name:"Draft with Heavy"}));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(box.value).toMatch(/lighthouse/);
  expect(useDraftChoice.getState().model).toBe("local-heavy");
});

it("separates local helpers from cloud review and keeps an existing draft intact", () => {
  const box = setup();
  fireEvent.change(box,{target:{value:"Keep this draft"}});
  const win = open();
  fireEvent.click(win.getByRole("button",{name:"Local agents"}));
  fireEvent.click(win.getByRole("button",{name:"Backstage planner"}));
  expect(win.getByText(/local subagents/)).toBeTruthy();
  expect(win.queryByText(/Claude Code/)).toBeNull();
  fireEvent.click(win.getByRole("button", {name:"Back to examples"}));
  fireEvent.click(win.getByRole("button",{name:"Cloud delegation"}));
  fireEvent.click(win.getByRole("button",{name:"Flight over the archipelago"}));
  expect(win.getByText(/Blender.*Astra|Astra.*Blender/)).toBeTruthy();
  expect((win.getByRole("button",{name:"Draft with Light"}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(win.getByRole("button",{name:"Close"}));
  expect(box.value).toBe("Keep this draft");
  expect(useDraftChoice.getState().model).toBeNull();
});

it("places a cloud request in a local draft without sending, starting a connector or granting consent", () => {
  const box = setup();
  const win = open();
  fireEvent.click(win.getByRole("button",{name:"Cloud delegation"}));
  fireEvent.click(win.getByRole("button",{name:"Flight over the archipelago"}));
  fireEvent.click(win.getByRole("button",{name:"Draft with Light"}));
  expect(box.value).toMatch(/Astra/);
  expect(box.value).toMatch(/Claude Code/);
  expect(box.value).toMatch(/Blender/);
  expect(useDraftChoice.getState().model).toBe("local-light");
});

it("shows six illustrated choices per mode and keeps the editor untouched while browsing", () => {
  const box = setup();
  const win = open();
  const all = Object.values(examples).flat();
  expect(new Set(all.map(e => e.id)).size).toBe(30);
  for (const [mode, items] of Object.entries(examples)) {
    const name = mode === "team" ? "Local agents" : mode === "cloud" ? "Cloud delegation" : mode.charAt(0).toUpperCase()+mode.slice(1);
    fireEvent.click(win.getByRole("button",{name}));
    expect(items).toHaveLength(6);
    for (const e of items) {
      expect(e.prompt.it && e.prompt.en && e.check.it && e.check.en && e.summary.it && e.summary.en).toBeTruthy();
      const card = win.getByRole("button", {name:e.title.en});
      expect(card.querySelector("svg g")).toBeTruthy();
      expect(card.textContent).toContain(e.summary.en);
    }
  }
  expect(box.value).toBe("");
  expect(useDraftChoice.getState().model).toBeNull();
});

it("searches all modes, remembers results on Back and prepares the selected matching prompt", () => {
  const box = setup();
  const win = open();
  const search = win.getByRole("searchbox");
  fireEvent.change(search, {target:{value:"zzxyz"}});
  expect(win.getByText("No results")).toBeTruthy();
  fireEvent.change(search, {target:{value:"faro"}});
  expect(win.getByRole("button", {name:"Keeper of the lighthouse"})).toBeTruthy();
  fireEvent.change(search, {target:{value:"LIGHTHOUSE"}});
  fireEvent.click(win.getByRole("button", {name:"Keeper of the lighthouse"}));
  expect(box.value).toBe("");
  fireEvent.click(win.getByRole("button", {name:"Back to examples"}));
  expect((win.getByRole("searchbox") as HTMLInputElement).value).toBe("LIGHTHOUSE");
  fireEvent.click(win.getByRole("button", {name:"Keeper of the lighthouse"}));
  fireEvent.click(win.getByRole("button", {name:"Draft with Heavy"}));
  expect(useDraftChoice.getState().model).toBe("local-heavy");
  expect(box.value).toBe(examples.heavy[0]!.prompt.en);
});

it("previews the next example without leaving the selected level", () => {
  const box = setup();
  const win = open();
  fireEvent.click(win.getByRole("button", {name:"Festival at dusk"}));
  fireEvent.click(win.getByRole("button", {name:"Next example"}));
  expect(win.getByText(examples.light[1]!.check.en)).toBeTruthy();
  fireEvent.click(win.getByRole("button", {name:"Draft with Light"}));
  expect(box.value).toBe(examples.light[1]!.prompt.en);
});
