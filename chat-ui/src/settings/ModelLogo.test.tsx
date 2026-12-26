import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ModelLogo } from "./ModelLogo";
import { modelNotes } from "./modelNotes";
import { advice } from "./lightProfiles";
import deepseek from "./model-icons/deepseek.svg";
import google from "./model-icons/google.svg";
import meta from "./model-icons/meta.svg";
import nvidia from "./model-icons/nvidia.svg";
import ornith from "./model-icons/initials-ornith.svg";
import prismml from "./model-icons/initials-bonsai.svg";
import qwen from "./model-icons/qwen.svg";
import xiaomimimo from "./model-icons/xiaomimimo.svg";

function logo(name: string, repo?: string) {
  const { container } = render(<ModelLogo model={{ name }} repo={repo} size={19} />);
  return container.querySelector("img")?.getAttribute("src");
}

describe("Local model logos", () => {
  afterEach(cleanup);

  it("uses the same bundled artwork for every curated Hugging Face entry and raw search result", () => {
    for (const [repo, { name }] of modelNotes) {
      const expected = logo(name);
      expect(expected, name).toBeTruthy();
      expect(logo(repo), repo).toBe(expected);
      expect(logo(name, repo), repo).toBe(expected);
    }
    for (const name of Object.keys(advice)) expect(logo(name), name).toBeTruthy();
  });

  it.each([
    ["turintech/Nemotron-3.5-Bolt-E4B-Artemis-GGUF", nvidia],
    ["turintech/gemma-4-E2B-it-Artemis-GGUF", google],
    ["prism-ml/Ternary-Bonsai-2-2B-gguf", prismml],
    ["unsloth/Ornith-1.5-122B-GGUF", ornith],
    ["huihui-ai/Huihui-Qwen3.8-27B-abliterated-GGUF", qwen],
    ["bartowski/OpenUncensored_Qwen4-35B-A3B-GGUF", qwen],
    ["unsloth/Muse-Glimmer-1.5-30B-GGUF", meta],
    ["nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF", nvidia],
    ["DeepSeek-R1-Distill-Qwen-7B", deepseek],
    ["bartowski/MiMo-V2.6-Distill-Qwen-9B-GGUF", xiaomimimo],
    ["Qwen3.6 35B-A3B MTP", qwen],
  ])("recognizes the family in %s", (repo, file) => {
    expect(logo(repo)).toBe(file);
  });

  it("uses six distinct local monograms for families without packaged publisher artwork", () => {
    const families = ["Bonsai 2", "Ornith 1.5", "Inkling 2 Mini", "K2 Horizon", "Nanbeige 4.3", "Flint"];
    const marks = families.map(name => logo(name));
    expect(new Set(marks).size).toBe(families.length);
    const initials = ["B", "O", "I", "K2", "N", "F"];
    marks.forEach((mark, index) => {
      expect(mark).toMatch(/^data:image\/svg\+xml;base64,/);
      const svg = atob(mark!.slice("data:image/svg+xml;base64,".length));
      expect(svg).toContain(`>${initials[index]}</text>`);
      expect(svg).not.toContain("<image");
    });
  });

  it("leaves unknown names neutral, even when the owner resembles a model family", () => {
    expect(logo("Qwen3/unknown")).toBeUndefined();
    expect(logo("unsloth/NotGemma4")).toBeUndefined();
    const { container } = render(<ModelLogo model={{ name: "Unknown" }} size={19} />);
    expect(container.querySelector("svg")?.getAttribute("width")).toBe("19");
  });
});
