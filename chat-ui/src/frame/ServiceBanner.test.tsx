import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { EarendelShell, ServiceBanner as Banner } from "@shell";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ServiceBanner } from "./ServiceBanner";

const down: Banner = { text: "Earendel stopped answering.", button: "restartServices", buttonTitle: "Restart services", busy: false };
const send = (detail: Banner | null) => act(() => void window.dispatchEvent(new CustomEvent("earendel:services", { detail })));

function withShell(now: Banner | null) {
  const servicePressed = vi.fn(() => Promise.resolve());
  let answer: (b: Banner | null) => void = () => {};
  const services = vi.fn(() => new Promise<Banner | null>((r) => (answer = r)));
  window.earendelShell = { services, servicePressed } as unknown as EarendelShell;
  return { servicePressed, answer: () => act(async () => answer(now)) };
}

describe("services banner (N3.6)", () => {
  afterEach(() => {
    cleanup();
    delete window.earendelShell;
  });

  it("shows the banner the shell already had when the page loaded, and its button asks the shell", async () => {
    const s = withShell(down);
    render(<ServiceBanner />);
    await s.answer();
    expect(screen.getByRole("status").textContent).toContain("Earendel stopped answering.");
    fireEvent.click(screen.getByRole("button", { name: "Restart services" }));
    expect(s.servicePressed).toHaveBeenCalledTimes(1);
  });

  it("follows the shell's events: busy shows no button when the shell gives none, null hides it", async () => {
    withShell(null);
    render(<ServiceBanner />);
    send({ text: "Restarting the services…", button: null, buttonTitle: null, busy: true });
    expect(screen.getByRole("status").textContent).toBe("Restarting the services…");
    expect(screen.queryByRole("button")).toBeNull();
    send(null);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("keeps an event that arrives before the shell's first answer", async () => {
    const s = withShell(null);
    render(<ServiceBanner />);
    send(down);
    await s.answer();
    expect(screen.getByRole("status").textContent).toContain("Earendel stopped answering.");
  });

  it("draws nothing in a plain browser", () => {
    render(<ServiceBanner />);
    expect(screen.queryByRole("status")).toBeNull();
  });
});
