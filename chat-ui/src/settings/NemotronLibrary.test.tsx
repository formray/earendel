import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, expect, it, vi } from "vitest";
import { filterLibrary, joinLibrary, parseCatalog } from "./library";
import { evidenceFor } from "./lightProfiles";
import { lightChat30 } from "./lightChat30";
import { CompactLibrary } from "./LibraryTable";
import type { LibraryActions } from "./useModelLibrary";

afterEach(cleanup);

function nemotronLibrary() {
  const bolt = {
    name: "Nemotron 3.5 Bolt E4B", repo: "ggml-org/NVIDIA-Nemotron-3.5-Bolt-E4B-GGUF",
    revision: "7d73a6d3071674a4600b03ba49cfb975e13bd820", file: "NVIDIA-Nemotron-3.5-Bolt-E4B-Q8_0.gguf",
    sha256: "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e",
    license: "OpenMDW 1.1 (NVIDIA) · Apache 2.0 (ggml-org)", size_bytes: 8_003_720_576,
  };
  const nano = {
    name: "Nemotron 3 Nano 4B", repo: "unsloth/NVIDIA-Nemotron-3-Nano-4B-GGUF",
    revision: "8e81be55c5aa3d63bb82b6ceec62d50805d9e1bb", file: "NVIDIA-Nemotron-3-Nano-4B-Q8_0.gguf",
    sha256: "81d4c5931c42f34789267445139dbdb196073760b99e11fbc7067fa2d2d7d629",
    license: "NVIDIA Nemotron Open Model License", size_bytes: 4_233_679_008,
  };
  const q4 = {
    name: nano.name, repo: "nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF", license: nano.license,
    revision: "ba223d14e45525f7fae81db77ea8cabeb2fc6c25", file: "NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf",
    sha256: "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2", size_bytes: 2_837_072_864,
  };
  const catalog = parseCatalog({ offers: [], publisher_models: [q4, bolt, nano].map(row => ({ ...row, role: "light", fits: true })) })!;
  return { models: joinLibrary(catalog.choices, catalog.offers, {}), q4, nano, bolt };
}

it("filters by words across the Light model name and quantization without confusing editions", () => {
  const { models, q4, nano, bolt } = nemotronLibrary();
  const find = (query: string) => filterLibrary(models, { role: "Light", filter: "all", onDisk: new Set(), query }).map(row => row.id);
  expect(find("Nano")).toEqual([q4.file, nano.file]);
  expect(find("Nano Q8")).toEqual([nano.file]);
  expect(find("  q4   nano  ")).toEqual([q4.file]);
  expect(find("Bolt Q8")).toEqual([bolt.file]);
  expect(find("Nemotron Q8")).toEqual([bolt.file, nano.file]);
  expect(find("Nano Bolt")).toEqual([]);
});

it("keeps Light Q8 publisher files distinct from Q4 and keeps digest-specific Arc results in the archive only", () => {
  const { models, q4, nano, bolt } = nemotronLibrary();
  const actions = {
    select: vi.fn(), download: vi.fn(), cancel: vi.fn(), assign: vi.fn(),
    remove: vi.fn(), reset: vi.fn(), configure: vi.fn(), setExternal: vi.fn(),
  } satisfies LibraryActions;
  render(<CompactLibrary role="Light" models={models} actions={actions} defaultExpanded
    state={{ onDisk: new Set(), inMemory: new Set(), selected: {} }} />, { wrapper: Tooltip.Provider });

  for (const file of [q4, bolt, nano]) {
    const trial = lightChat30.find(row => row.sha256 === file.sha256);
    expect(!!trial).toBe(file !== nano);
    const item = screen.getAllByRole("listitem").find(el => el.dataset.lightFile === file.sha256)!;
    expect(item.dataset.modelId).toBe(file.file);
    const row = within(item);
    const archived = evidenceFor(item.dataset.lightFile);
    expect(archived?.trial).toEqual(trial);
    if (trial) expect(archived?.trial.matches).toBe(trial.matches);
    else expect(archived).toBeUndefined();
    expect(row.queryByText(/\/30 correct/)).toBeNull();
    expect(row.queryByText("Earlier tests")).toBeNull();
    fireEvent.click(row.getByRole("button", { name: "Review file" }));
    expect(actions.select).toHaveBeenLastCalledWith(expect.objectContaining({
      id: file.file, offer: expect.objectContaining({ publisher: { repo: file.repo, revision: file.revision, sha256: file.sha256 } }),
    }));
  }
  expect(actions.download).not.toHaveBeenCalled();
  expect(actions.assign).not.toHaveBeenCalled();
});
