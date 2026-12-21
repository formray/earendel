import { translate, type Lang } from "@/i18n/i18n";

/** The sandbox can stop a runner after its test summary. A negative status may also
 * be a wait fallback, so report the number without guessing the signal or test outcome. */
export function commandStatus(lang: Lang, code: number): string {
  return code < 0 ? translate(lang, "No normal exit (status {code})", { code }) : translate(lang, "Exit {n}", { n: code });
}
