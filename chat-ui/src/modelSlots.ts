/** The three slots by their caller names (AGENTS.md: the names stay, the models behind them change). */
export const FALLBACK_SLOTS = [
  { id: "qwen3.5:9b", slot: "Arc Light" },
  { id: "qwen3.8:27b", slot: "Arc Medium" },
  { id: "qwen3.6:35b-coding", slot: "Arc Heavy" },
] as const;

/** Preserve unfamiliar and cloud names. A slot id alone cannot identify its current model. */
export function displayModel(value: string): string {
  return FALLBACK_SLOTS.find(({ id }) => id === value.trim())?.slot ?? value;
}
