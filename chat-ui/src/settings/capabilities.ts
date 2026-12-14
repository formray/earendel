import { msg } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";

// The Capabilities page (CapabilitiesPage.swift): Arc's tools grouped by kind, where each works,
// whether it needs the internet and its state on this Mac, then the models. Everything comes from
// `GET /earendel/capabilities` (capabilities.rs); the page decides nothing. A switch is drawn only
// where the host offers one, and flipping it posts `{"on": bool}` to `/earendel/capabilities/{id}`.

export const CAPABILITIES_PATH = "/capabilities";

export type CapabilityTool = {
  id: string;
  title: string;
  detail: string;
  place: "chat" | "projects" | "both";
  internet: boolean;
  state: "active" | "off" | "unavailable";
  reason?: string;
  switchable: boolean;
};

export type CapabilityModel = { name: string; quant: string; slotText: string; context?: number; loaded: boolean };

export type Capabilities = {
  groups: { title: string; tools: CapabilityTool[] }[];
  /** Undefined when the model engine did not answer. */
  models?: CapabilityModel[];
};

export function parseTool(v: unknown): CapabilityTool | null {
  const o = obj(v);
  const [id, title, detail, where, state] = [str(o.id), str(o.title), str(o.description), str(o.where), str(o.state)];
  if (!id || !title || detail === undefined || !where || !state) return null;
  return {
    id,
    title,
    detail,
    place: where === "chat" || where === "projects" ? where : "both",
    internet: bool(o.internet) ?? false,
    state: state === "active" || state === "off" ? state : "unavailable",
    reason: str(o.reason),
    switchable: bool(o.switch) ?? false,
  };
}

export function parseCapabilities(v: unknown): Capabilities {
  const o = obj(v);
  const groups = arr(o.groups).flatMap((g) => {
    const title = str(obj(g).title);
    return title ? [{ title, tools: arr(obj(g).tools).flatMap((t) => parseTool(t) ?? []) }] : [];
  });
  const models = Array.isArray(o.models)
    ? o.models.flatMap((m) => {
        const x = obj(m);
        const name = str(x.name);
        return name ? [{ name, quant: str(x.quant) ?? "", slotText: str(x.slot_text) ?? "", context: num(x.context), loaded: bool(x.loaded) ?? false }] : [];
      })
    : undefined;
  return { groups, models };
}

/** The page after one tool's switch answered: the host's row replaces the old one. */
export function replaceTool(c: Capabilities, tool: CapabilityTool): Capabilities {
  return { ...c, groups: c.groups.map((g) => ({ ...g, tools: g.tools.map((t) => (t.id === tool.id ? tool : t)) })) };
}

export const PLACE: Record<CapabilityTool["place"], string> = { chat: msg("Chat"), projects: msg("Projects"), both: msg("Chat and projects") };
export const STATE: Record<CapabilityTool["state"], string> = { active: msg("On"), off: msg("Off"), unavailable: msg("Not available") };

/** «Inkling 2 Mini · Q8_0». */
export const modelTitle = (m: CapabilityModel) => (m.quant ? `${m.name} · ${m.quant}` : m.name);
