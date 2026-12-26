import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ModelGuide } from "./ModelGuide";
import { installed, joinLibrary, parseCatalog, type LibraryModel } from "./library";
import type { LibraryActions } from "./useModelLibrary";

afterEach(cleanup);

const nano = { role: "light", file: "NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf", name: "Nemotron 3 Nano 4B", repo: "nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF", license: "NVIDIA", revision: "b".repeat(40) };
const gemma = { role: "light", file: "gemma-4-E4B-it-Q8_0.gguf", name: "Gemma 4 E4B", vision: true };
const q4 = { ...gemma, name: "Gemma 4 E4B Q4_K_M", file: "gemma-4-E4B-it-Q4_K_M.gguf", vision: false };
const heavy = { title: "Qwen4 35B-A3B", role: "heavy", file: "Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", quant: "Q8_0", on_disk: true, fits: true };
const bolt = { ...nano, name: "Nemotron 3.5 Bolt E4B", file: "Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf", repo: "nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB" };
const inkling = { role: "medium", name: "Inkling 2 Mini", file: "Inkling-2-Mini-Q8_0.gguf" };

function catalog(offers: object[], publishers: object[] = [], choices: object[] = []) {
  const withFile = (o: object) => ({ sha256: "a".repeat(64), fits: true, ...o });
  const result = parseCatalog({ offers: offers.map(withFile), publisher_models: publishers.map(withFile), choices })!;
  return joinLibrary(result.choices, result.offers, {});
}

function guide(models: LibraryModel[], selected: Record<string, string> = {}) {
  const actions: LibraryActions = {
    select: vi.fn(), download: vi.fn(), assign: vi.fn(), cancel: vi.fn(), remove: vi.fn(), reset: vi.fn(), configure: vi.fn(), setExternal: vi.fn(),
  };
  const state = { selected, onDisk: installed(models), inMemory: new Set<string>() };
  const onDetails = vi.fn();
  render(<ModelGuide models={models} state={state} actions={actions} onDetails={onDetails} />);
  return { actions, onDetails };
}

function click(name: string) {
  fireEvent.click(screen.getByRole("button", { name }));
}

describe("Model guide", () => {
  it("shows just one real file at a time and keeps the selected level distinct from a recommendation", () => {
    const models = catalog([q4, gemma, inkling], [nano, bolt], [heavy]);
    const { actions, onDetails } = guide(models, { Light: gemma.file, Heavy: heavy.file });
    for (const [activity, file] of [
      ["Extract data", nano.file], ["Rewrite text", q4.file], ["Read images", gemma.file],
      ["Study documents", inkling.file], ["Write code", heavy.file], ["Create dialogue", bolt.file],
    ] as const) {
      click(activity);
      expect(screen.getAllByRole("heading")).toHaveLength(1);
      expect(screen.getByRole("button", { name: activity }).getAttribute("aria-pressed")).toBe("true");
      click("Details");
      expect(onDetails).toHaveBeenLastCalledWith(models.find((m) => m.id === file));
    }
    click("Read images");
    expect(screen.getByText("Selected for Light")).toBeTruthy();
    expect(screen.getByText("Q8")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /use as/i })).toBeNull();
    expect(actions.select).not.toHaveBeenCalled();
  });

  it("does not infer vision, compatibility or a valid file from a familiar name", () => {
    for (const change of [{ vision: false }, { vision: undefined }, { installed: true, path: "/models/gemma" }, { fits: false }, { fits: undefined }, { sha256: "bad" }, { disconnected: true }]) {
      guide(catalog([q4, { ...gemma, ...change }]));
      click("Read images");
      expect(screen.getByText("No compatible model for this activity.")).toBeTruthy();
      expect(screen.queryByText("Details")).toBeNull();
      cleanup();
    }
  });

  it("offers a compatible image file with its own projector if the first choice does not fit", () => {
    const alternative = { name: "Ministral 3 8B", file: "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf", role: "light",
      installed: true, path: "/models/ministral", mmproj_path: "/models/vision", vision: true };
    const models = catalog([{ ...gemma, fits: false }, alternative]);
    const { actions } = guide(models);
    click("Read images");
    expect(screen.getByText("Ministral 3 8B")).toBeTruthy();
    click("Use as Light");
    expect(actions.select).toHaveBeenCalledWith(models[1]);
  });

  it("requests publisher review before use and waits for verification", () => {
    for (const [publisherState, text] of [
      [undefined, "Review file"], ["pending", "Downloading…"], ["checking", "Checking…"], ["error", "Check failed"], ["ready", "Use as Light"],
    ] as const) {
      const models = catalog([], [nano]);
      Object.assign(models[0]!.offer!, { publisherState, installed: publisherState === "ready", path: publisherState === "ready" ? "/models/nano" : undefined });
      const { actions } = guide(models);
      expect(screen.getByText(text)).toBeTruthy();
      if (!publisherState || publisherState === "ready") {
        click(text);
        expect(actions.select).toHaveBeenCalledWith(models[0]);
      } else {
        expect(screen.queryByRole("button", { name: /review file|use as/i })).toBeNull();
      }
      expect(actions.download).not.toHaveBeenCalled();
      cleanup();
    }
  });

  it("delegates the existing download confirmation and cancellation, never overwriting an active transfer", () => {
    const models = catalog([gemma, { ...inkling, download: { state: "downloading", done: 5, total: 10 } }]);
    const { actions } = guide(models);
    fireEvent.change(screen.getByRole("combobox", { name: "Activities" }), { target: { value: "photo" } });
    click("Download and use as Light");
    expect(actions.select).toHaveBeenCalledWith(models[0]);
    click("Study documents");
    expect(screen.getByText(/50%/)).toBeTruthy();
    click("Cancel");
    expect(actions.cancel).toHaveBeenCalledWith(models[1]);
    expect(actions.select).toHaveBeenCalledTimes(1);
  });
});
