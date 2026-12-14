import { App } from "@/App";
import { useSetupRoute } from "./bridge";
import { SetupScreen } from "./SetupScreen";

/**
 * The page's root: the first-start screen while the shell runs the setup (`#/setup`), the app after it.
 * At `#/setup` no host is behind the origin (the shell serves the page from the bundle), so nothing of
 * the app mounts there: no boot, no host call, no stream.
 */
export function Root() {
  return useSetupRoute() ? <SetupScreen /> : <App />;
}
