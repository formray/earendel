import { useEffect, useRef, useState } from "react";
import type { Person, Settings } from "@/contract";
import { useT } from "@/i18n/i18n";
import { Select } from "@/kit";
import { useStore } from "@/state/store";
import { Row } from "./controls";
import { saveSettings } from "./v1";

// The rest of today's Settings › Account › Profile (Account.svelte v0.11.4) beside the name: bio, gender and birth
// date, plus the email today's account carries. Host 1.34.0 keeps them on `person` and fills {{USER_EMAIL}},
// {{USER_BIO}}, {{USER_GENDER}}, {{USER_BIRTH_DATE}} and {{USER_AGE}} with them. Each is saved when left, as the name.

/** The person as host 1.34.0 keeps it: the four fields are left out when empty, and an empty text clears one. */
export type Profile = Person & { email?: string; bio?: string; gender?: string; birth_date?: string };
type ProfileField = "email" | "bio" | "gender" | "birth_date";

/** The host's bounds, one line each. */
export const PROFILE_MAX = { email: 80, bio: 200, gender: 80 } as const;

/** The fields came with the person's variables (protocol 1.34.0); a host before it has neither. */
export const hasProfile = (s: Settings | undefined) => !!s && "variables" in s;

/** Saves one field; `person` is replaced whole by the host, so the rest is sent as the host last answered it. */
export function saveProfile(field: ProfileField, value: string) {
  const now = useStore.getState().settings?.person;
  if (!now) return;
  void saveSettings({ person: { ...now, [field]: value.replace(/\s+/g, " ").trim() } as Person });
}

/** A one-line text saved when left or on Enter, with the host's bound. */
function LineField({ label, value, max, type = "text", placeholder, onSave }: { label: string; value: string; max?: number; type?: "text" | "email" | "date"; placeholder?: string; onSave: (v: string) => void }) {
  const [draft, setDraft] = useState(value);
  const last = useRef(value);
  useEffect(() => {
    if (value !== last.current) {
      last.current = value;
      setDraft(value);
    }
  }, [value]);
  const commit = () => draft !== value && onSave(draft);
  return (
    <input
      type={type}
      value={draft}
      maxLength={max}
      aria-label={label}
      placeholder={placeholder}
      spellCheck={false}
      // The look of the kit's Field (the Name beside it), which takes neither a bound nor a date.
      className="w-56 shrink-0 rounded-control border border-edge bg-bg px-2.5 py-1 text-[13px] outline-none transition-colors placeholder:text-faint focus:border-accent focus:ring-2 focus:ring-accent/20 dark:[color-scheme:dark]"
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
    />
  );
}

const KNOWN = ["male", "female"];

/** Today's gender choice: Prefer not to say, Male, Female, or Custom with a text of one's own, under the row. */
function GenderRow({ value }: { value: string }) {
  const t = useT();
  const [custom, setCustom] = useState(value !== "" && !KNOWN.includes(value));
  const choice = custom ? "custom" : value === "" ? "none" : value;
  return (
    <Row
      item="gender"
      below={custom && <LineField label={t("Custom gender")} value={KNOWN.includes(value) ? "" : value} max={PROFILE_MAX.gender} placeholder={t("Enter your gender")} onSave={(v) => saveProfile("gender", v)} />}
    >
      <Select
        label={t("Gender")}
        value={choice}
        options={[
          { id: "none", label: t("Prefer not to say") },
          { id: "male", label: t("Male") },
          { id: "female", label: t("Female") },
          { id: "custom", label: t("Custom") },
        ]}
        onChange={(v) => {
          setCustom(v === "custom");
          // As today, Custom starts empty; the text is saved when it is left.
          if (v === "custom") return void (KNOWN.includes(value) && saveProfile("gender", ""));
          saveProfile("gender", v === "none" ? "" : v);
        }}
      />
    </Row>
  );
}

/** The four rows, under the name in Settings › General › You; nothing on a host before 1.34.0. */
export function ProfileRows() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  if (!hasProfile(settings) || !settings) return null;
  const p = settings.person as Profile;
  return (
    <>
      <Row item="email">
        <LineField label={t("Email")} type="email" value={p.email ?? ""} max={PROFILE_MAX.email} placeholder="name@example.com" onSave={(v) => saveProfile("email", v)} />
      </Row>
      <Row item="bio">
        <LineField label={t("Bio")} value={p.bio ?? ""} max={PROFILE_MAX.bio} placeholder={t("Share your background and interests")} onSave={(v) => saveProfile("bio", v)} />
      </Row>
      <GenderRow value={p.gender ?? ""} />
      <Row item="birthDate">
        <LineField label={t("Birth date")} type="date" value={p.birth_date ?? ""} onSave={(v) => saveProfile("birth_date", v)} />
      </Row>
    </>
  );
}
