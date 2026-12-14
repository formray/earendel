import { setPref } from "@/settings/prefs";
import type { ChatApi } from "@/api/client";
import type { Greeting, GreetingRequest, OnboardingAnswers, OnboardingResult } from "@/contract";
import type { Lang } from "@/i18n/i18n";
import { ABOUT_LIMIT, oneLine, type Answers } from "./model";

/** The answers the host keeps: the person, the language and the voice (the look and layout are 6b's preferences). */
export type PersonAnswers = Pick<Answers, "name" | "callName" | "about" | "folder" | "language" | "voice">;

/** The host's limits (contract 1.12.0): one line each, name 80, what to call you 60, about 200. */
const NAME_LIMIT = 80;
const CALL_LIMIT = 60;

const lang = (language: string): Lang => (language === "it" ? "it" : "en");

/**
 * The presentation's host part (contract 1.12.0 and 1.13.0). Save is one `POST /onboarding`: the host
 * keeps the person, the language and the seen marker in one change and writes the memory lines itself,
 * in the chosen language, editing its own lines on a redo; Skip is `onboarding_seen: true`; the greeting
 * is the model's line when a model already loaded said one in time.
 */
export function hostPerson(api: ChatApi) {
  return {
    load: async (): Promise<PersonAnswers> => {
      const s = await api.settings();
      return { name: s.person.name, callName: s.person.call_name, about: s.person.about, folder: s.person.projects_folder ?? null, language: lang(s.language), voice: s.voice.enabled };
    },
    save: async (a: Answers, start: Answers): Promise<{ memoryFailures: string[] }> => {
      const body: OnboardingAnswers = {
        name: oneLine(a.name, NAME_LIMIT),
        call_name: oneLine(a.callName, CALL_LIMIT),
        about: oneLine(a.about, ABOUT_LIMIT),
        projects_folder: a.folder ?? undefined,
        language: a.language,
      };
      const result = await api.request<OnboardingResult>("POST", "/onboarding", body);
      if (a.voice !== null && a.voice !== start.voice) {
        await api.patchSettings({ voice: { ...result.settings.voice, enabled: a.voice } });
        // As 0.5's presentation: the voice answer also shows or hides Quick Entry's microphone.
        setPref("EarendelVoiceDictation", a.voice);
      }
      return { memoryFailures: result.memory_failures };
    },
    skip: async () => {
      await api.patchSettings({ onboarding_seen: true });
    },
    /** Asked after Save, so the host reads the name and language it just kept. */
    greeting: async (): Promise<string | null> => {
      const g = await api.request<Greeting>("POST", "/onboarding/greeting", {} satisfies GreetingRequest);
      return g.from === "model" ? g.greeting : null;
    },
  };
}
