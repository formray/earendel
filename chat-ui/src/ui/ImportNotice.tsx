import { useState } from "react";
import { X } from "lucide-react";
import type { ImportStatus } from "@/contract";
import { IconButton, Notice } from "@/kit";
import { Meter } from "@/settings/controls";
import { plural, useLang, useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";

/** The run the person closed, by its start: a later run (a failed one tried again) shows again. */
const CLOSED = "earendel.importClosed";

function closedRun(): number | null {
  try {
    const raw = localStorage.getItem(CLOSED);
    return raw == null ? null : Number(raw);
  } catch {
    return null;
  }
}

/**
 * The first-start import of a 0.5 install's chats (protocol 1.51.0): how far it is while it runs, how many of
 * the source's chats ended here, and each chat it could not bring over with the reason, or why the source could
 * not be read. A finished notice can be closed; nothing is shown when no import ran or the source was empty.
 */
export function ImportNotice() {
  const status = useStore((s) => s.app.import);
  const [closed, setClosed] = useState(closedRun);
  if (!status) return null;
  if (status.state === "done" && status.chats_in_source === 0) return null;
  if (status.state !== "running" && closed === status.started_at) return null;
  const close = () => {
    try {
      localStorage.setItem(CLOSED, String(status.started_at));
    } catch {
      /* the notice closes for this window only */
    }
    setClosed(status.started_at);
  };
  return (
    <div className="px-2 pt-1">
      <Body status={status} onClose={status.state === "running" ? undefined : close} />
    </div>
  );
}

function Body({ status: s, onClose }: { status: ImportStatus; onClose?: () => void }) {
  const t = useT();
  const lang = useLang();
  const action = onClose && (
    <IconButton label={t("Close")} onClick={onClose} className="-my-0.5 -mr-1.5 shrink-0">
      <X size={14} />
    </IconButton>
  );
  if (s.state === "running") {
    const of = s.chats_in_source > 0 ? s.chats_done / s.chats_in_source : 0;
    return (
      <Notice tone="plain">
        <div className="text-text">{t("Bringing over your chats from Earendel 0.5")}</div>
        <div className="mt-1.5 flex items-center gap-2">
          <Meter fraction={of} label={t("Chats brought over")} width="w-full" />
          <span className="shrink-0 text-[12px] tabular-nums">{t("{n} of {m}", { n: s.chats_done, m: s.chats_in_source })}</span>
        </div>
      </Notice>
    );
  }
  const here = s.chats_imported + s.chats_skipped;
  const missing = s.files_missing > 0 && (
    <div className="mt-1">{plural(lang, s.files_missing, "1 file was not found; its message says so.", "{n} files were not found; their messages say so.")}</div>
  );
  if (s.state === "done") {
    return (
      <Notice tone="plain" action={action}>
        <div className="text-text">{t("Your chats from Earendel 0.5 are here: {n} of {m}.", { n: here, m: s.chats_in_source })}</div>
        {missing}
      </Notice>
    );
  }
  return (
    <Notice tone="bad" action={action}>
      {s.error && s.failed.length === 0 ? (
        <div>{t("Your chats from Earendel 0.5 could not be read: {error}", { error: s.error })}</div>
      ) : (
        <>
          <div>
            {t("{n} of {m} chats from Earendel 0.5 are here. Still to bring over:", { n: here, m: s.chats_in_source })}
          </div>
          <ul className="mt-1 max-h-32 space-y-0.5 overflow-y-auto">
            {s.failed.map((f) => (
              <li key={f.chat_id} className="min-w-0">
                <span className="font-medium break-words">{f.title}</span>
                {" — "}
                <span className="break-words">{f.reason}</span>
              </li>
            ))}
          </ul>
        </>
      )}
      {missing}
      <div className="mt-1">{t("Earendel tries again at the next start.")}</div>
    </Notice>
  );
}
