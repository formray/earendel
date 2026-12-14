import { afterEach, describe, expect, it } from "vitest";
import { currentRoute } from "@/state/route";
import { chatOnRoute, currentPage, currentPageArg, openPage, PAGES, registerPage, tabsOnRoute } from "./route";

afterEach(() => {
  location.hash = "";
});

describe("page routes", () => {
  it("names each page from its hash, with or without a trailing slash", () => {
    for (const name of PAGES) {
      location.hash = `#/${name}`;
      expect(currentPage()).toBe(name);
      location.hash = `#/${name}/`;
      expect(currentPage()).toBe(name);
    }
  });

  it("names no page for a chat, the start or an unknown name", () => {
    for (const hash of ["#/c/abc", "#/", "#/nowhere", ""]) {
      location.hash = hash;
      expect(currentPage()).toBeNull();
    }
  });

  it("opening a page leaves no conversation open", () => {
    location.hash = "#/c/abc";
    openPage(PAGES[0]);
    expect(currentPage()).toBe(PAGES[0]);
    expect(currentRoute()).toBeNull();
  });
});

describe("pages another area registers (6b's Capabilities and Connectors)", () => {
  it("is a page once registered, with an optional argument after its name, and none after it is removed", () => {
    location.hash = "#/connectors/github";
    expect(currentPage()).toBeNull();
    const remove = registerPage("connectors", () => null);
    expect(currentPage()).toBe("connectors");
    expect(currentPageArg()).toBe("github");
    openPage("connectors");
    expect(location.hash).toBe("#/connectors");
    expect(currentPageArg()).toBeUndefined();
    openPage("connectors", "notion");
    expect(location.hash).toBe("#/connectors/notion");
    remove();
    expect(currentPage()).toBeNull();
  });

  it("cannot take a built-in page's name", () => {
    expect(() => registerPage("memory", () => null)).toThrow();
  });
});

describe("back to the chat", () => {
  it("returns to the chat the first page was opened from, across pages", async () => {
    const { backToChat } = await import("./route");
    location.hash = "#/c/abc";
    openPage(PAGES[0]);
    openPage("help");
    backToChat();
    expect(currentRoute()).toBe("abc");
  });

  it("returns there also when the address changed by a link or the shell, not by openPage", async () => {
    const { backToChat } = await import("./route");
    const changed = () => new Promise((r) => window.addEventListener("hashchange", r, { once: true }));
    location.hash = "#/c/xyz";
    await changed();
    location.hash = "#/memory";
    await changed();
    backToChat();
    expect(currentRoute()).toBe("xyz");
  });
});

describe("pages and session tabs", () => {
  it("a page leaves the current tab's chat in place; a chat on screen goes into the tabs as before", () => {
    const tabs = { ids: ["abc", "def"], active: 0 };
    expect(tabsOnRoute(tabs, null, "agents")).toBe(tabs);
    expect(tabsOnRoute(tabs, "def", null)).toEqual({ ids: ["abc", "def"], active: 1 });
    expect(tabsOnRoute(tabs, null, null)).toEqual({ ids: [null, "def"], active: 0 });
  });

  it("a page keeps the open chat under it, so Back finds it as it was (an unsaved edit in Files included)", () => {
    const open = { activeId: "abc", loaded: true };
    expect(chatOnRoute(null, "agents", open)).toBe("keep");
    expect(chatOnRoute("abc", null, open)).toBe("keep");
    expect(chatOnRoute("def", null, open)).toBe("def");
    expect(chatOnRoute(null, null, open)).toBe(null);
    expect(chatOnRoute("abc", null, { activeId: "abc", loaded: false })).toBe("abc");
  });
});
