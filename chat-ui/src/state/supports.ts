/**
 * What the host can do, from the protocol version it reports (`GET /system`). A feature whose route the
 * contract does not have yet maps to null: its control is drawn disabled and says it needs the host;
 * when session 2 adds the route, its version goes here. Below a feature's version the same holds.
 */
const SINCE = {
  approvals_by_conversation: "1.2.0",
  model_download: "1.3.0",
  activity: "1.3.0",
  terminals: "1.4.0",
  project_files: "1.5.0",
  turns: "1.10.0",
  continue: "1.14.0",
  fork: "1.14.0",
  edit_answer: "1.14.0",
  feedback: "1.14.0",
  speak: "1.14.0",
  personal_memory: "1.28.0",
  controls: "1.31.0",
  variables: "1.34.0",
  /** «$» and Skills in «/»: GET /skills and `skills: [id]` on send and edit (host-workspace, ae559e7a9). */
  skills: "1.37.0",
  /**
   * «#» knowledge: GET /knowledge (1.37.0), the `{kind, id, name}` reference a send takes (1.40.0), and the turn that
   * reads knowledge bases and their files (S2, 71c1fe161). Before it a send's knowledge was stored and not read.
   */
  knowledge: "1.48.0",
  /** «#» chat folders, read in the turn by the files Open WebUI keeps in them (S2, 363174b4d). */
  knowledge_folders: "1.49.0",
  /** Temporary chats: `CreateConversation.temporary`, `Conversation.temporary` (S2, 230de4da1; no other flag). */
  temporary: "1.39.0",
  /** «Save Chat»: POST /conversations/temporary:<id>/save (S2, 623238407). */
  save_temporary: "1.41.0",
  /** The first-start import's progress, count and failures: GET /import, `import.updated` (S2, de2af056a). */
  import: "1.51.0",
  /** The reasoning an answer ran with: `Message.reasoning` (S2, fd8145f57). */
  reasoning_used: "1.52.0",
  /** Arc's tools on or off per send: GET /tools, `ToolChoice.ids` (S2, a2f7cffe7). */
  tools_menu: "1.53.0",
  /** Direct project work for one message, separate from selecting a folder. */
  project_job: "1.67.0",
} as const satisfies Record<string, string | null>;

export type Feature = keyof typeof SINCE;

export function atLeast(version: string | undefined, min: string): boolean {
  if (!version) return false;
  const a = version.split(".").map(Number);
  const b = min.split(".").map(Number);
  for (let i = 0; i < 3; i++) {
    const d = (a[i] ?? 0) - (b[i] ?? 0);
    if (d) return d > 0;
  }
  return true;
}

export const supports = (protocol: string | undefined, f: Feature) => {
  const since = SINCE[f];
  return since != null && atLeast(protocol, since);
};
