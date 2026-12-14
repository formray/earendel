import type { ChatApi } from "@/api/client";
import { hostPerson } from "./host";
import { emptyAnswers, type Layout, type Theme } from "./model";
import type { OnboardingPorts } from "./ports";

export type Look = { accent: string; theme: Theme; layout: Layout };

/** The look and the window layout: 6b's preferences (settings/look.ts, layout.ts, prefs.ts). */
export type LookPort = {
  accents: OnboardingPorts["accents"];
  current: () => Look;
  preview: (look: Look) => void;
  /** Back to the saved look (Skip). */
  restore: () => void;
  save: (look: Look) => void | Promise<void>;
};

/** What only the shell can do or know; every member is optional in a plain browser. */
export type ShellPart = Pick<OnboardingPorts, "pickFolder" | "scanMac" | "connectors"> & { home: string; voice: boolean };

/**
 * The presentation's ports for the app: the person, language, voice and memory lines on the host
 * (`hostPerson`), the look on 6b's preferences, the rest from the shell. The app opens the presentation
 * when `settings.onboarding_seen` is false, and Settings › General opens it again.
 */
export function onboardingPorts(api: ChatApi, look: LookPort, shell: ShellPart): OnboardingPorts {
  const person = hostPerson(api);
  return {
    ...shell,
    accents: look.accents,
    load: async () => ({ ...emptyAnswers(), ...look.current(), ...(await person.load()) }),
    preview: look.preview,
    restore: look.restore,
    save: async (answers, start) => {
      await look.save({ accent: answers.accent, theme: answers.theme, layout: answers.layout });
      return person.save(answers, start);
    },
    skip: person.skip,
    greeting: person.greeting,
  };
}
