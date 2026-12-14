import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { PlaceRows } from "./PlaceRows";
import { registerPage } from "./route";

afterEach(() => {
  cleanup();
  location.hash = "";
});

const rows = () => screen.getAllByRole("button").map((b) => b.textContent);

describe("the sidebar's page rows", () => {
  it("follow today's sidebar; Capabilities and Connectors show once their owner registers them", () => {
    render(<PlaceRows />);
    expect(rows()).toEqual(["Agents", "Artifacts", "Routines", "Memory", "Arc’s activity"]);
    let removes: (() => void)[] = [];
    act(() => {
      removes = [registerPage("capabilities", () => null), registerPage("connectors", () => null)];
    });
    expect(rows()).toEqual(["Agents", "Artifacts", "Capabilities", "Routines", "Memory", "Arc’s activity", "Connectors"]);
    fireEvent.click(screen.getByRole("button", { name: "Connectors" }));
    expect(location.hash).toBe("#/connectors");
    act(() => removes.forEach((r) => r()));
    expect(rows()).not.toContain("Connectors");
  });
});
