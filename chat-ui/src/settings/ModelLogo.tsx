import { Box } from "lucide-react";
import deepseek from "./model-icons/deepseek.svg";
import google from "./model-icons/google.svg";
import granite from "./model-icons/ibm.svg";
import ifm from "./model-icons/initials-k2.svg";
import ling from "./model-icons/ling.svg";
import liquid from "./model-icons/liquid.svg";
import meta from "./model-icons/meta.svg";
import mistral from "./model-icons/mistral.svg";
import nanbeige from "./model-icons/initials-nanbeige.svg";
import nvidia from "./model-icons/nvidia.svg";
import openai from "./model-icons/openai.svg";
import ornith from "./model-icons/initials-ornith.svg";
import prism from "./model-icons/initials-bonsai.svg";
import qwen from "./model-icons/qwen.svg";
import recursive from "./model-icons/initials-flint.svg";
import thinking from "./model-icons/initials-inkling.svg";
import mimo from "./model-icons/xiaomimimo.svg";
import zai from "./model-icons/zai.svg";

// Artwork is local. Match model families, never distributors. Distilled models
// may also name a base model (e.g. MiMo-V2.6-Distill-Qwen), so check those first.
const marks: [RegExp, string, string?][] = [
  [/^DeepSeek\b/i, deepseek],
  [/^(?:Xiaomi )?MiMo\b/i, mimo, "dark:invert"],
  [/^(?:NVIDIA )?Nemotron\b/i, nvidia],
  [/^(?:Ternary )?Bonsai\b/i, prism],
  [/^Ornith\b/i, ornith],
  [/^Gemma(?=\d|\b)/i, google],
  [/^Inkling\b/i, thinking],
  [/^Granite\b/i, granite, "dark:invert"],
  [/^K2 Horizon\b/i, ifm],
  [/^Ling\b/i, ling],
  [/^LFM\d/i, liquid, "dark:invert"],
  [/^(?:Muse Glimmer|(?:Meta )?Llama)\b/i, meta],
  [/^(?:Ministral|Magistral|Mistral|Mixtral)\b/i, mistral],
  [/^Nanbeige(?=\d|\b)/i, nanbeige],
  [/^gpt oss\b/i, openai, "dark:invert"],
  [/^Flint\b/i, recursive],
  [/^GLM\b/i, zai, "dark:invert"],
  [/\bQwen(?=\d|\b)/i, qwen],
];

export function ModelLogo({ model, repo, size = 22 }: { model: { name: string }; repo?: string; size?: number }) {
  const id = repo ?? model.name;
  // Strip only a repository owner. A display label may include “GSQ/RCO”.
  const name = id.replace(/^[\w.-]+\//, "").replace(/[-_]+/g, " ").trim();
  const match = marks.find(([pattern]) => pattern.test(name));
  if (!match) return <Box aria-hidden className="shrink-0 text-muted" size={size} />;
  return <img alt="" aria-hidden draggable={false} src={match[1]} width={size} height={size}
    className={"shrink-0 rounded-[3px] object-contain " + (match[2] ?? "")} />;
}
