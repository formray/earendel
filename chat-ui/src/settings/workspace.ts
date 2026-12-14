import { msg } from "@/i18n/i18n";
// Settings › Workspace: the terminal's variables (WorkspaceSettings.parse in ArcSettings.swift).

/** Set by the shell and the app: never from here. */
export const RESERVED = new Set(["PATH", "HOME", "SHELL", "PWD", "OLDPWD", "TERM", "TERM_PROGRAM", "USER", "LOGNAME", "TMPDIR"]);

/** Variables that make the shell or a program load and run code: never from a preference. */
export function runsCode(name: string): boolean {
  const n = name.toUpperCase();
  return (
    ["DYLD_", "LD_", "PYTHON", "PERL", "RUBY", "NODE_", "GIT_", "BASH_", "ZDOTDIR", "PROMPT_COMMAND", "PS4"].some((p) => n.startsWith(p)) ||
    ["ENV", "PAGER", "MANPAGER", "EDITOR", "VISUAL", "SHELLOPTS", "IFS", "FPATH", "LESSOPEN", "LESSCLOSE"].includes(n) ||
    n.endsWith("_PAGER") ||
    n.endsWith("_EDITOR")
  );
}

export type EnvProblem = { text: string; vars: Record<string, string> };

/** "NAME=value" lines; a bad, reserved, code-running or secret-looking name is refused with the reason. */
export function parseEnv(text: string): { env: Record<string, string>; problems: EnvProblem[] } {
  const env: Record<string, string> = {};
  const problems: EnvProblem[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const eq = line.indexOf("=");
    if (eq < 0) {
      problems.push({ text: msg("“{line}”: = is missing."), vars: { line } });
      continue;
    }
    const name = line.slice(0, eq).trim();
    const value = line.slice(eq + 1);
    if (!/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(name)) problems.push({ text: msg("“{name}” is not a variable name."), vars: { name } });
    else if (RESERVED.has(name) || name.startsWith("EARENDEL_")) problems.push({ text: msg("{name} is set by Earendel."), vars: { name } });
    else if (runsCode(name)) problems.push({ text: msg("{name} makes the shell run programs: set it in your .zshrc if you need it."), vars: { name } });
    else if (/(KEY|TOKEN|SECRET|PASSWORD|PASSWD)/i.test(name)) problems.push({ text: msg("{name} looks like a secret: keys are not saved here."), vars: { name } });
    else env[name] = value.slice(0, 1000);
  }
  return { env, problems };
}
