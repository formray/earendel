import { describe, expect, it } from "vitest";
import { translate, type Lang } from "@/i18n/i18n";
import type { Review } from "../types";
import { undoDone, undoFileLine, undoPlan, undoRedone, undoRefusal, undoThroughText } from "./plan";

const tr = (lang: Lang) => (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
const t = tr("it");
const en = tr("en");
const P = "progetto-10387a89a3cc";

/** The live case (final17): a routine rewrote main.py. */
const overwritten: Review = {
  project_id: P,
  job_id: "j-20261031-2304-ab12",
  request: "Ogni sera controlla le spese del giorno e aggiorna il riepilogo",
  files: [
    { path: "main.py", op: "modified", plus: 3, minus: 41, diff: "--- a/main.py\n+++ b/main.py\n@@ -1,3 +1,2 @@\n-import csv\n-def riepilogo(righe):\n+print('ok')\n" },
    { path: "note.txt", op: "added", plus: 1, minus: 0, diff: "@@ -0,0 +1 @@\n+fatto\n" },
    { path: "vecchio.py", op: "deleted", plus: null, minus: null, diff: null },
  ],
  changed_outside: [],
  open_intents: [],
  restorable: true,
};
const none: Review = { project_id: P, job_id: null, files: [], restorable: false, changed_outside: [], open_intents: [] };

describe("undo plan", () => {
  it("a restorable job asks to confirm, naming the request and the files", () => {
    const plan = undoPlan(t, overwritten);
    expect(plan.kind).toBe("confirm");
    if (plan.kind !== "confirm") return;
    expect(plan.title).toBe("Annullare questo lavoro?");
    expect(plan.skip).toBe(false);
    expect(plan.text).toContain("«Ogni sera controlla le spese del giorno e aggiorna il riepilogo»");
    expect(plan.text).toContain("3 file torneranno come erano prima del lavoro");
    expect(plan.text).toContain("Gli altri file del progetto restano come sono.");
    expect(overwritten.files.map((f) => undoFileLine(t, f))).toEqual([
      "main.py · modificato da Arc, torna com’era (+3 −41)",
      "note.txt · creato da Arc, verrà tolto",
      "vecchio.py · cancellato da Arc, verrà ricreato",
    ]);
  });

  it("nothing to undo", () => {
    const plan = undoPlan(t, none);
    expect(plan.kind === "nothing" && plan.text.startsWith("Nessun lavoro da annullare")).toBe(true);
  });

  it("blocks when files changed outside Arc, a write was interrupted, or a copy is missing", () => {
    const outside = undoPlan(t, { ...overwritten, restorable: false, changed_outside: ["main.py"] });
    expect(outside).toMatchObject({ kind: "blocked", title: "Questo lavoro non si può annullare da qui" });
    for (const s of ["main.py", "fuori da Arc", "non tocco niente"]) expect(outside.text).toContain(s);
    expect(undoPlan(t, { ...overwritten, restorable: false, open_intents: ["4.1"] }).text).toContain("si è interrotto mentre scriveva");
    expect(undoPlan(t, { ...overwritten, restorable: false }).text).toContain("copia di prima");
  });

  it("offers to leave the files changed outside Arc and put back the others", () => {
    const skipping = { ...overwritten, restorable: false, changed_outside: ["main.py"], restorable_skipping: true };
    const plan = undoPlan(t, skipping);
    expect(plan).toMatchObject({ kind: "confirm", skip: true });
    expect(plan.text).toContain("Dopo il lavoro di Arc hai cambiato main.py: resta come è. Gli altri 2 file torneranno");
    expect(undoPlan(en, skipping).text).toContain("You changed main.py after Arc’s job. It will stay as it is. The other 2 files");
    // The list says the same: the file changed outside stays (UndoJob.swift said it would go back).
    const files = skipping.files;
    expect(files.map((f) => undoFileLine(en, f, skipping.changed_outside.includes(f.path)))).toEqual([
      "main.py · changed after Arc’s job, stays as it is",
      "note.txt · created by Arc, will be removed",
      "vecchio.py · deleted by Arc, will be recreated",
    ]);
    expect(undoFileLine(t, files[0]!, true)).toBe("main.py · cambiato dopo il lavoro di Arc, resta com’è");
    // Undoing the whole job (no skip) is not offered then; the line keeps what Arc did.
    expect(undoFileLine(en, files[0]!)).toBe("main.py · changed by Arc, goes back to how it was (+3 −41)");
  });

  it("offers redo when nothing is left to undo", () => {
    const plan = undoPlan(t, { ...none, redo: { job_id: "j-1", request: "Aggiungi le spese", files: ["main.py", "note.txt"] } });
    expect(plan).toEqual({
      kind: "redo",
      title: "Rifare l’ultimo lavoro annullato?",
      text: "Hai annullato «Aggiungi le spese» · 2 file. Rifai rimette main.py, note.txt come li aveva lasciati Arc.",
    });
  });

  it("lists the earlier jobs undone newest first", () => {
    const history = [
      { job_id: "j-3", request: "Ultimo", files: ["a.py"] },
      { job_id: "j-2", request: "Medio", files: ["b.py", "c.py"] },
      { job_id: "j-1", request: "Primo", files: ["a.py"] },
    ];
    expect(undoThroughText(t, history, "j-2")).toBe(
      "Annullo questi 2 lavori, dal più recente al più vecchio:\n1. «Ultimo» · 1 file\n2. «Medio» · 2 file\n\nSe uno non si può annullare mi fermo lì: quelli già annullati restano annullati.",
    );
    expect(undoThroughText(t, history, "nope")).toBe("");
  });
});

describe("undo results and refusals", () => {
  it("says every refusal in plain words, and that nothing was touched", () => {
    const cases: [number, { reason?: string; paths?: string[] }, string][] = [
      [409, { reason: "not_last_job", paths: [] }, "un altro lavoro"],
      [409, { reason: "changed_outside_arc", paths: ["main.py"] }, "main.py"],
      [409, { reason: "job_interrupted_during_write", paths: ["main.py"] }, "interrotto"],
      [409, { reason: "snapshot_missing", paths: ["main.py"] }, "copia di prima"],
      [409, { reason: "project_busy" }, "sta lavorando"],
      [409, { reason: "newer_job" }, "un altro lavoro"],
      [0, {}, "non raggiungibile"],
      [403, {}, "Accesso"],
      [500, {}, "HTTP 500"],
      [404, { reason: "not_found" }, "non sa ancora annullare"],
      [404, { reason: "job_not_found" }, "non è più disponibile"],
    ];
    for (const [status, body, needle] of cases) {
      const text = undoRefusal(t, status, body);
      expect(text).toContain(needle);
      if (status === 409 && body.reason !== "project_busy") expect(text.endsWith("Nessun file è stato toccato.")).toBe(true);
    }
    expect(undoRefusal(en, 409, { reason: "snapshot_missing" })).toContain("a file");
  });

  it("reads the restore's result only for the job asked about", () => {
    const restored = { project_id: P, job_id: "j-20261031-2304-ab12", restored: [{ path: "main.py" }, { path: "note.txt" }, { path: "vecchio.py" }] };
    expect(undoDone(t, restored, "j-20261031-2304-ab12", P)).toBe("Lavoro annullato: 3 file sono di nuovo come prima (main.py, note.txt, vecchio.py).");
    expect(undoDone(en, restored, "j-20261031-2304-ab12", P)).toBe("Job undone: 3 files are back as they were (main.py, note.txt, vecchio.py).");
    expect(undoDone(t, restored, "altro", P)).toBeNull();
    expect(undoDone(t, { project_id: P, job_id: "j-1", skipped: ["main.py"], restored: [{ path: "note.txt" }] }, "j-1", P)).toBe(
      "Lavoro annullato: 1 file è di nuovo come prima (note.txt). Lasciati come li hai cambiati tu: main.py.",
    );
    const through = undoDone(t, { project_id: P, job_id: "j-1", undone: [{}, {}], stopped: { reason: "changed_outside_arc", paths: ["a.py"] } }, "j-1", P) ?? "";
    expect(through.startsWith("2 lavori annullati, dal più recente. Poi mi sono fermato:")).toBe(true);
    expect(through).toContain("a.py");
  });

  it("reads the redo's result only for the job asked about", () => {
    const redone = { project_id: P, job_id: "j-1", redone: ["main.py"] };
    expect(undoRedone(t, redone, "j-1", P)).toBe("Lavoro rifatto: 1 file è di nuovo come lo aveva lasciato Arc (main.py).");
    expect(undoRedone(en, redone, "j-1", P)).toBe("Job redone: 1 file is back as Arc left it (main.py).");
    expect(undoRedone(t, redone, "j-2", P)).toBeNull();
  });
});
