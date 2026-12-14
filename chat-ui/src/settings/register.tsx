import type { ReactNode } from "react";
import { PageFrame } from "@/frame/PageFrame";
import { useT } from "@/i18n/i18n";
import { backToChat, registerPage } from "@/pages/route";
import { CapabilitiesPage } from "./CapabilitiesPage";
import { ConnectorsPage } from "./ConnectorsPage";

/** The app's page frame, as 6d's pages have it: Back (and Esc) to the chat, then the title. */
function Framed({ title, children }: { title: string; children: ReactNode }) {
  const t = useT();
  return (
    <PageFrame onBack={backToChat} title={t(title)}>
      {children}
    </PageFrame>
  );
}

registerPage("capabilities", () => (
  <Framed title="Capabilities">
    <CapabilitiesPage />
  </Framed>
));
registerPage("connectors", ({ arg }) => (
  <Framed title="Connectors">
    <ConnectorsPage focus={arg} />
  </Framed>
));
