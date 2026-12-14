import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { diffLines } from "./diff";
import type { ChangeRow } from "./rows";

/** At most this many lines of a file's diff are drawn; the rest is counted. */
export const SHOWN_LINES = 400;

/** A file's diff in place: old and new line numbers, added green, removed red, hunk headers grey. */
export function DiffView({ row }: { row: ChangeRow }) {
  const t = useT();
  if (!row.diff) {
    return <p className="py-1 pr-3 pl-8 text-caption text-muted">{row.op === "deleted" ? t("File deleted.") : t("No text difference to show (not a text file, or too large).")}</p>;
  }
  const lines = diffLines(row.diff);
  const hidden = lines.length - SHOWN_LINES;
  return (
    <div className="pb-1">
      <div className="overflow-x-auto border-y border-line font-mono text-caption leading-[1.55]">
        <table className="w-full border-collapse">
          <tbody>
            {lines.slice(0, SHOWN_LINES).map((l, i) => (
              <tr
                key={i}
                className={cx(
                  l.kind === "added" && "bg-[color-mix(in_srgb,var(--ok)_14%,transparent)]",
                  l.kind === "removed" && "bg-[color-mix(in_srgb,var(--bad)_14%,transparent)]",
                  l.kind === "hunk" && "bg-panel text-faint",
                )}
              >
                <td className="w-9 pr-1.5 text-right align-top text-faint select-none">{l.old ?? ""}</td>
                <td className="w-9 pr-1.5 text-right align-top text-faint select-none">{l.new ?? ""}</td>
                <td className="w-3 align-top text-faint select-none">{l.kind === "added" ? "+" : l.kind === "removed" ? "−" : ""}</td>
                <td className="pr-3 whitespace-pre">{l.text}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {hidden > 0 && <p className="py-1 pl-8 text-caption text-muted">{hidden === 1 ? t("One more line not shown.") : t("{n} more lines not shown.", { n: hidden })}</p>}
      {row.truncated && <p className="py-1 pl-8 text-caption text-muted">{t("The difference is cut: the file changed a lot.")}</p>}
    </div>
  );
}
