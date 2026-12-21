import type { ChatApi } from "@/api/client";
import { hostApi } from "../host";

/*
 * Memory as the host keeps it (host/crates/host/src/personal_memory.rs `payload`), under the chat API
 * as proposed in gap G1 (docs/0.6.0/pages-progress.md). These shapes move to the generated contract when
 * session 2 mounts the routes; this file is the only one that names them.
 */

/** `source`: `chat` (said in a chat), `page` (written here), `proposal` (Arc proposed it). */
export type MemoryEntry = { id: string; text: string; source: string; added_at?: number | null };

export type MemoryView = { entries: MemoryEntry[]; pending: MemoryEntry[]; used: number; limit: number; entry_limit: number; cloud: boolean };

/** What earlier jobs taught (host lessons.rs): a lesson from a correction, a recipe from a confirmed delivery. */
export type LearnedItem = { id: string; type: "lesson" | "recipe" | string; text: string; kind: string; source_job: string };

export type LearnedList = { items: LearnedItem[] };

/** A skill Arc learned from a job the person let stand (host learned_skills.rs): it reads it in similar jobs. */
export type LearnedSkill = { name: string; description: string; created: string; job: string | null; source?: string; revisable?: boolean };
export type StrategyDraft = { name: string; description: string; body: string; projects: number; setbacks: number; token: string };
export type GuideVersions = { current: string; previous: string; token: string };

/** `on`: learning from use is on (Settings › Capabilities). */
export type LearnedSkills = { on: boolean; skills: LearnedSkill[]; archived?: LearnedSkill[] };

const id = (value: string) => encodeURIComponent(value);

export function memoryApi(api: ChatApi) {
  const host = hostApi(api);
  return {
    view: () => host.request<MemoryView>("GET", "/memory"),
    add: (text: string) => host.request<MemoryView>("POST", "/memory/entries", { text }),
    edit: (entry: string, text: string) => host.request<MemoryView>("POST", `/memory/entries/${id(entry)}`, { text }),
    confirm: (entry: string) => host.request<MemoryView>("POST", `/memory/entries/${id(entry)}/confirm`),
    remove: (entry: string) => host.request<MemoryView>("DELETE", `/memory/entries/${id(entry)}`),
    cloud: (on: boolean) => host.request<MemoryView>("POST", "/memory/cloud", { on }),
    learned: () => host.request<LearnedList>("GET", "/memory/learned"),
    forget: (item: string) => host.request<LearnedList>("DELETE", `/memory/learned/${id(item)}`),
    skills: () => host.request<LearnedSkills>("GET", "/memory/skills"),
    strategyDrafts: () => host.request<{ drafts: StrategyDraft[] }>("GET", "/memory/skills/experience/drafts"),
    decideStrategy: (token: string, action: "approve" | "dismiss") =>
      host.request<LearnedSkills & { drafts: StrategyDraft[] }>("POST", `/memory/skills/experience/drafts/${id(token)}/${action}`),
    guideVersions: (name: string) => host.request<GuideVersions>("GET", `/memory/skills/${id(name)}/revisions`),
    rollbackGuide: (name: string, token: string) => host.request<LearnedSkills>("POST", `/memory/skills/${id(name)}/rollback-${id(token)}`),
    /** Out of what Arc reads, kept in the archive (never deleted). */
    archiveSkill: (name: string) => host.request<LearnedSkills>("POST", `/memory/skills/${id(name)}/archive`),
    /** Undo of an archive. */
    restoreSkill: (name: string) => host.request<LearnedSkills>("POST", `/memory/skills/${id(name)}/restore`),
    /** Earendel's ARC.md: the person's instructions for every project, read by every job. */
    instructions: () => host.request<{ text: string }>("GET", "/memory/instructions"),
    saveInstructions: (text: string) => host.request<{ text: string }>("POST", "/memory/instructions", { text }),
  };
}

export type MemoryApi = ReturnType<typeof memoryApi>;
