import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { optionsOf, pick } from "../pickInTest";
import { Chat } from "./Chat";

const host = vi.hoisted(() => ({ file: { personality: "" } as Record<string, unknown>, calls: [] as string[] }));
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  api: () => ({
    request: async (method: string, _path: string, body?: Record<string, unknown>) => {
      host.calls.push(body ? `${method} ${JSON.stringify(body)}` : method);
      if (method === "PATCH") host.file = { ...host.file, ...body };
      return host.file;
    },
  }),
}));

afterEach(cleanup);

describe("Chat › Personality", () => {
  it("shows the default personality by name and goes back to it", async () => {
    host.file = { personality: "" };
    render(<Chat sub={0} title="Personality" />);
    await act(async () => {});
    expect(screen.getByRole("combobox", { name: "Arc’s personality" }).textContent).toBe("As always");
    expect(await optionsOf("Arc’s personality")).toEqual(["As always", "Concise", "Warm", "Teaching", "Technical"]);
    await pick("Arc’s personality", "Technical");
    await pick("Arc’s personality", "As always");
    expect(host.calls).toEqual(["GET", 'PATCH {"personality":"tecnica"}', 'PATCH {"personality":""}']);
  });
});
