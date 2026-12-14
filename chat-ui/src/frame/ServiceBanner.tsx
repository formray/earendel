import { useEffect, useState } from "react";
import type { ServiceBanner as Banner } from "@shell";
import { Button, Spinner } from "@/kit";
import { shell } from "./shell";

/**
 * The line over the chat while a service behind it is down or restarting (N3.6). The shell decides
 * everything: what it says (already in the app's language), the button, and what the button does.
 * The page only draws it: the banner now on load, then every `earendel:services`.
 */
export function ServiceBanner() {
  const banner = useServiceBanner();
  const [pressing, setPressing] = useState(false);
  if (!banner) return null;
  const press = () => {
    setPressing(true);
    void shell()?.servicePressed().finally(() => setPressing(false));
  };
  return (
    <div
      role="status"
      className="fixed top-[calc(var(--topbar)+12px)] left-1/2 z-30 flex w-max max-w-[min(640px,calc(100vw-32px))] -translate-x-1/2 items-center gap-2.5 rounded-[10px] border border-warn bg-bg px-3.5 py-2.5 text-[13px] shadow-pop"
    >
      {banner.busy && <Spinner className="shrink-0 text-muted" />}
      <span className="line-clamp-3 min-w-0">{banner.text}</span>
      {banner.button && banner.buttonTitle && (
        <Button size="sm" className="shrink-0" disabled={pressing} onClick={press}>
          {banner.buttonTitle}
        </Button>
      )}
    </div>
  );
}

/** The shell's banner now, kept current. An event that arrives before `services()` answers wins. */
function useServiceBanner() {
  const [banner, setBanner] = useState<Banner | null>(null);
  useEffect(() => {
    let heard = false;
    const change = (e: WindowEventMap["earendel:services"]) => {
      heard = true;
      setBanner(e.detail);
    };
    window.addEventListener("earendel:services", change);
    void shell()
      ?.services()
      .then((now) => heard || setBanner(now), () => {});
    return () => window.removeEventListener("earendel:services", change);
  }, []);
  return banner;
}
