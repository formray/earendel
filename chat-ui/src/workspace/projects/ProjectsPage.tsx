import type { ReactNode } from "react";
import { FolderPlus, RotateCw } from "lucide-react";
import { PageFrame } from "@/frame/PageFrame";
import { useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, Section, Select, Spinner, Tip } from "@/kit";
import { backToChat } from "@/pages/route";
import { UndoDialog } from "../undo/UndoDialog";
import { AnalysisDialog } from "./AnalysisDialog";
import { dataSummary, projectDetails } from "./model";
import { RecipeDialog } from "./RecipeDialog";
import { useProjects } from "./useProjects";

/**
 * Projects (DeveloperWindow.swift, today's «Projects · Earendel» window): Arc's local working copies,
 * to pick one and copy its name for the chat, import a folder, see its recipe, undo Arc's last job,
 * prepare a static analysis, work on a SQLite copy and allow a cloud model on it. The host does the
 * work; this page shows its answers. The isolated live preview waits on the shell (row 8.6).
 */
export function ProjectsPage() {
  const t = useT();
  const p = useProjects();
  const project = p.selected;
  const free = !p.busy && !p.asking;
  const consent = project ? p.cloud[project.id] : undefined;

  return (
    <PageFrame
      title={t("Projects")}
      onBack={backToChat}
      actions={
        <>
          <Button variant="quiet" disabled={!free} onClick={() => void p.refresh()}>
            <RotateCw size={14} />
            {t("Refresh")}
          </Button>
          <Button variant="primary" disabled={!free || !p.canPick} onClick={() => void p.importFolder()}>
            <FolderPlus size={14} />
            {t("Import folder…")}
          </Button>
        </>
      }
    >
      <p className="mb-4 text-ui text-muted">
        {t("Earendel works on local copies: the originals stay unchanged. Choose a project, copy its name and ask Arc in the chat what to change. Explanations about the code may contain mistakes: check them against the files.")}
        {!p.canPick && <span className="mt-1 block">{t("Choosing a folder needs the Earendel app.")}</span>}
      </p>
      <p role="status" aria-live="polite" title={p.say?.full?.(t)} className="mb-6 flex min-h-5 items-center gap-2 text-small text-muted">
        {p.busy && <Spinner />}
        {p.say?.text(t)}
      </p>

      <Section title={t("Working project")}>
        {p.list.length > 0 && project && (
          <Select wide label={t("Working project")} disabled={!free} value={project.id} options={p.list.map((x) => ({ id: x.id, label: `${x.name} · ${x.id}` }))} onChange={p.select} />
        )}
        <p className="mt-3 font-mono text-small whitespace-pre-line">{project ? projectDetails(t, project) : t("No project selected. Import a local folder or ask Arc to create one in the chat.")}</p>
        <Row>
          <Button disabled={!free || !project} onClick={() => project && void p.copyName(project)}>
            {t("Copy name for the chat")}
          </Button>
          <Tip text={t("Show and edit how Earendel builds and checks the project")}>
            <Button disabled={!free || !project} onClick={() => project && void p.openRecipe(project)}>
              {t("Recipe…")}
            </Button>
          </Tip>
          <Tip text={t("Show the files changed by Arc’s last job and put them back as they were")}>
            <Button disabled={!free || !project} onClick={() => project && p.undo(project)}>
              {t("Undo this job…")}
            </Button>
          </Tip>
        </Row>
      </Section>

      <Section title={t("Static analysis")} hint={t("Prepare a question about the sources, without starting the project.")}>
        <Tip text={t("Prepare a static analysis request for the selected project")}>
          <Button disabled={!free || !project} onClick={() => project && p.setAsking({ kind: "analysis", project })}>
            {t("Analyze statically…")}
          </Button>
        </Tip>
      </Section>

      <Section title={t("SQLite copy")}>
        <p className="font-mono text-small whitespace-pre-line">
          {!project
            ? t("Select a project to work on a SQLite copy.")
            : project.data
              ? dataSummary(t, project.data) + "\n" + t("Original preserved; migrations keep the previous version of the copy.")
              : t("No SQLite copy selected. Stop the preview before copying a closed database.")}
        </p>
        <Row>
          <Button disabled={!free || !project || !p.canPick} onClick={() => project && void p.chooseDatabase(project)}>
            {t("Copy database…")}
          </Button>
          <Button disabled={!free || !project} onClick={() => project && void p.inspectData(project)}>
            {t("Data state")}
          </Button>
          <Button disabled={!free || !project?.data} onClick={() => project && p.setAsking({ kind: "rollback", project })}>
            {t("Restore previous version")}
          </Button>
          <Tip text={t("Allow or withdraw permission for a cloud model to work on this project")}>
            <Button
              disabled={!free || !consent}
              onClick={() => project && consent && (consent.allowed ? void p.setConsent(project, false) : p.setAsking({ kind: "cloud", project, folder: consent.folder }))}
            >
              {consent?.allowed ? t("Withdraw cloud consent") : t("Allow the cloud…")}
            </Button>
          </Tip>
        </Row>
      </Section>

      <Asking p={p} />
    </PageFrame>
  );
}

const Row = ({ children }: { children: ReactNode }) => <div className="mt-3 flex flex-wrap gap-2">{children}</div>;

/** The open dialog, if any. */
function Asking({ p }: { p: ReturnType<typeof useProjects> }) {
  const t = useT();
  const a = p.asking;
  const close = () => p.setAsking(null);
  switch (a?.kind) {
    case undefined:
      return null;
    case "recipe":
      return <RecipeDialog name={a.project.name} recipe={a.recipe} onClose={close} onSave={(commands) => void p.saveRecipe(a.project, commands)} />;
    case "analysis":
      return <AnalysisDialog project={a.project.id} onClose={close} onCopy={(question) => void p.analyze(a.project, question)} />;
    case "undo":
      return <UndoDialog source={a.source} onClose={close} />;
    case "cloud":
      return (
        <ConfirmDialog
          title={t("Let a cloud model work on this project?")}
          text={
            <span className="whitespace-pre-line">
              {[
                t("When you choose a cloud model in chat and ask it to work on this project, the files in this folder will leave the Mac for its provider:"),
                a.folder,
                t("Every call is recorded and counts against the day's budget. You can withdraw consent here at any time."),
              ].join("\n\n")}
            </span>
          }
          action={t("Allow")}
          onConfirm={() => {
            close();
            void p.setConsent(a.project, true);
          }}
          onClose={close}
        />
      );
    case "closed-database":
      return (
        <ConfirmDialog
          title={t("Is the database closed in every app?")}
          text={t("Before continuing, close every app and process that uses this database. Confirm only when it is really closed. Earendel copies the file into its own data area; the original stays unchanged.")}
          action={t("It is closed: create copy")}
          onConfirm={() => {
            close();
            void p.copyDatabase(a.project, a.path);
          }}
          onClose={close}
        />
      );
    case "rollback":
      return (
        <ConfirmDialog
          danger
          title={t("Restore the previous version of the copy?")}
          text={t("If a previous version is available, Earendel makes it current and also keeps the present copy. The original database stays unchanged. This changes the version used by the next migrations.")}
          action={t("Restore previous copy")}
          onConfirm={() => {
            close();
            void p.rollbackData(a.project);
          }}
          onClose={close}
        />
      );
  }
}
