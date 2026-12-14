import type { Answers, Layout, Theme } from "./model";

/** A service Arc can connect, as the connectors' host words it. */
export type Connector = { id: string; title: string; connected: boolean; state_text?: string };

/**
 * What the presentation needs from the rest of the app. The look, the layout and the saved answers are
 * Settings' (6b: settings/look.ts, layout.ts, prefs.ts); the person, the language, the voice, the seen
 * marker and the memory lines are the host's (`hostPerson`, contract 1.12.0 and 1.13.0); the folder picker
 * and the Mac's app names are the shell's.
 */
export type OnboardingPorts = {
  /** The person's home folder, to show `~/Code`. */
  home: string;
  /** Whether the voice package is in the app: the voice step shows only then. */
  voice: boolean;
  accents: { id: string; name: string; color: string }[];
  /** The answers to start from: what is saved, for a redo. */
  load: () => Promise<Answers>;
  /** Shows a colour, theme and layout at once, before anything is saved. */
  preview: (look: { accent: string; theme: Theme; layout: Layout }) => void;
  /** Puts the look and the layout back as saved (Skip). */
  restore: () => void;
  /**
   * Saves the answers (`start`: what the presentation began with) and marks the presentation seen; the
   * host writes the memory lines and answers the ones it could not.
   */
  save: (answers: Answers, start: Answers) => Promise<{ memoryFailures: string[] }>;
  /** Marks the presentation seen and changes nothing else (Skip). */
  skip: () => Promise<void>;
  /** The model's one line when a model is ready in time (asked after Save); null keeps the fixed line. */
  greeting: () => Promise<string | null>;
  pickFolder?: () => Promise<string | null>;
  scanMac?: () => Promise<{ apps: string[]; tools: string[] }>;
  connectors?: { list: () => Promise<Connector[]>; open: (id: string) => void };
};
