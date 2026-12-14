import type { T } from "../undo/plan";

/**
 * The Projects page's model (DeveloperWindow.swift): the host's `/earendel/projects*` replies, which are
 * not in the v1 contract, read the way the Swift window read them, and the window's words for them.
 */

/** A SQLite copy selected for a project (`selected_data`). */
export type SelectedData = { id: string; generation: number; version: number; tables: { name: string; rows: number }[] };

/** "web", "node", "python", "rust" or "other", from the copy's files (the host's `project_kind`). */
export type LocalProject = {
  id: string;
  name: string;
  files: number;
  excluded: number;
  kind: string;
  /** What the import left out, each path with its reason (only in the import's reply). */
  leftOut: { path: string; reason: string }[];
  data: SelectedData | null;
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
/** A whole number from 0 to `max` (never a boolean). */
const count = (v: unknown, max = 2_147_483_647): number | undefined => (typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= max ? v : undefined);

/** The copy, `null` for none, `undefined` when the value is not a data state the window can trust. */
export function parseData(v: unknown): SelectedData | null | undefined {
  if (v === null) return null;
  if (!isObj(v) || Object.keys(v).sort().join() !== "current,data_id,generation,original_sha256") return undefined;
  const { data_id, generation, original_sha256, current } = v;
  if (typeof data_id !== "string" || !/^data-[a-f0-9]{32}$/.test(data_id)) return undefined;
  if (typeof original_sha256 !== "string" || !/^[a-f0-9]{64}$/.test(original_sha256) || !isObj(current)) return undefined;
  const gen = count(generation);
  const version = count(current.user_version, 2_147_483_646);
  if (!gen || version === undefined || typeof current.sha256 !== "string" || !/^[a-f0-9]{64}$/.test(current.sha256)) return undefined;
  if (!Array.isArray(current.tables) || current.tables.length > 64) return undefined;
  const tables: SelectedData["tables"] = [];
  for (const table of current.tables as unknown[]) {
    const rows = isObj(table) ? count(table.row_count, 8_388_608) : undefined;
    if (!isObj(table) || typeof table.name !== "string" || !/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(table.name) || rows === undefined) return undefined;
    tables.push({ name: table.name, rows });
  }
  return { id: data_id, generation: gen, version, tables };
}

/** The account's own copy (`progetto-…`), or a folder the chat's jobs made (`chat/<name>`, host 1.18.0). */
const PROJECT_ID = /^(?:[a-zA-Z0-9][a-zA-Z0-9_-]{0,79}|chat\/[a-z0-9][a-z0-9-]{0,63})$/;

export function parseProject(v: unknown): LocalProject | null {
  if (!isObj(v) || typeof v.project_id !== "string" || !PROJECT_ID.test(v.project_id) || typeof v.name !== "string") return null;
  const files = count(v.file_count);
  const excluded = count(v.excluded_count);
  if (files === undefined || excluded === undefined) return null;
  const data = v.selected_data === undefined ? null : parseData(v.selected_data);
  if (data === undefined) return null;
  const leftOut = (Array.isArray(v.excluded) ? (v.excluded as unknown[]) : []).flatMap((row) =>
    isObj(row) && typeof row.path === "string" && typeof row.reason === "string" ? [{ path: row.path, reason: row.reason }] : [],
  );
  return { id: v.project_id, name: v.name, files, excluded, kind: typeof v.kind === "string" ? v.kind : "other", leftOut, data };
}

const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
/** By name as Finder sorts («web 9» before «web 10»). */
export const sortProjects = (list: LocalProject[]) => [...list].sort((a, b) => byName.compare(a.name, b.name));

/** The host's list sorted by name; `null` when any row is not a project («Invalid project list»). */
export function parseProjects(v: unknown): LocalProject[] | null {
  if (!isObj(v) || !Array.isArray(v.projects)) return null;
  const parsed = (v.projects as unknown[]).map(parseProject);
  return parsed.every((p) => p !== null) ? sortProjects(parsed as LocalProject[]) : null;
}

/** A data route's answer for `project`: its copy, null for none, undefined when it is not one. */
export const parseDataReply = (v: unknown, project: string): SelectedData | null | undefined =>
  isObj(v) && v.project_id === project && "selected_data" in v ? parseData(v.selected_data) : undefined;

export const RECIPE_STEPS = ["build", "test", "run"] as const;
export type RecipeStep = (typeof RECIPE_STEPS)[number];
export type Recipe = { text: string; commands: Record<RecipeStep, string> };

/** The recipe the host worked out for `project` (its document and its build, test and run lines), else null. */
export function parseRecipe(v: unknown, project: string): Recipe | null {
  if (!isObj(v) || v.project_id !== project || !isObj(v.recipe) || typeof v.text !== "string") return null;
  const commands = isObj(v.recipe.commands) ? v.recipe.commands : {};
  const line = (step: RecipeStep) => {
    const c = commands[step];
    return isObj(c) && typeof c.line === "string" ? c.line : "";
  };
  return { text: v.text, commands: { build: line("build"), test: line("test"), run: line("run") } };
}

export type CloudConsent = Record<string, { allowed: boolean; folder: string }>;

/** `/earendel/cloud/projects`: whether a cloud model may work on each project, and its folder. */
export function parseCloud(v: unknown): CloudConsent {
  const rows = isObj(v) && Array.isArray(v.projects) ? (v.projects as unknown[]) : [];
  const consent: CloudConsent = {};
  for (const row of rows) if (isObj(row) && typeof row.project === "string" && typeof row.folder === "string") consent[row.project] = { allowed: row.cloud_consent === true, folder: row.folder };
  return consent;
}

/** The example request under the name, worded for what the project is. */
export function suggestion(t: T, kind: string, id: string): string {
  switch (kind) {
    case "web":
      return t("Change the page or the backend of the project called {id} …", { id });
    case "node":
      return t("Change the Node backend of the project called {id} …", { id });
    case "python":
      return t("Change the Python program of the project called {id} …", { id });
    case "rust":
      return t("Change the Rust program of the project called {id} …", { id });
    default:
      return t("Change the project called {id} …", { id });
  }
}

export function projectDetails(t: T, p: LocalProject): string {
  const guidance = p.data ? t("Change the backend of the project called {id} and migrate the selected SQLite copy …", { id: p.id }) : suggestion(t, p.kind, p.id);
  return `${t("{id} · Files copied: {files} · Files excluded: {excluded}", { id: p.id, files: p.files, excluded: p.excluded })}\n${t("In the chat: {guidance}", { guidance })}`;
}

const LEFT_OUT_ORDER = ["secret", "binary", "too_large", "link", "hard_link", "not_a_file", "name_clash", "unsupported_name", "hidden", "reserved_name", "dependencies", "build_output", "version_control"];

function leftOutReason(t: T, reason: string): string {
  const words: Record<string, string> = {
    secret: t("private files (.env, keys, credentials)"),
    binary: t("files that are not text"),
    too_large: t("text over 8 MB"),
    link: t("links"),
    hard_link: t("files with a second name elsewhere"),
    not_a_file: t("special files"),
    name_clash: t("names that differ only in capitals"),
    unsupported_name: t("names a project cannot have"),
    hidden: t("hidden files"),
    reserved_name: t("names Earendel keeps for itself"),
    dependencies: t("installed dependencies"),
    build_output: t("build output"),
    version_control: t("version control history"),
  };
  return (Object.hasOwn(words, reason) && words[reason]) || reason;
}

/** What an import left out, grouped by reason: a line for the status (five names each, then how many more), every path for its tooltip. */
export function leftOutText(t: T, rows: LocalProject["leftOut"]): { short: string; full: string } {
  const groups = new Map<string, string[]>();
  for (const row of rows) groups.set(row.reason, [...(groups.get(row.reason) ?? []), row.path]);
  const reasons = [...LEFT_OUT_ORDER, ...[...groups.keys()].filter((r) => !LEFT_OUT_ORDER.includes(r)).sort()];
  const short: string[] = [];
  const full: string[] = [];
  for (const reason of reasons) {
    const paths = groups.get(reason);
    if (!paths?.length) continue;
    const label = leftOutReason(t, reason);
    const list = paths.slice(0, 5).join(", ");
    const named = paths.length === 6 ? t("{list} and one more", { list }) : paths.length > 6 ? t("{list} and {n} more", { list, n: paths.length - 5 }) : list;
    short.push(`${label}: ${named}`);
    full.push(`${label}:\n${paths.map((p) => "  " + p).join("\n")}`);
  }
  return { short: short.join("; "), full: full.join("\n") };
}

export function dataSummary(t: T, d: SelectedData): string {
  const counts = d.tables.slice(0, 3).map(({ name, rows }) => {
    const shown = name.length > 24 ? name.slice(0, 24) + "…" : name;
    return rows === 1 ? t("{name}: 1 row", { name: shown }) : t("{name}: {n} rows", { name: shown, n: rows });
  });
  if (d.tables.length > 3) counts.push(d.tables.length === 4 ? t("one more table") : t("{n} more tables", { n: d.tables.length - 3 }));
  const head =
    d.tables.length === 1
      ? t("SQLite · version {version} · 1 table · generation {generation}", { version: d.version, generation: d.generation })
      : t("SQLite · version {version} · {n} tables · generation {generation}", { version: d.version, n: d.tables.length, generation: d.generation });
  return counts.length ? `${head}\n${counts.join(" · ")}` : head;
}

/** Every refusal of the projects routes in plain words (DeveloperWindow.swift `failure`); status 0 is no answer. */
export function projectRefusal(t: T, status: number, reason?: string): string {
  if (status === 0) return t("Local runtime not reachable. Try again when Earendel is available.");
  if (status === 401 || status === 403) return t("Native access to the projects is not available. Reopen the panel from the signed-in chat.");
  const words: Record<string, string> = {
    runtime_busy: t("The runtime is busy. Wait for the current job to finish."),
    project_busy: t("The project is being worked on. Wait for the result before changing the copy or starting the preview."),
    missing_node: t("Node is not available on this Mac. Prepare the local tools before starting the API."),
    sandbox_unavailable: t("Protected execution of the API is not available on this Mac."),
    api_entry_missing: t("The project does not contain the server.mjs backend."),
    api_startup_failed: t("API not started. Check that server.mjs exports handleRequest and that the dependencies are available locally."),
    api_startup_timeout: t("The API did not finish starting. Check the backend and try again."),
    api_source_changed: t("The project changed during startup. Restart the preview once you have finished the changes."),
    api_stop_pending: t("API stop still to be confirmed. Try Stop again."),
    project_not_found: t("The project copy is not available. Refresh the list."),
    preview_prerequisite: t("Preview not started: check the frontend/API commands and the local dependencies in the project."),
    unsafe_project: t(
      "The folder's path goes through a link (symlink), or one of its folders became a link during the copy: Earendel does not follow links. Choose the real folder and try again.",
    ),
    file_too_large: t("A file grew past 8 MB during the copy. Try again when the project is not changing."),
    no_sources: t("This folder has no text source files to import."),
    not_a_project_folder: t("This folder holds far more than one project (the home folder, a disk or a top folder of the Mac). Choose the project's own folder."),
    source_changed: t("The project changed during the copy. Try again when you are not changing it."),
    project_operation_failed: t("The project operation did not complete. Choose a valid local project and try again."),
    workspace_busy: t("The project is being worked on or has an active preview. Stop it and wait before changing the data copy."),
    data_busy: t("The SQLite copy is being worked on. Wait for the migration to finish before trying again."),
    closed_source_required: t("Close every app and process that uses the database, then confirm the copy of the closed file."),
    sqlite_sidecar: t("The database has SQLite working files attached. Close it completely in every app before trying again."),
    unsafe_file: t("File not allowed. Choose a local SQLite database of your own, without links."),
    unsafe_path: t("Path not allowed. Choose a local database without symbolic links."),
    file_changed: t("The file changed during the operation. Close the database in every app and try again."),
    file_limit: t("Database over the 8 MiB limit, or empty file. Choose a smaller SQLite database."),
    invalid_sqlite: t("The file is not a valid SQLite database or did not pass the integrity check."),
    unsupported_schema: t("This SQLite schema contains triggers or virtual tables, which are not supported yet."),
    schema_identifier: t("The SQLite schema uses names or types this working copy does not support."),
    schema_limit: t("The SQLite schema exceeds the supported table or column limits."),
    selected_data_required: t("First select a SQLite copy with Copy database."),
    invalid_selected_data: t("The SQLite selection is no longer valid. Refresh Data state before trying again."),
    invalid_receipt: t("The runtime did not confirm the integrity of the data state. No restore confirmed."),
    invalid_recipe_line: t("Invalid command: a single line, at most 500 characters."),
    invalid_recipe_step: t("Recipe step not recognized."),
    invalid_recipe_edit: t("Invalid recipe change."),
    previous_unavailable: t("The SQLite copy has no previous version to restore yet."),
    receipt_publication_failed: t("Data state update not confirmed. Use Data state to check the actual version."),
  };
  return (reason && Object.hasOwn(words, reason) && words[reason]) || t("Operation failed (HTTP {status}). The runtime did not confirm the result.", { status });
}
