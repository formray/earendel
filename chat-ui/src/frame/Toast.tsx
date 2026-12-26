import { useEffect } from "react";
import { finishDownload } from "@/ui/fileObservation";
import { useT } from "@/i18n/i18n";
import { toast, useStore } from "@/state/store";

/** The app's passing message (`toast(text)` in state/store.ts): bottom centre, gone after 5 s. */
export function Toast() {
  const t = useT();
  useEffect(() => {
    const downloaded = (event: Event) => {
      const { success, url } = (event as CustomEvent<{ success?: boolean; url?: string }>).detail ?? {};
      if (typeof success === "boolean") finishDownload(url, success);
      if (typeof success === "boolean") toast(success ? t("Saved in Downloads") : t("Download failed"));
    };
    window.addEventListener("earendel:download", downloaded);
    return () => window.removeEventListener("earendel:download", downloaded);
  }, [t]);
  const shown = useStore((s) => s.toast);
  useEffect(() => {
    if (!shown) return;
    const id = setTimeout(() => useStore.setState({ toast: undefined }), 5000);
    return () => clearTimeout(id);
  }, [shown]);
  if (!shown) return null;
  return (
    <div role="alert" className="fixed bottom-5 left-1/2 z-[70] flex max-w-md -translate-x-1/2 animate-pop-in items-center gap-3 rounded-[10px] bg-ink px-3.5 py-2 text-[13px] text-bg shadow-pop">
      <span>{shown.text}</span>
      {shown.action && (
        <button
          type="button"
          onClick={() => {
            useStore.setState({ toast: undefined });
            shown.action!.run();
          }}
          className="shrink-0 rounded-md px-1.5 py-0.5 font-semibold text-bg underline-offset-2 hover:underline"
        >
          {shown.action.label}
        </button>
      )}
    </div>
  );
}
