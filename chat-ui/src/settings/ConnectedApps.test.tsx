import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseClients } from "./clients";
import { ConnectedApps } from "./ConnectedApps";

const host = vi.hoisted(() => ({ data: undefined as ReturnType<typeof parseClients> | undefined, reload: vi.fn(), poll: undefined as unknown }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: (_path: string, _parse: unknown, poll?: unknown) => {
    host.poll = poll;
    return { data: host.data, missing: false, loading: false, reload: host.reload };
  },
}));

let answer: boolean | Error = true;
const manageClient = vi.fn(async () => (answer instanceof Error ? Promise.reject(answer) : answer));

afterEach(cleanup);
beforeEach(() => {
  answer = true;
  manageClient.mockClear();
  host.reload.mockClear();
  (window as { earendelShell?: unknown }).earendelShell = { manageClient };
});

const show = (clients: unknown[]) => {
  host.data = parseClients({ clients });
  render(<ConnectedApps />);
};
const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));

describe("Apps that can use Arc", () => {
  it("allows a waiting request through the app's own sheet and reads the list again", async () => {
    show([{ id: "c", name: "Cursor", created: 1, code: "K7Q" }]);
    await click("Allow");
    expect(manageClient).toHaveBeenCalledWith("approve", "c", "Cursor");
    expect(host.reload).toHaveBeenCalled();
  });

  it("refusing a request revokes it; nothing changes when the person says no in the sheet", async () => {
    answer = false;
    show([{ id: "c", name: "Cursor", created: 1 }]);
    await click("Don’t allow");
    expect(manageClient).toHaveBeenCalledWith("revoke", "c", "Cursor");
    expect(screen.getByText("Nothing changed.")).toBeTruthy();
  });

  it("revokes an app after the app's own sheet, then says so", async () => {
    show([{ id: "z", name: "Zed", kind: "acp", created: 1, approved: 1 }]);
    await click("Revoke");
    expect(manageClient).toHaveBeenCalledWith("revoke", "z", "Zed");
    expect(screen.getByText("“Zed” has been revoked.")).toBeTruthy();
  });

  // The shell asks about a new request itself every 5 s (session 7); the list follows at the same pace.
  it("reads the list again every 5 s, as the shell asks about new requests", () => {
    show([]);
    expect(host.poll).toEqual({ on: true, every: 5000 });
  });

  it("says when the app could not ask, as when another sheet is open", async () => {
    answer = new Error("another sheet is open");
    show([{ id: "c", name: "Cursor", created: 1 }]);
    await click("Allow");
    expect(screen.getByText("Earendel’s app could not ask for your confirmation now. Try again in a moment.")).toBeTruthy();
  });

  it("in a plain browser lists the apps and says the choice is made in the app", () => {
    delete (window as { earendelShell?: unknown }).earendelShell;
    show([{ id: "z", name: "Zed", kind: "acp", created: 1, approved: 1 }]);
    expect(screen.queryByRole("button", { name: "Revoke" })).toBeNull();
    expect(screen.getByText("In the Earendel app")).toBeTruthy();
  });

  it("explains how to connect an app when there is none", () => {
    show([]);
    expect(screen.getByText(/earendel-host mcp \(earendel-host acp for an editor\)/)).toBeTruthy();
  });
});
