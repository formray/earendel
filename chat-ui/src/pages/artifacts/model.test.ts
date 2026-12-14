import { describe, expect, it } from "vitest";
import { artifact } from "./fixtures";
import { counts, day, desktopFailure, filterArtifacts, liveAddress, size } from "./model";

describe("artifacts model", () => {
  const rows = [artifact(), artifact({ id: "b".repeat(32), name: "snake", relative: "snake", kind: "program", project: "games", chat_title: "Snake in Rust" })];

  it("filters by tab and by every word of the search, kind words included", () => {
    expect(filterArtifacts(rows, "program", "", "en").map((r) => r.name)).toEqual(["snake"]);
    expect(filterArtifacts(rows, "all", "rust games", "en").map((r) => r.name)).toEqual(["snake"]);
    expect(filterArtifacts(rows, "all", "web page", "en").map((r) => r.name)).toEqual(["index.html"]);
    expect(filterArtifacts(rows, "all", "pagina", "it").map((r) => r.name)).toEqual(["index.html"]);
    expect(filterArtifacts(rows, "image", "", "en")).toEqual([]);
  });

  it("counts each tab for the current search", () => {
    expect(counts(rows, "", "en")).toEqual({ all: 2, program: 1, file: 0, image: 0, document: 0, web: 1 });
    expect(counts(rows, "landing", "en").all).toBe(1);
  });

  it("writes sizes in decimal units, as the Finder", () => {
    expect(size("en", 547)).toBe("547 bytes");
    expect(size("en", 3800)).toBe("3.8 KB");
    expect(size("it", 3800)).toBe("3,8 KB");
    expect(size("en", 12_000_000)).toBe("12 MB");
    expect(size("en", 1000)).toBe("1 KB");
  });

  it("names today and yesterday, and dates older days", () => {
    const now = new Date(2026, 11, 4, 10, 0);
    expect(day("en", new Date(2026, 11, 4, 9, 57).getTime() / 1000, now)).toBe("Today, 09:57");
    expect(day("en", new Date(2026, 11, 3, 14, 2).getTime() / 1000, now)).toBe("Yesterday, 14:02");
    expect(day("en", new Date(2026, 9, 28, 8, 0).getTime() / 1000, now)).toBe("28 Oct 2026");
  });

  it("says why a Desktop copy was refused", () => {
    expect(desktopFailure("en", "unsafe_bundle", "app")).toBe("app contains links to files outside it: for safety it is not copied.");
    expect(desktopFailure("en", undefined, "app")).toBe("app could not be copied to the Desktop.");
  });
  it("opens a live preview only on a private 127.0.0.1 port that is not the host's (EarendelWindow.openLivePreview)", () => {
    expect(liveAddress("http://127.0.0.1:52011/", "47321")).toBe("http://127.0.0.1:52011/");
    expect(liveAddress("http://127.0.0.1:47321/", "47321")).toBeNull();
    expect(liveAddress("http://127.0.0.1/", "47321")).toBeNull();
    expect(liveAddress("https://127.0.0.1:52011/", "47321")).toBeNull();
    expect(liveAddress("http://localhost:52011/", "47321")).toBeNull();
    expect(liveAddress("http://example.com:52011/", "47321")).toBeNull();
    expect(liveAddress("not a url", "47321")).toBeNull();
  });
});
