import { create } from "zustand";
import type { ToolEntry, ToolList } from "@/contract";
import { api } from "./store";

// Arc's tools the composer's «+» menu turns on or off for a send (1.53.0: GET /tools, as 0.5's Tools list:
// Write a file, Connectors, Past sessions). Asked once per page; a host without the list: none, and the
// send leaves `tools.ids` out (the host's defaults).

export const useTools = create<{ tools: ToolEntry[] | null }>(() => ({ tools: null }));

let asked = false;

export function loadTools(): void {
  if (asked) return;
  asked = true;
  api()
    .request<ToolList>("GET", "/tools")
    .then(
      (r) => useTools.setState({ tools: Array.isArray(r?.tools) ? r.tools : [] }),
      () => {
        asked = false;
        useTools.setState({ tools: [] });
      },
    );
}

/** The ids on for a send: the person's choice, else the tools on by default. */
export function toolsOn(tools: ToolEntry[], chosen: string[] | null): string[] {
  return chosen ?? tools.filter((t) => t.default_on).map((t) => t.id);
}

/** What the send says: nothing while the choice is the defaults, else the list (an empty one is none). */
export function sentIds(tools: ToolEntry[], chosen: string[] | null): string[] | null {
  if (!chosen) return null;
  const defaults = toolsOn(tools, null);
  const same = chosen.length === defaults.length && chosen.every((id) => defaults.includes(id));
  return same ? null : chosen;
}

/** One tool turned on or off, in the list's order. */
export function toggled(tools: ToolEntry[], chosen: string[] | null, id: string, on: boolean): string[] {
  const now = new Set(toolsOn(tools, chosen));
  if (on) now.add(id);
  else now.delete(id);
  return tools.map((t) => t.id).filter((x) => now.has(x));
}
