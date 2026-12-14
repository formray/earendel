import { createElement, type ComponentType } from "react";
import { ActivityPage } from "./activity/ActivityPage";
import { AgentsPage } from "./agents/AgentsPage";
import { ArtifactsPage } from "./artifacts/ArtifactsPage";
import { HelpPage } from "./help/HelpPage";
import { MemoryPage } from "./memory/MemoryPage";
import { RoutinesPage } from "./routines/RoutinesPage";
import { registeredPage, usePageArg, type PageName } from "./route";

const VIEWS: Record<PageName, ComponentType> = {
  activity: ActivityPage,
  agents: AgentsPage,
  artifacts: ArtifactsPage,
  routines: RoutinesPage,
  memory: MemoryPage,
  help: HelpPage,
};

/**
 * The page named by the address, in the conversation's place (the frame's sidebar state comes from
 * `useFrame()`): one of the app's own, or one another area registered, given the address's argument.
 */
export function PageView({ name }: { name: string }) {
  const arg = usePageArg();
  const Own = VIEWS[name as PageName] as ComponentType | undefined;
  if (Own) return <Own />;
  // Looked up, not made here: the registry keeps one component per name, so its state survives renders.
  const View = registeredPage(name);
  return View ? createElement(View, { arg }) : null;
}
