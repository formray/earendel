import { shellCall } from "@/settings/shell";

/** A file name from the chat's title: no path separators or characters Finder refuses, 80 characters at most. */
export function exportName(title: string, format: "md" | "json"): string {
  // eslint-disable-next-line no-control-regex -- control characters are exactly what a file name must not carry
  const base = title.replace(/[/\\:*?"<>|\u0000-\u001f]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 80).trim() || "Chat";
  return `${base}.${format}`;
}

/**
 * The chat's export saved where the person chooses (the Mac's save panel), or downloaded in a browser. Never by
 * sending the page to the export's address: in the app that replaced the whole window with the file's text, and
 * Reload only showed it again (walk 2026-12-08, row 2.3).
 */
export async function saveExport(text: string, title: string, format: "md" | "json", dialogTitle: string): Promise<string | null> {
  const name = exportName(title, format);
  const save = shellCall("saveFile");
  if (save) {
    // In Downloads, as 0.5's chat downloads (EarendelWindow.swift decideDestinationUsing); without it the Mac proposed
    // the last folder its panels showed, «attachments» in the walk (B10).
    return save({ title: dialogTitle, defaultName: name, filters: [{ name: format === "md" ? "Markdown" : "JSON", extensions: [format] }], text, start: "downloads" });
  }
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type: format === "md" ? "text/markdown" : "application/json" }));
  a.download = name;
  a.click();
  URL.revokeObjectURL(a.href);
  return name;
}
