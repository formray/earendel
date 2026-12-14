import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import { optionsOf, pick } from "../pickInTest";
import { writeArc, parseArc } from "../arc";
import { Security } from "./Security";

// Settings › Security › Commands: a page may only tighten Arc's limits; loosening is a request the
// app confirms in its own window (N12.31), never a plain switch.

const host = vi.hoisted(() => ({ file: {} as Record<string, unknown>, calls: [] as string[], hold: false, refuse: "" }));
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  api: () => ({
    request: async (method: string, _path: string, body?: Record<string, unknown>) => {
      host.calls.push(body ? `${method} ${JSON.stringify(body)}` : method);
      if (method === "PATCH" && host.refuse) throw new ApiError(400, "invalid", host.refuse);
      if (method === "PATCH" && host.hold) throw new ApiError(409, "needs_confirmation", "Confirm in Earendel.", { error: { code: "needs_confirmation", message: "Confirm in Earendel." }, change_id: "c-1", expires_at: 1 });
      if (method === "PATCH") host.file = { ...host.file, ...body };
      return host.file;
    },
  }),
}));

const show = async () => {
  render(<Security sub={0} title="Security" />, { wrapper: Tooltip.Provider });
  await act(async () => {});
};
const levels = () => optionsOf("Arc’s terminal");
const waitingGroup = () => screen.queryByRole("heading", { name: "Waiting for your confirmation" })?.closest("section") ?? null;

afterEach(cleanup);
beforeEach(() => {
  host.file = { terminal_level: "protected", approval_mode: "risky" };
  host.calls = [];
  host.hold = false;
  host.refuse = "";
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("Security › Arc's terminal and approvals", () => {
  it("lets the page tighten at once, and keeps the wider levels out of the picker", async () => {
    await show();
    expect(await levels()).toEqual(["Protected", "Ask"]);
    await pick("Arc’s terminal", "Ask");
    expect(host.calls).toEqual(["GET", 'PATCH {"terminal_level":"ask"}']);
  });

  it("asks for a wider level as a request the app confirms with the host's own words", async () => {
    const confirmChange = vi.fn(async () => {
      host.file = { ...host.file, terminal_level: "open" };
      return true;
    });
    (window as { earendelShell?: unknown }).earendelShell = { confirmChange };
    host.hold = true;
    await show();
    const ask = screen.getByRole("button", { name: "Ask to loosen Arc’s terminal…" });
    await act(async () => fireEvent.pointerDown(ask, { button: 0, ctrlKey: false }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Open \(default\)/ })));
    expect(host.calls).toEqual(["GET", 'PATCH {"terminal_level":"open"}', "GET"]);
    expect(confirmChange).toHaveBeenCalledWith("c-1");
    expect(await levels()).toEqual(["Open (default)", "Protected", "Ask"]);
  });

  it("says the request needs Earendel's app when there is no shell, and sends nothing", async () => {
    await show();
    const ask = screen.getByRole("button", { name: "Ask to loosen command approval…" });
    expect(ask).toHaveProperty("disabled", true);
    expect(screen.getAllByText("Loosening is confirmed in Earendel’s app.").length).toBeGreaterThan(0);
    expect(host.calls).toEqual(["GET"]);
  });

  it("reports a declined request and leaves the level as it was", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { confirmChange: vi.fn(async () => false) };
    host.hold = true;
    await show();
    await act(async () => fireEvent.pointerDown(screen.getByRole("button", { name: "Ask to loosen command approval…" }), { button: 0, ctrlKey: false }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Never/ })));
    expect(screen.getByText("Not changed: it was not confirmed.")).toBeTruthy();
    expect(await optionsOf("Command approval")).toEqual(["Only risky ones (recommended)", "Always"]);
  });

  it("says what became of a removed always-allowed command, and the host's reason when it refused", async () => {
    host.file = { ...host.file, allow_commands: ["ls", "git status"] };
    await show();
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "Remove" })[0]!));
    expect(host.calls).toEqual(["GET", 'PATCH {"allow_commands":["git status"]}']);
    screen.getByText("It will ask again.");
    host.refuse = "allow_commands has a value the host does not take";
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Remove" })));
    screen.getByText("allow_commands has a value the host does not take");
    screen.getByText("git status");
  });

  it("follows a change written elsewhere, such as the footer's reset", async () => {
    host.file = { ...host.file, approval_minutes: 10 };
    await show();
    expect(screen.getByRole("combobox", { name: "Approval wait" }).textContent).toBe("10 minutes");
    await act(async () => void (await writeArc(parseArc(host.file), { approval_minutes: 30 })));
    expect(screen.getByRole("combobox", { name: "Approval wait" }).textContent).toBe("30 minutes");
  });

  // «Allow always» on a command card, with the shell's key, waits for the app (S2 c595aa93c): GET lists it under `held`.
  const waiting = (expires = Date.now() + 60_000) => ({
    change_id: "h-1",
    expires_at: expires,
    changes: [{ field: "allow_commands", label: "Always-allowed commands", before: "ls", after: "ls, make test" }],
  });

  it("lists a change waiting for the app, in the host's words, and lets the app confirm it", async () => {
    const confirmChange = vi.fn(async () => {
      host.file = { ...host.file, allow_commands: ["ls", "make test"], held: [] };
      return true;
    });
    (window as { earendelShell?: unknown }).earendelShell = { confirmChange };
    host.file = { ...host.file, allow_commands: ["ls"], held: [waiting(), { ...waiting(1), change_id: "h-old" }] };
    await show();
    const group = waitingGroup()!;
    expect(group.textContent).toContain("Always-allowed commands: ls → ls, make test");
    expect(group.textContent).not.toContain("h-old");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Confirm in the app" })));
    expect(confirmChange).toHaveBeenCalledWith("h-1");
    expect(waitingGroup()).toBeNull();
    screen.getByText("make test");
  });

  it("without the app says where a waiting change is confirmed, and offers no button", async () => {
    host.file = { ...host.file, held: [waiting()] };
    await show();
    expect(waitingGroup()!.textContent).toContain("Confirm it in Earendel’s app within two minutes of the request.");
    expect(screen.queryByRole("button", { name: "Confirm in the app" })).toBeNull();
  });

  it("says when the app did not apply a waiting change", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { confirmChange: vi.fn(async () => false) };
    host.file = { ...host.file, held: [waiting()] };
    await show();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Confirm in the app" })));
    screen.getByText("Not changed: it was not confirmed.");
  });

  // The bridge rejects while another confirmation is open, without the host's key or for a malformed id (session 7).
  it("says when the app could not ask, for a request and for a waiting change", async () => {
    (window as { earendelShell?: unknown }).earendelShell = { confirmChange: vi.fn(async () => Promise.reject(new Error("another confirmation is open"))) };
    host.hold = true;
    host.file = { ...host.file, held: [waiting()] };
    await show();
    await act(async () => fireEvent.pointerDown(screen.getByRole("button", { name: "Ask to loosen command approval…" }), { button: 0, ctrlKey: false }));
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Never/ })));
    expect(screen.getAllByText("Earendel’s app could not ask for your confirmation now. Try again in a moment.")).toHaveLength(1);
    expect(await optionsOf("Command approval")).toEqual(["Only risky ones (recommended)", "Always"]);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Confirm in the app" })));
    expect(screen.getAllByText("Earendel’s app could not ask for your confirmation now. Try again in a moment.")).toHaveLength(2);
  });
});
