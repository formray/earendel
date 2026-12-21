import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { PageView } from "../PageView";
import { fakeHost, renderPage } from "../testing";
import type { MemoryEntry, MemoryView } from "./api";
import { MemoryPanel } from "./MemoryPage";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  skills = [];
  shelf = [];
  learningOn = true;
  suggest = false;
});

const entry = (id: string, text: string, source = "page"): MemoryEntry => ({ id, text, source, added_at: 1_764_460_800 });

type Skill = { revisable?: boolean; name: string; description: string; created: string; job: string | null };
/** The learned skills in use and the ones archived (learned_skills.rs keeps them as files). */
let skills: Skill[] = [];
let shelf: Skill[] = [];
let learningOn = true;
let suggest = false;

/** A host keeping one memory in RAM, as personal_memory.rs answers it. */
function memoryHost(start: Partial<MemoryView> = {}, learned: { id: string; type: string; text: string; kind: string; source_job: string }[] | null = [], includeArchive = false) {
  const skillsAnswer = (): [number, unknown] => [200, { on: learningOn, skills, ...(includeArchive && shelf.length ? { archived: shelf } : {}) }];
  const m: MemoryView = { entries: [], pending: [], used: 0, limit: 1500, entry_limit: 300, cloud: false, ...start };
  const ok = (): [number, unknown] => [200, { ...m, used: m.entries.reduce((n, e) => n + e.text.length, 0) }];
  const calls = fakeHost((method, path, body) => {
    const b = body as { text?: string; on?: boolean } | undefined;
    if (method === "GET" && path === "/earendel/memory") return ok();
    if (method === "POST" && path === "/earendel/memory/entries") {
      if (m.entries.length >= 2) return [409, { reason: "full" }];
      m.entries.push(entry("n" + m.entries.length, b!.text!));
      return ok();
    }
    if (method === "POST" && path === "/earendel/memory/cloud") return (m.cloud = !!b!.on), ok();
    const confirm = /^\/earendel\/memory\/entries\/([^/]+)\/confirm$/.exec(path);
    if (confirm) {
      const p = m.pending.find((e) => e.id === confirm[1])!;
      m.pending = m.pending.filter((e) => e !== p);
      m.entries.push(p);
      return ok();
    }
    const one = /^\/earendel\/memory\/entries\/([^/]+)$/.exec(path);
    if (one && method === "DELETE") return (m.entries = m.entries.filter((e) => e.id !== one[1])), (m.pending = m.pending.filter((e) => e.id !== one[1])), ok();
    if (one && method === "POST") return (m.entries = m.entries.map((e) => (e.id === one[1] ? { ...e, text: b!.text! } : e))), ok();
    if (path === "/earendel/memory/learned" && learned) return [200, { items: learned }];
    if (path === "/earendel/memory/skills/local-records/revisions" && method === "GET") {
      return [200, { current: "Updated text", previous: "Original text", token: "snapshot" }];
    }
    if (path === "/earendel/memory/skills/local-records/rollback-snapshot" && method === "POST") {
      if (skills[0]?.job !== "job_8") return [409, { reason: "review_again" }];
      skills = [{ ...skills[0], description: "Restored guide" }];
      return skillsAnswer();
    }
    if (path === "/earendel/memory/skills/experience/drafts" && method === "GET") {
      const draft = { name: "repair-python-syntax", description: "Python syntax checks", projects: 2, setbacks: 1, body: "Inspect the failing line.", token: "snapshot" };
      return [200, { drafts: suggest ? [draft] : [] }];
    }
    if (path === "/earendel/memory/skills/experience/drafts/snapshot/dismiss" && method === "POST") {
      suggest = false;
      return [200, { on: true, skills, drafts: [] }];
    }
    if (path === "/earendel/memory/skills/experience/drafts/snapshot/approve" && method === "POST") {
      if (!suggest) return [409, { reason: "review_again" }];
      suggest = false;
      skills = [{ name: "repair-python-syntax", description: "Python syntax checks", created: "2026-12-15", job: null }];
      return [200, { on: true, skills, drafts: [] }];
    }
    if (path === "/earendel/memory/skills" && learned) return skillsAnswer();
    const move = /^\/earendel\/memory\/skills\/([^/]+)\/(archive|restore)$/.exec(path);
    if (move && method === "POST") {
      const [from, to] = move[2] === "archive" ? [skills, shelf] : [shelf, skills];
      const s = from.find((k) => k.name === move[1]);
      if (!s) return [404, { reason: "not_found" }];
      from.splice(from.indexOf(s), 1);
      to.push(s);
      return skillsAnswer();
    }
    const gone = /^\/earendel\/memory\/learned\/(.+)$/.exec(path);
    if (gone && learned) return (learned = learned.filter((l) => l.id !== gone[1])), [200, { items: learned }];
    return undefined;
  });
  return { m, calls };
}

const open = (lang: "en" | "it" = "en") => renderPage(<PageView name="memory" />, lang);

describe("Memory page", () => {
  it("adds an entry with Enter, clears the field and draws the host's new view", async () => {
    const { calls } = memoryHost();
    open();
    expect(await screen.findByText("Arc does not know anything about you yet. Add an entry above or ask for it in a chat.")).toBeTruthy();
    const field = screen.getByRole("textbox", { name: "New memory entry" });
    fireEvent.change(field, { target: { value: "  Uses fish as shell  " } });
    fireEvent.submit(field.closest("form")!);
    expect(await screen.findByText("Uses fish as shell")).toBeTruthy();
    expect((field as HTMLInputElement).value).toBe("");
    expect(screen.getByText("18 of 1500 characters used")).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/entries");
  });

  it("refuses an entry over the host's per-entry limit without a request", async () => {
    const { calls } = memoryHost({ entry_limit: 10 });
    open();
    const field = await screen.findByRole("textbox", { name: "New memory entry" });
    await waitFor(() => expect((field as HTMLInputElement).disabled).toBe(false));
    fireEvent.change(field, { target: { value: "eleven char" } });
    expect(screen.getByText("An entry can be at most 10 characters.")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Add" }) as HTMLButtonElement).disabled).toBe(true);
    expect(calls.filter((c) => c.startsWith("POST"))).toEqual([]);
  });

  it("shows the host's reason when the memory is full and keeps what was typed", async () => {
    memoryHost({ entries: [entry("a", "one"), entry("b", "two")] });
    open();
    const field = await screen.findByRole("textbox", { name: "New memory entry" });
    await screen.findByText("one");
    fireEvent.change(field, { target: { value: "three" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect((await screen.findByRole("alert")).textContent).toBe("The memory is full: remove or shorten an entry before adding more.");
    expect((field as HTMLInputElement).value).toBe("three");
  });

  it("confirms a proposal into memory", async () => {
    memoryHost({ pending: [entry("p", "Prefers Rust examples", "proposal")] });
    open();
    const pending = await screen.findByRole("list", { name: "To confirm" });
    expect(within(pending).getByText(/Proposed by Arc · /)).toBeTruthy();
    fireEvent.click(within(pending).getByRole("button", { name: "Confirm" }));
    const kept = await screen.findByRole("list", { name: "In memory" });
    expect(within(kept).getByText("Prefers Rust examples")).toBeTruthy();
    expect(screen.queryByRole("list", { name: "To confirm" })).toBeNull();
  });

  it("edits in place: Esc cancels, unchanged text sends nothing, Enter saves", async () => {
    const { calls } = memoryHost({ entries: [entry("a", "Uses Zed")] });
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Edit: Uses Zed" }));
    let box = screen.getByRole("textbox", { name: "Memory entry" }) as HTMLTextAreaElement;
    // The text comes selected, as a macOS field does: typing replaces it.
    expect(document.activeElement).toBe(box);
    expect([box.selectionStart, box.selectionEnd]).toEqual([0, "Uses Zed".length]);
    fireEvent.keyDown(box, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "Memory entry" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Edit: Uses Zed" }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(calls.filter((c) => c.startsWith("POST"))).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Edit: Uses Zed" }));
    box = screen.getByRole("textbox", { name: "Memory entry" }) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "Uses Helix" } });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(await screen.findByText("Uses Helix")).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/entries/a");
  });

  it("asks before deleting, and Cancel keeps the entry", async () => {
    const { calls } = memoryHost({ entries: [entry("a", "Uses Zed")] });
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Delete: Uses Zed" }));
    const dialog = screen.getByRole("alertdialog");
    expect(dialog.textContent).toContain("“Uses Zed” no longer stays in Arc’s memory. This cannot be undone.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(calls.some((c) => c.startsWith("DELETE"))).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Delete: Uses Zed" }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Arc does not know anything about you yet. Add an entry above or ask for it in a chat.")).toBeTruthy();
    expect(calls).toContain("DELETE /earendel/memory/entries/a");
  });

  it("lists what jobs learned and deletes a note after asking", async () => {
    memoryHost({}, [{ id: "l1", type: "lesson", text: "Run the tests before delivering", kind: "rust", source_job: "j7" }]);
    open();
    const list = await screen.findByRole("list", { name: "What I learned" });
    expect(within(list).getByText("Lesson from a correction · rust · job j7")).toBeTruthy();
    fireEvent.click(within(list).getByRole("button", { name: "Delete: Run the tests before delivering" }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText(/Nothing yet\. When you say in a chat/)).toBeTruthy();
  });

  it("leaves What I learned out when the host has no such route", async () => {
    memoryHost({}, null);
    open();
    await screen.findByRole("switch");
    expect(screen.queryByText("What I learned")).toBeNull();
  });

  it("turns the cloud switch with the host's answer", async () => {
    const { m } = memoryHost();
    open();
    const sw = await screen.findByRole("switch", { name: "Use the memory with models outside this Mac too" });
    fireEvent.click(sw);
    await waitFor(() => expect(sw.getAttribute("aria-checked")).toBe("true"));
    expect(m.cloud).toBe(true);
  });

  it("says plainly when the host refuses the page, in Italian too", async () => {
    fakeHost(() => [403, {}]);
    open("it");
    expect((await screen.findByRole("alert")).textContent).toBe("Earendel ha rifiutato la richiesta. Ricarica la finestra e riprova.");
  });

  it("says the host has no memory yet when the route is missing, not that an entry is gone", async () => {
    fakeHost(() => [404, { error: { code: "not_found", message: "no such route" } }]);
    open();
    expect((await screen.findByRole("alert")).textContent).toBe("This version of Earendel does not have the memory yet.");
  });

  it("is one component another page embeds: the panel works without the page frame", async () => {
    const { calls } = memoryHost();
    renderPage(<MemoryPanel />);
    // No frame of its own: no main region, no Back, no page title.
    expect(screen.queryByRole("main")).toBeNull();
    expect(screen.queryByRole("button", { name: "Back to the chat (Esc)" })).toBeNull();
    const field = await screen.findByRole("textbox", { name: "New memory entry" });
    await waitFor(() => expect((field as HTMLInputElement).disabled).toBe(false));
    fireEvent.change(field, { target: { value: "Uses fish" } });
    fireEvent.submit(field.closest("form")!);
    expect(await screen.findByText("Uses fish")).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/entries");
  });

  it("lists the skills Arc learned, archives one and undoes it", async () => {
    skills = [{ name: "csv-totals", description: "Scripts that total a CSV by column.", created: "2026-12-10", job: "job_7" }];
    const { calls } = memoryHost();
    open();
    expect(await screen.findByText("csv-totals")).toBeTruthy();
    expect(screen.getByText("Scripts that total a CSV by column.")).toBeTruthy();
    expect(screen.getByText("Learned 10 Dec · job job_7")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Archive: csv-totals" }));
    expect(await screen.findByText("Archived: Arc no longer uses it.")).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/skills/csv-totals/archive");
    expect(shelf.map((k) => k.name)).toEqual(["csv-totals"]);
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Archive: csv-totals" })).toBeTruthy());
    expect(calls).toContain("POST /earendel/memory/skills/csv-totals/restore");
    expect(skills.map((k) => k.name)).toEqual(["csv-totals"]);
  });

  it("can undo an archive after leaving Memory, and keeps the restored guide active on reopening", async () => {
    skills = [{ name: "csv-totals", description: "Total a CSV by column.", created: "2026-12-10", job: "job_7" }];
    const { calls } = memoryHost({}, [], true);
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Archive: csv-totals" }));
    await screen.findByText("Archived: Arc no longer uses it.");
    cleanup();

    open();
    const undo = await screen.findByRole("button", { name: "Undo" });
    expect(screen.getByText("csv-totals")).toBeTruthy();
    expect(screen.queryByText("Arc can read these guides in similar jobs.")).toBeNull();
    fireEvent.click(undo);
    await screen.findByRole("button", { name: "Archive: csv-totals" });
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(shelf).toEqual([]);
    cleanup();

    open();
    await screen.findByRole("button", { name: "Archive: csv-totals" });
    expect(screen.queryByText("Archived: Arc no longer uses it.")).toBeNull();
    expect(calls.filter((c) => c.startsWith("POST"))).toEqual([
      "POST /earendel/memory/skills/csv-totals/archive",
      "POST /earendel/memory/skills/csv-totals/restore",
    ]);
  });

  it("reviews the exact strategy from independent projects before enabling it", async () => {
    suggest = true;
    const { calls } = memoryHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Review strategy" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Inspect the failing line.")).toBeTruthy();
    expect(within(dialog).getByText(/2 projects/)).toBeTruthy();
    expect(within(dialog).getByText(/1 incomplete/)).toBeTruthy();
    expect(calls.some(c => c.endsWith("/approve"))).toBe(false);
    fireEvent.click(within(dialog).getByRole("button", { name: "Enable guide" }));
    expect(await screen.findByRole("button", { name: "Archive: repair-python-syntax" })).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/skills/experience/drafts/snapshot/approve");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("dismisses a reviewed strategy without ever enabling it", async () => {
    suggest = true;
    const { calls } = memoryHost();
    open("it");
    fireEvent.click(await screen.findByRole("button", { name: "Esamina strategia" }));
    fireEvent.click(await screen.findByRole("button", { name: "Scarta strategia" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByText("Strategie da rivedere")).toBeNull();
    expect(calls.filter(c => c.startsWith("POST"))).toEqual(["POST /earendel/memory/skills/experience/drafts/snapshot/dismiss"]);
    expect(skills).toEqual([]);
  });

  it("refetches the evidence after a stale strategy decision", async () => {
    suggest = true;
    const { calls } = memoryHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Review strategy" }));
    suggest = false;
    fireEvent.click(await screen.findByRole("button", { name: "Enable guide" }));
    expect(await screen.findByText("The evidence changed. Review the available strategies again.")).toBeTruthy();
    expect(calls.filter(c => c.endsWith("/drafts"))).toHaveLength(2);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(skills).toEqual([]);
  });

  it("compares guide versions and restores only the reviewed pair", async () => {
    skills = [{ name: "local-records", description: "Updated guide", created: "2026-12-15", job: "job_8", revisable: true }];
    const { calls } = memoryHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Compare versions" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Original text")).toBeTruthy();
    expect(within(dialog).getByText("Updated text")).toBeTruthy();
    expect(calls.some(c => c.includes("rollback-"))).toBe(false);
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore previous version" }));
    expect(await screen.findByText("Restored guide")).toBeTruthy();
    expect(calls).toContain("POST /earendel/memory/skills/local-records/rollback-snapshot");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("requires another review when a guide changes while the dialog is open", async () => {
    skills = [{ name: "local-records", description: "Updated guide", created: "2026-12-15", job: "job_8", revisable: true }];
    const { calls } = memoryHost();
    open("it");
    fireEvent.click(await screen.findByRole("button", { name: "Confronta versioni" }));
    const restore = await screen.findByRole("button", { name: "Ripristina versione precedente" });
    skills[0]!.job = "job_9";
    fireEvent.click(restore);
    expect(await screen.findByText("La guida è cambiata. Confronta di nuovo le versioni.")).toBeTruthy();
    expect((restore as HTMLButtonElement).disabled).toBe(true);
    expect(calls.filter(c => c.includes("rollback-"))).toHaveLength(1);
  });

  it("says in Italian when learning from use is off", async () => {
    learningOn = false;
    skills = [{ name: "csv-totals", description: "Scripts that total a CSV by column.", created: "2026-12-10", job: "job_7" }];
    memoryHost();
    open("it");
    expect(await screen.findByText("«Impara dal mio uso» è spento: Arc non scrive guide nuove e non usa quelle imparate. Si accende in Capacità.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Archivia: csv-totals" })).toBeTruthy();
    expect(screen.queryByText("Arc può leggere queste guide in lavori simili.")).toBeNull();
  });
});
