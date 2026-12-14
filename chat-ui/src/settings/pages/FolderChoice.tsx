import { useT } from "@/i18n/i18n";
import { Button } from "@/kit";
import { NeedsApp, Row } from "../controls";
import { shellCall } from "../shell";

/** A folder row: the path, Choose… with the Mac's own panel, and Clear (today's folder rows). */
export function FolderChoice({ item, path, onChange }: { item: string; path: string; onChange: (path: string) => void }) {
  const t = useT();
  const pick = shellCall("pickFiles");
  return (
    <Row item={item} below={<code className="block truncate rounded bg-panel px-2 py-1 text-[12px] text-muted">{path || t("Not chosen: Earendel’s own folder")}</code>}>
      {pick ? (
        <Button
          onClick={async () => {
            const [p] = await pick({ directory: true, title: t("Choose a folder"), start: path || undefined });
            if (p) onChange(p);
          }}
        >
          {t("Choose…")}
        </Button>
      ) : (
        <NeedsApp />
      )}
      {path && (
        <Button variant="quiet" onClick={() => onChange("")}>
          {t("Clear")}
        </Button>
      )}
    </Row>
  );
}
