import { describe, expect, it } from "vitest";
import { parseFallback, parseNamed } from "./fallback";

describe("the fallback model", () => {
  it("reads the choice from the cloud configuration, only when it is a slot", () => {
    expect(parseFallback({ config: { fallback_model: "qwen3.8:27b" } })).toBe("qwen3.8:27b");
    expect(parseFallback({ fallback_model: "qwen3.5:9b" })).toBe("qwen3.5:9b");
    expect(parseFallback({ config: { fallback_model: "cloud/openai/gpt-5.2" } })).toBeUndefined();
    expect(parseFallback({})).toBeUndefined();
  });

  it("reads the models the engine named, with their titles", () => {
    expect(parseNamed({ models: { "qwen3.5:9b": { title: "Gemma 4 E4B" }, "qwen3.6:35b-coding": {} } })).toEqual({ "qwen3.5:9b": "Gemma 4 E4B", "qwen3.6:35b-coding": "" });
    expect(parseNamed({})).toEqual({});
  });
});
