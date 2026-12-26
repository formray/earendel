import { cleanup, render } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it } from "vitest";
import type { LibraryModel } from "./library";
import { LibraryGroup } from "./LibraryTable";

const base = { quant: "Q8_0", fits: true, lightBeside: false, isDefault: false, onDisk: true, disconnected: false, nowKnown: true };
const models: LibraryModel[] = [
  { id: "q", name: "Qwen4 35B-A3B", role: "Arc Heavy", choice: { ...base, title: "Qwen4 35B-A3B", role: "heavy", window: 262144, windowNow: 131072, gb: 45.13 } },
  { id: "i", name: "Inkling 2 Mini", role: "Arc Medium", choice: { ...base, title: "Inkling 2 Mini", role: "medium", window: 262144, gb: 40.56 } },
];
const actions = new Proxy({}, { get: () => () => {} }) as never;
const px = (s: string) => Number(s.replace("px", ""));

describe("the models table below the widest Settings window", () => {
  afterEach(cleanup);

  // Live at 1024 px (rc.20, 2026-12-11): the table took the 679 px it had, the Model column shrank to 126 px with the
  // names cut («Qwen4 3…»), «does not fit now» took three lines of the 62 px Context column; at 800 px the Model
  // column was gone. The Settings window is at most 1040 px wide: 736 px for the page.
  it("keeps every column readable: the table scrolls sideways rather than squeeze the model's name", () => {
    const { container } = render(
      <Tooltip.Provider>
        <LibraryGroup role="Arc" models={models} titled={false} state={{ selected: {}, onDisk: new Set(), inMemory: new Set() }} actions={actions} />
      </Tooltip.Provider>,
    );
    const table = container.querySelector("table")!;
    const heads = [...table.querySelectorAll("th")];
    const fixed = heads.slice(1).map((th) => px(th.style.width));
    expect(fixed.every((w) => w > 0), "every column but the model's has its width").toBe(true);
    const context = heads.find((th) => th.textContent === "Context")!;
    expect(px(context.style.width)).toBeGreaterThanOrEqual(84);
    const min = px(table.style.minWidth);
    expect(min - fixed.reduce((a, b) => a + b, 0), "the model's column keeps at least 144 px").toBeGreaterThanOrEqual(144);
    expect(min, "no sideways scroll in the widest Settings window").toBeLessThanOrEqual(718);
    expect(table.parentElement!.className).toContain("overflow-x-auto");
  });

  // rc.20 gate (2026-12-11, 1440 px): the table's box was 718 px, not 736, so it still scrolled 16 px; and every name
  // longer than the column was cut, so «Qwen3.6 35B-A3B MTP» and «Qwen3.6 35B-A3B» both read «Qwen3.6 35B-…».
  it("shows each model's whole name, wrapping it rather than cutting it", () => {
    const long: LibraryModel[] = [
      { id: "m", name: "Qwen3.6 35B-A3B MTP", role: "Arc Heavy", choice: { ...base, title: "Qwen3.6 35B-A3B MTP", role: "heavy", window: 262144, gb: 40.3 } },
      { id: "n", name: "Qwen3.6 35B-A3B", role: "Arc Heavy", choice: { ...base, title: "Qwen3.6 35B-A3B", role: "heavy", window: 262144, gb: 39.0 } },
    ];
    const { getByText } = render(
      <Tooltip.Provider>
        <LibraryGroup role="Arc" models={long} titled={false} state={{ selected: {}, onDisk: new Set(), inMemory: new Set() }} actions={actions} />
      </Tooltip.Provider>,
    );
    const names = long.map((m) => getByText(m.name));
    expect(names.map((n) => n.textContent)).toEqual(["Qwen3.6 35B-A3B MTP", "Qwen3.6 35B-A3B"]);
    for (const n of names) {
      expect(n.hasAttribute("title"), "no native tooltip obscures the details popover").toBe(false);
      expect(n.className, "a name is never cut with an ellipsis").not.toContain("truncate");
      expect(n.className, "a long name wraps inside its column").toContain("break-words");
    }
  });
});
