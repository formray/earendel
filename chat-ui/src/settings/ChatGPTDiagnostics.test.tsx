import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatApi } from "@/api/client";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { Diagnostics } from "./pages/Diagnostics";
import { optionsOf, pick } from "./pickInTest";
import { breadcrumb, searchSettings } from "./registry";

const account = {
  enabled: true, providers: {}, chatgpt: { state: "connected", plan_usage: true, email: "private@example.test" },
  models: [
    { name: "cloud/openai/key", label: "Key" },
    { name: "cloud/other/wrong", label: "Other", plan: true },
    { name: "cloud/chatgpt/one", label: "One", plan: true },
    { name: "cloud/chatgpt/two", label: "Two", plan: true },
  ],
};
const trace = {
  model: "Qwen4", requested: "Automatic", status: "failed", duration_ms: 4200, first_token_ms: null,
  events: [
    { kind: "tool", name: "query_table", at_ms: 0, duration_ms: 56, outcome: "ok" },
    { kind: "write", name: "write_file", at_ms: 156, duration_ms: 5, outcome: "error" },
    { kind: "finish", name: null, at_ms: 4200, duration_ms: null, outcome: "failed" },
  ],
};
const answer = { ok: true, model: "gpt-one-123", facts: "Local failure", hypotheses: "Maybe <script>1</script>", missing: "File bytes", next: "Verify" };
const preview = { ok: true, case: trace, symptom: "No PDF" };
const replies = new Map<string, unknown>();
const sent: [string, unknown][] = [];
const show = async (lang = "en") => {
  useStore.setState({ api: new ChatApi({ base: "/earendel/chat/v1", token: "session" }), settings: { language: lang } as Settings });
  await act(async () => { render(<Diagnostics sub={2} title="ChatGPT" />); });
};
const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const send = "Send preview to ChatGPT";
const prepare = "Preview on this Mac";
const edit = (value: string) => fireEvent.change(screen.getByRole("textbox"), { target: { value } });
const ready = () => !(screen.getByRole("button", { name: send }) as HTMLButtonElement).disabled;

beforeEach(() => {
  sent.length = 0;
  replies.clear();
  replies.set("/cloud", account);
  replies.set("/diagnostics/cases", { cases: [{ id: "x", title: "Private title", at_ms: 1200 }, { id: "y", title: "Earlier", at_ms: 0 }] });
  replies.set("/diagnostics/preview", preview);
  replies.set("/diagnostics/diagnose", answer);
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    const path = url.replace(/^\/earendel/, "");
    if (init.method === "POST") sent.push([path, JSON.parse(String(init.body))]);
    const reply = replies.get(path);
    if (reply instanceof Error) throw reply;
    return new Response(JSON.stringify(reply), { status: reply ? 200 : 404 });
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

describe("Settings › Diagnostics › ChatGPT", () => {
  it("finds the new page while keeping the local checks and the export separate", () => {
    const item = searchSettings("diagnostics chatgpt")[0]!;
    expect(breadcrumb(item.section, item.sub)).toEqual(["Settings", "Diagnostics", "ChatGPT"]);
    expect(breadcrumb("diagnostics", 1).at(-1)).toBe("Runtime diagnostics");
  });

  it("sends only an explicitly reviewed case using a plan model and displays the actual respondent as plain text", async () => {
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, chat: "private", events: trace.events.map((e) => ({ ...e, arguments: "raw" })) } });
    await show();
    expect(sent).toEqual([]);
    edit(" No PDF ");
    await click(prepare);
    expect(sent).toEqual([["/diagnostics/preview", { id: "x", symptom: " No PDF " }]]);
    expect(screen.getByText("query_table")).toBeTruthy();
    expect(screen.getByText("write_file")).toBeTruthy();
    expect(screen.getByText("No PDF", { selector: "p" })).toBeTruthy();
    expect(screen.getByText("No download recorded.")).toBeTruthy();
    expect(screen.getByText("No in-app preview recorded.")).toBeTruthy();
    expect(await optionsOf("ChatGPT model")).toEqual(["One", "Two"]);
    await pick("ChatGPT model", "Two");
    expect(sent).toHaveLength(1);
    await click(send);
    expect(sent[1]).toEqual(["/diagnostics/diagnose", { id: "x", case: trace, symptom: "No PDF", model: "cloud/chatgpt/two", language: "en", confirmed: true }]);
    for (const value of [answer.facts, answer.hypotheses, answer.missing, answer.next, answer.model]) expect(screen.getByText(value)).toBeTruthy();
    expect(document.querySelector("script")).toBeNull();
    edit("Changed");
    expect(screen.queryByText(answer.facts)).toBeNull();
    expect(screen.queryByRole("button", { name: send })).toBeNull();
    await click(prepare);
    await pick("Request", /Earlier/);
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("");
    expect(screen.queryByRole("button", { name: send })).toBeNull();
    expect(sent).toHaveLength(3);
  });

  it("keeps local preview usable without plan permission even if the host lists models", async () => {
    replies.set("/cloud", { ...account, chatgpt: { state: "plan_disabled", plan_usage: false } });
    await show();
    await click(prepare);
    expect(screen.getByText("write_file")).toBeTruthy();
    expect(screen.getByText(/without permission to use the plan/)).toBeTruthy();
    expect(ready()).toBe(false);
    await click("Reconnect");
    expect(sent.at(-1)).toEqual(["/cloud/chatgpt/connect", {}]);
  });

  it("separates chat offers, per-call mismatches and project attempts before sending only displayed fields", async () => {
    const toolsets = [
      { scope: "chat", menus: 2, partial: false, offered: ["query_table", "start_project"], requested: ["query_table"], outside: ["query_table"] },
      { scope: "project", menus: 0, partial: true, offered: [], requested: ["read_file"], outside: [] },
    ];
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, toolsets: toolsets.map(s => ({ ...s, arguments: "private" })) } });
    await show("it");
    await click("Anteprima sul Mac");
    expect(screen.getByText("Strumenti della chat")).toBeTruthy();
    expect(screen.getByText("Strumenti disponibili · 2 · Chiamate al modello · 2")).toBeTruthy();
    expect(screen.getByText("query_table, start_project")).toBeTruthy();
    expect(screen.getByText(/Richiesti in una chiamata in cui erano assenti · query_table/)).toBeTruthy();
    expect(screen.getByText("Strumenti del progetto")).toBeTruthy();
    expect(screen.getByText("L’elenco degli strumenti disponibili non è stato registrato.")).toBeTruthy();
    expect(screen.getByText("read_file")).toBeTruthy();
    expect(sent).toHaveLength(1);
    await click("Invia anteprima a ChatGPT");
    expect(sent[1]?.[1]).toMatchObject({ case: { ...trace, toolsets } });
    expect(JSON.stringify(sent[1])).not.toContain("private");
  });

  it("shows a delegated case without implying that attachments, agent tools or the model were observed", async () => {
    const external = { ...trace, requested: null, model: null, status: "complete", events: [
      { kind: "proposal_request", name: "Grok", outcome: "complete", at_ms: 0, duration_ms: 4200 },
      { kind: "proposal", name: null, outcome: "pending", at_ms: null, duration_ms: null },
    ] };
    replies.set("/diagnostics/preview", { ...preview, case: external });
    await show();
    await click(prepare);
    expect(screen.getByText("Grok")).toBeTruthy();
    expect(screen.getByText("Pending review")).toBeTruthy();
    expect(screen.getByText(/The agent’s instructions/)).toBeTruthy();
    expect(screen.queryByText("No attachment recorded.")).toBeNull();
    expect(screen.queryByText("Model used")).toBeNull();
    expect(sent).toHaveLength(1);
    await click(send);
    expect(sent[1]?.[1]).toMatchObject({ case: external });
  });

  it("refuses a malformed menu in the local preview", async () => {
    const invalid = { scope: "chat", menus: 1, partial: false, offered: ["private/path"], requested: [], outside: [] };
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, toolsets: [invalid] } });
    await show();
    await click(prepare);
    expect(screen.queryByRole("button", { name: send })).toBeNull();
    expect(sent).toHaveLength(1);
  });

  it("shows prepared project context for the last call separately from earlier calls and sends only on request", async () => {
    const model = { kind: "model", name: "Gemma", at_ms: 12, duration_ms: 5, outcome: "ok" };
    const evidence = { ...trace, events: [
      { ...model, project_context: { project_notes: false, project_history: true, next_check: true } },
      { ...model, at_ms: 20 },
      { ...model, at_ms: 30, project_context: { project_notes: true, project_history: true, next_check: false } },
      trace.events[2],
    ] };
    replies.set("/diagnostics/preview", { ...preview, case: evidence });
    await show("it");
    await click("Anteprima sul Mac");
    const title = screen.getByText("Contesto del progetto · Ultima chiamata al modello");
    const latest = within(title.nextElementSibling as HTMLElement);
    expect(latest.getByText("Note del progetto").nextElementSibling?.textContent).toBe("Sì");
    expect(latest.getByText("Lavori recenti").nextElementSibling?.textContent).toBe("Sì");
    expect(latest.getByText("Verifica suggerita").nextElementSibling?.textContent).toBe("No");
    expect(screen.getByText(/Non sappiamo cosa il modello abbia letto o usato/)).toBeTruthy();
    const previous = screen.getByText("Chiamate precedenti al modello");
    fireEvent.click(previous);
    const earlier = within(previous.closest("details")!);
    expect(earlier.getByText("Verifica suggerita").nextElementSibling?.textContent).toBe("Sì");
    expect(earlier.getByText("Non misurato")).toBeTruthy();
    expect(sent).toHaveLength(1);
    await click("Invia anteprima a ChatGPT");
    expect(sent[1]?.[1]).toEqual({ id: "x", case: evidence, symptom: preview.symptom,
      model: "cloud/chatgpt/one", language: "it", confirmed: true });
  });

  it("keeps an unmeasured call distinct from three absent items and refuses project text", async () => {
    const event = { kind: "model", name: "Gemma", at_ms: 10, duration_ms: 1, outcome: "ok" };
    const prepareWith = async (item: unknown) => {
      replies.set("/diagnostics/preview", { ...preview, case: { ...trace, events: [item] } });
      await click(prepare);
    };
    await show();
    await prepareWith(event);
    expect(screen.getByText("Project context was not measured for this request.")).toBeTruthy();
    const project_context = { project_notes: false, project_history: false, next_check: false };
    await prepareWith({ ...event, project_context });
    expect(screen.getByText("Suggested check").nextElementSibling?.textContent).toBe("No");
    await prepareWith({ ...event, project_context: { ...project_context, text: "private details" } });
    expect(screen.queryByRole("button", { name: send })).toBeNull();
    expect(screen.queryByText(/private details/)).toBeNull();
    expect(sent.every(([path]) => path === "/diagnostics/preview")).toBe(true);
  });

  it("does not allow a stale connected status without the explicit plan permission", async () => {
    replies.set("/cloud", { ...account, chatgpt: { state: "connected", plan_usage: false } });
    await show();
    await click(prepare);
    expect(ready()).toBe(false);
    expect(screen.getByText(/without permission to use the plan/)).toBeTruthy();
    expect(sent).toHaveLength(1);
  });

  it("uses the current account and cloud switch and never sends after sign-in until asked", async () => {
    replies.set("/cloud", { ...account, enabled: false, chatgpt: { state: "disconnected" } });
    await show();
    await click(prepare);
    expect(ready()).toBe(false);
    replies.set("/cloud/chatgpt/connect", { ...account, enabled: false });
    replies.set("/cloud", { ...account, enabled: false });
    await click("Continue with ChatGPT");
    expect(ready()).toBe(false);
    replies.set("/cloud/config", account);
    replies.set("/cloud", account);
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Use cloud models" })));
    expect(ready()).toBe(true);
    expect(sent.slice(1)).toEqual([["/cloud/chatgpt/connect", {}], ["/cloud/config", { enabled: true }]]);
  });

  it("shows a local review if the engine is unreachable and refuses sensitive descriptions", async () => {
    replies.set("/cloud", new Error("offline"));
    await show();
    await click(prepare);
    expect(screen.getByText("query_table")).toBeTruthy();
    expect(ready()).toBe(false);
    replies.set("/diagnostics/preview", { ok: false, problem: "sensitive" });
    edit("password=secret");
    await click(prepare);
    expect(screen.getByRole("alert").textContent).toMatch(/sensitive/i);
    expect(screen.queryByRole("button", { name: send })).toBeNull();
    expect(sent.every(([path]) => path === "/diagnostics/preview")).toBe(true);
  });

  it("shows stopped project work and command failures separately from the chat tool", async () => {
    const event = { at_ms: 10, duration_ms: null, name: null };
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, events: [
      { ...event, kind: "tool", name: "start_project", outcome: "requested" },
      { ...event, kind: "job", outcome: "stopped" },
      { ...event, kind: "command", outcome: "error" },
      { ...event, kind: "check", outcome: "ok" },
    ] } });
    await show();
    await click(prepare);
    for (const text of ["start_project", "Stopped", "Project command", "Error", "Check"]) {
      expect(screen.getByText(text)).toBeTruthy();
    }
  });

  it.each(["en", "it"])("separates chat receipts from the job log and sends the original outcomes only after review (%s)", async (lang) => {
    const italian = lang === "it";
    const event = { at_ms: 10, duration_ms: null };
    const evidence = { ...trace, model: "GPT-5", events: [
      { ...event, kind: "model", name: "GPT-5", outcome: "ok" },
      { ...event, kind: "job", name: "Qwen4", outcome: "failed" },
      { ...event, kind: "job", name: null, outcome: "stopped" },
      { ...event, kind: "write", name: "write_file", outcome: "edit_required" },
      { ...event, kind: "tool", name: "apply_edit", outcome: "edit_source_missing" },
      { ...event, kind: "tool", name: "read_file", outcome: "repeated_call" },
      { ...event, kind: "command", name: "run_command", outcome: "denied" },
      { ...event, kind: "tool", name: "check_web", outcome: "unknown", duration_ms: 42 },
      { ...event, kind: "check", name: "run_check", outcome: "error" },
      { ...event, kind: "job", name: null, outcome: "truncated" },
    ] };
    replies.set("/diagnostics/preview", { ...preview, case: evidence });
    await show(lang);
    await click(italian ? "Anteprima sul Mac" : prepare);
    const table = within(screen.getByRole("table"));
    const row = (name: string) => within(table.getByText(name).closest("tr")!);
    expect(row("GPT-5").getByText(italian ? "Ricevuta del modello della chat" : "Chat model receipt")).toBeTruthy();
    expect(table.getByText(italian ? "Modello nel registro del lavoro · Qwen4" : "Model in job log · Qwen4")).toBeTruthy();
    expect(table.getByText(italian ? "Modello nel registro del lavoro · Non rilevato" : "Model in job log · Not recorded")).toBeTruthy();
    const omitted = table.getByText(italian ? "Alcuni eventi omessi per il limite di dimensione" : "Some events omitted due to size limit");
    expect(omitted.classList.contains("text-warn")).toBe(true);
    expect(omitted.closest("tr")!.textContent).not.toContain(italian ? "Modello nel registro" : "Model in job log");
    for (const [name, en, it] of [
      ["write_file", "Targeted edit required", "Richiesta una modifica puntuale"],
      ["apply_edit", "Text to replace not found", "Testo da sostituire non trovato"],
      ["read_file", "Repeated call", "Chiamata ripetuta"],
      ["run_command", "Denied", "Negato"],
      ["run_check", "Error", "Errore"],
    ] as const) {
      expect(row(name).getByText(italian ? it : en).classList.contains("text-warn")).toBe(true);
    }
    expect(row("check_web").getByText(italian ? "Non rilevato" : "Not recorded").classList.contains("text-warn")).toBe(false);
    expect(row("GPT-5").getByText(italian ? "Riuscito" : "Succeeded").classList.contains("text-warn")).toBe(false);
    expect(sent).toHaveLength(1);
    await click(italian ? "Invia anteprima a ChatGPT" : send);
    expect(sent[1]).toEqual(["/diagnostics/diagnose", { id: "x", case: evidence, symptom: preview.symptom,
      model: "cloud/chatgpt/one", language: lang, confirmed: true }]);
  });

  it("distinguishes a requested download from a save and loading a preview from external reopening", async () => {
    const event = { at_ms: 10, duration_ms: 0, name: "PDF" };
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, events: [
      { ...event, kind: "attachment", outcome: "ok" },
      { ...event, kind: "download", outcome: "requested" },
      { ...event, kind: "download", outcome: "ok" },
      { ...event, kind: "reopen", outcome: "loaded" },
    ] } });
    await show("it");
    await click("Anteprima sul Mac");
    for (const text of ["Allegato", "Richiesto", "Salvato", "Anteprima caricata"]) expect(screen.getByText(text)).toBeTruthy();
    await click("Invia anteprima a ChatGPT");
    expect(sent[1]?.[1]).toMatchObject({ language: "it" });
    for (const text of ["Fatti", "Ipotesi", "Prove mancanti", "Prossima verifica"]) expect(screen.getByText(text)).toBeTruthy();
  });

  it("does not turn a download click into a confirmed save", async () => {
    const event = { kind: "download", outcome: "requested", name: "PDF", at_ms: 20, duration_ms: null };
    replies.set("/diagnostics/preview", { ...preview, case: { ...trace, model: null, events: [event] } });
    await show();
    await click(prepare);
    expect(screen.getByText("Download requested. Save not confirmed.")).toBeTruthy();
    expect(screen.queryByText("Saved")).toBeNull();
    expect(screen.getByText("Model used").nextElementSibling?.textContent).toBe("Not recorded");
  });

  it.each([["network", "connection"], ["quota", "limit"], ["changed", "changed"], ["invalid", "response"]])("reports %s without retrying", async (problem, expected) => {
    replies.set("/diagnostics/diagnose", { ok: false, problem });
    await show();
    await click(prepare);
    await click(send);
    expect(screen.getByRole("alert").textContent).toContain(expected);
    if (problem === "changed") expect(screen.queryByRole("button", { name: send })).toBeNull();
    expect(sent).toHaveLength(2);
  });
});
