import { msg } from "@/i18n/i18n";
import type { EarendelShell, ShellInfo } from "@shell";
import { shell } from "@/frame/shell";

// The Tauri shell's bridge as Settings uses it: session 7's `shell/bridge.d.ts`, plus the members Settings
// needs that the bridge does not have yet (proposed to session 7, progress file gap V.2), or that session 7
// built on a branch not yet in this one's base (`recordingShortcut`, C.2; the diagnostics export, backup and
// restore with their new results, `latestBackup` and `info`'s home and voice: `c2616fbf2`, `cbc4a2f67`,
// `6a0c6d358`). In a plain browser there is no shell: every caller says so and goes on.

interface Proposed {
  /** Built by session 7 (`8cb828e26`), not yet in this branch's base: the menus have no keys while on. */
  recordingShortcut(on: boolean): Promise<void>;
  /** Opens a check run's readable report (`LEGGIMI.txt` in Application Support/Earendel/Verification/<run>). */
  openVerificationReport(runId: string): Promise<boolean>;
  /** Asks where to save, then runs `earendel-host verification export`; null when the person cancelled. */
  exportVerification(runId: string): Promise<{ ok: boolean; path?: string } | null>;
  /** Null when the person cancelled the save panel. */
  exportDiagnostics(): Promise<{ ok: boolean; path?: string } | null>;
  /** The newest copy's file name in Application Support/Earendel/backups, null when there is none. */
  latestBackup(): Promise<string | null>;
  /** The shell asks first; null when the person said no. `title` and `detail` are in the app's language. */
  backup(): Promise<{ ok: boolean; title: string; detail: string; path: string | null } | null>;
  /** Native from start to end (panel, question, key, outcome, relaunch on "restored"). */
  restoreBackup(): Promise<"cancelled" | "failed" | "restored">;
  /** `home` for `~/…` paths; `voice` when Read Aloud's voice is in the app (gap C.3). */
  info(): Promise<ShellInfo & { home: string; voice: boolean }>;
}

type Changed = "browser" | "exportDiagnostics" | "backup" | "restoreBackup" | "info";
export type SettingsShell = Omit<EarendelShell, Changed> & Proposed;

/** One member of the shell, or undefined in a browser or a shell that does not have it yet. */
export function shellCall<K extends keyof SettingsShell>(name: K): SettingsShell[K] | undefined {
  const s = shell() as Partial<SettingsShell> | undefined;
  const f = s?.[name];
  return typeof f === "function" ? (f.bind(s) as SettingsShell[K]) : undefined;
}

/** The app's own sheet could not be shown (another is open, no host key, a malformed id): the bridge rejected. */
export const COULD_NOT_ASK = msg("Earendel’s app could not ask for your confirmation now. Try again in a moment.");

/** Opens a link in the person's browser: the shell's, or a new tab. */
export function openLink(url: string) {
  const external = shellCall("openExternal");
  if (external) void external(url);
  else window.open(url, "_blank", "noopener");
}
