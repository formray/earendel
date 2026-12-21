import type { Message } from "@/contract";

// The native runner repeats its successful tool output verbatim as the answer.
// Match only the two host formats. Never parse markup supplied by a message.
const labels = [
  {
    title: "Command run",
    location: "in the chat's folder (exit 0, ",
    noFiles: " It created no files.",
    disabled: "Command exited with code 0. Attachments are disabled.",
  },
  {
    title: "Comando eseguito",
    location: "nella cartella della chat (uscita 0, ",
    noFiles: " Non ha creato file.",
    disabled: "Comando terminato con uscita 0. Allegati disattivati.",
  },
];

// A complete, unlabelled fence around stdout. Only unwrap it if no inner
// line could have closed the fence. Render the payload as text, never Markdown.
function fenced(body: string): string | null {
  const end = body.indexOf("\n");
  if (end < 3) return null;
  const fence = body.slice(0, end);
  if (fence !== "`".repeat(end) || !body.endsWith("\n" + fence)) return null;
  const printed = body.slice(end + 1, -end - 1);
  return printed.trim() && !printed.includes(fence) ? printed : null;
}

export function commandReply(m: Message) {
  if (m.role !== "assistant" || m.status !== "complete" || m.error) return null;
  const calls = m.parts.filter((p) => p.type === "tool_call");
  const call = calls[0];
  if (calls.length !== 1 || call?.name !== "run_command" || call.status !== "ok" || !call.output) return null;
  const answers = m.parts.filter((p) => p.type === "text");
  const answer = answers[0];
  if (answers.length !== 1 || answer?.text !== call.output || m.parts.indexOf(answer) < m.parts.indexOf(call)) return null;
  if (m.parts.some((p) => p.type === "job" || p.type === "sources")) return null;
  const args = call.arguments;
  if (!args || typeof args !== "object" || !("command" in args) || typeof args.command !== "string" || !args.command.trim()) return null;

  const files = m.parts.some((p) => p.type === "file");
  const output = call.output;
  const chars = Array.from(args.command.trim());
  const shown = chars.length > 300 ? chars.slice(0, 297).join("") + "..." : chars.join("");
  for (const { title, location, noFiles, disabled } of labels) {
    const note = "\n\n" + disabled;
    if (!files && output.endsWith(note)) {
      const printed = fenced(output.slice(0, -note.length));
      return printed ? { text: printed, literal: true, evidence: printed + note } : null;
    }

    // chat_commands::describe includes the command (up to 300 code points),
    // exit code, elapsed seconds to one decimal place and the file outcome.
    const marker = "\n\n<details>\n<summary>" + title + "</summary>\n\n";
    const start = output.lastIndexOf(marker);
    const close = "\n</details>";
    if (start < 1 || !output.endsWith(close)) continue;
    const facts = output.slice(start + marker.length, -close.length);
    const prefix = "`" + shown + "` " + location;
    const suffix = " s)." + (files ? "" : noFiles);
    if (!facts.startsWith(prefix) || !facts.endsWith(suffix)) continue;
    const elapsed = facts.slice(prefix.length, -suffix.length);
    if (!/^\d+\.\d$/.test(elapsed)) continue;
    const body = output.slice(0, start);
    if (!body.trim()) return null;
    const printed = fenced(body);
    const text = printed ?? body;
    return { text, literal: printed !== null, evidence: text + "\n\n" + facts };
  }
  return null;
}
