import { act, cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation } from "@/contract";
import { fakeHost, renderPage } from "@/pages/testing";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { TerminalPanel } from "./TerminalPanel";
import { attachShell, closeShell, interrupt, openShell } from "./shells";
import { useShells } from "./tabs";

vi.mock("./shells", () => ({ attachShell: vi.fn(), openShell: vi.fn(), closeShell: vi.fn(), interrupt: vi.fn() }));
const cwd = "/projects/chat/docs/.worktrees/original";
const target = "/projects/chat/docs/.worktrees/revision";
const tab = { id: "s1", title: "zsh 1", cwd, fenced: false, ended: false };
function chat(id: string, project: string) {
  const conversation: Conversation = { id, title: "T", project, created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 };
  history.replaceState(null, "", "#/c/" + id);
  useStore.setState({ activeId: id, conv: fromSnapshot({ conversation, messages: [], jobs: [], approvals: [], seq: 1 }) });
  window.dispatchEvent(new Event("hashchange"));
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  history.replaceState(null, "", "#/");
  useShells.setState({ shells: [], shown: null });
  useStore.setState({ activeId: null, conv: null });
});

describe("A manual terminal follows its own shell", () => {
  it("distinguishes worktrees, keeps the old shell live and opens a new one only on request", async () => {
    fakeHost((_, path) => [200, { exists: true, dir: path.includes("/c1/") ? cwd : target }]);
    useShells.setState({ shells: [tab], shown: tab.id });
    chat("c1", "chat/docs/.worktrees/original");
    renderPage(<TerminalPanel />);
    expect(await screen.findByText("Starting folder")).toBeTruthy();
    expect(await screen.findByText("Current project")).toBeTruthy();
    expect(screen.queryByText("Different starting folder")).toBeNull();
    act(() => chat("c2", "chat/docs/.worktrees/revision"));
    expect(await screen.findByText("Different starting folder")).toBeTruthy();
    expect(screen.getByText(cwd)).toBeTruthy();
    expect(screen.getByText(target)).toBeTruthy();
    expect(openShell).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "New terminal here" }));
    expect(openShell).toHaveBeenCalledWith("c2");
    expect(attachShell).toHaveBeenCalledOnce();
    expect(closeShell).not.toHaveBeenCalled();
    expect(interrupt).not.toHaveBeenCalled();
  });

  it("updates the project on a move within one chat, ignoring stale folder reads", async () => {
    fakeHost(() => [200, { exists: true, dir: target }]);
    let resolve!: (response: Response) => void;
    vi.mocked(fetch).mockImplementationOnce(() => new Promise<Response>(r => { resolve = r; }));
    useShells.setState({ shells: [tab], shown: tab.id });
    chat("c1", "chat/docs/.worktrees/original");
    renderPage(<TerminalPanel />, "it");
    act(() => chat("c1", "chat/docs/.worktrees/revision"));
    expect(await screen.findByText("Cartella iniziale diversa")).toBeTruthy();
    await act(async () => { resolve(Response.json({ exists: true, dir: cwd })); });
    expect(screen.getByText(target)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Nuovo terminale qui" }));
    expect(openShell).toHaveBeenCalledWith("c1");
  });
});
