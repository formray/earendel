import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { installed, type LibraryModel, type Offer } from "./library";
import { CompactLibrary } from "./LibraryTable";
import { evidenceFor } from "./lightProfiles";
import { lightTrials25 } from "./lightTrials25";
import type { LibraryActions } from "./useModelLibrary";

const file = (extra: Partial<Offer> = {}): LibraryModel => {
  const offer: Offer = {
    name: "Gemma 4 E4B", role: "light", file: "gemma.gguf", sha256: "a".repeat(64), quant: "Q8_0",
    about: "Vision model", size: 5e9, needGB: 6, context: 32768, license: "Gemma", params: "4B",
    badges: [], installed: false, mtp: false, disconnected: false, fits: true, inUse: false, ...extra,
  };
  return { id: offer.file, name: offer.name, role: "Light", offer };
};
const local = { installed: true, path: "/models/gemma.gguf" };
const publisher = { repo: "publisher/model", revision: "a".repeat(40), sha256: "a".repeat(64) };
const show = (rows: LibraryModel[], defaultExpanded = false) => {
  const actions = {
    select: vi.fn(), download: vi.fn(), cancel: vi.fn(), assign: vi.fn(),
    remove: vi.fn(), reset: vi.fn(), configure: vi.fn(), setExternal: vi.fn(),
  } satisfies LibraryActions;
  const view = (models: LibraryModel[], selected: Record<string, string> = {}) => (
    <CompactLibrary role="Light" models={models} actions={actions} external defaultExpanded={defaultExpanded}
      state={{ onDisk: installed(models), inMemory: new Set<string>(), selected }} />
  );
  const { rerender } = render(view(rows), { wrapper: Tooltip.Provider });
  return { actions, update: (models: LibraryModel[], selected?: Record<string, string>) => rerender(view(models, selected)) };
};
const button = (name: string | RegExp) => screen.getByRole("button", { name });

describe("Compact model library", () => {
  afterEach(cleanup);

  it("keeps the file target focusable, reveals all the facts inline, and keeps download separate from assignment", () => {
    const model = file();
    const { actions, update } = show([model]);
    const row = screen.getByRole("listitem");
    expect(row.dataset.modelId).toBe(model.id);
    expect(row.dataset.lightFile).toBe(model.offer!.sha256);
    row.focus();
    expect(document.activeElement).toBe(row);
    expect(screen.getByText("Q8")).toBeTruthy();
    expect(screen.getByText("Reading screenshots and rewriting text")).toBeTruthy();
    expect(screen.queryByText("RAM")).toBeNull();
    expect(screen.queryByTitle(model.name)).toBeNull();
    fireEvent.click(button("Download"));
    expect(actions.download).toHaveBeenCalledWith(model);
    expect(actions.select).not.toHaveBeenCalled();
    const toggle = button(/Gemma 4 E4B/);
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const details = within(document.getElementById(toggle.getAttribute("aria-controls")!)!);
    for (const value of ["RAM", "5.0 GB", "32K", "Q8_0", "Vision model", "License", "Google", "Fits on your Mac"]) {
      expect(details.getByText(value)).toBeTruthy();
    }
    fireEvent.click(button("Download to external disk"));
    expect(actions.download).toHaveBeenLastCalledWith(model, true);
    fireEvent.click(button("Use as Light"));
    expect(actions.select).toHaveBeenCalledWith(model);
    fireEvent.click(toggle);
    expect(screen.queryByText("RAM")).toBeNull();
    const ready = file(local);
    update([ready]);
    fireEvent.click(button("Use"));
    expect(actions.select).toHaveBeenLastCalledWith(ready);
    update([file({ ...local, inUse: true })], { Light: model.id });
    expect(screen.getByText("Selected")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Use" })).toBeNull();
    fireEvent.click(toggle);
    fireEvent.click(button("Back to Arc’s model"));
    expect(actions.reset).toHaveBeenCalledWith("light");
    expect(button("Use for another level…")).toBeTruthy();
    fireEvent.click(button("Remove from the Mac"));
    expect(actions.remove).toHaveBeenCalledWith(file({ ...local, inUse: true }));
  });

  it("keeps publisher consent, measurement and matching separate from catalog downloads", () => {
    const initial = file({ publisher });
    const { actions, update } = show([initial], true);
    expect(button(/Gemma 4 E4B/).getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(button("Review file"));
    expect(actions.select).toHaveBeenCalledWith(initial);
    expect(actions.download).not.toHaveBeenCalled();
    for (const [publisherState, text] of [["pending", "Downloading…"], ["checking", "Checking…"], ["error", "Check failed"]] as const) {
      update([file({ publisher, publisherState, installed: publisherState !== "pending" })]);
      expect(screen.getByText(text)).toBeTruthy();
      expect(screen.queryByRole("button", { name: /^(Download|Use|Review file|Remove|Cancel)/ })).toBeNull();
    }
    const ready = file({ publisher, publisherState: "ready", ...local });
    update([ready]);
    fireEvent.click(button("Use"));
    expect(actions.select).toHaveBeenLastCalledWith(ready);
    expect(screen.queryByRole("button", { name: /Remove|Use for another level/ })).toBeNull();
  });

  it("keeps limits and unavailable files visible without offering unusable actions", () => {
    const { update } = show([file({ fits: false })], true);
    expect(screen.getByText("Incompatible")).toBeTruthy();
    expect(screen.getByText(/Needs a larger Mac/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^(Use|Download)/ })).toBeNull();
    update([file({ disconnected: true })]);
    expect(screen.getByText("Disk not connected")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^(Use|Download)/ })).toBeNull();
    update([{ id: "standalone", role: "Light", name: "Choice only" }]);
    expect(screen.queryByRole("button", { name: /^(Use|Download)/ })).toBeNull();
    update([file({ installed: true, path: undefined })]);
    expect(screen.queryByRole("button", { name: /^(Use|Download)/ })).toBeNull();
  });

  it("uses the current transfer for progress and cancellation, and shows failures even while collapsed", () => {
    const model = file({ download: { state: "downloading", done: 50, total: 100 } });
    const { actions, update } = show([model]);
    expect(screen.getByRole("progressbar", { name: "Downloading… 50%" })).toBeTruthy();
    fireEvent.click(button("Cancel download"));
    expect(actions.cancel).toHaveBeenCalledWith(model);
    update([file({ download: { state: "failed", error: "No space", done: 50, total: 100 } })]);
    expect(screen.getByText(/No space/)).toBeTruthy();
    expect(button("Download")).toBeTruthy();
  });

  it("keeps text-only advice on its exact file and historical scores outside Settings", () => {
    const text = file({ file: "q4.gguf", quant: "Q4_K_M", sha256: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87" });
    const vision = file({ file: "q8.gguf" });
    const { update } = show([text, vision]);
    fireEvent.click(button(/Gemma 4 E4B Q4/));
    expect(screen.getByText("Rewriting emails and notes")).toBeTruthy();
    expect(screen.getByText("Q4_K_M")).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/18\/30|11\/20|Earlier tests/);
    expect(screen.getByText(/text only in Arc/)).toBeTruthy();
    update([vision, text]);
    expect(button(/Gemma 4 E4B Q4/).getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(button(/Gemma 4 E4B Q8/));
    const second = within(button(/Gemma 4 E4B Q8/).closest("li")!);
    expect(second.queryByText(/18\/30|11\/20|text only in Arc/)).toBeNull();
    expect(second.getByText("Q8_0")).toBeTruthy();
    expect(second.queryByText(/Earlier tests|No earlier checks/)).toBeNull();

    expect(evidenceFor(text.offer?.sha256)?.trial.matches).toBe(18);
    expect(lightTrials25.find(t => t.sha256 === text.offer?.sha256)?.matches).toBe(11);
    expect(evidenceFor(vision.offer?.sha256)).toBeUndefined();
    expect(lightTrials25.find(t => t.sha256 === vision.offer?.sha256)).toBeUndefined();
  });

  it("shows a built-in model's current context limit and never offers to download or remove its files", () => {
    const arc = file({ arcLevel: "light" });
    arc.choice = { title: arc.name, role: "light", quant: "Q8_0", window: 32768, nowKnown: true, gb: 8,
      fits: true, lightBeside: false, isDefault: true, onDisk: true, disconnected: false };
    const { actions, update } = show([arc], true);
    expect(screen.getByText("does not fit now")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Download|Remove/ })).toBeNull();
    fireEvent.click(button("Use"));
    expect(actions.select).toHaveBeenCalledWith(arc);
    update([arc], { Light: arc.id });
    expect(screen.getByText("Selected")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Back to Arc|^Use$/ })).toBeNull();
  });
});
