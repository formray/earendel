/** The command a card shows. The host sends a direct program call as its JSON argv (exact, never a
 *  shell line); shown here as a shell line whose quoting keeps every word exactly as it is. Any
 *  other text is already the line that runs. */
export function commandLine(command: string): string {
  if (!command.startsWith("[")) return command;
  let argv: unknown;
  try {
    argv = JSON.parse(command);
  } catch {
    return command;
  }
  if (!Array.isArray(argv) || !argv.length || !argv.every((w) => typeof w === "string")) return command;
  return (argv as string[]).map(quote).join(" ");
}

function quote(word: string): string {
  if (word && /^[A-Za-z0-9_@%+=:,./-]+$/.test(word)) return word;
  return `'${word.replace(/'/g, `'\\''`)}'`;
}
