import { useState, type ReactNode } from "react";
import { AlertDialog, Dialog as RadixDialog } from "radix-ui";
import { useT } from "@/i18n/i18n";
import { Button } from "./Button";
import { cx } from "./cx";
import { inputClass } from "./Field";

const overlay = "fixed inset-0 z-40 animate-fade-in bg-black/30";
const panel = "fixed left-1/2 z-[41] -translate-x-1/2 animate-pop-in rounded-dialog border border-line bg-raised p-5 shadow-pop outline-none";

/**
 * A modal window over the app: title, optional description, content, and buttons in `footer`.
 * Escape and a click outside call `onClose`. One dialog at a time (today's app shows one page at a time).
 * `tall`: for long content (a list of files with their diffs): the window starts higher, grows up to 80 % of
 * the window's height, and only its content scrolls; title and footer stay in place.
 */
export function Dialog({ title, description, onClose, children, footer, width = 440, tall }: { title: string; description?: ReactNode; onClose: () => void; children?: ReactNode; footer?: ReactNode; width?: number; tall?: boolean }) {
  return (
    <RadixDialog.Root open onOpenChange={(o) => !o && onClose()}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className={overlay} />
        <RadixDialog.Content className={cx(panel, tall ? "top-[10%] flex max-h-[calc(80vh/var(--ui-scale,1))] flex-col" : "top-[20%]")} style={{ width: `min(${width}px, calc(92vw / var(--ui-scale, 1)))` }}>
          <RadixDialog.Title className="text-title font-semibold">{title}</RadixDialog.Title>
          <RadixDialog.Description className={description ? "mt-1.5 text-[13px] text-muted" : "sr-only"}>{description ?? title}</RadixDialog.Description>
          {children && <div className={cx("mt-4", tall && "-mx-5 min-h-0 flex-1 overflow-y-auto px-5")}>{children}</div>}
          {footer && <div className={cx("mt-5 flex justify-end gap-2", tall && "shrink-0")}>{footer}</div>}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}

/**
 * Asks before an action that changes or removes something: Cancel, or the action named on its button.
 * `onConfirm` may be async (the buttons wait). `cancel`/`onCancel` name the other answer when it is a
 * choice of its own; Escape only closes.
 */
export function ConfirmDialog({ title, text, action, cancel, danger, onConfirm, onCancel, onClose }: {
  title: string;
  text?: ReactNode;
  action: string;
  cancel?: string;
  danger?: boolean;
  onConfirm: () => void | Promise<void>;
  onCancel?: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  return (
    <AlertDialog.Root open onOpenChange={(o) => !o && !busy && onClose()}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className={overlay} />
        <AlertDialog.Content className={cx(panel, "top-[20%] w-[min(420px,calc(92vw/var(--ui-scale,1)))]")}>
          <AlertDialog.Title className="text-title font-semibold">{title}</AlertDialog.Title>
          <AlertDialog.Description className={text ? "mt-1.5 text-[13px] leading-relaxed text-muted" : "sr-only"}>{text ?? title}</AlertDialog.Description>
          <div className="mt-5 flex justify-end gap-2">
            <AlertDialog.Cancel asChild>
              <Button variant="quiet" disabled={busy} onClick={onCancel}>
                {cancel ?? t("Cancel")}
              </Button>
            </AlertDialog.Cancel>
            <Button
              variant={danger ? "danger" : "primary"}
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                try {
                  await onConfirm();
                } finally {
                  setBusy(false);
                  onClose();
                }
              }}
            >
              {action}
            </Button>
          </div>
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

/** One name asked in the app's own dialog (a web view may not offer window.prompt). */
export function NameDialog({ title, initial = "", onSubmit, onClose }: { title: string; initial?: string; onSubmit: (name: string) => void; onClose: () => void }) {
  const t = useT();
  const [name, setName] = useState(initial);
  const ok = name.trim().length > 0 && name.trim() !== initial.trim();
  return (
    <Dialog title={title} onClose={onClose} width={400}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!ok) return;
          onSubmit(name.trim());
          onClose();
        }}
      >
        <input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          onFocus={(e) => e.currentTarget.select()}
          aria-label={title}
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          className={inputClass}
        />
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="quiet" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button type="submit" variant="primary" disabled={!ok}>
            {t("Save")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
