import { create } from "zustand";
import { api } from "./store";
import type { PromptItem, PromptList } from "./commands";

// The person's Prompts for «/», read from the host each time the list opens, as today's list reads them while it
// shows (SlashCommands.svelte getItems). A host without the route (before 1.37.0) or without Open WebUI (503
// open_webui_unavailable) has none: the list then offers the commands alone, as today with no prompts.

export const usePrompts = create<{ prompts: PromptItem[] }>(() => ({ prompts: [] }));

export function loadPrompts(): void {
  api()
    .request<PromptList>("GET", "/prompts")
    .then(
      (r) => usePrompts.setState({ prompts: Array.isArray(r?.prompts) ? r.prompts : [] }),
      () => usePrompts.setState({ prompts: [] }),
    );
}
