import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { LightComparison } from "./LightComparison";
import { joinLibrary, parseCatalog } from "./library";
import type { LightChatTrial } from "./lightChat30";

const trials = vi.hoisted(() => [] as LightChatTrial[]);
vi.mock("./lightChat30", () => ({ lightChat30: trials }));

const sample: LightChatTrial = {
  name: "Alpha", size: "3B", quant: "Q4_K_M", sha256: "a".repeat(64), matches: 20,
  medianMs: 1250, commonCount: 9, templateErrors: 0, perMinute: 12.21, allMedianMs: 1340, rssGB: 6.442450944, scores: [5, 1, 4, 3, 5, 2],
};

const open = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));
const settings = useStore.getState().settings;

afterEach(() => {
  cleanup();
  trials.length = 0;
  useStore.setState({ settings });
});

describe("Light in Arc chat", () => {
  it("shows strengths from the selected file only and keeps the earlier 20 tasks separate", () => {
    trials.push(sample, {
      ...sample, quant: "Q8_0", sha256: "b".repeat(64), commonCount: 11, matches: 21, scores: [3, 4, 4, 3, 2, 5],
    });
    const catalog = parseCatalog({ offers: [
      { role: "light", file: "Alpha-Q4_K_M.gguf", name: sample.name, sha256: sample.sha256 },
    ] })!;
    render(<LightComparison models={joinLibrary(catalog.choices, catalog.offers, {})} />);
    expect(screen.queryByRole("table")).toBeNull();
    open(/30.*Arc/);
    const four = within(screen.getByRole("table", { name: /Q4_K_M/ }));
    expect(screen.getByText(/Median over 9\/30/)).toBeTruthy();
    expect(four.getByText("20/30")).toBeTruthy();
    expect(four.getByText(/Data extraction.*Structured formats/)).toBeTruthy();
    expect(four.getByText("6.0 GB")).toBeTruthy();
    expect(four.queryByText("CSV attachments")).toBeNull();
    open("Alpha");
    for (const [area, score] of [
      ["Data extraction", "5/5"], ["Calculation", "1/5"], ["Logic and constraints", "4/5"],
      ["Rewriting", "3/5"], ["Structured formats", "5/5"], ["CSV attachments", "2/5"],
    ] as const) {
      expect(four.getByText(area).closest("div")?.textContent).toContain(score);
    }
    expect(four.getByText(/SHA-256/).textContent).toContain(sample.sha256);
    expect(four.getByText("Same file")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("tab", { name: /Q8_0/ }), { key: "Enter" });
    const eight = within(screen.getByRole("table", { name: /Q8_0/ }));
    expect(screen.getByText(/Median over 11\/30/)).toBeTruthy();
    expect(eight.getByText("21/30")).toBeTruthy();
    expect(eight.getByText(/CSV attachments/)).toBeTruthy();
    expect(eight.queryByText(/SHA-256/)).toBeNull();
    open("Alpha");
    expect(eight.getByText("Other file · Q4_K_M")).toBeTruthy();
    expect(screen.queryByText("20/30")).toBeNull();
    open(/20 tasks.*25 Dec 2026/);
    expect(screen.queryByText("21/30")).toBeNull();
    expect(screen.getAllByRole("table")).toHaveLength(1);
    expect(screen.getAllByText(/^\d+\/20$/).length).toBeGreaterThan(0);
  });

  it("orders by correct replies, then time and RAM, within each size and quantization", () => {
    trials.push(
      { ...sample, name: "Fast", sha256: "b".repeat(64), matches: 19, medianMs: 122, scores: [4, 1, 4, 3, 5, 2] },
      { ...sample, name: "Slower", sha256: "c".repeat(64), medianMs: 1500 },
      sample,
      { ...sample, name: "Lean", sha256: "d".repeat(64), rssGB: 5.2 },
      { ...sample, name: "Single", sha256: "e".repeat(64), size: "E4B", medianMs: 100 },
      { ...sample, name: "Dense", sha256: "f".repeat(64), size: "4B" },
    );
    render(<LightComparison models={[]} />);
    open(/30.*Arc/);
    const table = within(screen.getByRole("table"));
    expect(table.getAllByRole("button").map((b) => b.textContent))
      .toEqual(["Lean", "Alpha", "Slower", "Fast", "Dense", "Single"]);
    expect(table.getByText("Fastest").closest("tr")).toBe(table.getByRole("button", { name: "Fast" }).closest("tr"));
    expect(table.getByText("0.122 s")).toBeTruthy();
    expect(table.getByText(/4B · Single model/)).toBeTruthy();
    expect(table.getByText(/E4B · Effective parameters · Single model/)).toBeTruthy();
  });

  it("highlights different leaders and does not present one success as a strength", () => {
    trials.push(sample, { ...sample, name: "Quick", sha256: "b".repeat(64), matches: 19, perMinute: 20 },
      { ...sample, name: "Rare", sha256: "c".repeat(64), matches: 1, perMinute: 0.1, scores: [1, 0, 0, 0, 0, 0] });
    render(<LightComparison models={[]} />);
    open(/30.*Arc/);
    const summary = screen.getByRole("group", { name: "Across all sizes" });
    expect(within(summary).getByText(/Alpha/)).toBeTruthy();
    expect(within(summary).getByText(/Quick/)).toBeTruthy();
    expect(within(summary).queryByText(/Rare/)).toBeNull();
    expect(screen.getByText("No area above 2/5")).toBeTruthy();
  });

  it("uses correct replies per minute for tiny intersections and keeps the failed time", () => {
    trials.push({ ...sample, commonCount: 2 },
      { ...sample, commonCount: 2, name: "Beta", sha256: "b".repeat(64), perMinute: 12.75 });
    render(<LightComparison models={[]} />);
    open(/30.*Arc/);
    const table = within(screen.getByRole("table"));
    expect(table.getByText("Correct/min")).toBeTruthy();
    expect(table.getByText("12.75")).toBeTruthy();
    expect(table.getAllByRole("button")[0]!.textContent).toBe("Beta");
    expect(table.queryByText("Fastest")).toBeNull();
    open("Beta");
    expect(table.getByText(/1.34 s/)).toBeTruthy();
  });

  it("shows template errors separately from the six area scores", () => {
    trials.push({ ...sample, templateErrors: 2 });
    render(<LightComparison models={[]} />);
    open(/30.*Arc/);
    const table = within(screen.getByRole("table"));
    expect(table.getByText("2 incompatible retries")).toBeTruthy();
    open("Alpha");
    expect(table.getByText(/conversation format/)).toBeTruthy();
    expect(table.getByText("20/30")).toBeTruthy();
  });

  it("uses Italian labels and makes no proficiency claim when no task succeeded", () => {
    useStore.setState({ settings: { ...settings, language: "it" } as Settings });
    trials.push({ ...sample, matches: 0, perMinute: 0, commonCount: 0, scores: [0, 0, 0, 0, 0, 0] },
      { ...sample, name: "Beta", sha256: "b".repeat(64), commonCount: 0 });
    render(<LightComparison models={[]} />);
    open(/30 prove.*Arc/);
    const table = within(screen.getByRole("table"));
    expect(table.getByText("0/30")).toBeTruthy();
    expect(table.getByText("Nessuna risposta corretta")).toBeTruthy();
    expect(table.getAllByText("6,0 GB")).toHaveLength(2);
    expect(table.queryByText(/^1,25/)).toBeNull();
    expect(table.queryByText("Più veloce")).toBeNull();
    expect(screen.getByText(/Tempi non confrontabili/)).toBeTruthy();
    open("Alpha");
    expect(table.getByText("Allegati CSV")).toBeTruthy();
    expect(table.getAllByText("0/5")).toHaveLength(6);
  });
});
