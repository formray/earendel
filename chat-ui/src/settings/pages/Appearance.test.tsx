import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { usePrefs } from "../prefs";
import { Appearance } from "./Appearance";

beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
});

describe("Appearance › Window", () => {
  it("marks the layout the person picks", () => {
    render(<Appearance sub={6} title="Window" />);
    const pick = (name: string) => screen.getByRole("radio", { name: new RegExp(`^${name}`) });
    expect(pick("Simple").getAttribute("aria-checked")).toBe("true");
    act(() => fireEvent.click(pick("Focus")));
    expect(pick("Focus").getAttribute("aria-checked")).toBe("true");
    act(() => fireEvent.click(pick("Develop")));
    expect(pick("Develop").getAttribute("aria-checked")).toBe("true");
    expect(pick("Simple").getAttribute("aria-checked")).toBe("false");
  });
});
