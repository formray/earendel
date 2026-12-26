import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useStore } from "@/state/store";
import { LightComparison } from "./LightComparison";
import { lightChat30 } from "./lightChat30";
import { advice, rankLight, evidenceFor, profileFor } from "./lightProfiles";
import { joinLibrary, parseCatalog } from "./library";

const settings = useStore.getState().settings;
afterEach(() => {
  cleanup();
  useStore.setState({ settings });
  vi.restoreAllMocks();
});

describe("Light recommendations", () => {
  it("covers every measured file and the three legacy Light offers without borrowing scores", () => {
    const seen = new Set(lightChat30.map(t => t.name));
    expect(seen.size).toBe(12);
    for (const name of [...seen, "Qwen3.5 4B", "Qwen3.5 9B", "Qwen3 8B"]) {
      expect(advice[name]?.use).toBeTruthy();
      expect(advice[name]?.url).toMatch(/^https:\/\//);
    }
    const all = [...rankLight("Q4_K_M"), ...rankLight("Q8_0")];
    expect(all.length).toBe(21);
    expect(new Set(all.map(({ trial }) => trial.sha256)).size).toBe(21);
    expect(all.every(r => r.points >= 0 && r.points <= 100 && r.csv <= 5 && r.csv >= r.trial.scores[5]!)).toBe(true);
    expect(profileFor("Gemma 4 E4B", "Q4_K_M")?.example).toContain("text only");
    expect(profileFor("Gemma 4 E4B", "Q8_0")?.use).toContain("screenshots");
    expect(evidenceFor("a".repeat(64))).toBeUndefined();
  });

  it("keeps all variants, with a quality floor and a separate, unrounded score per file", () => {
    const q4 = rankLight("Q4_K_M"), q8 = rankLight("Q8_0");
    expect(q4.slice(0, 3).map(r => r.points.toFixed(2))).toEqual(["88.00","78.06","78.01"]);
    expect(q8.slice(0, 3).map(r => r.points.toFixed(2))).toEqual(["78.60","75.63","67.62"]);
    expect(q4.filter(r => r.recommended)).toHaveLength(5);
    expect(q8.filter(r => r.recommended)).toHaveLength(3);
    expect(q8[3]!.recommended).toBe(false);
    expect(q8[3]!.points).toBeGreaterThan(q8[2]!.points);
  });

  it("opens only the exact file, labels missing and incompatible versions and separates sources", () => {
    const find = vi.fn(), open = vi.spyOn(window, "open").mockImplementation(() => null);
    const nano = rankLight("Q4_K_M")[0]!.trial;
    const bolt = rankLight("Q4_K_M")[2]!.trial;
    const catalog = parseCatalog({ offers: [nano, bolt].map((r, i) => ({
      role: "light", file: r.name + "-Q4_K_M.gguf", name:r.name, sha256:r.sha256, fits: i===0,
    })) })!;
    render(<LightComparison models={joinLibrary(catalog.choices,catalog.offers,{})} onLocate={find} />);
    fireEvent.click(screen.getByRole("button", { name: /Choosing a Light model/ }));
    const guide = within(screen.getByRole("list", { name: "Light recommendations" }));
    expect(guide.getAllByRole("listitem")).toHaveLength(12);
    expect(guide.getByText("Does not fit")).toBeTruthy();
    fireEvent.click(guide.getByRole("button", { name: /Nemotron 3 Nano/ }));
    expect(open).not.toHaveBeenCalled();
    fireEvent.click(guide.getByRole("button", { name: "NVIDIA" }));
    expect(open).toHaveBeenCalledWith(advice[nano.name]!.url, "_blank", "noopener");
    fireEvent.click(guide.getByRole("button", { name: "Show in library" }));
    expect(find).toHaveBeenCalledWith(nano.sha256);
    fireEvent.keyDown(screen.getByRole("tab", { name: /^Q8/ }), { key: "Enter" });
    expect(guide.getAllByRole("listitem")).toHaveLength(9);
    expect(guide.getAllByText("Outside catalog")).toHaveLength(9);
    expect(guide.queryByText("Show in library")).toBeNull();
    expect(guide.queryByText("Does not fit")).toBeNull();
  });
});
