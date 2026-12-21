import { msg } from "@/i18n/i18n";

// Editorial notes based on each publisher's https://huggingface.co/<repo> model card (2026-12-14).
// Exact IDs only. Never used for ranking, eligibility, routing or a performance claim.
export const modelNotes = new Map([
  ["turintech/Nemotron-3.5-Bolt-E4B-Artemis-GGUF", {
    name: "Nemotron 3.5 Bolt E4B",
    detail: msg("NVIDIA adapted Gemma 4 E4B. Try comparing tool selection with the original Gemma."),
  }],
  ["turintech/gemma-4-E2B-it-Artemis-GGUF", {
    name: "Gemma 4 E2B",
    detail: msg("A smaller Gemma for chat and tools. Compare memory use and errors on short requests."),
  }],
  ["prism-ml/Ternary-Bonsai-2-2B-gguf", {
    name: "Ternary Bonsai 2 · 2B",
    detail: msg("Uses three values for transformer weights. Try reading screenshots with a small memory budget."),
  }],
  ["turintech/gemma-4-E4B-it-Artemis-GGUF", {
    name: "Gemma 4 E4B",
    detail: msg("TurinTech compressed Google’s chat model with Artemis. Compare file size and accuracy on the same images."),
  }],
  ["unsloth/Qwen3.5-4B-GGUF", {
    name: "Qwen3.5 4B",
    detail: msg("Combines text and vision. Try extracting the rows of a table from a photo."),
  }],
  ["unsloth/Inkling-2-Mini-GGUF", {
    name: "Inkling 2 Mini",
    detail: msg("A multilingual model for images, text and code. Try turning a screenshot into a working page."),
  }],
  ["unsloth/gemma-4-26B-A4B-it-GGUF", {
    name: "Gemma 4 26B-A4B",
    detail: msg("Activates part of its weights at a time. Compare speed and memory when editing code."),
  }],
  ["huihui-ai/Huihui-Qwen3.8-27B-abliterated-GGUF", {
    name: "Huihui Qwen3.8 27B · Abliterated",
    detail: msg("A community variant that changes refusals. Compare how it follows instructions before giving it tools."),
  }],
  ["ornith-ai/Ornith-1.5-9B-GGUF", {
    name: "Ornith 1.5 9B",
    detail: msg("Designed for reasoning. Try a problem with several constraints and check which ones it respects."),
  }],
  ["AtomicChat/Inkling-2-Mini-Uncensored-GGUF", {
    name: "Inkling 2 Mini · Uncensored",
    detail: msg("A modified Inkling with different response boundaries. Compare it with the original on the same document."),
  }],
  ["unsloth/Qwen4-35B-A3B-GGUF", {
    name: "Qwen4 35B-A3B",
    detail: msg("Designed for code and multi-step tasks. Try fixing a failing test in a project with several files."),
  }],
  ["ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF", {
    name: "Qwen3.8 Flash Next · GSQ/RCO",
    detail: msg("Uses different compression levels within the model. Compare disk space and output with standard variants."),
  }],
  ["unsloth/Qwen3.8-Flash-Next-GGUF", {
    name: "Qwen3.8 Flash Next",
    detail: msg("Uses sparse attention. Compare how well it finds references in a long document."),
  }],
  ["OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF", {
    name: "Qwen4 35B-A3B · Uncensored",
    detail: msg("A modified Qwen4 with different refusal behavior. Test how closely it follows a project’s rules."),
  }],
  ["ornith-ai/Ornith-1.5-35B-A3B-GGUF", {
    name: "Ornith 1.5 35B-A3B",
    detail: msg("A reasoning model that splits work across experts. Try comparing plans for a complex project."),
  }],
]);
