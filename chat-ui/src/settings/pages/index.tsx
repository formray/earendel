import type { ComponentType } from "react";
import { Bell, Boxes, Brain, Cable, Cpu, FolderGit2, Keyboard, MessageSquare, Mic, Palette, Settings2, Shield, SlidersHorizontal, Stethoscope, Archive, type LucideIcon } from "lucide-react";
import type { SectionId } from "../registry";
import { Advanced } from "./Advanced";
import { Appearance } from "./Appearance";
import { Chat } from "./Chat";
import { Connections } from "./Connections";
import { Diagnostics } from "./Diagnostics";
import { General } from "./General";
import { Memory } from "./Memory";
import { Models } from "./Models";
import { Notifications } from "./Notifications";
import { Projects } from "./Projects";
import { Security } from "./Security";
import { Sessions } from "./Sessions";
import { Shortcuts } from "./Shortcuts";
import type { PageProps } from "./types";
import { Voice } from "./Voice";
import { Workspace } from "./Workspace";

export const PAGES: Record<SectionId, ComponentType<PageProps>> = {
  general: General,
  appearance: Appearance,
  notifications: Notifications,
  shortcuts: Shortcuts,
  chat: Chat,
  sessions: Sessions,
  models: Models,
  projects: Projects,
  workspace: Workspace,
  security: Security,
  connections: Connections,
  voice: Voice,
  memory: Memory,
  diagnostics: Diagnostics,
  advanced: Advanced,
};

export const SECTION_ICON: Record<SectionId, LucideIcon> = {
  general: Settings2,
  appearance: Palette,
  notifications: Bell,
  shortcuts: Keyboard,
  chat: MessageSquare,
  sessions: Archive,
  models: Cpu,
  projects: FolderGit2,
  workspace: Boxes,
  security: Shield,
  connections: Cable,
  voice: Mic,
  memory: Brain,
  diagnostics: Stethoscope,
  advanced: SlidersHorizontal,
};
