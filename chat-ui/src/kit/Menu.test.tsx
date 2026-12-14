import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { DropdownMenu } from "radix-ui";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Menu, MenuItem, menuContent } from "./Menu";

const press = (el: Element) => fireEvent.pointerDown(el, { button: 0, ctrlKey: false, pointerType: "mouse" });
const release = (el: Element) => fireEvent.pointerUp(el, { button: 0, pointerType: "mouse" });

describe("a menu item is chosen only by a click that starts on it (Giuseppe, 2026-12-04)", () => {
  afterEach(cleanup);

  it("the kit's menu: the release of the opening click on an item chooses nothing; a click on the item does", async () => {
    const chosen = vi.fn();
    render(<Menu trigger={<button type="button">Open</button>}><MenuItem onSelect={chosen}>Heavy</MenuItem></Menu>);
    press(screen.getByRole("button", { name: "Open" }));
    const item = await screen.findByRole("menuitem", { name: "Heavy" });
    release(item);
    expect(chosen).not.toHaveBeenCalled();
    press(item);
    release(item);
    fireEvent.click(item);
    expect(chosen).toHaveBeenCalledOnce();
  });

  it("any dropdown built on Radix, a checkbox item too; its content keeps to the room it has", async () => {
    const changed = vi.fn();
    render(
      <DropdownMenu.Root>
        <DropdownMenu.Trigger>Open</DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content className={menuContent}>
            <DropdownMenu.CheckboxItem checked={false} onCheckedChange={changed}>Memory</DropdownMenu.CheckboxItem>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>,
    );
    press(screen.getByRole("button", { name: "Open" }));
    release(await screen.findByRole("menuitemcheckbox", { name: "Memory" }));
    expect(changed).not.toHaveBeenCalled();
    expect(screen.getByRole("menu").className).toContain("max-h-[calc(var(--radix-dropdown-menu-content-available-height)/var(--ui-scale,1))]");
  });
});
