import { useT } from "@/i18n/i18n";
import { ConfirmDialog } from "@/kit";
import { api } from "@/state/store";

/** «Stop this work of Arc?» (Arc's commands, Background activity), then the chat's Stop; the job's own state then says «Stopping». */
export function StopArcConfirm({ conversation, onClose }: { conversation: string; onClose: () => void }) {
  const t = useT();
  return (
    <ConfirmDialog
      title={t("Stop this work of Arc?")}
      text={t("Arc stops here: what it already wrote stays, and you can go on with a new message. Stopping a helper does not stop the rest.")}
      action={t("Stop")}
      danger
      onConfirm={() => void api().stop(conversation).catch(() => undefined)}
      onClose={onClose}
    />
  );
}
