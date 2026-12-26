import { msg } from "@/i18n/i18n";
import { lightChat30, type LightChatTrial } from "./lightChat30";
import { macosGB } from "./units";

// Use cases describe the original model. File-specific evidence is joined only by SHA-256.
type Advice = {
  use: string;
  example: string;
  publisher: string;
  url: string;
  reading?: { title: string; url: string };
};

export const advice: Record<string, Advice | undefined> = {
  "Gemma 4 E4B": {
    use: msg("Reading screenshots and rewriting text"),
    example: msg("Ask about a chart or turn notes into an email. Images require a vision file."),
    publisher: "Google", url: "https://ai.google.dev/gemma/docs/core/model_card_4",
    reading: { title: "Simon Willison", url: "https://simonwillison.net/2026/apr/2/gemma-4/" },
  },
  "Nemotron 3 Nano 4B": {
    use: msg("Quick replies and structured data"),
    example: msg("Try short conversations, extracting fields into JSON or calling a tool."),
    publisher: "NVIDIA", url: "https://huggingface.co/blog/nvidia/nemotron-3-nano-4b",
    reading: { title: "WumboLabs", url: "https://wumbolabs.dev/evaluations/nemotron-3-nano-4b/" },
  },
  "Nemotron 3.5 Bolt E4B": {
    use: msg("Interactive characters and assistants"),
    example: msg("Write game dialogue or design an assistant that uses tools across turns. NVIDIA also suggests robot interfaces."),
    publisher: "NVIDIA", url: "https://research.nvidia.com/labs/nemotron/Nemotron-3.5-Bolt-E4B-4GB/",
    reading: { title: "MarkTechPost", url: "https://www.marktechpost.com/2026/10/23/nvidia-nemotron-3-5-bolt-e4b-4gb/" },
  },
  "LFM2.5 2.6B": {
    use: msg("Local tasks with little RAM"),
    example: msg("Plan a few steps or use tools on a small device. Allow more time for replies in Arc."),
    publisher: "Liquid AI", url: "https://www.liquid.ai/blog/lfm2-5-2-6b",
    reading: { title: "VentureBeat", url: "https://venturebeat.com/technology/no-cloud-no-gpus-no-problem-liquid-ais-new-model-lfm2-5-2-6b-brings-powerful-ai-agents-to-devices-as-small-as-a-raspberry-pi" },
  },
  "Granite 4.2 8B": {
    use: msg("Long documents and multi-step questions"),
    example: msg("Compare sections of a document or follow a longer conversation."),
    publisher: "IBM", url: "https://huggingface.co/ibm-granite/granite-4.2-8b",
  },
  "Granite 4.2 3B": {
    use: msg("Multilingual chat and code"),
    example: msg("Discuss a snippet of code or answer in another language."),
    publisher: "IBM", url: "https://huggingface.co/ibm-granite/granite-4.2-3b",
  },
  "Ministral 3 8B": {
    use: msg("Rewriting and image questions"),
    example: msg("Shorten a message or describe a photo with the vision component installed."),
    publisher: "Mistral AI", url: "https://mistral.ai/news/mistral-3",
  },
  "Ministral 3 3B": {
    use: msg("Short replies on small devices"),
    example: msg("Try short local conversations. Some retries failed with this model in Arc."),
    publisher: "Mistral AI", url: "https://mistral.ai/news/mistral-3",
  },
  "K2 Horizon 3.7B": {
    use: msg("Code and terminal tasks"),
    example: msg("Explore a script or reason through a command. IFM uses a much larger output budget than our short tests."),
    publisher: "IFM", url: "https://huggingface.co/IFM/K2-Horizon-3.7B",
  },
  "LFM3 VL 2B": {
    use: msg("Short chats and text extraction"),
    example: msg("For charts and photos, add a matching image projector from Hugging Face."),
    publisher: "Liquid AI", url: "https://huggingface.co/LiquidAI/LFM3-VL-2B",
  },
  "LFM3 1.7B": {
    use: msg("Simple tools and structured replies"),
    example: msg("Try a single tool call. Liquid advises against autonomous coding with this model."),
    publisher: "Liquid AI", url: "https://huggingface.co/LiquidAI/LFM3-1.7B",
  },
  "Nanbeige 4.3 3B": {
    use: msg("Office tasks and information retrieval"),
    example: msg("Organize office notes or look up a detail using a tool."),
    publisher: "Nanbeige", url: "https://huggingface.co/Nanbeige/Nanbeige4.3-3B",
  },
  "Qwen3.5 4B": {
    use: msg("Multilingual requests"),
    example: msg("Try a short question and ask for the reply in another language."),
    publisher: "Qwen", url: "https://huggingface.co/Qwen/Qwen3.5-4B",
  },
  "Qwen3.5 9B": {
    use: msg("Multilingual texts"),
    example: msg("Compare two versions of a text written in different languages."),
    publisher: "Qwen", url: "https://huggingface.co/Qwen/Qwen3.5-9B",
  },
  "Qwen3 8B": {
    use: msg("Translation and creative writing"),
    example: msg("Translate a passage or draft a short dialogue."),
    publisher: "Qwen", url: "https://huggingface.co/Qwen/Qwen3-8B",
  },
};

/** Arc's Gemma Q4 test file has no image projector. */
export function profileFor(name: string, quant?: string) {
  const profile = advice[name];
  if (name === "Gemma 4 E4B" && quant === "Q4_K_M" && profile) {
    return { ...profile, use: msg("Rewriting emails and notes"),
      example: msg("Turn rough notes into a clear email. This Q4 file is text only in Arc.") };
  }
  return profile;
}

// One unassisted, correctly named, readable delivery in the requested CSV structure.
// The values of its cells are assessed separately as part of the 30 correctness checks.
const deliveries: Record<string, number | undefined> = {
  "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2": 5, // Nemotron 3 Nano 4B Q4_K_M
  "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87": 5, // Gemma 4 E4B Q4_K_M
  "813360d24b7a366bd376f6ad479d4064d33c00568a9ca69eee514832f31f6514": 4, // Nemotron 3.5 Bolt E4B Q4_K_M
  "02a8b7e17487d326e46d68ce0ba24211e1b80a14c4cd0597fa73c1cd697f52ed": 4, // LFM2.5 2.6B Q4_K_M
  "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5": 4, // Granite 4.2 3B Q4_K_M
  "56dac2e192ff0d9ab8507f4f1aeb4aed0463449bbbefaac79497f041c95f21eb": 4, // LFM3 VL 2B Q4_K_M
  "07773aed93890d4f5d08b421430000d5c8d73cefc74fbdc32e67d820f23207b2": 5, // K2 Horizon 3.7B Q4_K_M
  "16a9369d0805f80b7377d25d87f937a90c05dc04ad79173a52001e42c9aab311": 4, // Granite 4.2 8B Q4_K_M
  "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761": 3, // Ministral 3 8B Q4_K_M
  "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8": 0, // Ministral 3 3B Q4_K_M
  "3793e1e6e2266919d6e015287221b41100175a98eddaba92e111aed3b05c93c4": 1, // LFM3 1.7B Q4_K_M
  "13e6af49c47760a4f05cb438ca6d0828ff351f937e9f3fd78ae87a54b23c67d8": 1, // Nanbeige 4.3 3B Q4_K_M
  "1e22128dfa128bdfb684da167e74e072d0a056baa7d06d9f280291e2839b0fc9": 5, // LFM2.5 2.6B Q8_0
  "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e": 5, // Nemotron 3.5 Bolt E4B Q8_0
  "e138e54189a751d90ea8c0b236360490613ecd465d28d68fa6094d3db7fa6727": 5, // LFM3 VL 2B Q8_0
  "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6": 5, // Gemma 4 E4B Q8_0
  "70c6e5b77435062a46bfa3f0b9fa21744a10161ed23eabe9fdc47b3fb6711ad3": 3, // Ministral 3 3B Q8_0
  "fbe986738041418e26de9e123ba740cb654931f85bf572a71bd01f9e6b85e53d": 3, // Granite 4.2 3B Q8_0
  "8203991019c36dd618145aa76246097252e45283a4f75c0991a0ce902a0ad7d3": 5, // K2 Horizon 3.7B Q8_0
  "8f6b24182258205e9e01e21f1f24a1f208c1e8115578825d202ce39976af20b6": 3, // LFM3 1.7B Q8_0
  "ce7e36fe9782fbe45d960d3dcca0fce46026b7cffdc7c209ddb8b10b75aad097": 4, // Nanbeige 4.3 3B Q8_0
};

const credit = (x: number, ideal: number, limit: number) => Math.min(1, Math.max(0, (limit - x) / (limit - ideal)));

export function evidenceFor(sha?: string) {
  const trial = sha && lightChat30.find(t => t.sha256 === sha);
  if (!trial) return;
  const csv = deliveries[trial.sha256];
  if (csv === undefined) return;
  const points = 40 * trial.matches / 30 + 10 * csv / 5
    + 25 * credit(macosGB(trial.rssGB), 4, 10)
    + 25 * credit(trial.allMedianMs / 1000, 2, 8);
  return { trial, csv, points, recommended: trial.matches >= 18 };
}

// A retrospective Light text index. Never compare two precisions, affect the
// engine's own load order or promote a consistently wrong but quick model.
export function rankLight(quant: LightChatTrial["quant"]) {
  return lightChat30.filter(t => t.quant === quant).map(t => evidenceFor(t.sha256))
    .filter(r => r !== undefined)
    .sort((a, b) => Number(b.recommended) - Number(a.recommended) || b.points - a.points
      || b.trial.matches - a.trial.matches || a.trial.name.localeCompare(b.trial.name));
}
