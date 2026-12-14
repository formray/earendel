import { afterEach, describe, expect, it } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { setupLang, useSetupRoute } from "./bridge";

afterEach(() => {
  location.hash = "";
});

describe("the setup's route and language", () => {
  it("the shell shows the first-start screen at #/setup and leaves it for the chat", async () => {
    location.hash = "#/setup";
    const { result } = renderHook(() => useSetupRoute());
    expect(result.current).toBe(true);
    await act(async () => {
      location.hash = "#/";
      await new Promise((r) => window.addEventListener("hashchange", r, { once: true }));
    });
    expect(result.current).toBe(false);
  });

  it("takes the Mac's first Italian or English, else English", () => {
    expect(setupLang(["it-IT", "en-US"])).toBe("it");
    expect(setupLang(["fr", "EN-gb"])).toBe("en");
    expect(setupLang(["de-DE"])).toBe("en");
    expect(setupLang([])).toBe("en");
  });
});
