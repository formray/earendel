import { afterEach, describe, expect, it, vi } from "vitest";
import { installShellReceiver, onBeforeQuit, onCommand, onSetup } from "./shell";

describe("shell receiver", () => {
  const off: (() => void)[] = [];
  afterEach(() => off.splice(0).forEach((f) => f()));

  it("runs the registered command for the shell's call and for the menu event", () => {
    installShellReceiver();
    const run = vi.fn();
    off.push(onCommand("settings", run));
    window.earendel?.command?.("settings", "appearance");
    window.dispatchEvent(new CustomEvent("earendel:menu", { detail: { id: "settings", arg: "models" } }));
    expect(run.mock.calls).toEqual([["appearance"], ["models"]]);
  });

  it("asks the newest handler first; one that returns false passes the command on (find by focus)", () => {
    installShellReceiver();
    const search = vi.fn();
    const editor = vi.fn(() => false);
    off.push(onCommand("find", search), onCommand("find", editor));
    window.earendel?.command?.("find");
    expect(editor).toHaveBeenCalledTimes(1);
    expect(search).toHaveBeenCalledTimes(1);
    editor.mockReturnValue(true);
    window.earendel?.command?.("find");
    expect(search).toHaveBeenCalledTimes(1);
  });

  it("forgets a command once its owner unregisters, and ignores unknown ones", () => {
    installShellReceiver();
    const run = vi.fn();
    onCommand("help", run)();
    window.earendel?.command?.("help");
    window.earendel?.command?.("find");
    expect(run).not.toHaveBeenCalled();
  });

  it("answers the shell's quit question from the pages: any cancel stays, a page's own question is final, else the shell asks", async () => {
    installShellReceiver();
    const ask = () => window.earendel?.beforeQuit?.({ running: true });
    expect(await ask()).toBe("ask");
    const files = vi.fn(async (o: { running: boolean }) => (o.running ? ("quit" as const) : ("ask" as const)));
    off.push(onBeforeQuit(files));
    expect(await ask()).toBe("quit");
    expect(files).toHaveBeenLastCalledWith({ running: true });
    const later = vi.fn(async () => "ask" as const);
    off.push(onBeforeQuit(async () => "cancel"), onBeforeQuit(later));
    expect(await ask()).toBe("cancel");
    expect(later).not.toHaveBeenCalled();
  });

  it("passes the setup runner's lines to the setup page", () => {
    installShellReceiver();
    const lines: string[] = [];
    off.push(onSetup((l) => lines.push(l)));
    window.earendel?.setup?.("EARENDEL_SETUP {}");
    expect(lines).toEqual(["EARENDEL_SETUP {}"]);
  });

  it("keeps the lines that come before the setup page listens, and hands them over in order once", () => {
    installShellReceiver();
    window.earendel?.setup?.("EARENDEL_SETUP 1");
    window.earendel?.setup?.("EARENDEL_SETUP 2");
    const lines: string[] = [];
    const stop = onSetup((l) => lines.push(l));
    window.earendel?.setup?.("EARENDEL_SETUP 3");
    expect(lines).toEqual(["EARENDEL_SETUP 1", "EARENDEL_SETUP 2", "EARENDEL_SETUP 3"]);
    stop();
    const again: string[] = [];
    off.push(onSetup((l) => again.push(l)));
    expect(again).toEqual([]);
  });

  it("marks the page only when the shell hosts it", () => {
    installShellReceiver();
    expect(document.documentElement.dataset.shell).toBeUndefined();
  });

  it("keeps the bar and the traffic-light inset at their native size in points at any page zoom", async () => {
    const root = document.documentElement;
    window.earendelShell = { zoom: async () => 110 } as unknown as typeof window.earendelShell;
    installShellReceiver();
    await vi.waitFor(() => expect(root.style.getPropertyValue("--shell-topbar")).not.toBe(""));
    expect(parseFloat(root.style.getPropertyValue("--shell-topbar"))).toBeCloseTo(52 / 1.1);
    expect(parseFloat(root.style.getPropertyValue("--shell-traffic-inset"))).toBeCloseTo(92 / 1.1);
    window.dispatchEvent(new CustomEvent("earendel:zoom", { detail: { percent: 125 } }));
    expect(parseFloat(root.style.getPropertyValue("--shell-topbar"))).toBeCloseTo(41.6);
    expect(parseFloat(root.style.getPropertyValue("--shell-traffic-inset"))).toBeCloseTo(73.6);
    // The interface scale (body's zoom) is undone in CSS, where the bar's two sizes divide by --ui-scale
    // (index.css; dev/check-titlebar.mjs measures it in WebKit and Chromium).
    delete window.earendelShell;
    root.style.removeProperty("--shell-topbar");
    root.style.removeProperty("--shell-traffic-inset");
    delete root.dataset.shell;
  });
});
