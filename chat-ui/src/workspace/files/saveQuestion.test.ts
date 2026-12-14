import { describe, expect, it, vi } from "vitest";
import { saveAtQuit, saveQuestion } from "./saveQuestion";

const t = (text: string, vars?: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (_, k: string) => String(vars?.[k] ?? ""));

describe("saveQuestion", () => {
  it("asks to save the named file before it leaves", () => {
    expect(saveQuestion(t, "main.rs", { quitting: false, arcWorking: false, locked: null })).toEqual({
      title: "Save the changes to “main.rs”?",
      text: "If you do not save, the changes are lost.",
      canSave: true,
    });
  });

  it("at quit with Arc working, says Save stops Arc first", () => {
    const q = saveQuestion(t, "main.rs", { quitting: true, arcWorking: true, locked: null });
    expect(q.canSave).toBe(true);
    expect(q.text).toContain("Save stops Arc in this project first. If the work does not stop, the file stays open.");
  });

  it("at quit with work running anywhere, says the work stops, before Save's own note (quitAlert)", () => {
    const lost = "If you do not save, the changes are lost.";
    const stops = "Arc is still working. If you quit Earendel, the work in progress stops.";
    expect(saveQuestion(t, "a.txt", { quitting: true, running: true, arcWorking: false, locked: null }).text).toBe(`${lost}\n\n${stops}`);
    expect(saveQuestion(t, "a.txt", { quitting: true, running: true, arcWorking: true, locked: null }).text).toBe(
      `${lost}\n\n${stops}\n\nSave stops Arc in this project first. If the work does not stop, the file stays open.`,
    );
    expect(saveQuestion(t, "a.txt", { quitting: false, running: true, arcWorking: false, locked: null }).text).toBe(lost);
  });

  it("gives the reason and no Save when the file cannot be saved", () => {
    const q = saveQuestion(t, "a.txt", { quitting: true, arcWorking: false, locked: "This file has mixed line ends." });
    expect(q).toMatchObject({ canSave: false });
    expect(q.text).toContain("This file has mixed line ends.");
  });

  it("while leaving, a lock by Arc's work also takes Save away", () => {
    expect(saveQuestion(t, "a.txt", { quitting: false, arcWorking: true, locked: "Arc is working on this project." }).canSave).toBe(false);
  });
});

describe("saveAtQuit", () => {
  it("saves at once when Arc is not working", async () => {
    const stop = vi.fn(async () => undefined);
    const save = vi.fn(async () => true);
    expect(await saveAtQuit(false, stop, save)).toBe(true);
    expect(stop).not.toHaveBeenCalled();
  });

  it("stops Arc before saving", async () => {
    const order: string[] = [];
    const ok = await saveAtQuit(true, async () => void order.push("stop"), async () => (order.push("save"), true));
    expect(ok).toBe(true);
    expect(order).toEqual(["stop", "save"]);
  });

  it("keeps the app open when Arc does not stop", async () => {
    const save = vi.fn(async () => true);
    expect(await saveAtQuit(true, () => Promise.reject(new Error("refused")), save)).toBe(false);
    expect(save).not.toHaveBeenCalled();
  });
});
