import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import { Advanced } from "./Advanced";

// Settings › Advanced › One-plan-per-round development: the developer job's engine, read and written
// through the host's /developer-settings (contract 1.19.0), as SettingsWindow.swift `onePlanChanged` says it.

const host = vi.hoisted(() => ({ request: vi.fn() }));
vi.mock("@/state/store", async (real) => ({ ...(await real<typeof import("@/state/store")>()), api: () => ({ request: host.request }) }));

const show = async () => act(async () => void render(<Advanced sub={0} title="Advanced" summary="" />));
const toggle = () => screen.getByRole("switch", { name: "One-plan-per-round development" });

describe("Settings › Advanced › project engine", () => {
  afterEach(() => {
    cleanup();
    host.request.mockReset();
  });

  it("shows the engine the host reads and saves a change, saying when it applies", async () => {
    host.request.mockImplementation(async (method: string, _path: string, body?: { engine: string }) => ({ engine: method === "PATCH" ? body!.engine : "tools", delegate: true }));
    await show();
    expect(toggle().getAttribute("aria-checked")).toBe("false");
    await act(async () => fireEvent.click(toggle()));
    expect(host.request).toHaveBeenCalledWith("PATCH", "/developer-settings", { engine: "plan" });
    expect(toggle().getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText("On from the next project request.")).toBeTruthy();
    await act(async () => fireEvent.click(toggle()));
    expect(screen.getByText("Off: from the next project request Arc works with the tools.")).toBeTruthy();
  });

  it("puts the switch back and says why when the host does not save it", async () => {
    host.request.mockImplementation(async (method: string) => {
      if (method === "PATCH") throw new ApiError(400, "invalid", "engine: one of tools, plan");
      return { engine: "plan", delegate: true };
    });
    await show();
    await act(async () => fireEvent.click(toggle()));
    expect(toggle().getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText("Setting not saved: engine: one of tools, plan")).toBeTruthy();
  });

  it("says the engine is not reachable on a host without the route", async () => {
    host.request.mockRejectedValue(new ApiError(404, "not_found", ""));
    await show();
    expect(screen.getByText("The project engine: not reachable from this window yet")).toBeTruthy();
    expect(screen.queryByRole("switch")).toBeNull();
  });
});
