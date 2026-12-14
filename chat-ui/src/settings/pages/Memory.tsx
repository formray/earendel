import { useCallback, useEffect, useState } from "react";
import { useT } from "@/i18n/i18n";
import { Group, NeedsApp, Page, Row, type Say } from "../controls";
import { COULD_NOT_ASK, shellCall } from "../shell";
import type { PageProps } from "./types";
import { MemoryPanel } from "@/pages/memory/MemoryPage";
import { Button } from "@/kit";

export function Memory({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 ? (
        <MemoryPanel />
      ) : (
        <Backup />
      )}
    </Page>
  );
}

/** Backup and Restore through the shell, which asks in its own sheets as the Swift app did (session 7). The row
 *  says the latest copy when it opens and after a copy (SettingsWindow.swift `showLatestBackup`), what the shell
 *  is doing while it works, then its outcome. */
function Backup() {
  const t = useT();
  const backup = shellCall("backup");
  const restore = shellCall("restoreBackup");
  const [latest, setLatest] = useState<Say>(null);
  const [said, setSaid] = useState<{ backup?: Say; restore?: Say }>({});
  const [busy, setBusy] = useState<"backup" | "restore" | null>(null);
  const readLatest = useCallback(() => {
    shellCall("latestBackup")?.()
      .then((name) => setLatest({ text: name ? t("Latest copy: {name}", { name }) : t("No copy yet.") }))
      .catch(() => {});
  }, [t]);
  useEffect(readLatest, [readLatest]);

  const copy = async (run: NonNullable<typeof backup>) => {
    setBusy("backup");
    setSaid({ backup: { text: t("Copying…") } });
    const r = await run().catch(() => ({ ok: false, title: t(COULD_NOT_ASK), detail: "", path: null }));
    setBusy(null);
    setSaid({ backup: r && { text: [r.title, r.detail].filter(Boolean).join(" "), problem: !r.ok } });
    readLatest();
  };
  const bringBack = async (run: NonNullable<typeof restore>) => {
    setBusy("restore");
    setSaid({ restore: { text: t("Restoring…") } });
    const r = await run().catch(() => "refused" as const);
    setBusy(null);
    const text = { cancelled: null, failed: t("The copy was not restored."), restored: t("Restored. Earendel restarts to load it."), refused: t(COULD_NOT_ASK) }[r];
    setSaid({ restore: text ? { text, problem: r !== "restored" } : null });
  };

  return (
    <Group footnote={t("The archive is encrypted with backup.key, kept next to it: keep the two together, or the copy cannot be opened.")}>
      <Row item="backup" say={said.backup ?? latest}>
        {backup ? (
          <Button disabled={busy !== null} onClick={() => void copy(backup)}>
            {t("Make a backup now…")}
          </Button>
        ) : (
          <NeedsApp />
        )}
      </Row>
      <Row item="restore" say={said.restore}>
        {restore ? (
          <Button disabled={busy !== null} onClick={() => void bringBack(restore)}>
            {t("Restore…")}
          </Button>
        ) : (
          <NeedsApp />
        )}
      </Row>
    </Group>
  );
}
