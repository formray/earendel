/** What else points to a connector besides its own name (OnboardingApps.swift `ConnectorSuggestions`). */
const ALIASES: Record<string, string[]> = {
  github: ["git", "gh", "github desktop", "sourcetree", "tower", "fork"],
  atlassian: ["jira", "confluence", "sourcetree"],
  sentry: ["sentry-cli"],
};

const words = (id: string, title: string) => [id.toLowerCase(), ...title.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => w.length >= 4), ...(ALIASES[id] ?? [])];

/** The connectors (in their order) that an app or tool found on the Mac points to. */
export function suggested(connectors: { id: string; title: string }[], inventory: { apps: string[]; tools: string[] }): string[] {
  const found = [...inventory.apps, ...inventory.tools].map((s) => s.toLowerCase());
  return connectors
    .filter((c) => {
      const names = words(c.id, c.title);
      return found.some((item) => names.some((n) => item === n || item.startsWith(n + " ") || item.endsWith(" " + n) || item.includes(` ${n} `)));
    })
    .map((c) => c.id);
}
