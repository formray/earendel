import { useCallback, useEffect, useState } from "react";
import { shell } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import type { T } from "../undo/plan";
import { refusalOf, type UndoSource } from "../undo/source";
import { projectUndo, projects as host } from "./api";
import { dataSummary, leftOutText, parseCloud, parseDataReply, parseProject, parseProjects, parseRecipe, projectRefusal, sortProjects, type CloudConsent, type LocalProject, type Recipe } from "./model";

/** The status line, worded when drawn so it follows the language; `full` is its tooltip. */
export type Say = { text: (t: T) => string; full?: (t: T) => string };

export type Asking =
  | { kind: "recipe"; project: LocalProject; recipe: Recipe }
  | { kind: "analysis"; project: LocalProject }
  | { kind: "cloud"; project: LocalProject; folder: string }
  | { kind: "closed-database"; project: LocalProject; path: string }
  | { kind: "rollback"; project: LocalProject }
  | { kind: "undo"; source: UndoSource };

const loading = (t: T) => t("Loading the local projects…");

const failed = (e: unknown): Say => {
  const r = refusalOf(e);
  return { text: (t) => projectRefusal(t, r.status, r.reason) };
};

/**
 * The Projects page's state and actions (DeveloperWindow.swift): one host call at a time, its progress
 * then its outcome in the status line; a dialog open holds the other controls.
 */
export function useProjects() {
  /** For words used at once (the panel's title, the copied request); the status line is worded when drawn. */
  const now = useT();
  const [list, setList] = useState<LocalProject[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [cloud, setCloud] = useState<CloudConsent>({});
  const [busy, setBusy] = useState(true);
  const [say, setSay] = useState<Say | null>({ text: loading });
  const [asking, setAsking] = useState<Asking | null>(null);
  const selected = list.find((p) => p.id === selectedId) ?? null;

  const run = useCallback(async (progress: (t: T) => string, work: () => Promise<Say | null>) => {
    setBusy(true);
    setSay({ text: progress });
    try {
      setSay(await work());
    } catch (e) {
      setSay(failed(e));
    } finally {
      setBusy(false);
    }
  }, []);

  const readCloud = useCallback(() => void host.cloud().then((v) => setCloud(parseCloud(v)), () => undefined), []);

  /** The host's list drawn, the selection kept when the project is still there. */
  const show = useCallback(
    (answer: unknown): Say => {
      const projects = parseProjects(answer);
      if (!projects) return { text: (t) => t("Invalid project list. Try again.") };
      setList(projects);
      setSelectedId((id) => (projects.some((p) => p.id === id) ? id : (projects[0]?.id ?? null)));
      readCloud();
      return { text: (t) => (projects.length ? t("Local projects updated.") : t("No working copy. Import a Frontend or Backend folder.")) };
    },
    [readCloud],
  );

  const refresh = () => run(loading, async () => show(await host.list()));

  // The page opens loading (the state's first values), as the window did when shown.
  useEffect(() => {
    let live = true;
    host
      .list()
      .then(show, failed)
      .then((s) => live && (setSay(s), setBusy(false)));
    return () => {
      live = false;
    };
  }, [show]);

  const canPick = !!shell()?.pickFiles;

  async function importFolder() {
    const native = shell();
    if (!native) return;
    const start = useStore.getState().settings?.person.projects_folder ?? undefined;
    const [folder] = await native.pickFiles({ directory: true, title: now("Create a copy of the Frontend or Backend project"), start });
    if (!folder) return;
    await run(
      (t) => t("Creating the working copy…"),
      async () => {
        const project = parseProject(await host.importFolder(folder));
        if (!project) return { text: (t) => projectRefusal(t, 200) };
        setList((l) => sortProjects([...l.filter((p) => p.id !== project.id), project]));
        setSelectedId(project.id);
        readCloud();
        return {
          text: (t) => {
            const copy = t("Copy ready. Files copied: {files}. Files excluded: {excluded}. Original preserved.", { files: project.files, excluded: project.excluded });
            const { short } = leftOutText(t, project.leftOut);
            return short ? `${copy} ${t("Left out: {list}.", { list: short })}` : copy;
          },
          full: (t) => leftOutText(t, project.leftOut).full,
        };
      },
    );
  }

  async function copy(text: string, done: Say, fail: Say) {
    setSay(await navigator.clipboard.writeText(text).then(() => done, () => fail));
  }

  const copyName = (p: LocalProject) =>
    copy(p.id, { text: (t) => t("Name copied: {id}. Paste it into your request in the chat.", { id: p.id }) }, { text: (t) => t("The name was not copied. Try again.") });

  async function analyze(p: LocalProject, question: string) {
    setAsking(null);
    const text = question.trim();
    if (!text || new TextEncoder().encode(text).length > 4096) return setSay({ text: (t) => t("Enter a question for the static analysis, at most 4096 bytes.") });
    await copy(
      now("Statically analyze the project {id}: {text}", { id: p.id, text }),
      { text: (t) => t("Static request copied. Paste it and send it in the chat to analyze {id}.", { id: p.id }) },
      { text: (t) => t("Copy failed. Try preparing the static request again.") },
    );
  }

  const openRecipe = (p: LocalProject) =>
    run(
      (t) => t("Reading the recipe…"),
      async () => {
        const recipe = parseRecipe(await host.recipe(p.id), p.id);
        if (!recipe) return { text: (t) => projectRefusal(t, 200) };
        setAsking({ kind: "recipe", project: p, recipe });
        return null;
      },
    );

  const saveRecipe = (p: LocalProject, commands: Recipe["commands"]) => {
    setAsking(null);
    return run(
      (t) => t("Saving the recipe…"),
      async () => {
        const reply = await host.editRecipe(p.id, commands);
        const saved = typeof reply === "object" && reply !== null && (reply as { project_id?: unknown }).project_id === p.id;
        return saved ? { text: (t) => t("Recipe saved. The next requests on this project use these commands.") } : { text: (t) => projectRefusal(t, 200) };
      },
    );
  };

  /** A data route's answer drawn into the project; `empty`: «no copy» is a valid answer (Data state). */
  const data = (p: LocalProject, progress: (t: T) => string, success: (t: T) => string, send: () => Promise<unknown>, empty = false) =>
    run(progress, async () => {
      const copy = parseDataReply(await send(), p.id);
      if (copy === undefined || (copy === null && !empty)) return { text: (t) => t("The runtime did not return a valid data state. Try Data state again.") };
      setList((l) => l.map((x) => (x.id === p.id ? { ...x, data: copy } : x)));
      return { text: (t) => (copy ? `${success(t)} ${dataSummary(t, copy).replace(/\n/g, " · ")}` : t("No SQLite copy selected for this project.")) };
    });

  const inspectData = (p: LocalProject) => data(p, (t) => t("Checking the SQLite copy…"), (t) => t("Data state updated."), () => host.inspectData(p.id), true);

  async function chooseDatabase(p: LocalProject) {
    const native = shell();
    if (!native) return;
    const [path] = await native.pickFiles({ title: now("Copy a closed SQLite database"), filters: [{ name: "SQLite", extensions: ["sqlite", "sqlite3", "db"] }] });
    if (path) setAsking({ kind: "closed-database", project: p, path });
  }

  const copyDatabase = (p: LocalProject, path: string) => data(p, (t) => t("Creating the SQLite copy…"), (t) => t("SQLite copy ready."), () => host.importData(p.id, path));
  const rollbackData = (p: LocalProject) => data(p, (t) => t("Restoring the SQLite copy…"), (t) => t("Previous version restored."), () => host.rollbackData(p.id));

  const setConsent = (p: LocalProject, allow: boolean) =>
    run(
      (t) => (allow ? t("Saving consent…") : t("Withdrawing consent…")),
      async () => {
        const folder = cloud[p.id]?.folder ?? "";
        const reply = (await host.setCloud(p.id, allow)) as { cloud_consent?: unknown } | undefined;
        const allowed = reply?.cloud_consent;
        if (typeof allowed !== "boolean") return { text: (t) => projectRefusal(t, 200) };
        setCloud((c) => ({ ...c, [p.id]: { allowed, folder } }));
        return { text: (t) => (allowed ? t("Consent given: a cloud model chosen in chat may work on {folder}.", { folder }) : t("Consent withdrawn: this project stays on the Mac.")) };
      },
    );

  return {
    list, selected, select: setSelectedId, cloud, busy, say, asking, setAsking, canPick,
    refresh, importFolder, copyName, analyze, openRecipe, saveRecipe, inspectData, chooseDatabase, copyDatabase, rollbackData, setConsent,
    undo: (p: LocalProject) => setAsking({ kind: "undo", source: projectUndo(p.id) }),
  };
}
