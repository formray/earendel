import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { optionsOf, pick } from "./pickInTest";
import { ProfileRows } from "./Profile";

const host = vi.hoisted(() => ({ patches: [] as unknown[] }));
vi.mock("@/state/store", async (real) => {
  const mod = await real<typeof import("@/state/store")>();
  return {
    ...mod,
    api: () => ({
      patchSettings: async (p: Record<string, unknown>) => {
        host.patches.push(p);
        return { ...mod.useStore.getState().settings, ...p };
      },
    }),
  };
});

const person = { name: "Ada", call_name: "", about: "Tests things.", projects_folder: "/p" };
const base = { language: "en", appearance: "dark", tool_calls: "technical", voice: {}, web_search_default: false, onboarding_seen: true } as unknown as Settings;
const withPerson = (extra: object, variables = true) => useStore.setState({ settings: { ...base, person: { ...person, ...extra }, ...(variables ? { variables: {} } : {}) } as Settings });

beforeEach(() => {
  host.patches = [];
});
afterEach(cleanup);

describe("Settings › General › the rest of today's Profile", () => {
  it("shows nothing on a host before 1.34.0", () => {
    withPerson({}, false);
    render(<ProfileRows />);
    expect(screen.queryByRole("textbox", { name: "Bio" })).toBeNull();
  });

  it("saves a field when left, sending the whole person as the host last answered it", async () => {
    withPerson({ bio: "Old line." });
    render(<ProfileRows />);
    const email = screen.getByRole("textbox", { name: "Email" });
    expect(email.getAttribute("maxlength")).toBe("80");
    fireEvent.change(email, { target: { value: " ada@example.com " } });
    await act(async () => fireEvent.blur(email));
    const bio = screen.getByRole("textbox", { name: "Bio" });
    expect((bio as HTMLInputElement).value).toBe("Old line.");
    fireEvent.change(bio, { target: { value: "" } });
    await act(async () => fireEvent.blur(bio));
    expect(host.patches).toEqual([{ person: { ...person, bio: "Old line.", email: "ada@example.com" } }, { person: { ...person, bio: "", email: "ada@example.com" } }]);
  });

  it("offers today's gender choices; Custom takes a text of one's own", async () => {
    withPerson({ gender: "female" });
    render(<ProfileRows />);
    expect(await optionsOf("Gender")).toEqual(["Prefer not to say", "Male", "Female", "Custom"]);
    await pick("Gender", "Custom");
    const own = screen.getByRole("textbox", { name: "Custom gender" });
    fireEvent.change(own, { target: { value: "Non-binary" } });
    await act(async () => fireEvent.blur(own));
    await pick("Gender", "Prefer not to say");
    expect(host.patches.map((p) => (p as { person: { gender: string } }).person.gender)).toEqual(["", "Non-binary", ""]);
  });

  it("keeps the birth date as the date field gives it", async () => {
    withPerson({ birth_date: "1990-05-17" });
    const { container } = render(<ProfileRows />);
    const date = container.querySelector('input[type="date"]') as HTMLInputElement;
    expect(date.value).toBe("1990-05-17");
    fireEvent.change(date, { target: { value: "1991-02-03" } });
    await act(async () => fireEvent.blur(date));
    expect(host.patches).toEqual([{ person: { ...person, birth_date: "1991-02-03" } }]);
  });
});
