import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { RepoFilesPane, type FileActions } from "./RepoFilesPane";
import { downloadBody } from "./modelSearch";
const send = vi.hoisted(() => vi.fn());
vi.mock("./host", async (real) => ({ ...await real<typeof import("./host")>(), hostSend: send }));

afterEach(() => { cleanup(); send.mockReset(); });
const repo = "org/Any-GGUF";
const revision = "a".repeat(40);
const part = (name: string, gb: number) => ({ file: name + ".gguf", size_bytes: gb * 1e9, sha256: "b".repeat(64) });
const files = [part("Any-Q3_K_M", 3), part("Any-Q4_K_M", 4), part("Any-Q8_0", 8)];
const projectors = [part("mmproj-F16", 0.6), part("mmproj-F32", 1.2)];
async function show(rows = files, images = projectors, budgetGB = 12, started = {}) {
  const request = vi.fn();
  const actions: FileActions = { onDownload: (listing, file) => request(downloadBody(listing, file)), started, onCheck: vi.fn(),
    machine: { budgetGB, usedGB: 0, loaded: [], changed: {}, swapAlmostFull: false } };
  send.mockResolvedValue({ ok: true, value: { repo, revision, files: rows, projectors: images } });
  await act(async () => { render(<RepoFilesPane repo={repo} actions={actions} />); });
  return request;
}
const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
it("changes the visible total with the profile and images, then sends just the chosen pair", async () => {
  const request = await show();
  expect(screen.getAllByRole("radio")).toHaveLength(3);
  expect(screen.getByRole("radio", { name: /Balanced/ }).matches(":checked")).toBe(true);
  expect(button("Download · 4.0 GB").disabled).toBe(false);
  fireEvent.click(screen.getByRole("radio", { name: /High quality/ }));
  fireEvent.click(screen.getByRole("switch", { name: "Image understanding" }));
  expect(request).not.toHaveBeenCalled();
  fireEvent.click(button("Download · 8.6 GB"));
  expect(request).toHaveBeenCalledExactlyOnceWith({repo, revision, ...files[2], mmproj: projectors[0]});
  expect(send).toHaveBeenCalledTimes(1);
});
it("selects a smaller default with headroom, without replacing an explicit choice", async () => {
  await show(files, projectors, 4);
  expect(screen.getByRole("radio", { name: /Compact/ }).matches(":checked")).toBe(true);
  fireEvent.click(screen.getByRole("switch"));
  expect(button("Download · 3.6 GB")).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: /High quality/ }));
  expect(button("Download · 8.6 GB")).toBeTruthy();
  expect(screen.getByText(/model memory budget/)).toBeTruthy();
});
it("avoids guessing across editions and keeps manual selection available", async () => {
  await show([...files, part("Other-Q8_0", 12)]);
  expect(screen.queryByRole("radio")).toBeNull();
  expect(button("Download").disabled).toBe(true);
  expect(screen.getByRole("combobox", { name: "Model edition" })).toBeTruthy();
  expect(screen.queryByRole("switch")).toBeNull();
});
it("locks an active transfer and never offers images where no projector exists", async () => {
  await show(files, [], 12, { [repo + "/" + files[1]!.file]: true });
  expect(screen.queryByRole("switch")).toBeNull();
  expect(button("Downloading…").disabled).toBe(true);
  expect(button("Check downloads")).toBeTruthy();
});
it("keeps the only file visible, with no synthetic alternatives", async () => {
  await show([part("independent", 3)], []);
  expect(screen.getByText("independent.gguf")).toBeTruthy();
  expect(screen.queryByRole("radio")).toBeNull();
  expect(button("Download · 3.0 GB")).toBeTruthy();
});
it("does not imply a recommendation for unknown filenames", async () => {
  await show([part("m-special", 3), part("m-experimental", 9)], []);
  expect(screen.queryByRole("radio")).toBeNull();
  expect(screen.getByRole("combobox", { name: "Model variant" })).toBeTruthy();
  expect(button("Download").disabled).toBe(true);
});

it("restores the installed variant and its exact image file when reopening", async () => {
  const request = vi.fn();
  const local = [{ repo, path: "/p/Any-Q8_0.gguf", file: files[2]!.file, sha256: files[2]!.sha256, mmprojPath: "/p/mmproj-F16.gguf", added: false }];
  send.mockResolvedValue({ ok: true, value: { repo, revision, files, projectors } });
  await act(async () => { render(<RepoFilesPane repo={repo} actions={{ onDownload: request, started: {}, onCheck: vi.fn() }} local={local} />); });
  expect(screen.getByRole("radio", { name: /High quality/ }).matches(":checked")).toBe(true);
  expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe("true");
  expect(button("On the Mac").disabled).toBe(true);
  fireEvent.click(screen.getByRole("switch"));
  expect(button("Download · 8.0 GB").disabled).toBe(false);
  expect(request).not.toHaveBeenCalled();
});
it("restores an ongoing download instead of starting another when returning to the row", async () => {
  await show(files, projectors, 12, { [repo + "/" + files[2]!.file]: true });
  expect(button("Downloading…").disabled).toBe(true);
  expect(screen.getByRole("radio", { name: /High quality/ }).matches(":disabled")).toBe(true);
});

it("keeps the selected projector visible across navigation during a transfer", async () => {
  const key = repo + "/" + files[2]!.file;
  const actions = { onDownload: vi.fn(), onCheck: vi.fn(), started: { [key]: true },
    progress: { [key]: { label: "Downloading… 13%", percent: 13, projector: projectors[1]!.file } } };
  send.mockResolvedValue({ ok: true, value: { repo, revision, files, projectors } });
  await act(async () => { render(<RepoFilesPane repo={repo} actions={actions} />); });
  expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe("true");
  expect(screen.getByText("+1.2 GB")).toBeTruthy();
});
