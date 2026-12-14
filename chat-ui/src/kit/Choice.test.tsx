import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Chips, Select } from "./Choice";
import { Tabs } from "./Tabs";

const options = [
  { id: "all", label: "All", count: 3 },
  { id: "failed", label: "Failed", count: 0 },
] as const;

// A count is its own word for screen readers ("All 3"), not glued to the label ("All3").
describe("counts on chips and tabs", () => {
  it("chips name each button with its count", () => {
    render(<Chips label="Filter" value="all" options={[...options]} onChange={() => {}} />);
    expect(screen.getByRole("button", { name: "All 3" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Failed 0" })).toBeTruthy();
  });

  it("tabs name each tab with its count", () => {
    render(<Tabs label="Panel" value="all" options={[...options]} onChange={() => {}} />);
    expect(screen.getByRole("tab", { name: "All 3" })).toBeTruthy();
  });
});

describe("select", () => {
  it("shows an option whose id is empty (a default such as «Auto»), which Radix alone refuses", () => {
    render(<Select label="Thinking" value="" options={[{ id: "", label: "Automatic" }, { id: "high", label: "High" }]} onChange={() => {}} />);
    expect(screen.getByRole("combobox", { name: "Thinking" }).textContent).toContain("Automatic");
  });
});
