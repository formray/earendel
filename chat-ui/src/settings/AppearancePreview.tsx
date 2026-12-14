import { useT } from "@/i18n/i18n";
import { ArcAvatar } from "./Avatars";

// A small, live picture of the chat on the Appearance pages that change it (Giuseppe, 2026-12-04: today's separate
// «Preview» page was not understood: hidden while choosing, not said to be an example, and it looked clickable).
// It is drawn with the same variables the chat uses, so a choice shows in it at once. It is a picture: nothing in
// it takes a click or the keyboard focus, and a screen reader reads it as one labelled image.

/** The Appearance pages whose choices show in the chat (by title, so the order of the pages can change). */
export const PREVIEWED_PAGES = ["Theme and color", "Text", "Code", "Density", "Chat"];

export function AppearancePreview() {
  const t = useT();
  return (
    <div data-setting="appearancePreview" className="mt-2 rounded-xl transition-shadow data-[found=true]:ring-2 data-[found=true]:ring-accent/40">
      <p className="mb-1 px-1 text-[12px] text-faint">{t("Preview: this is how the chat looks with these settings")}</p>
      <div
        role="img"
        aria-label={t("Example of a message from Arc with code")}
        inert
        className="pointer-events-none flex gap-2 overflow-hidden rounded-xl border border-dashed border-line bg-bg px-3 py-2.5 text-ink select-none"
        style={{ fontSize: "calc(14px * var(--chat-text-scale, 1))", lineHeight: "var(--chat-line-height, 1.55)" }}
      >
        <ArcAvatar size={22} />
        <div className="min-w-0 flex-1">
          <p className="truncate">{t("The fix is in the ring buffer:")}</p>
          <pre className="mt-1 overflow-hidden rounded-lg border border-line bg-raised px-2.5 py-1.5 font-mono" style={{ fontSize: "var(--code-size, 14px)" }}>
            <span className="text-accent">let</span>
            {" next = (self.head + 1) % N;\nself.buf[self.head] = byte;"}
          </pre>
        </div>
      </div>
    </div>
  );
}
