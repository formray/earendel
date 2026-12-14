import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Conversation, Job, ProjectInfo } from "@/contract";
import { onCommand, runCommand } from "@/frame/shell";
import { fromSnapshot } from "@/state/conversation";
import { setPref } from "@/settings/prefs";
import { useStore } from "@/state/store";
import { useHostProjects } from "@/state/projects";
import { ProjectStatus } from "./ProjectStatus";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: null, seq: 1 };
const job: Job = {
  id: "j1", conversation_id: "c1", message_id: "a1", project: "a-hello-script", project_dir: "/p/a-hello-script", status: "delivered",
  started_at: 1, steps: [], changes: [],
};

/** The host answers the project route with `info`, every other request with `other`. */
function withHost(info: () => Promise<ProjectInfo>, other: () => Promise<unknown> = () => new Promise(() => {})) {
  const request = vi.fn((_method: string, path: string) => (path.endsWith("/project") ? info() : other()));
  useStore.setState({ api: { request } as unknown as ChatApi });
  return request;
}

const show = (jobs: Job[]) => useStore.setState({ conv: fromSnapshot({ conversation, messages: [], jobs, approvals: [], seq: 1 }) });
const draw = () =>
  render(
    <Tooltip.Provider>
      <ProjectStatus />
    </Tooltip.Provider>,
  );

describe("status bar project (WorkspaceViews.swift)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    useStore.setState({ conv: null });
  });
  afterEach(cleanup);

  it("names the host's project for the shown chat", async () => {
    withHost(() => Promise.resolve({ name: "Greeting", dir: "/p/greeting", exists: true, busy: false }));
    show([job]);
    draw();
    expect(await screen.findByRole("button", { name: /^Greeting\. / })).toBeTruthy();
  });

  it("names the newest job's project while the host has none for the chat", async () => {
    const request = withHost(() => Promise.reject(new ApiError(404, "no_project", "")));
    show([job]);
    draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    // The sidebar's readable name, not the folder's (2026-12-10).
    expect(screen.getByRole("button", { name: /^A hello script\. / })).toBeTruthy();
  });

  it("follows a rename made in the sidebar", async () => {
    setPref("EarendelProjectNames", { "a-hello-script": "Greeter" });
    const request = withHost(() => Promise.resolve({ name: "a-hello-script", dir: "/p/a-hello-script", exists: true, busy: false }));
    show([job]);
    draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    expect(await screen.findByRole("button", { name: /^Greeter\. / })).toBeTruthy();
    setPref("EarendelProjectNames", {});
  });

  it("a chat-made folder shows the sidebar's readable name, not the host's slug without its suffix", async () => {
    const dir = "/s/Projects/chat/make-a-hello-page-called-gamma-dab476";
    useHostProjects.setState({ names: { "chat/make-a-hello-page-called-gamma-dab476": "Make a hello page called Gamma" } });
    const request = withHost(() => Promise.resolve({ name: "make-a-hello-page-called-gamma", dir, exists: true, busy: false }));
    show([{ ...job, project: "make-a-hello-page-called-gamma", project_dir: dir }]);
    draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    expect(await screen.findByRole("button", { name: /^Make a hello page called Gamma\. / })).toBeTruthy();
    useHostProjects.setState({ names: {} });
  });

  it("follows a move at once: the project the chat names, not the folder of its last job", async () => {
    useHostProjects.setState({ names: { "progetto-0123456789ab": "Garden notes" } });
    const request = withHost(() => Promise.resolve({ name: "a-hello-script", dir: "/p/a-hello-script", exists: true, busy: false }));
    useStore.setState({ conv: fromSnapshot({ conversation: { ...conversation, project: "progetto-0123456789ab" }, messages: [], jobs: [job], approvals: [], seq: 1 }) });
    draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    expect(await screen.findByRole("button", { name: /^Garden notes\. / })).toBeTruthy();
    useHostProjects.setState({ names: {} });
  });

  it("shows nothing for a chat without a project", async () => {
    const request = withHost(() => Promise.reject(new ApiError(404, "no_project", "")));
    show([]);
    const { container } = draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    expect(container.textContent).toBe("");
  });

  it("shows nothing on a page that is not the chat", async () => {
    withHost(() => Promise.resolve({ name: "Greeting", dir: "/p/greeting", exists: true, busy: false }));
    show([job]);
    const { container } = draw();
    await screen.findByRole("button", { name: /^Greeting\. / });
    act(() => {
      location.hash = "#/activity";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(container.textContent).toBe("");
  });

  it("its menu's «Undo this job…» opens the review of the chat's newest job", async () => {
    const request = withHost(() => Promise.resolve({ name: "Greeting", dir: "/p/greeting", exists: true, busy: false }));
    show([job]);
    draw();
    const button = await screen.findByRole("button", { name: /^Greeting\. / });
    fireEvent.keyDown(button, { key: "Enter" });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Undo this job…" }));
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/jobs/j1/review"));
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("its menu's «Open Projects» opens the Projects page", async () => {
    withHost(() => Promise.resolve({ name: "Greeting", dir: "/p/greeting", exists: true, busy: false }));
    const open = vi.fn();
    const off = onCommand("open-page", open);
    show([job]);
    draw();
    fireEvent.keyDown(await screen.findByRole("button", { name: /^Greeting\. / }), { key: "Enter" });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open Projects" }));
    off();
    expect(open).toHaveBeenCalledWith("projects");
  });

  it("an answer's «Review or undo» link (`undo-job`) opens the same review", async () => {
    const request = withHost(() => Promise.resolve({ name: "Greeting", dir: "/p/greeting", exists: true, busy: false }));
    show([job]);
    draw();
    await screen.findByRole("button", { name: /^Greeting\. / });
    act(() => runCommand("undo-job"));
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/jobs/j1/review"));
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("`undo-job` with a job id (a job card's «Review or undo…») opens that job's review", async () => {
    const request = withHost(() => Promise.reject(new ApiError(404, "no_project", "")));
    show([]);
    draw();
    await waitFor(() => expect(request).toHaveBeenCalled());
    let taken = false;
    act(() => {
      taken = runCommand("undo-job", "j7");
    });
    expect(taken).toBe(true);
    await waitFor(() => expect(request).toHaveBeenCalledWith("GET", "/jobs/j7/review"));
    expect(screen.getByRole("dialog")).toBeTruthy();
  });
});
