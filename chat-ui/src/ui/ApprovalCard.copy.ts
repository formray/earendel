import type { Lang } from "@/i18n/i18n";

const en = {
  files: "You decide whether to apply the files.",
  review: "Checks the work and any follow-up fix",
  opinion: "Reviews once, without fixes",
  reader: "Codex has read-only access for this task.",
  readers: "Codex and Claude Code have read-only access for this task.",
  editor: "Codex can read data for this task.",
  team: "Codex and Claude Code can read data for this task.",
  changes: "Codex needs approval for each change, which then takes effect immediately.",
  scene: "Other Mac apps can access the temporary scene on port 9876 during this task.",
  cloud: "The task and filtered files go to the cloud using your account quota.",
  cloudWithResults: "The task, filtered files and connector results go to the cloud using your account quota.",
  risk: "This code can change data immediately, even outside the copy.",
  result: "The result goes to Codex in the cloud.",
};

export const consentCopy: Record<Lang, typeof en> = {
  en,
  it: {
    files: "Decidi tu se applicare i file al progetto.",
    review: "Controlla il lavoro e l’eventuale correzione",
    opinion: "Dà un parere, senza correzioni",
    reader: "Codex può solo leggere i dati per questo incarico.",
    readers: "Codex e Claude Code possono solo leggere i dati per questo incarico.",
    editor: "Codex può leggere i dati per questo incarico.",
    team: "Codex e Claude Code possono leggere i dati per questo incarico.",
    changes: "Ogni modifica di Codex richiede un consenso a parte e ha effetto subito.",
    scene: "Durante l’incarico, altre app del Mac possono accedere alla scena temporanea sulla porta 9876.",
    cloud: "Invii al cloud l’incarico e i file filtrati usando la quota dei tuoi account.",
    cloudWithResults: "Invii al cloud l’incarico, i file filtrati e i risultati dei connettori usando la quota dei tuoi account.",
    risk: "Questo codice può modificare subito i dati, anche fuori dalla copia.",
    result: "Il risultato arriva a Codex nel cloud.",
  },
};
