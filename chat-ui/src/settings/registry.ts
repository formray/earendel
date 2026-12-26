// The Settings window's sections and every row search can find (today's SettingsSections.swift
// `SettingsSection` and `settingsIndex`). Pages take their titles and details from here, so search and
// pages never disagree. Texts are English; the Italian is in src/i18n/it.ts.

export type SectionId =
  | "general"
  | "appearance"
  | "notifications"
  | "shortcuts"
  | "chat"
  | "sessions"
  | "models"
  | "projects"
  | "workspace"
  | "security"
  | "connections"
  | "voice"
  | "memory"
  | "diagnostics"
  | "advanced";

export type Section = { id: SectionId; title: string; summary: string; subsections: string[]; menuOrder?: number[] };

export const SECTIONS: Section[] = [
  { id: "general", title: "General", summary: "The language, Arc’s work and how you appear to each other in the chat.", subsections: ["Language", "Arc’s work", "Your avatar", "Arc’s avatar", "Quick Entry", "Introduction"] },
  { id: "appearance", title: "Appearance", summary: "Theme, color, fonts and spacing: they apply at once to the app and the chat.", subsections: ["Theme and color", "Text", "Code", "Density", "Chat", "Motion", "Window"] },
  { id: "notifications", title: "Notifications", summary: "When macOS tells you what Arc is doing, one choice per kind.", subsections: ["macOS notifications", "By type"] },
  { id: "shortcuts", title: "Shortcuts", summary: "All of Earendel’s keyboard shortcuts. Click one and press the new combination.", subsections: ["Shortcuts"] },
  { id: "chat", title: "Chat", summary: "How Arc answers and what time it is for Arc.", subsections: ["Personality", "Time zone", "System prompt", "Advanced parameters", "User variables"] },
  { id: "sessions", title: "Sessions", summary: "The chat archive and the folder for new projects.", subsections: ["Archiving", "Archived", "New projects"] },
  { id: "models", title: "Models", summary: "Arc’s models, on the Mac and in the cloud, the subagents and the fallback.", subsections: ["On the Mac", "Cloud providers", "Subagents", "Fallback", "Hugging Face"], menuOrder: [0, 4, 1, 2, 3] },
  { id: "projects", title: "Projects", summary: "The folders on this Mac that Arc works on.", subsections: ["Local projects"] },
  { id: "workspace", title: "Workspace", summary: "The folders you work in and Earendel’s terminal.", subsections: ["Working folder", "Repository", "Terminal"] },
  { id: "security", title: "Security", summary: "What Arc can do on its own and what the model sees.", subsections: ["Arc’s commands", "Secrets"] },
  { id: "connections", title: "Connections", summary: "The services Arc reads from and the apps that can use Arc.", subsections: ["Services and apps Arc can use", "Apps that can use Arc"] },
  { id: "voice", title: "Voice", summary: "Dictation and reading aloud, on the Mac.", subsections: ["Dictation", "Reading aloud"] },
  { id: "memory", title: "Memory and backup", summary: "What Arc remembers about you and the backup of everything.", subsections: ["Memory", "Backup"] },
  { id: "diagnostics", title: "Diagnostics", summary: "Run checks on this Mac or choose a single request to review with ChatGPT.", subsections: ["Check", "Runtime diagnostics", "ChatGPT"] },
  { id: "advanced", title: "Advanced", summary: "Choices for those who know what they change.", subsections: ["Project engine", "Arc’s limits"] },
];

export function section(id: SectionId): Section {
  return SECTIONS.find((s) => s.id === id)!;
}

/** Every subsection is a page of its own when a section has more than one. */
export const paged = (s: Section) => s.subsections.length > 1;

/** The section the window opens on: the last one shown; an older build's «providers» is Models. */
export function lastSection(saved: string | null | undefined): SectionId {
  if (saved === "providers") return "models";
  return SECTIONS.some((s) => s.id === saved) ? (saved as SectionId) : "general";
}

/** "Settings › Models › Cloud providers"; a section with one subsection stops at the section. */
export function breadcrumb(id: SectionId, sub: number): string[] {
  const s = section(id);
  return ["Settings", s.title, ...(paged(s) && s.subsections[sub] !== undefined ? [s.subsections[sub]] : [])];
}

/** One row of Settings as search finds it. `id` names the row on its page. */
export type SettingsItem = { id: string; title: string; detail: string; keywords: string; section: SectionId; sub: number };

const item = (id: string, section: SectionId, sub: number, title: string, detail: string, keywords: string): SettingsItem => ({ id, title, detail, keywords, section, sub });

/** The footer of the left column, on every page. */
export const FOOTER_ITEMS = ["settingsExport", "settingsImport", "settingsReset"];

export const SETTINGS_INDEX: SettingsItem[] = [
  item("language", "general", 0, "Language", "The language of Earendel’s windows and menus, the chat and Arc’s answers. They change at once; the Mac’s own panels (Open, Save, About) follow when Earendel restarts.", "italiano inglese english lingua language locale"),
  item("awake", "general", 1, "Keep the Mac awake", "The Mac does not sleep while Arc works.", "stop sonno sleep energia caffeina energy caffeine"),
  item("personKind", "general", 2, "Avatar type", "Initials, image or symbol beside your messages.", "avatar profilo foto profile photo"),
  item("name", "general", 2, "Name", "What Arc calls you; your initials come from here.", "nome profilo utente name profile user"),
  item("email", "general", 2, "Email", "Used in system prompts as {{USER_EMAIL}}.", "email posta indirizzo mail address profilo profile"),
  item("bio", "general", 2, "Bio", "A line about you, used in system prompts as {{USER_BIO}}.", "bio biografia su di me about profilo profile"),
  item("gender", "general", 2, "Gender", "Used in system prompts as {{USER_GENDER}}.", "genere sesso gender profilo profile"),
  item("birthDate", "general", 2, "Birth date", "Used in system prompts as {{USER_BIRTH_DATE}} and {{USER_AGE}}.", "data di nascita compleanno età birth date birthday age profilo profile"),
  item("initials", "general", 2, "Initials", "Instead of the ones from your name.", "iniziali avatar initials"),
  item("image", "general", 2, "Image", "A photo for your avatar.", "foto immagine avatar photo image picture"),
  item("arcKind", "general", 3, "Arc’s avatar", "Next to Arc’s answers and the Agents item.", "arc avatar simbolo symbol"),
  item("quickEntry", "general", 4, "Quick Entry from any app", "A panel to write to Arc over any app, without opening the window.", "quick entry pannello globale panel global"),
  item("quickEntryShortcut", "general", 4, "Quick Entry shortcut", "Click, then press the key combination.", "quick entry scorciatoia tastiera combinazione shortcut keyboard"),
  item("redoOnboarding", "general", 5, "Redo the introduction", "Name, color, theme, language, what you do, projects folder and voice, with Arc. Skip changes nothing.", "presentazione benvenuto inizio primo avvio onboarding configurazione rifai introduction welcome setup"),
  item("appearancePreview", "appearance", 0, "Appearance preview", "A message and code drawn with your choices, at the top of the Appearance pages that change the chat.", "anteprima esempio prova aspetto preview sample"),
  item("theme", "appearance", 0, "Light or dark", "System follows the Mac; Light and Dark stay fixed.", "tema chiaro scuro dark light sistema notte modalità theme system night mode"),
  item("highContrast", "appearance", 0, "High contrast", "Make text, controls and borders easier to see.", "alto contrasto accessibilità leggibilità high contrast accessibility readability"),
  item("accent", "appearance", 0, "Accent color", "Earendel adjusts the shade for readability and keeps your original color.", "colore accento tinta blu indaco salvia verde prugna viola grafite grigio arancio corallo lampone oro caldo accent color blue indigo sage green plum purple graphite gray orange coral raspberry gold warm personalizzato selettore esadecimale custom picker hex rgb"),
  item("palette", "appearance", 0, "Theme", "Earendel’s colors or an open palette. Each one has its light and dark version.", "tema palette colori galleria helix caldera catppuccin solarized everforest nord rose pine tokyo night one carta ardesia notte theme colors gallery"),
  item("interfaceFont", "appearance", 1, "Interface font", "For the chat and the sidebar.", "carattere font tipografia serif arrotondato avenir charter typography rounded"),
  item("interfaceScale", "appearance", 1, "Interface scale", "The whole chat and the sidebar. ⌘+ zooms in, ⌘− zooms out, ⌘0 goes back to 110 %.", "scala zoom ingrandisci rimpicciolisci percentuale dimensione interfaccia grande piccolo scale size interface large small"),
  item("chatText", "appearance", 1, "Chat text", "Only the messages, on top of the interface scale.", "dimensione testo messaggi chat grande piccolo leggibilità corpo percentuale size text messages large small readability"),
  item("lineSpacing", "appearance", 1, "Chat line spacing", "The space between the lines of messages.", "interlinea righe spazio altezza riga line spacing height"),
  item("codeFont", "appearance", 2, "Code font", "Monospaced, for code blocks and commands.", "codice monospaziato mono font menlo monaco sf mono courier code monospaced"),
  item("codeSize", "appearance", 2, "Code size", "In points, only for code blocks.", "codice dimensione grandezza punti code size points"),
  item("density", "appearance", 3, "Density", "Compact tightens rows, the sidebar and the cards.", "densità compatta comoda spazio spaziature righe density compact comfortable spacing rows"),
  item("composerStyle", "appearance", 4, "Project selector position", "Relative to the message field.", "composer layout chat project position posizione progetto"),
  item("chatWidth", "appearance", 4, "Message width", "How wide the messages get in the chat.", "larghezza messaggi colonna stretta media piena width messages column narrow medium full"),
  item("transcriptView", "appearance", 4, "Transcript view", "Normal and Reasoning: the reasoning folded on one line («Thought for N s»), as in 0.5. Detailed: the reasoning open. The tools used stay folded on one line and open with a click. Each chat can choose another one from the «…» menu at the top.", "trascrizione vista normale ragionamento dettagliata passi pensieri dettagli transcript view normal reasoning detailed steps thinking details"),
  item("reasoningOpen", "appearance", 4, "Show reasoning open", "Arc’s reasoning and steps open by themselves; when off they stay closed and one click opens them.", "ragionamento pensiero dettagli espandi apri chiudi reasoning thinking details expand open close"),
  item("toolView", "appearance", 4, "Tool calls", "Product shows what Arc used; Technical also the data sent and received.", "strumenti chiamate tool prodotto tecnica argomenti risultato dettagli json tools calls product technical arguments result"),
  item("diffView", "appearance", 4, "File diffs", "The cards of the files Arc changed: open, closed on the name, or hidden.", "diff modifiche file cambiati schede righe codice nascondi mostra changes files changed cards lines code hide show"),
  item("reduceMotion", "appearance", 5, "Reduce animations", "Also when Reduce motion is on on the Mac.", "animazioni movimento riduci accessibilità transizioni animations motion reduce accessibility transitions"),
  item("layoutPreset", "appearance", 6, "Window layout", "Simple, Develop or Focus: sessions, chat and the panel with files and terminal. Also in the introduction.", "disposizione layout finestra colonne pannello terminale sessioni barra laterale semplice sviluppo concentrato window columns panel terminal sessions sidebar simple develop development focus focused"),
  item("localModels", "models", 0, "Arc’s models", "Arc Light, Medium and Heavy answer without internet: model, file, context and status.", "light medium heavy locale offline qwen modello quantizzazione contesto slot percorso scarica local model quantization context path download"),
  item("modelLibrary", "models", 0, "Model library", "All models", "libreria catalogo confronta specifiche RAM disk context quantization"),
  item("modelGuide", "models", 0, "Help me choose", "What do you want to do?", "aiutami scegliere consiglio attività guide recommendation"),
  item("externalModels", "models", 0, "External models folder", "A folder on an external disk for models, beside this Mac’s own. A model kept there is not available while the disk is unplugged.", "disco esterno ssd cartella modelli esterna volume usb thunderbolt external disk drive folder models"),
  item("popularModels", "models", 4, "Most downloaded on Hugging Face", "Repository downloads over the last 30 days", "gguf popular ranking classifica più scaricati popolari"),
  item("modelSearch", "models", 4, "Find more models", "Search Hugging Face", "hugging face gguf model search cerca"),
  item("addModelFile", "models", 0, "Add model file…", "Added from the Mac", "gguf import file model aggiungi add"),
  item("defaultReasoning", "models", 0, "Default reasoning", "Used when a chat leaves reasoning on Auto.", "ragionamento predefinito automatico reasoning default auto"),
  item("cloudModels", "models", 1, "Use cloud models", "Choose a cloud model for each Arc chat.", "fornitori providers cloud modelli arc"),
  item("accounts", "models", 1, "ChatGPT subscription", "ChatGPT uses your plan allowance. No API key is needed.", "account abbonamento chatgpt plus pro accedi accesso piano subscription sign in login"),
  item("openaiApi", "models", 1, "OpenAI API key", "Use OpenAI models in Arc chats.", "openai api chiave chiavi key keys gpt"),
  item("anthropicApi", "models", 1, "Anthropic API key", "Use Claude models in Arc chats.", "anthropic claude api chiave chiavi key keys"),
  item("xaiApi", "models", 1, "xAI API key", "Use Grok models in Arc chats.", "xai grok api chiave chiavi key keys"),
  item("customEndpoint", "models", 1, "Custom endpoints", "A server compatible with OpenAI: LM Studio on the Mac or your company’s proxy.", "endpoint personalizzato openai compatibile lm studio server proxy indirizzo custom compatible address"),
  item("cloud", "models", 1, "Daily API budget", "The daily budget covers API calls on this Mac. Subscription usage is separate.", "budget giornaliero api spesa spent today oggi limite cronologia richieste storico request history costi token"),
  item("externalAgents", "models", 1, "Codex, Claude Code and Grok", "For individual tasks, choose + → Delegate in a project chat. For online use, sign in separately to each agent’s CLI in Terminal → Sessions.", "agenti esterni external agents delega delegate incarico task login accesso accedi subscription abbonamento cli"),
  item("maxHelpers", "models", 2, "Subagents in parallel", "How many Arc subagents work at once. The Mac’s memory may allow fewer.", "sotto-agenti sottoagenti subagenti paralleli delega subagents parallel helpers"),
  item("helperEffort", "models", 2, "How much a subagent thinks", "How much a subagent thinks before acting. Deep is slower.", "sotto-agenti sottoagenti ragionamento sforzo pensiero subagenti subagents reasoning effort thinking"),
  item("helperTurns", "models", 2, "Maximum steps of a subagent", "From 4 to 40. Usually 10.", "sotto-agenti sottoagenti subagenti passi subagents steps"),
  item("jobThinking", "models", 2, "How much Arc thinks while it works", "How much Arc thinks while it works with each model. Automatic follows the measured rules; in the chat you can choose it for one job.", "ragionamento pensa lavori lavoro progetto livello automatico profondo massimo reasoning thinking jobs project level automatic"),
  item("fallbackModel", "models", 3, "Fallback model", "It answers when a cloud model cannot: no network, budget used up, service down.", "riserva fallback modello principale non risponde reserve main model"),
  item("projects", "projects", 0, "Local projects", "State, controls and preview of the folders Arc works on.", "progetti cartelle anteprima projects folders preview"),
  item("notify", "notifications", 0, "Earendel notifications", "Off, no notifications from Arc. On, the ones chosen below.", "notifiche avvisi macos fine lavoro notifications alerts job finished"),
  item("testNotice", "notifications", 0, "Test notification", "Sends one now, to see how it arrives.", "prova test notifica permesso notification permission"),
  item("notice.approval", "notifications", 1, "Approval requested", "An Arc command or a change to a connected service is waiting for your yes: the card appears in its chat.", "approvazione conferma connettore permesso approval confirmation connector"),
  item("notice.needsAnswer", "notifications", 1, "Arc needs an answer", "A project is waiting for you to answer its questions.", "domanda risposta chiarimento attesa question answer waiting"),
  item("notice.replyReady", "notifications", 1, "Answer ready", "Arc answered a job request.", "risposta pronta finita answer ready finished"),
  item("notice.failed", "notifications", 1, "Job not completed", "Arc stopped without delivering.", "errore fallito non riuscito error failed"),
  item("notice.background", "notifications", 1, "Background job finished", "A project delivered, or a model just downloaded and ready.", "background progetto consegnato modello scaricato pronto project delivered model downloaded ready"),
  item("shortcutSearch", "shortcuts", 0, "Search for a shortcut", "By name or by key combination.", "scorciatoie tastiera tasti cerca shortcuts keyboard keys search"),
  item("shortcutsReset", "shortcuts", 0, "Reset all shortcuts", "The initial key combinations come back; Quick Entry has its own.", "ripristina scorciatoie tastiera predefinite reset shortcuts keyboard defaults"),
  item("personality", "chat", 0, "Arc’s personality", "The tone of the answers, in chats and jobs.", "personalità tono stile carattere conciso caloroso personality tone style character concise warm"),
  item("formatAnswersInChat", "chat", 0, "Answers in a format stay in the chat", "A request for JSON, YAML or a table is answered in the chat; a file only when you ask for a file. Off: as before.", "formato json yaml tabella risposta chat file instradamento format table answer routing"),
  item("timeZone", "chat", 1, "Time zone", "What time it is for Arc. Usually the Mac’s.", "fuso orario ora data zona time zone hour date"),
  item("systemPrompt", "chat", 2, "System prompt", "Set the default system prompt for new chats.", "prompt di sistema istruzioni predefinite system prompt instructions default"),
  item("modelParams", "chat", 3, "Model parameters", "How the model writes its answers, for every chat that does not set its own. Default leaves each one to the model.", "parametri avanzati modello temperatura seme top_k top_p min_p penalità ripetizione mirostat max_tokens stop advanced parameters model temperature seed penalty repeat"),
  item("userVariables", "chat", 4, "User variables", "Text you keep once and use in system prompts as {{user.variables.key}}.", "variabili utente chiave valore prompt di sistema user variables key value system prompt account"),
  item("autoArchive", "sessions", 0, "Archive inactive chats", "After these days without messages. Never the pinned ones.", "archivia automatico inattive vecchie pulizia archive automatic inactive old cleanup"),
  item("archived", "sessions", 1, "Archived chats", "Restore to bring them back among the sessions.", "archiviate archivio ripristina archived archive restore"),
  item("projectsFolder", "sessions", 2, "Folder for new projects", "Where the folder picker opens when you import a project.", "cartella progetti nuovi importa predefinita folder new projects import default"),
  item("workFolder", "workspace", 0, "Working folder", "Where the terminal opens when there is no project.", "cartella lavoro predefinita terminale folder work default terminal"),
  item("repoRoots", "workspace", 1, "Look for repositories in", "The folders where Earendel looks for git repositories.", "git repository cerca cartelle radici search folders roots"),
  item("repoExcludes", "workspace", 1, "Exclude", "Names of folders to skip, separated by commas.", "escludi esclusioni node_modules exclude exclusions"),
  item("repoList", "workspace", 1, "Repositories found", "Click Import to make one an Arc project.", "repository trovati importa found import"),
  item("terminalFont", "workspace", 2, "Terminal font", "With the prompt symbols (Nerd Font): the bundled one or one installed on the Mac.", "carattere font terminale prompt nerd powerline simboli zsh terminal symbols"),
  item("terminalEnv", "workspace", 2, "Terminal variables", "One per line, NAME=value. Never keys or passwords.", "variabili ambiente env terminale shell variables environment terminal"),
  item("commandPolicy", "security", 0, "Arc’s commands", "In chats Arc runs commands in its isolated space, without network, and only the allowed programs. In work on a project the terminal level chosen below applies.", "approvazione comandi sandbox sicurezza permessi approval commands security permissions"),
  item("terminalLevel", "security", 0, "Arc’s terminal", "How open the terminal is where Arc works on a project. Open (default): your own Mac terminal, with your programs, the network and your folders; Arc’s commands can do what your own terminal can. If a tool is missing, Arc asks whether to download it. Protected: a terminal in the project folder, closed towards the outside (on the network it reaches only the official package registries for pip, npm and cargo; nothing outside the project). Ask: like Protected, and to go outside it asks for your yes, one command at a time.", "terminale livello protetto chiedi aperto sandbox rete cartelle shell comandi terminal level protected ask open network folders commands"),
  item("approvalMode", "security", 0, "Command approval", "When Arc asks for your yes before running a command. Risky: deletes, moves or overwrites files.", "approvazione comandi conferma rischiosi sempre mai sandbox rm approval commands confirmation risky always never"),
  item("allowedCommands", "security", 0, "Always-allowed commands", "The ones for which you chose “Always allow”. Remove one to make it ask again.", "permessi sempre consenti allowlist comandi permissions always allow commands"),
  item("approvalTimeout", "security", 0, "Approval wait", "How long a command or a change to a connected service waits before it counts as no.", "approvazione attesa timeout scadenza conferma approval wait expiry confirmation"),
  item("redactSecrets", "security", 1, "Hide secrets", "Keys, tokens and passwords in the texts become [secret] before reaching the cloud model.", "segreti oscura chiavi token password privacy secrets hide keys"),
  item("connectors", "connections", 0, "Connectors", "The services Arc reads from.", "connettori servizi github google calendario posta connectors services calendar mail"),
  item("apps", "connections", 1, "Connected apps", "The apps and editors that can use Arc.", "mcp acp editor app collegate zed connected apps editors"),
  item("dictation", "voice", 0, "Dictation", "The microphone in the chat and in Quick Entry. Off hides it and its key.", "dettatura microfono attiva spenta dictation microphone on off"),
  item("dictationShortcut", "voice", 0, "Dictation shortcut", "In Quick Entry: starts and stops dictation.", "dettatura scorciatoia microfono dictation shortcut microphone"),
  item("voiceLanguage", "voice", 0, "Dictation language", "Automatic recognizes Italian and English by itself.", "lingua dettatura whisper italiano inglese dictation language italian english"),
  item("voiceMax", "voice", 0, "Maximum recording length", "Then dictation stops by itself.", "durata registrazione massima secondi recording length maximum seconds"),
  item("readAloud", "voice", 1, "Read answers aloud", "Arc reads each answer as soon as it arrives.", "leggi alta voce sintesi kokoro read aloud speech"),
  item("voiceName", "voice", 1, "Voice", "The Kokoro voice that reads the answers.", "voce kokoro sara nicola voice"),
  item("memory", "memory", 0, "Memory", "What Arc remembers about you: read, correct, remove.", "memoria ricorda profilo personale memory remembers profile personal"),
  item("backup", "memory", 1, "Backup", "Chats, projects and settings in an encrypted archive.", "backup copia sicurezza archivio copy archive"),
  item("restore", "memory", 1, "Restore a copy", "Brings chats, projects, memory and settings back as they are in a copy. What is there now is set aside, not deleted.", "ripristina copia backup archivio recupera chiave restore copy archive recover key"),
  item("verify", "diagnostics", 0, "Earendel check", "Tests the chat, models and services and writes a report.", "verifica test controllo rapporto check report"),
  item("export", "diagnostics", 1, "Runtime diagnostics", "The last 24 hours in an archive, without conversations.", "diagnostica log esporta errori diagnostics logs export errors"),
  item("diagnose", "diagnostics", 2, "Review a chat request", "Preview the events on this Mac. ChatGPT receives the preview only when you choose to send it.", "diagnostica chatgpt sintomo errore richiesta diagnosi plan piano symptom error"),
  item("onePlan", "advanced", 0, "One-plan-per-round development", "The previous engine: the whole project in one plan each round.", "motore piano revisione sviluppo engine plan review development"),
  item("limits", "advanced", 1, "Arc’s limits", "Steps, retries, file reading and command output of a job.", "limiti passi tentativi lettura comandi limits steps retries reading commands"),
  item("settingsExport", "general", 0, "Export the settings", "A file to use on another Mac. Never keys or passwords.", "esporta salva file export save"),
  item("settingsImport", "general", 0, "Import the settings", "From a file exported by Earendel.", "importa carica file import load"),
  item("settingsReset", "general", 0, "Reset to defaults", "Back to this window’s initial choices.", "ripristina reset predefiniti azzera defaults"),
];

/** Lower case, no accents: "Attività" finds "attivita". */
export function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}

/** Where a row is: "Models › Cloud providers", or the footer of the left column. */
export function place(it: SettingsItem, t: (s: string) => string = (s) => s): string {
  if (FOOTER_ITEMS.includes(it.id)) return t("Bottom left, under the sections");
  const s = section(it.section);
  return paged(s) ? `${t(s.title)} › ${t(s.subsections[it.sub] ?? "")}` : t(s.title);
}

/**
 * The rows whose words hold every word of `query`, best first: a title that starts with the query,
 * then titles that contain it, then titles with more of its words, each in page order. `t` gives the
 * texts in the window's language; keywords hold both languages.
 */
export function searchSettings(query: string, t: (s: string) => string = (s) => s): SettingsItem[] {
  const words = fold(query).split(/[\s›]+/).filter(Boolean);
  if (!words.length) return [];
  const whole = fold(query.trim());
  const found = SETTINGS_INDEX.map((it, i) => ({ it, i })).filter(({ it }) => {
    const s = section(it.section);
    const text = fold([t(it.title), t(it.detail), it.keywords, t(s.title), t(s.subsections[it.sub] ?? "")].join(" "));
    return words.every((w) => text.includes(w));
  });
  const rank = (it: SettingsItem): [number, number] => {
    const title = fold(t(it.title));
    return [title.startsWith(whole) ? 0 : title.includes(whole) ? 1 : 2, -words.filter((w) => title.includes(w)).length];
  };
  return found
    .map((f) => ({ ...f, r: rank(f.it) }))
    .sort((a, b) => a.r[0] - b.r[0] || a.r[1] - b.r[1] || a.i - b.i)
    .map((f) => f.it);
}

export function settingsItem(id: string): SettingsItem {
  return SETTINGS_INDEX.find((i) => i.id === id) ?? { id, title: id, detail: "", keywords: "", section: "general", sub: 0 };
}
