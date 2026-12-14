import type { ChatApi } from "@/api/client";
import { hostApi, WINDOW_ID } from "../host";

/*
 * Routines as the host keeps them (host/crates/host/src/routines/), under the chat API as proposed in gap
 * G2 (docs/0.6.0/pages-progress.md); the projects list is the host's `/earendel/projects/choices` shape. These
 * shapes move to the generated contract when session 2 mounts the routes; this file is the only one that
 * names them.
 */

/** `weekday`: 0 = Monday … 6 = Sunday; `time`: «HH:MM», 24 h; `hours`: 1–168. */
export type Schedule = { kind: "daily" | "weekdays"; time: string } | { kind: "weekly"; weekday: number; time: string } | { kind: "hours"; hours: number };

/** Times are in seconds. `session_id` is the chat the run opened. */
export type RoutineRun = { due: number; started?: number; manual?: boolean; late?: boolean; session_id?: string | null; outcome: string; detail?: string | null };

export type Routine = {
  id: string;
  name: string;
  request: string;
  project_id: string;
  schedule: Schedule;
  schedule_text?: string;
  enabled?: boolean;
  next_run?: number | null;
  last_run?: RoutineRun | null;
  history?: RoutineRun[];
  /** Present while a due run waits for Arc to be free. */
  pending?: object | null;
  notes?: string;
  monitor?: { command?: string } | null;
  failures_in_row?: number;
  suggest_pause?: boolean;
};

export type RoutineList = { routines: Routine[]; running?: string | null; starting?: string | null; damaged?: string[] };

/** What Save sends besides `id` (edit) or `project_id` (new). */
export type RoutineInput = { name: string; request: string; schedule: Schedule; notes: string; monitor_command: string };

export type Project = { project_id: string; name?: string };

export function routinesApi(api: ChatApi) {
  const host = hostApi(api);
  return {
    list: () => host.request<RoutineList>("GET", "/routines"),
    // The composer's list (`/projects/choices`): each project by its folder's name, as the composer's
    // project menu names it, not the Projects page's «Arc · date · first files» (C3, 2026-12-09).
    projects: () => host.request<{ projects: Project[] }>("GET", "/projects/choices", undefined, { "X-Earendel-Window": WINDOW_ID }).then((r) => r.projects.map((p) => ({ id: p.project_id, name: p.name || p.project_id }))),
    parse: (schedule: Schedule) => host.request<{ schedule_text: string; next_run?: number | null }>("POST", "/routines/parse", { schedule }),
    create: (project_id: string, input: RoutineInput) => host.request<{ routine?: Routine }>("POST", "/routines/create", { ...input, project_id }),
    edit: (id: string, input: RoutineInput) => host.request<{ routine?: Routine }>("POST", "/routines/edit", { ...input, id }),
    run: (id: string) => host.request<unknown>("POST", "/routines/run", { id }),
    pause: (id: string, paused: boolean) => host.request<unknown>("POST", "/routines/pause", { id, paused }),
    remove: (id: string) => host.request<unknown>("POST", "/routines/delete", { id }),
  };
}

export type RoutinesApi = ReturnType<typeof routinesApi>;
