import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { runCommand } from "@/frame/shell";
import { PageView } from "./PageView";
import { registerPage, usePage } from "./route";

afterEach(() => {
  cleanup();
  location.hash = "";
});

/** What App.tsx does with the page the address names. */
function Main() {
  const page = usePage();
  return page ? <PageView name={page} /> : <p>chat</p>;
}

describe("a page another area registers", () => {
  it("shows in the conversation's place with the address's argument, and leaves when removed", () => {
    const remove = registerPage("connectors", ({ arg }) => <h1>Connectors {arg ?? "all"}</h1>);
    location.hash = "#/connectors/github";
    render(<Main />);
    expect(screen.getByRole("heading").textContent).toBe("Connectors github");
    act(() => {
      location.hash = "#/connectors";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(screen.getByRole("heading").textContent).toBe("Connectors all");
    act(remove);
    expect(screen.getByText("chat")).toBeTruthy();
  });

  it("opens through the open-page command with its argument", async () => {
    const { onCommand } = await import("@/frame/shell");
    const { openPageCommand } = await import("./route");
    const remove = registerPage("capabilities", () => <h1>Capabilities</h1>);
    const off = onCommand("open-page", openPageCommand);
    runCommand("open-page", "connectors/notion");
    expect(location.hash).toBe("");
    runCommand("open-page", "capabilities");
    expect(location.hash).toBe("#/capabilities");
    off();
    remove();
  });
});
