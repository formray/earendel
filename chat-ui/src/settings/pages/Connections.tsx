import { ConnectedApps } from "../ConnectedApps";
import { Connectors } from "../ConnectorsPage";
import { Page } from "../controls";
import type { PageProps } from "./types";

/** Settings › Connections: the services Arc reads from (the sidebar's Connectors page) and the apps that can use Arc. */
export function Connections({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      <div data-setting={sub === 0 ? "connectors" : "apps"} className="space-y-6">
        {sub === 0 ? <Connectors intro /> : <ConnectedApps />}
      </div>
    </Page>
  );
}
