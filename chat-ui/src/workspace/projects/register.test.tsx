import { render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { describe, expect, it } from "vitest";
import type { ChatApi } from "@/api/client";
import { registeredPage } from "@/pages/route";
import { useStore } from "@/state/store";
import "./register";

describe("the Projects page in the app's page area", () => {
  it("is registered as `projects`, with Back to the chat", () => {
    useStore.setState({ api: { host: () => ({ request: () => new Promise(() => {}) }) } as unknown as ChatApi });
    const Projects = registeredPage("projects")!;
    render(
      <Tooltip.Provider>
        <Projects />
      </Tooltip.Provider>,
    );
    expect(screen.getByRole("heading", { name: "Projects" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Back to the chat (Esc)" })).toBeTruthy();
  });
});
