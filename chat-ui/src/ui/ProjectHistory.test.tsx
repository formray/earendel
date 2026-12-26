import { cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { renderPage } from "@/pages/testing";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { ProjectHistory, type ProjectHistoryEntry } from "./ProjectHistory";

const row: ProjectHistoryEntry = {
  conversation_id: "old", at: 123, source: "arc", status: "delivered",
  files: ["report.py"], runs: [{ script: "report.py", exit_code: 0, number: "55" }],
  checks_passed: 2, checks_failed: 1, next: "review_failures",
};
const props = { history: [row], conversation: "new", project: "chat/one", busy: false, close: vi.fn() };
function origin(project: string) {
  const chat = { id: "old", title: "Budget", project, created_at: 1, updated_at: 1, pinned: false, archived: false,
    personal_memory: true, params: {}, variables: {}, seq: 1 };
  useStore.setState({ app: { ...emptyApp(), conversations: { old: chat } } });
}
afterEach(() => {
  cleanup();
  history.replaceState(null, "", "#/");
  useStore.setState({ app: emptyApp() });
  vi.clearAllMocks();
});

it("keeps a delivered file, an actual run and failed checks distinct, and links the original chat", () => {
  origin("chat/one");
  renderPage(<ProjectHistory {...props} />);
  expect(screen.getByText("Arc · Project delivered")).toBeTruthy();
  expect(screen.getByText("Exit code 0")).toBeTruthy();
  expect(screen.getByText("Printed 55")).toBeTruthy();
  expect(screen.getByText("Checks: 2 passed, 1 failed")).toBeTruthy();
  expect(screen.getByText("Check the failed runs or checks before continuing.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Budget" }));
  expect(props.close).toHaveBeenCalledOnce();
  expect(location.hash).toContain("old");
});

it("hides another project's title and separates an undone edit from files currently on disk", () => {
  origin("chat/two");
  const edit: ProjectHistoryEntry = { ...row, source: "codex", status: "undone", reviews: [{ agent: "claude", status: "completed" }],
    runs: [], checks_passed: 0, checks_failed: 0, next: undefined };
  renderPage(<ProjectHistory {...props} history={[edit]} />, "it");
  expect(screen.getByText("Codex · Annullato")).toBeTruthy();
  expect(screen.getByText("Revisione di Claude completata")).toBeTruthy();
  expect(screen.queryByText(/Prova i file modificati/)).toBeNull();
  expect(screen.queryByText("Budget")).toBeNull();
  expect(screen.queryByRole("button")).toBeNull();
});

it("reports review receipts separately from a test of the applied files", () => {
  const edit: ProjectHistoryEntry = { ...row, source: "codex", status: "applied", runs: [], checks_passed: 0, checks_failed: 0,
    reviews: [{ agent: "claude", status: "completed" }, { agent: "grok", status: "failed" }], next: "test_modified_files" };
  renderPage(<ProjectHistory {...props} history={[edit]} />);
  expect(screen.getByText("Review by Claude completed")).toBeTruthy();
  expect(screen.getByText("Review by Grok failed")).toBeTruthy();
  expect(screen.getByText("No run recorded for this change. Test the modified files.")).toBeTruthy();
  expect(screen.queryByText("Exit code 0")).toBeNull();
  expect(screen.queryByText("No linked review")).toBeNull();
});

it("distinguishes an applied edit with no linked review from an Arc job", () => {
  const edit: ProjectHistoryEntry = { ...row, source: "codex", status: "applied", runs: [], checks_passed: 0, checks_failed: 0,
    reviews: [], next: "test_modified_files" };
  renderPage(<ProjectHistory {...props} history={[edit, row]} />);
  expect(screen.getAllByText("No linked review")).toHaveLength(1);
});

it("leaves an empty project memory free of activity prompts", () => {
  renderPage(<ProjectHistory {...props} history={[]} />);
  expect(screen.queryByRole("list")).toBeNull();
});
