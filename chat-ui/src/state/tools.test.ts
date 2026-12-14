import { describe, expect, it } from "vitest";
import type { ToolEntry } from "@/contract";
import { sentIds, toggled, toolsOn } from "./tools";

// S2's list (1.53.0), 0.5's defaults: Write a file and Past sessions on, Connectors off.
const tools: ToolEntry[] = [
  { id: "write_file", name: "Write a file", description: "", kind: "tool", default_on: true, local_only: false },
  { id: "earendel-connettori", name: "Connectors", description: "", kind: "server", default_on: false, local_only: true },
  { id: "earendel-sessioni", name: "Past sessions", description: "", kind: "server", default_on: true, local_only: true },
];

describe("Arc's tools for a send (1.53.0)", () => {
  it("keeps the host's defaults until the person changes one, and says nothing for them", () => {
    expect(toolsOn(tools, null)).toEqual(["write_file", "earendel-sessioni"]);
    expect(sentIds(tools, null)).toBeNull();
  });

  it("a tool turned on or off is sent as the whole list, in the list's order; back to the defaults sends nothing", () => {
    const on = toggled(tools, null, "earendel-connettori", true);
    expect(on).toEqual(["write_file", "earendel-connettori", "earendel-sessioni"]);
    expect(sentIds(tools, on)).toEqual(on);
    const back = toggled(tools, on, "earendel-connettori", false);
    expect(sentIds(tools, back)).toBeNull();
    const none = toggled(tools, toggled(tools, null, "write_file", false), "earendel-sessioni", false);
    expect(sentIds(tools, none)).toEqual([]);
  });
});
