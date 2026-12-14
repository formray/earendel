import { cleanup, render, screen } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { Tooltip } from "radix-ui";
import { afterEach, describe, expect, it } from "vitest";
import { Button, IconButton } from "./Button";
import { Input } from "./Field";

// Giuseppe, 2026-12-05 (0.6.0-rc.1): «i tasti arrotondati ovunque», as in 0.5. Buttons are pills; text fields and
// tabs keep the control's corners.
describe("buttons are pills", () => {
  afterEach(cleanup);
  it("the button token is a pill and the control's stays a corner", () => {
    const css = readFileSync("src/index.css", "utf8");
    expect(css).toMatch(/--radius-button:\s*9999px/);
    expect(css).toMatch(/--radius-control:\s*6px/);
  });
  it("every kind of button draws it; a text field does not", () => {
    render(
      <Tooltip.Provider>
        {(["plain", "primary", "danger", "quiet"] as const).map((v) => (
          <Button key={v} variant={v}>{v}</Button>
        ))}
        <IconButton label="More">+</IconButton>
        <Input aria-label="Name" />
      </Tooltip.Provider>,
    );
    for (const v of ["plain", "primary", "danger", "quiet"]) expect(screen.getByRole("button", { name: v }).className).toContain("rounded-button");
    expect(screen.getByRole("button", { name: "More" }).className).toContain("rounded-button");
    expect(screen.getByRole("textbox", { name: "Name" }).className).toContain("rounded-control");
  });
});
