import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { hostPrefsInTest } from "../hostPrefsInTest";
import { setPref, usePrefs, type Notice } from "../prefs";
import { Notifications, wantsNotice } from "./Notifications";

const shell = (members: Record<string, unknown>) => ((window as { earendelShell?: unknown }).earendelShell = members);

afterEach(cleanup);
beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("notices", () => {
  it("follow today's first choices: answers, failures and background work, not approvals", () => {
    const kinds: Notice[] = ["replyReady", "failed", "background", "approval", "needsAnswer"];
    expect(kinds.map((k) => wantsNotice(k))).toEqual([true, true, true, false, false]);
  });

  it("stop when the master switch is off", () => {
    setPref("notifyWhenArcFinishes", false);
    expect(wantsNotice("replyReady")).toBe(false);
  });

  it("name each kind's switch by its title and save it", () => {
    render(<Notifications sub={1} title="By type" />);
    const approval = screen.getByRole("switch", { name: "Approval requested" });
    act(() => fireEvent.click(approval));
    expect(wantsNotice("approval")).toBe(true);
  });
});

describe("notices on a host that does not keep them", () => {
  it("say so beside the switch, in a row that keeps its text, and on the kinds' page", () => {
    usePrefs.setState({ host: "missing" });
    const { unmount } = render(<Notifications sub={0} title="macOS" />);
    expect(screen.queryByRole("switch", { name: "Earendel notifications" })).toBeNull();
    expect(screen.getByText("Needs a newer host").closest("[title]")?.getAttribute("title")).toContain("does not keep these choices yet");
    unmount();
    render(<Notifications sub={1} title="By type" />);
    screen.getByText("Notifications: not reachable from this window yet");
  });
});

describe("Test notification", () => {
  it("says what macOS did with it, as the shell found out", async () => {
    shell({ notify: vi.fn(), testNotification: vi.fn(async () => ({ result: "silent", text: "macOS delivers Earendel’s notifications without a banner." })) });
    render(<Notifications sub={0} title="macOS" />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Test notification" })));
    expect(screen.getByText("macOS delivers Earendel’s notifications without a banner.").className).toContain("text-warn");
  });

  it("sends today's test notice where the shell cannot check it", async () => {
    const notify = vi.fn(async () => {});
    shell({ notify });
    render(<Notifications sub={0} title="macOS" />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Test notification" })));
    expect(notify).toHaveBeenCalledWith({ title: "Test notification", body: "This is how Earendel’s notifications look. Choose which ones you get in Settings › Notifications." });
  });
});
