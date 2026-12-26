import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Conversation } from "@/contract";
import { fakeHost, renderPage } from "@/pages/testing";
import { fromSnapshot } from "@/state/conversation";
import { delegation, type Delegations } from "@/state/delegation";
import { useProposalOpener } from "@/state/idleComposer";
import { useStore } from "@/state/store";
import { ServicePreview } from "./ServicePreview";

const chat: Conversation = { id: "c".repeat(32), title: "Gate", project: "chat/gate", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 };
const id = "a".repeat(32);
const base = "/earendel/artifacts/" + id + "/service/" + chat.id;
const url = "http://127.0.0.1:48217/health";
function model(): Delegations {
  return { conversation: chat.id, project: chat.project!, plans: {}, waiting: [],
    rows: [{ id, conversation_id: chat.id, agent: "codex", mode: "edit", task: "Build", status: "completed", result: "", started_at: 1, finished_at: 2, exit_code: 0,
      proposal: { state: "applied", files: [{ path: "server.py", before: null, after: "from http.server import HTTPServer" }] } }],
    checks: { [id]: { status: "passed", checked_at: 3, exit_code: 0, details: "Python" } } };
}
function display(feed: Delegations) {
  useProposalOpener.setState({feed});
  return renderPage(<ServicePreview flow={delegation(feed, id)!} project={chat.project!}/>);
}
beforeEach(() => {
  history.replaceState(null, "", "#/c/" + chat.id);
  useStore.setState({ activeId: chat.id, conv: fromSnapshot({ conversation: chat, messages: [], jobs: [], approvals: [], seq: 1 }) });
});
afterEach(() => {
  cleanup(); vi.unstubAllGlobals(); vi.clearAllMocks(); useProposalOpener.setState({feed:null});
  history.replaceState(null, "", "#/"); useStore.setState({ activeId: null, conv: null });
});

it("starts a service only on click and offers a working stop in this chat", async () => {
  // The immediate status read after start must report a running process
  // until Stop. Otherwise this fixture simulates an exit before the click.
  let running = false;
  const calls = fakeHost((method, path) => {
    if (method === "POST" && path === base + "/start/server.py") running = true;
    if (method === "POST" && path === base + "/stop") running = false;
    return [200, running && (path === base + "/status" || path === base + "/start/server.py") ? {url} : {}];
  });
  display(model());
  const button = await screen.findByRole("button",{name:"Start service"});
  expect(calls.some(c=>c.startsWith("POST"))).toBe(false);
  fireEvent.click(button);
  expect(await screen.findByText("Service responded on this Mac")).toBeTruthy();
  expect(calls).toContain("POST " + base + "/start/server.py");
  fireEvent.click(screen.getByRole("button",{name:"Stop service"}));
  await waitFor(()=>expect(calls).toContain("POST " + base + "/stop"));
  expect(running).toBe(false);
  expect(await screen.findByRole("button",{name:"Start service"})).toBeTruthy();
});

it("never opens a nonlocal response", async () => {
  fakeHost((_,p) => p.endsWith("/status") ? [200,{}] : [200,{url:"https://other.invalid"}]);
  display(model());
  fireEvent.click(await screen.findByRole("button",{name:"Start service"}));
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.queryByRole("button",{name:"Stop service"})).toBeNull();
});

it("withholds execution of unconfirmed, stale or unrelated files", () => {
  const calls = fakeHost(()=>[200,{}]);
  for(const kind of ["pending","stale","other"] as const) {
    const feed=model();
    if(kind==="pending") feed.rows[0]!.proposal!.state="pending";
    if(kind==="stale") feed.checks[id]!.status="stale";
    if(kind==="other") feed.rows[0]!.proposal!.files[0]!.path="another/server.py";
    const view=display(feed);
    expect(screen.queryByRole("button")).toBeNull();
    view.unmount();
  }
  expect(calls).toHaveLength(0);
});

it("can start the applied service from the newest change to a helper, then shows when it stopped",async()=>{
  let running=false;
  const calls=fakeHost((_,path)=>{
    if(path.endsWith("/start/server.py")) running=true;
    if(path.endsWith("/stop")) running=false;
    return [200,running ? {url}:{}];
  });
  const feed=model();
  const prior="b".repeat(32);
  feed.rows.push({...feed.rows[0]!, id:prior});
  feed.checks[prior]={...feed.checks[id]!,status:"stale",checked_at:1};
  feed.rows[0]!.proposal={state:"applied",files:[{path:"audit.py",before:null,after:"# helper"}]};
  display(feed);
  fireEvent.click(await screen.findByRole("button",{name:"Start service"}));
  fireEvent.click(await screen.findByRole("button",{name:"Stop service"}));
  expect(await screen.findByText("Service stopped")).toBeTruthy();
  expect(calls.filter(c=>c.startsWith("POST"))).toEqual(["POST "+base+"/start/server.py","POST "+base+"/stop"]);
});
