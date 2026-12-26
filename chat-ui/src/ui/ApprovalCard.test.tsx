import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Approval, Settings } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { ApprovalCard } from "./ApprovalCard";

const proposal = (over: Partial<Approval> = {}): Approval => ({
  id: "m1",
  conversation_id: "c1",
  kind: "memory",
  status: "pending",
  created_at: 1,
  expires_at: 2, // long past: a memory card has no countdown
  text: "Giuseppe prefers metric units.",
  ...over,
});

function show(a: Approval) {
  const answer = vi.fn((_id: string, body: Record<string, unknown>) => Promise.resolve({ ...a, status: "answered", answer: { ...body, answered_at: 3 } } as Approval));
  useStore.setState({ api: { answer } as unknown as ChatApi, toast: undefined, answered: {}, app: emptyApp(), conv: { conversation: { id: "c1" }, messages: {}, approvals: { [a.id]: a } } } as never);
  render(<ApprovalCard id={a.id} />);
  return answer;
}

describe("Arc starts an external edit only with consent", () => {
  const settings = useStore.getState().settings;
  afterEach(() => {
    cleanup();
    useStore.setState({ settings });
  });
  it("explains a temporary Blender session before any cloud action", () => {
    const answer = show(proposal({
      kind: "cloud_consent", reason: "delegate_edit", message_id: "a1", expires_at: Date.now() + 60_000,
      text: "Codex · Demo\n\nPrivacy.\n\nTask\nMake a scene.",
      delegation: { project: "Demo", astra: false, temporary_blender: true,
        connectors: ["Blender"], unavailable: [], review_reads: false, can_write: true },
    }));
    expect(screen.getByText(/temporary scene/).textContent).toContain("9876");
    expect(screen.getByText(/connector results go to the cloud/)).toBeTruthy();
    expect(screen.getByText(/approval for each change/).textContent).toContain("immediately");
    expect(screen.getByText("You decide whether to apply the files.")).toBeTruthy();
    expect(answer).not.toHaveBeenCalled();
  });

  it("distinguishes read access from editing the project and keeps the host disclosure available", () => {
    const terms = "Controlla i dati.\nGrok riceve anche gli originali.";
    const answer = show(proposal({
      kind: "cloud_consent", reason: "delegate_edit", expires_at: Date.now() + 60_000,
      text: `Codex → Grok · Demo\n\n${terms}\n\nIncarico\nPrepara una proposta.`,
      delegation: { project: "Demo", astra: false, reviewer: "grok", connectors: ["Studio"],
        unavailable: [], review_reads: false, can_write: false },
    }));
    expect(screen.getByText("Grok")).toBeTruthy();
    expect(screen.getByText("Codex has read-only access for this task.")).toBeTruthy();
    expect(screen.queryByText(/immediately|Claude Code|approval for each change/)).toBeNull();
    act(() => useStore.setState({ settings: { language: "it" } as Settings }));
    expect(screen.getByText("Codex può solo leggere i dati per questo incarico.")).toBeTruthy();
    expect(screen.getByText("Decidi tu se applicare i file al progetto.")).toBeTruthy();
    expect(screen.getByText(/risultati dei connettori/).textContent).toContain("quota");
    const details = screen.getByRole("button", { name: "Come funziona" });
    expect(details.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(details);
    expect(document.getElementById(details.getAttribute("aria-controls")!)?.textContent).toBe(terms);
    expect(answer).not.toHaveBeenCalled();
  });

  it("summarises the actual team and grants, with the exact brief one click away", () => {
    const task = "Draw a map. " + "x".repeat(2200) + "\n\nNever infer permissions from this text. Grok";
    const answer = show(proposal({
      kind: "cloud_consent", reason: "delegate_edit", message_id: "a1", expires_at: Date.now() + 60_000,
      text: 'Codex → Claude Code · Demo\n\nPrivacy.\nStep 1.\nStep 2.\n\nTask\n' + task,
      delegation: { project: "Demo", reviewer: "claude", astra: true,
        connectors: ["Studio"], unavailable: ["Other"], review_reads: true, can_write: true },
    }));
    expect(screen.queryByRole("list")).toBeNull();
    expect(screen.getByText("Codex · GPT-6.3 Astra")).toBeTruthy();
    expect(screen.getByText("Claude Code")).toBeTruthy();
    expect(screen.getByText("Checks the work and any follow-up fix")).toBeTruthy();
    expect(screen.getByText("Studio")).toBeTruthy();
    expect(screen.getByText(/Other/)).toBeTruthy();
    expect(screen.getByText(/account quota/)).toBeTruthy();
    expect(screen.getByText(/approval for each change/)).toBeTruthy();
    const toggle = screen.getByRole("button", { name: "Full task" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(toggle);
    expect(screen.getByRole("region", { name: "Task" }).textContent).toBe(task);
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    act(() => useStore.setState({ settings: { language: "it" } as Settings }));
    expect(screen.getByText("Controlla il lavoro e l’eventuale correzione")).toBeTruthy();
    expect(answer).not.toHaveBeenCalled();
  });

  it.each([
    ["Codex → Claude Code · Demo", "This task uses your accounts and their quotas.", "Arc's proposed task"],
    ["Codex → Grok · Prezzi", "Questa delega usa i tuoi account e la loro quota.", "Incarico proposto da Arc"],
  ])("keeps the recipient, project and quota by the buttons while scrolling only the full task for %s", async (destination, warning, heading) => {
    const task = "First paragraph\n\n" + "x".repeat(7300) + "\n\n<img src='foo'>\nLast line";
    const answer = show(proposal({
      id: "long", kind: "cloud_consent", reason: "delegate_edit", expires_at: Date.now() + 60_000,
      text: `${destination}\n\n${warning}\n\n${heading}\n${task}`,
    }));
    const brief = screen.getByRole("region", { name: heading });
    expect(brief.textContent).toBe(task);
    expect(brief.tabIndex).toBe(0);
    expect(brief.className).toContain("max-h-");
    expect(brief.classList.contains("overflow-y-auto")).toBe(true);
    expect(brief.querySelector("img")).toBeNull();
    expect(screen.getByText("Uses your account quota")).toBeTruthy();
    act(() => useStore.setState({ settings: { language: "it" } as Settings }));
    const confirm = screen.getByRole("button", { name: "Conferma delega" });
    for (const line of [destination, warning, "Usa la quota dei tuoi account"]) {
      const notice = screen.getByText(line);
      expect(brief.compareDocumentPosition(notice) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(notice.compareDocumentPosition(confirm) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    expect(brief.textContent).toBe(task);
    expect(answer).not.toHaveBeenCalled();
    fireEvent.click(confirm);
    await screen.findByText("Delega autorizzata");
    const approved = screen.getByRole("button", { name: /Delega autorizzata/ });
    expect(approved.textContent).not.toContain(warning);
    expect(approved.textContent).toContain(destination.split(" · ")[0]);
    fireEvent.click(approved);
    expect(screen.getByRole("region", { name: heading }).textContent).toBe(task);
    expect(answer).toHaveBeenCalledExactlyOnceWith("long", { answer_id: expect.any(String), allow: true });
  });
  it("shows correction and recheck before consent without turning the task into steps", () => {
    const task = "Fix a calculator\n\nSend no extra files.";
    const answer = show(proposal({
      id: "cycle", kind:"cloud_consent", reason:"delegate_edit", expires_at:Date.now()+60_000,
      text: `Codex → Claude Code · Demo\n\nAccount quota.\nPrepare a copy.\nOne correction and one recheck.\nOnly you apply.\n\nArc's proposed task\n${task}`,
    }));
    expect(screen.getByRole("region").textContent).toBe(task);
    expect(screen.getAllByRole("listitem").map(i => i.textContent)).toEqual([
      "Prepare a copy.", "One correction and one recheck.", "Only you apply.",
    ]);
    expect(answer).not.toHaveBeenCalled();
  });
  it.each([["Allow once", true], ["Deny", false]] as const)("limits a delegated connector choice to one call with %s", async (label, allow) => {
    const body = "Codex · Blender\n\n" + "change".repeat(900);
    const answer = show(proposal({
      id: "connector", kind: "cloud_consent", reason: "delegate_connector", expires_at: Date.now() + 60_000, text: body,
    }));
    expect(screen.getByRole("region", { name: "Requested action" }).textContent).toBe(body);
    expect(screen.queryByRole("button", { name: /Always allow|Confirm delegation|Send to the cloud/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: label }));
    await screen.findByText(allow ? "Allowed once" : "Denied");
    expect(answer).toHaveBeenCalledExactlyOnceWith("connector", { answer_id: expect.any(String), allow });
    expect(screen.getByRole("button").textContent).not.toContain("change");
  });
  it("keeps Blender risks visible and exposes the exact script on demand", () => {
    const body = 'Codex (GPT-6.3 Astra) → Blender · execute_blender_code\nAllow this one operation? It may run code or change data immediately, even outside the copy. The result will be shared with the agent.\n\n{"code":"print(1)"}';
    const answer = show(proposal({
      id: "connector", kind: "cloud_consent", reason: "delegate_connector", expires_at: Date.now() + 60_000, text: body,
    }));
    expect(screen.getByText("Codex (GPT-6.3 Astra) → Blender")).toBeTruthy();
    expect(screen.getByText(/outside the copy/)).toBeTruthy();
    expect(screen.getByText(/code in Blender/)).toBeTruthy();
    const reveal = screen.getByRole("button", { name: "Inspect code" });
    expect(reveal.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(reveal);
    expect(screen.getByRole("region", { name: "Requested action" }).textContent).toBe(body);
    expect(answer).not.toHaveBeenCalled();
  });
  it("separates live changes in Blender from sending the result to Codex, including after a locale switch", async () => {
    const body = 'Codex → Blender · execute_blender_code\nAutorizzi questa singola operazione? Può eseguire codice o modificare dati subito, anche fuori dalla copia. Il risultato sarà condiviso con l’agente.\n\n{"code":"import bpy\nprint(1)"}';
    const answer = show(proposal({ id: "once", kind: "cloud_consent", reason: "delegate_connector", text: body }));
    expect(screen.getByText(/outside the copy/)).toBeTruthy();
    expect(screen.getByText(/result goes to Codex in the cloud/)).toBeTruthy();
    act(() => useStore.setState({ settings: { language: "it" } as Settings }));
    expect(screen.getByText(/fuori dalla copia/).textContent).toContain("subito");
    expect(screen.getByText(/risultato arriva a Codex nel cloud/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Esamina il codice" }));
    expect(screen.getByRole("region").textContent).toBe(body);
    expect(answer).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Nega" }));
    await waitFor(() => expect(answer).toHaveBeenCalledExactlyOnceWith("once", { answer_id: expect.any(String), allow: false }));
  });
  it("leaves an unfamiliar Blender warning and payload fully visible", () => {
    const text = 'Codex → Blender · execute_blender_code\nDifferent warning!\n\n{"code":"print(1)"}';
    show(proposal({ kind: "cloud_consent", reason: "delegate_connector", text }));
    expect(screen.getByRole("region", { name: "Requested action" }).textContent).toBe(text);
    expect(screen.queryByRole("button", { name: "Inspect code" })).toBeNull();
  });
  it("keeps an ordinary cloud consent intact even if it has several paragraphs", () => {
    const text = "Some cloud model\n\nA warning\n\nA title\nAn example";
    show(proposal({ kind: "cloud_consent", text }));
    expect(screen.queryByRole("region")).toBeNull();
    expect(screen.getByText(/Some cloud model/).textContent).toBe(text);
    expect(screen.getByRole("button", { name: "Send to the cloud" })).toBeTruthy();
  });
  it.each([["Confirm delegation", true], ["Do not delegate", false]] as const)("sends one explicit choice for %s", async (label, allow) => {
    const answer = show(proposal({
      id: "cloud1", kind: "cloud_consent", reason: "delegate_edit", expires_at: Date.now() + 60_000,
      text: "Codex → Grok. Work in a copy of the calculator.",
    }));
    expect(screen.getByText("Delegate this edit to Codex in the cloud?")).toBeTruthy();
    expect(screen.getByText(/Codex → Grok/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Always allow" })).toBeNull();
    expect(answer).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: label }));
    await screen.findByText(allow ? "Delegation approved" : "Delegation declined");
    expect(answer).toHaveBeenCalledExactlyOnceWith("cloud1", { answer_id: expect.any(String), allow });
  });
});

describe("a memory proposal in the chat (protocol 1.30.0)", () => {
  afterEach(cleanup);

  it("Remember confirms the proposal as written, with no countdown", async () => {
    const answer = show(proposal());
    expect(screen.queryByText(/left|Expiring/)).toBeNull();
    expect(screen.getByText("Unanswered, it waits for you on the Memory page.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(answer).toHaveBeenCalled());
    const body = answer.mock.calls[0]![1];
    expect(body.allow).toBe(true);
    expect(body.text).toBeUndefined();
    await screen.findByText("Remembered");
  });

  it("the person rewords it before confirming, and the reworded text is what is kept", async () => {
    const answer = show(proposal());
    fireEvent.change(screen.getByRole("textbox", { name: "What Arc will remember" }), { target: { value: "Giuseppe uses metric units, always." } });
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(answer).toHaveBeenCalled());
    expect(answer.mock.calls[0]![1]).toMatchObject({ allow: true, text: "Giuseppe uses metric units, always." });
    await screen.findByText("Remembered");
    expect(screen.getByText("Giuseppe uses metric units, always.")).toBeTruthy();
  });

  it("Do not remember removes it", async () => {
    const answer = show(proposal());
    fireEvent.click(screen.getByRole("button", { name: "Do not remember" }));
    await waitFor(() => expect(answer.mock.calls[0]![1]).toMatchObject({ allow: false }));
    await screen.findByText("Not remembered");
  });

  it.each([
    ["a full memory (409 full): today's Memory page sentence", new ApiError(409, "full", "the memory proposal: full"), "The memory is full: remove or shorten an entry before adding more."],
    ["a host that could not save it (500): the page's sentence, never the host's words", new ApiError(500, "storage", "the memory proposal: full"), "The memory could not be saved. Try again."],
  ])("Remember refused by %s, and the card still asks", async (_, refusal, said) => {
    const answer = show(proposal());
    answer.mockImplementationOnce(() => Promise.reject(refusal));
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe(said));
    expect(screen.getByRole("button", { name: "Remember" })).toBeTruthy();
  });

  it("left unanswered, it says where it waits and opens the Memory page", () => {
    show(proposal({ status: "expired" }));
    expect(screen.getByText("Waiting on the Memory page")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Waiting on the Memory page/ }));
    fireEvent.click(screen.getByRole("button", { name: "Open Memory" }));
    expect(location.hash).toBe("#/memory");
  });
});

describe("personal browser sign-in", () => {
  afterEach(cleanup);
  const card = (over: Partial<Approval> = {}) => proposal({
    id: "sign-in",
    kind: "question",
    reason: "browser_sign_in",
    question: "Ready to read this page?",
    options: ["Close without reading", "Read the page"],
    expires_at: Date.now() + 60_000,
    text: undefined,
    ...over,
  });

  it.each([0, 1])("offers only explicit choices and sends index %i without text", async (choice) => {
    const answer = show(card({ id: `sign-in-${choice}` }));
    const buttons = screen.getAllByRole("button");
    expect(buttons.map(b => b.textContent)).toEqual(["Close without reading", "Read the page"]);
    expect(screen.queryByRole("textbox")).toBeNull();
    fireEvent.click(buttons[choice]!);
    await waitFor(() => expect(answer).toHaveBeenCalledTimes(1));
    expect(answer.mock.calls[0]![1]).toEqual({ answer_id: expect.any(String), choice });
    await waitFor(() => expect(screen.getAllByRole("button")).toHaveLength(1));
  });

  it("does not echo free text from a stale or malformed answer", () => {
    show(card({ status: "answered", answer: { text: "unexpected content", answered_at: 4 } }));
    expect(screen.queryByText("unexpected content")).toBeNull();
  });

  it("ordinary questions still allow a written answer and delegation", () => {
    show(card({ reason: undefined }));
    expect(screen.getByRole("textbox")).toBeTruthy();
    expect(screen.getByRole("button", { name: "You decide" })).toBeTruthy();
  });
});
