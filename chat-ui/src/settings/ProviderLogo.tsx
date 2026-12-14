import anthropic from "./provider-icons/anthropic.svg";
import custom from "./provider-icons/custom.svg";
import openai from "./provider-icons/openai.svg";
import xai from "./provider-icons/xai.svg";

// The providers' official logos, the same files as today's app (packaging/provider-icons, sources and
// terms in its SOURCES.md): copied here so the page bundles them. ChatGPT uses OpenAI's mark.
const LOGOS: Record<string, string> = { anthropic, openai, chatgpt: openai, xai, custom };

export function ProviderLogo({ id, size = 28 }: { id: string; size?: number }) {
  return <img src={LOGOS[id] ?? custom} width={size} height={size} alt="" className="shrink-0 rounded-[7px]" />;
}
