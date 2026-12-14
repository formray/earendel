import { useT } from "@/i18n/i18n";
import { Button } from "@/kit";
import { NeedsApp, Row } from "./controls";
import type { External } from "./library";
import { shellCall } from "./shell";

// Models › On the Mac › External models folder (founder, 2026-12-09): a second models folder on an external
// disk, searched after this Mac's own. The engine saves it in model-engine.json; a model kept there reads
// «Disk not connected» while the disk is unplugged and comes back when it is plugged in again.

export function ExternalFolder({ external, onChange }: { external: External; onChange: (path: string | null) => void }) {
  const t = useT();
  const pick = shellCall("pickFiles");
  const path = external.path ?? "";
  // No second folder: say where the models are, also when the whole models folder is on an external disk.
  const folder = external.modelsFolder;
  const none = !folder
    ? t("Not chosen: models stay on this Mac’s disk")
    : folder.externalDisk
      ? t("Not chosen. Every model is already on an external disk, in {path}", { path: folder.path })
      : t("Not chosen: models stay in {path}", { path: folder.path });
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-raised">
      <Row
        item="externalModels"
        say={path && !external.connected ? { text: t("Disk not connected"), problem: true } : null}
        below={<code className="block whitespace-pre-wrap break-all rounded bg-panel px-2 py-1 text-[12px] text-muted" title={path || none}>{path || none}</code>}
      >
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
          <Button variant="quiet" onClick={() => onChange(null)}>
            {t("Remove")}
          </Button>
        )}
      </Row>
    </div>
  );
}
