import Foundation

/// Impostazioni: the sections of the one settings window (SettingsWindow.swift) and the app menu's
/// entries, each of which opens its section. Pure logic, checked by SettingsCheck.swift.
enum SettingsSection: String, CaseIterable {
    case general, appearance, notifications, shortcuts, chat, sessions, models, projects, workspace, security, connections, voice, memory, diagnostics, advanced

    var title: String {
        switch self {
        case .general: return L("Generale")
        case .appearance: return L("Aspetto")
        case .models: return L("Modelli")
        case .projects: return L("Progetti")
        case .connections: return L("Connessioni")
        case .memory: return L("Memoria e copia")
        case .diagnostics: return L("Diagnostica")
        case .advanced: return L("Avanzate")
        default: return arcSection(self).title
        }
    }

    var symbol: String {
        switch self {
        case .general: return "gearshape"
        case .appearance: return "paintpalette"
        case .models: return "cpu"
        case .projects: return "folder"
        case .connections: return "link"
        case .memory: return "brain.head.profile"
        case .diagnostics: return "stethoscope"
        case .advanced: return "slider.horizontal.3"
        default: return arcSection(self).symbol
        }
    }

    /// What the section is for, under its title.
    var summary: String {
        switch self {
        case .general: return L("La lingua, il lavoro di Arc e come vi vedete in chat.")
        case .appearance: return L("Tema, colore, caratteri e spazi: valgono subito per l’app e per la chat.")
        case .models: return L("I modelli di Arc, sul Mac e nel cloud, i sotto-agenti e la riserva.")
        case .projects: return L("Le cartelle di questo Mac su cui Arc lavora.")
        case .connections: return L("I servizi da cui Arc legge e le app che possono usare Arc.")
        case .memory: return L("Cosa Arc ricorda di te e la copia di sicurezza di tutto.")
        case .diagnostics: return L("Per capire cosa non va, senza mandare niente fuori dal Mac.")
        case .advanced: return L("Scelte per chi sa cosa cambiano.")
        default: return arcSection(self).summary
        }
    }

    /// The subsections in the sidebar. In a paged section each is a page of its own (an embedded
    /// page: Fornitori cloud, Connettori, App collegate, Memoria); otherwise each is a group of the page.
    var subsections: [String] {
        switch self {
        case .general: return [L("Lingua"), L("Lavoro di Arc"), L("Il tuo avatar"), L("Avatar di Arc"), "Quick Entry", L("Presentazione")]
        case .appearance: return [L("Anteprima"), L("Tema e colore"), L("Testo"), L("Codice"), L("Densità"), L("Chat"), L("Movimento"), L("Finestra")]
        case .models: return [L("Sul Mac"), L("Fornitori cloud"), L("Sotto-agenti"), L("Riserva")]
        case .projects: return [L("Progetti locali")]
        case .connections: return [L("Servizi e app che Arc può usare"), L("App che possono usare Arc")]
        case .memory: return [L("Memoria"), L("Copia di sicurezza")]
        case .diagnostics: return [L("Verifica"), L("Diagnostica runtime")]
        case .advanced: return [L("Motore dei progetti"), L("Limiti di Arc")]
        default: return arcSection(self).subsections
        }
    }

    /// Every subsection is a page of its own (final26 #6: no long pages with several groups).
    var paged: Bool { subsections.count > 1 }

    /// The last section shown opens again next time (⌘, from anywhere).
    static let lastKey = "settingsLastSection"
    static func last(_ defaults: UserDefaults = .standard) -> SettingsSection {
        if defaults.string(forKey: lastKey) == "providers" { return .models }
        return defaults.string(forKey: lastKey).flatMap(SettingsSection.init(rawValue:)) ?? .general
    }
}

/// One entry of the app menu (Earendel › …). `section` is where it lands; `pane` is the
/// subsection (SettingsSection.subsections).
struct SettingsMenuEntry: Equatable {
    var title: String
    var section: SettingsSection
    var pane: Int = 0
}

/// The app menu below "Impostazioni…", in the order it had before the window existed.
let settingsMenuEntries: [SettingsMenuEntry] = [
    SettingsMenuEntry(title: L("Lingua"), section: .general),
    SettingsMenuEntry(title: L("Copia di sicurezza"), section: .memory, pane: 1),
    SettingsMenuEntry(title: L("Modelli di Arc…"), section: .models, pane: 0),
    SettingsMenuEntry(title: L("Esporta diagnostica runtime (24 ore)…"), section: .diagnostics, pane: 1),
    SettingsMenuEntry(title: L("Verifica Earendel…"), section: .diagnostics),
    SettingsMenuEntry(title: L("Modelli cloud…"), section: .models, pane: 1),
    SettingsMenuEntry(title: L("Progetti locali…"), section: .projects),
    SettingsMenuEntry(title: L("App collegate…"), section: .connections, pane: 1),
    SettingsMenuEntry(title: L("Sviluppo con un piano per giro…"), section: .advanced),
    SettingsMenuEntry(title: L("Avvisa quando Arc finisce un lavoro…"), section: .notifications),
    SettingsMenuEntry(title: L("Tieni sveglio il Mac mentre Arc lavora…"), section: .general, pane: 1),
]

/// App settings for Arc's work, both on unless the person turns them off in Impostazioni › Generale.
enum ArcWorkSettings {
    static let notifyKey = "notifyWhenArcFinishes"
    static let awakeKey = "keepMacAwakeWhileArcWorks"
    static func register() { UserDefaults.standard.register(defaults: [notifyKey: true, awakeKey: true]) }
    static var notify: Bool { UserDefaults.standard.bool(forKey: notifyKey) }
    static var awake: Bool { UserDefaults.standard.bool(forKey: awakeKey) }
}

/// The engine of new project jobs, in developer-settings.json (host/crates/host/src/developer_settings.rs,
/// read at the start of each job). "tools" is the tool loop with reviewer v2, the default; "plan" is
/// the earlier plan actor: one whole plan per round, reviewed by review v1. Only an explicit "plan"
/// selects it; a missing or damaged file means the default.
struct DeveloperEngineSetting {
    var url: URL = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/Earendel/developer-settings.json")

    var onePlanPerRound: Bool {
        guard let data = try? Data(contentsOf: url),
              let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return false }
        return value["engine"] as? String == "plan"
    }

    /// Writes only `engine`, keeping the file's other keys (skill_learning, subagents…).
    func save(onePlanPerRound on: Bool) -> Bool {
        var value: [String: Any] = [:]
        if let data = try? Data(contentsOf: url), let old = try? JSONSerialization.jsonObject(with: data) as? [String: Any] { value = old }
        value["engine"] = on ? "plan" : "tools"
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONSerialization.data(withJSONObject: value).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            return true
        } catch {
            return false
        }
    }
}

/// The three local models of Impostazioni › Modelli: what each is for and, when the host's
/// `/earendel/status` → `downloads` lists it, its state ("Arc Light · in memoria, pronto").
struct LocalModelRow: Equatable {
    var role: String
    var title: String
    /// What the level is for, under its name on the card: «risposte rapide».
    var purpose: String
    var status: String
    /// Light or Medium not on the Mac yet and not downloading (paused, stopped, failed): the row
    /// offers «Scarica e configura», which resumes the engine's download.
    var canDownload = false
    /// "Inkling 2 Mini · Q8_0 · 27,8 GB · contesto 256K · 1 richiesta alla volta", from the engine.
    var facts = ""
    /// Where its file is on this Mac.
    var path: String?
    /// The model's name for a person («Qwen3.6 35B-A3B coding»), its size on disk and context.
    var model = ""
    var size: Int64?
    var context: Int?
    /// The engine's download state (loaded, downloaded, downloading, …); nil when it did not answer.
    var state: String?
    var percent: Int?
    /// The level the engine works on (`downloads.working`).
    var working = false

    /// «6,6 GB · 256K»: what is on disk and how much it reads at once.
    var cardFacts: String {
        [size.flatMap { $0 > 0 ? MachineInfo.gb(Double($0) / 1e9) : nil }, context.flatMap { $0 > 0 ? ($0 >= 1024 ? "\($0 / 1024)K" : "\($0)") : nil }]
            .compactMap { $0 }.joined(separator: " · ")
    }

    /// «in memoria», «scaricato», «scarico… 45 %», «da scaricare».
    var cardState: String {
        switch state {
        case "loaded"?: return L("in memoria")
        case "downloaded"?: return L("scaricato")
        case "downloading"?: return percent.map { L("scarico… \($0) %") } ?? L("scarico…")
        case nil: return L("Stato non disponibile")
        default: return L("da scaricare")
        }
    }
}

func localModelRows(_ downloads: DownloadsStatus?) -> [LocalModelRow] {
    // The founder's slots (AGENTS.md §9), as the levels' blocks below say them (defect 9).
    // The working level is the one the engine works on (live test 2026-11-29: Medium said «livello di
    // lavoro su 64 GB» while the engine worked on Heavy).
    let rows = [("light", "Arc Light", L("modelli compatti per le attività quotidiane")),
                ("medium", "Arc Medium", L("lavori e chat lunghe")),
                ("heavy", "Arc Heavy", L("il più grande, lavori difficili"))]
    return rows.map { role, title, usual in
        let listed = downloads?.models.first { $0.role == role }
        let working = listed.map { $0.name == downloads?.working } ?? false
        let purpose = working ? L("livello di lavoro su questo Mac") : usual
        // The download line without its leading label: "in memoria, pronto".
        let state = listed.map { String($0.line.dropFirst($0.label.count + 3)) } ?? L("Stato non disponibile")
        let stopped = listed.map { !$0.usable && ["paused", "missing", "failed", "on_request"].contains($0.state) } ?? false
        return LocalModelRow(role: role, title: listed?.label ?? title, purpose: purpose, status: state, canDownload: stopped,
                             facts: listed.map(modelFacts) ?? "", path: listed?.path,
                             model: listed.map { $0.title ?? $0.model ?? $0.name } ?? "", size: listed?.size, context: listed?.context,
                             state: listed?.state, percent: listed?.percent, working: working)
    }
}

/// What a person reads of `facts`: the tag (qwen3.5:9b) and the quantization (Q4_K_M) are left for
/// the hover (final26 point 7); a model's own name (Qwen3.6 27B), its size, context and slots stay.
func shownFacts(_ facts: String) -> String {
    facts.components(separatedBy: " · ").filter { part in
        let tag = part.contains(":") && !part.contains(" ") && part == part.lowercased()
        let quant = part.range(of: "^(I?Q[0-9][0-9A-Z_]*|B?F(16|32)|MXFP4)$", options: .regularExpression) != nil
        return !tag && !quant
    }.joined(separator: " · ")
}

/// The model in one line: its name, quantization, size on disk, context and slots. The name is the
/// engine's title of the model the level serves now, never the level's caller name (`model`, `name`).
func modelFacts(_ model: ModelDownload) -> String {
    var parts = [model.title ?? model.model ?? model.name]
    if let quant = model.quant { parts.append(quant) }
    if let size = model.size, size > 0 { parts.append(L10n.size(size)) }
    if let context = model.context, context > 0 { parts.append(L("contesto \(context >= 1024 ? "\(context / 1024)K" : "\(context)")")) }
    if let slots = model.slots { parts.append(slots == 1 ? L("1 richiesta alla volta") : L("\(slots) richieste insieme")) }
    return parts.joined(separator: " · ")
}

// MARK: - Breadcrumb and search

/// "Impostazioni › Modelli › Fornitori cloud"; a section with one subsection stops at the section.
func settingsBreadcrumb(_ section: SettingsSection, sub: Int) -> [String] {
    let subs = section.subsections
    return [L("Impostazioni"), section.title] + (subs.count > 1 && subs.indices.contains(sub) ? [subs[sub]] : [])
}

/// One row of Impostazioni, as search finds it. `id` names the row on its page.
struct SettingsItem: Equatable {
    var id: String
    var title: String
    var detail: String
    var keywords: String
    var section: SettingsSection
    var sub: Int

    var place: String {
        // Esporta, Importa and Ripristina are the footer of the left column, on every page.
        if ["settingsExport", "settingsImport", "settingsReset"].contains(id) { return L("In basso a sinistra, sotto le sezioni") }
        let subs = section.subsections
        return subs.count > 1 ? "\(section.title) › \(subs[sub])" : section.title
    }
}

/// Every row of the window, in page order. The pages take their titles and descriptions from here,
/// so search and window never disagree.
let settingsIndex: [SettingsItem] = [
    SettingsItem(id: "language", title: "Lingua / Language", detail: L("La lingua di finestre, menu, chat e risposte di Arc. La chat si ricarica subito; finestre e menu cambiano quando Earendel riparte."), keywords: "italiano inglese english lingua language locale", section: .general, sub: 0),
    SettingsItem(id: "awake", title: L("Tieni sveglio il Mac"), detail: L("Il Mac non va in stop mentre Arc lavora."), keywords: "stop sonno sleep energia caffeina", section: .general, sub: 1),
    SettingsItem(id: "personKind", title: L("Tipo di avatar"), detail: L("Iniziali, immagine o simbolo accanto ai tuoi messaggi."), keywords: "avatar profilo foto", section: .general, sub: 2),
    SettingsItem(id: "name", title: L("Nome"), detail: L("Come ti chiama Arc; le iniziali vengono da qui."), keywords: "nome profilo utente", section: .general, sub: 2),
    SettingsItem(id: "initials", title: L("Iniziali"), detail: L("Al posto di quelle del nome."), keywords: "iniziali avatar", section: .general, sub: 2),
    SettingsItem(id: "image", title: L("Immagine"), detail: L("Una foto per il tuo avatar."), keywords: "foto immagine avatar", section: .general, sub: 2),
    SettingsItem(id: "arcKind", title: L("Avatar di Arc"), detail: L("Accanto alle risposte di Arc e alla voce Agenti."), keywords: "arc avatar simbolo", section: .general, sub: 3),
    SettingsItem(id: "quickEntry", title: L("Quick Entry da qualunque app"), detail: L("Un pannello per scrivere ad Arc sopra ogni app, senza aprire la finestra."), keywords: "quick entry pannello globale", section: .general, sub: 4),
    SettingsItem(id: "quickEntryShortcut", title: L("Scorciatoia della Quick Entry"), detail: L("Fai clic, poi premi la combinazione."), keywords: "quick entry scorciatoia tastiera combinazione", section: .general, sub: 4),
    SettingsItem(id: "redoOnboarding", title: L("Rifai la presentazione"), detail: L("Nome, colore, tema, lingua, di cosa ti occupi, cartella dei progetti e voce, con Arc. Salta non cambia niente."), keywords: "presentazione benvenuto inizio primo avvio onboarding configurazione rifai", section: .general, sub: 5),
    SettingsItem(id: "appearancePreview", title: L("Anteprima dell’aspetto"), detail: L("Barra laterale, messaggio e codice con le scelte di questa pagina."), keywords: "anteprima esempio prova aspetto", section: .appearance, sub: 0),
    SettingsItem(id: "theme", title: L("Chiaro o scuro"), detail: L("Sistema segue il Mac; Chiaro e Scuro restano fissi."), keywords: L("tema chiaro scuro dark light sistema notte modalità"), section: .appearance, sub: 1),
    SettingsItem(id: "palette", title: L("Tema"), detail: L("I colori di Earendel o una palette libera. Ognuna ha la sua versione chiara e scura."), keywords: "tema palette colori galleria catppuccin solarized everforest nord rose pine tokyo night one carta ardesia notte", section: .appearance, sub: 1),
    SettingsItem(id: "accent", title: L("Colore d’accento"), detail: L("Link, pulsanti, icone e intestazioni. Tutti leggibili in chiaro e in scuro."), keywords: "colore accento tinta blu indaco salvia verde prugna viola grafite grigio", section: .appearance, sub: 1),
    SettingsItem(id: "interfaceFont", title: L("Carattere dell’interfaccia"), detail: L("Per la chat e la barra laterale."), keywords: "carattere font tipografia serif arrotondato avenir charter", section: .appearance, sub: 2),
    SettingsItem(id: "interfaceScale", title: L("Scala dell’interfaccia"), detail: L("Tutta la chat e la barra laterale. ⌘+ ingrandisce, ⌘− rimpicciolisce, ⌘0 torna al 100\u{a0}%."), keywords: "scala zoom ingrandisci rimpicciolisci percentuale dimensione interfaccia grande piccolo", section: .appearance, sub: 2),
    SettingsItem(id: "chatText", title: L("Testo della chat"), detail: L("Solo i messaggi, sopra la scala dell’interfaccia."), keywords: L("dimensione testo messaggi chat grande piccolo leggibilità corpo percentuale"), section: .appearance, sub: 2),
    SettingsItem(id: "lineSpacing", title: L("Interlinea della chat"), detail: L("Lo spazio tra le righe dei messaggi."), keywords: "interlinea righe spazio altezza riga", section: .appearance, sub: 2),
    SettingsItem(id: "codeFont", title: L("Carattere del codice"), detail: L("Monospaziato, per i blocchi di codice e i comandi."), keywords: "codice monospaziato mono font menlo monaco sf mono courier", section: .appearance, sub: 3),
    SettingsItem(id: "codeSize", title: L("Dimensione del codice"), detail: L("In punti, solo per i blocchi di codice."), keywords: "codice dimensione grandezza punti", section: .appearance, sub: 3),
    SettingsItem(id: "density", title: L("Densità"), detail: L("Compatta stringe righe, barra laterale e schede."), keywords: L("densità compatta comoda spazio spaziature righe"), section: .appearance, sub: 4),
    SettingsItem(id: "composerStyle", title: L("Posizione del selettore progetto"), detail: L("Rispetto al campo del messaggio."), keywords: "composer layout chat project position posizione progetto", section: .appearance, sub: 5),
    SettingsItem(id: "chatWidth", title: L("Larghezza dei messaggi"), detail: L("Quanto si allargano i messaggi nella chat."), keywords: "larghezza messaggi colonna stretta media piena", section: .appearance, sub: 5),
    SettingsItem(id: "transcriptView", title: L("Vista della trascrizione"), detail: L("Normale: niente ragionamento. Ragionamento: anche il ragionamento, chiuso al suo posto. Dettagliata: il ragionamento aperto. Gli strumenti usati restano chiusi su una riga e si aprono con un clic. Ogni chat può sceglierne un’altra dal menu «…» in alto."), keywords: L("trascrizione vista normale ragionamento dettagliata passi pensieri dettagli"), section: .appearance, sub: 5),
    SettingsItem(id: "reasoningOpen", title: L("Mostra il ragionamento aperto"), detail: L("Ragionamento e passi di Arc si aprono da soli; se spento restano chiusi, un clic li apre."), keywords: L("ragionamento pensiero dettagli espandi apri chiudi"), section: .appearance, sub: 5),
    SettingsItem(id: "toolView", title: L("Chiamate degli strumenti"), detail: L("Prodotto mostra cosa ha usato Arc; Tecnica anche i dati passati e ricevuti."), keywords: "strumenti chiamate tool prodotto tecnica argomenti risultato dettagli json", section: .appearance, sub: 5),
    SettingsItem(id: "diffView", title: L("Diff dei file"), detail: L("Le schede dei file cambiati da Arc: aperte, chiuse sul nome o nascoste."), keywords: L("diff modifiche file cambiati schede righe codice nascondi mostra"), section: .appearance, sub: 5),
    SettingsItem(id: "reduceMotion", title: L("Riduci le animazioni"), detail: L("Anche quando è acceso Riduci movimento sul Mac."), keywords: L("animazioni movimento riduci accessibilità transizioni"), section: .appearance, sub: 6),
    SettingsItem(id: "layoutPreset", title: L("Disposizione della finestra"), detail: L("Semplice, Sviluppo o Concentrato: sessioni, chat e pannello con file e terminale. Anche nella presentazione."), keywords: "disposizione layout finestra colonne pannello terminale sessioni barra laterale semplice sviluppo concentrato", section: .appearance, sub: 7),
    SettingsItem(id: "localModels", title: L("Modelli di Arc"), detail: L("Arc Light, Medium e Heavy rispondono senza internet: modello, file, contesto e stato."), keywords: L("light medium heavy locale offline qwen modello quantizzazione contesto slot percorso scarica"), section: .models, sub: 0),
    SettingsItem(id: "modelSearch", title: L("Trova altri modelli"), detail: L("Aggiungi file modello…"), keywords: "hugging face gguf import file model search cerca aggiungi", section: .models, sub: 0),
    SettingsItem(id: "cloud", title: L("Modelli cloud"), detail: L("Chiavi, budget giornaliero e registro di ciò che esce dal Mac."), keywords: "fornitori providers cloud anthropic openai xai grok claude gpt chiave budget", section: .models, sub: 1),
    SettingsItem(id: "projects", title: L("Progetti locali"), detail: L("Stato, controlli e anteprima delle cartelle su cui lavora Arc."), keywords: "progetti cartelle anteprima", section: .projects, sub: 0),
    SettingsItem(id: "connectors", title: L("Connettori"), detail: L("I servizi da cui Arc legge."), keywords: "connettori servizi github google calendario posta", section: .connections, sub: 0),
    SettingsItem(id: "apps", title: L("App collegate"), detail: L("Le app e gli editor che possono usare Arc."), keywords: "mcp acp editor app collegate zed", section: .connections, sub: 1),
    SettingsItem(id: "memory", title: L("Memoria"), detail: L("Cosa Arc ricorda di te: leggi, correggi, togli."), keywords: "memoria ricorda profilo personale", section: .memory, sub: 0),
    SettingsItem(id: "backup", title: L("Copia di sicurezza"), detail: L("Chat, progetti e impostazioni in un archivio cifrato."), keywords: "backup copia sicurezza archivio", section: .memory, sub: 1),
    SettingsItem(id: "restore", title: L("Ripristina una copia"), detail: L("Riporta chat, progetti, memoria e impostazioni come in una copia. Quello che c’è adesso va da parte, non si cancella."), keywords: L("ripristina copia backup archivio recupera chiave"), section: .memory, sub: 1),
    SettingsItem(id: "verify", title: L("Verifica Earendel"), detail: L("Prova chat, modelli e servizi e scrive un rapporto."), keywords: "verifica test controllo rapporto", section: .diagnostics, sub: 0),
    SettingsItem(id: "export", title: L("Diagnostica runtime"), detail: L("Le ultime 24 ore in un archivio, senza conversazioni."), keywords: "diagnostica log esporta errori", section: .diagnostics, sub: 1),
    SettingsItem(id: "onePlan", title: L("Sviluppo con un piano per giro"), detail: L("Il motore precedente: tutto il progetto in un piano a ogni giro."), keywords: "motore piano revisione sviluppo", section: .advanced, sub: 0),
    SettingsItem(id: "settingsExport", title: L("Esporta le impostazioni"), detail: L("Un file da usare su un altro Mac. Mai chiavi né password."), keywords: L("esporta salva file"), section: .general, sub: 0),
    SettingsItem(id: "settingsImport", title: L("Importa le impostazioni"), detail: L("Da un file esportato da Earendel."), keywords: L("importa carica file"), section: .general, sub: 0),
    SettingsItem(id: "settingsReset", title: L("Ripristina i predefiniti"), detail: L("Torna alle scelte iniziali di questa finestra."), keywords: "ripristina reset predefiniti azzera", section: .general, sub: 0),
] + arcSettingsItems

func settingsItem(_ id: String) -> SettingsItem {
    settingsIndex.first { $0.id == id } ?? SettingsItem(id: id, title: id, detail: "", keywords: "", section: .general, sub: 0)
}

/// Lower case, no accents: "Attività" finds "attivita".
func settingsFold(_ text: String) -> String {
    text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "it_IT"))
}

/// The rows whose words hold every word of `query`, best first: a title that starts with the
/// query, then titles that contain it, then titles with more of its words, each in page order.
func searchSettings(_ query: String) -> [SettingsItem] {
    let words = settingsFold(query).split(whereSeparator: { $0 == " " || $0 == "›" }).map(String.init)
    guard !words.isEmpty else { return [] }
    let whole = settingsFold(query.trimmingCharacters(in: .whitespaces))
    let found = settingsIndex.filter { item in
        let text = settingsFold([item.title, item.detail, item.keywords, item.section.title, item.section.subsections[item.sub]].joined(separator: " "))
        return words.allSatisfy(text.contains)
    }
    // The whole query at the start of a title, then inside it, then by how many words the title holds.
    func rank(_ item: SettingsItem) -> (Int, Int) {
        let title = settingsFold(item.title)
        return (title.hasPrefix(whole) ? 0 : title.contains(whole) ? 1 : 2, -words.filter(title.contains).count)
    }
    return found.enumerated().sorted { a, b in
        let (x, y) = (rank(a.element), rank(b.element))
        return (x.0, x.1, a.offset) < (y.0, y.1, b.offset)
    }.map(\.element)
}

// MARK: - Export, import, reset

/// The app's own preferences that Esporta writes and Importa reads, with their type. Never keys,
/// tokens or cloud secrets (those live in the Keychain), never the avatar's image file.
enum SettingsArchive {
    enum Kind { case string, bool, number, strings, map }
    static let keys: [String: Kind] = [
        "EarendelArcAvatar": .string, "EarendelPersonAvatar": .string, "EarendelPersonName": .string, "EarendelPersonInitials": .string,
        "chatLocale": .string, "notifyWhenArcFinishes": .bool, "keepMacAwakeWhileArcWorks": .bool,
        "EarendelViewMode": .string, "EarendelAppearance": .string, "EarendelRightColumn": .bool, "EarendelWebSidebar": .bool,
        "EarendelSessionsHidden": .bool, "EarendelSidebarWidth": .number, "EarendelPanelWidth": .number,
        "EarendelSessionGrouping": .string, "EarendelSessionOrder": .string, "EarendelSessionState": .string, "EarendelSessionArchived": .bool,
        // Impostazioni › Aspetto (AppearanceSettings.archiveKeys; the theme is EarendelAppearance above).
        "EarendelAccent": .string, "EarendelTheme": .string, "EarendelInterfaceFont": .string, "EarendelInterfaceScale": .number, "EarendelChatTextSize": .number, "EarendelCodeFont": .string,
        "EarendelCodeSize": .number, "EarendelLineSpacing": .string, "EarendelDensity": .string, "EarendelChatWidth": .string,
        "EarendelReasoningOpen": .bool, "EarendelReduceMotion": .bool, "EarendelToolView": .string, "EarendelDiffView": .string,
        "EarendelComposerStyle": .string, "EarendelTranscriptView": .string,
        // La presentazione (OnboardingStore; name, language, accent and theme are above).
        "EarendelCallName": .string, "EarendelAbout": .string, "EarendelProjectsFolder": .string,
        "EarendelVoiceReadAloud": .bool, "EarendelVoiceDictation": .bool,
    ].merging(arcArchiveKeys) { a, _ in a }
    /// Notifiche, Scorciatoie, Sessioni, Spazio di lavoro, Voce (ai/settings-complete). The host's
    /// choices travel as `arc` (arc-settings.json, ArcHostSettings). The terminal's variables never
    /// travel: a file from elsewhere must not choose what the person's shell runs.
    static let arcArchiveKeys: [String: Kind] = Dictionary(uniqueKeysWithValues: ArcNotice.allCases.map { ($0.key, Kind.bool) }).merging([
        AppShortcuts.key: .map, SessionSettings.archiveDaysKey: .number, SessionSettings.projectsFolderKey: .string,
        WorkspaceSettings.folderKey: .string, WorkspaceSettings.rootsKey: .strings, WorkspaceSettings.excludesKey: .strings,
        VoiceSettings.dictationKey: .bool, VoiceSettings.languageKey: .string, VoiceSettings.readAloudKey: .bool, VoiceSettings.voiceKey: .string,
        VoiceSettings.maxSecondsKey: .number,
    ]) { a, _ in a }
    static let format = L("earendel-impostazioni")

    /// The JSON file: `{"format", "version": 1, "settings": {...}, "one_plan_per_round": Bool}`.
    static func export(_ defaults: UserDefaults, engine: DeveloperEngineSetting, host: URL = ArcHostSettings.defaultURL) -> Data {
        var settings: [String: Any] = [:]
        for key in keys.keys.sorted() { if let value = defaults.object(forKey: key) { settings[key] = value } }
        let value: [String: Any] = ["format": format, "version": 1, "settings": settings, "one_plan_per_round": engine.onePlanPerRound,
                                    "arc": ArcHostSettings(url: host).json]
        return (try? JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])) ?? Data()
    }

    enum ImportResult: Equatable {
        case applied(Int)
        case refused(String)
    }

    /// Applies the listed keys with the right type; anything else in the file is left out.
    static func apply(_ data: Data, to defaults: UserDefaults, engine: DeveloperEngineSetting, host: URL = ArcHostSettings.defaultURL) -> ImportResult {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any], value["format"] as? String == format,
              let settings = value["settings"] as? [String: Any] else {
            return .refused(L("Questo file non è un’esportazione delle impostazioni di Earendel."))
        }
        var applied = 0
        for (key, raw) in settings {
            guard let kind = keys[key] else { continue }
            switch (kind, raw) {
            case (.string, let text as String) where text.count <= 1000: defaults.set(text, forKey: key)
            case (.strings, let list as [String]) where list.count <= 50 && list.allSatisfy({ $0.count <= 1000 }): defaults.set(list, forKey: key)
            case (.map, let map as [String: String]) where map.count <= 100 && map.allSatisfy({ $0.key.count <= 64 && $0.value.count <= 64 }): defaults.set(map, forKey: key)
            case (.bool, let number as NSNumber) where CFGetTypeID(number) == CFBooleanGetTypeID(): defaults.set(number.boolValue, forKey: key)
            case (.number, let number as NSNumber) where CFGetTypeID(number) != CFBooleanGetTypeID() && number.doubleValue.isFinite: defaults.set(number.doubleValue, forKey: key)
            default: continue
            }
            applied += 1
        }
        if let plan = value["one_plan_per_round"] as? Bool, plan != engine.onePlanPerRound, engine.save(onePlanPerRound: plan) { applied += 1 }
        // The host's choices: read with the same checks as the file itself, then saved whole.
        if let arc = value["arc"] as? [String: Any] {
            var chosen = ArcHostSettings(arc)
            // «Consenti sempre» stays this Mac's: a file never adds commands to it.
            chosen.allowCommands = ArcHostSettings(url: host).allowCommands
            if chosen.save(to: host) { applied += chosen.json.count }
        }
        return .applied(applied)
    }

    /// Back to the first choices: the listed keys and the project engine.
    static func reset(_ defaults: UserDefaults, engine: DeveloperEngineSetting, host: URL = ArcHostSettings.defaultURL, keepAllowedCommands: Bool = true) {
        keys.keys.forEach(defaults.removeObject(forKey:))
        if FileManager.default.fileExists(atPath: host.path) {
            var fresh = ArcHostSettings()
            if keepAllowedCommands { fresh.allowCommands = ArcHostSettings(url: host).allowCommands }
            _ = fresh.save(to: host)
        }
        defaults.removeObject(forKey: SettingsSection.lastKey)
        if engine.onePlanPerRound { _ = engine.save(onePlanPerRound: false) }
    }
}

// MARK: - Sections added by ai/settings-complete (SettingsArcPages.swift builds their pages)

struct ArcSectionInfo {
    var title: String
    var symbol: String
    var summary: String
    var subsections: [String]
}

func arcSection(_ section: SettingsSection) -> ArcSectionInfo {
    switch section {
    case .notifications: return ArcSectionInfo(title: L("Notifiche"), symbol: "bell", summary: L("Quando macOS ti avvisa di cosa fa Arc, una scelta per tipo."), subsections: [L("Notifiche di macOS"), L("Per tipo")])
    case .shortcuts: return ArcSectionInfo(title: L("Scorciatoie"), symbol: "keyboard", summary: L("Tutte le scorciatoie da tastiera di Earendel. Fai clic su una e premi la nuova combinazione."), subsections: [L("Scorciatoie")])
    case .chat: return ArcSectionInfo(title: "Chat", symbol: "bubble.left.and.bubble.right", summary: L("Come risponde Arc e che ora è per lui."), subsections: [L("Personalità"), L("Fuso orario")])
    case .sessions: return ArcSectionInfo(title: L("Sessioni"), symbol: "tray.full", summary: L("Archivio delle chat e cartella dei progetti nuovi."), subsections: [L("Archiviazione"), L("Archiviate"), L("Progetti nuovi")])
    case .workspace: return ArcSectionInfo(title: L("Spazio di lavoro"), symbol: "terminal", summary: L("Le cartelle in cui lavori e il terminale di Earendel."), subsections: [L("Cartella di lavoro"), "Repository", L("Terminale")])
    case .security: return ArcSectionInfo(title: L("Sicurezza"), symbol: "lock.shield", summary: L("Cosa Arc può fare da solo e cosa vede il modello."), subsections: [L("Comandi di Arc"), L("Segreti")])
    case .voice: return ArcSectionInfo(title: L("Voce"), symbol: "waveform", summary: L("Dettatura e lettura ad alta voce, sul Mac."), subsections: [L("Dettatura"), L("Lettura ad alta voce")])
    default: return ArcSectionInfo(title: section.rawValue, symbol: "gearshape", summary: "", subsections: [""])
    }
}

let arcSettingsItems: [SettingsItem] = [
    SettingsItem(id: "notify", title: L("Notifiche di Earendel"), detail: L("Spento, nessuna notifica di Arc. Acceso, quelle scelte qui sotto."), keywords: L("notifiche avvisi macos fine lavoro"), section: .notifications, sub: 0),
    SettingsItem(id: "testNotice", title: L("Prova notifica"), detail: L("Ne manda una adesso, per vedere come arriva."), keywords: "prova test notifica permesso", section: .notifications, sub: 0),
    SettingsItem(id: "notice.approval", title: L("Approvazione richiesta"), detail: L("Un comando di Arc o una modifica a un servizio collegato aspetta il tuo sì: la carta compare nella sua chat."), keywords: "approvazione conferma connettore permesso", section: .notifications, sub: 1),
    SettingsItem(id: "notice.needsAnswer", title: L("Arc ha bisogno di una risposta"), detail: L("Un progetto aspetta che rispondi alle sue domande."), keywords: "domanda risposta chiarimento attesa", section: .notifications, sub: 1),
    SettingsItem(id: "notice.replyReady", title: L("Risposta pronta"), detail: L("Arc ha risposto a una richiesta di lavoro."), keywords: "risposta pronta finita", section: .notifications, sub: 1),
    SettingsItem(id: "notice.failed", title: L("Lavoro non riuscito"), detail: L("Arc si è fermato senza consegnare."), keywords: L("errore fallito non riuscito"), section: .notifications, sub: 1),
    SettingsItem(id: "notice.background", title: L("Lavoro in background finito"), detail: L("Un progetto consegnato o un modello appena scaricato e pronto."), keywords: L("background progetto consegnato modello scaricato pronto"), section: .notifications, sub: 1),
    SettingsItem(id: "shortcutSearch", title: L("Cerca una scorciatoia"), detail: L("Per nome o per combinazione."), keywords: "scorciatoie tastiera tasti cerca", section: .shortcuts, sub: 0),
    SettingsItem(id: "shortcutsReset", title: L("Ripristina tutte le scorciatoie"), detail: L("Tornano le combinazioni iniziali; Quick Entry ha la sua."), keywords: "ripristina scorciatoie tastiera predefinite", section: .shortcuts, sub: 0),
    SettingsItem(id: "personality", title: L("Personalità di Arc"), detail: L("Il tono delle risposte, in chat e nei lavori."), keywords: L("personalità tono stile carattere conciso caloroso"), section: .chat, sub: 0),
    SettingsItem(id: "timeZone", title: L("Fuso orario"), detail: L("Che ora è per Arc. Di solito quello del Mac."), keywords: L("fuso orario ora data zona"), section: .chat, sub: 1),
    SettingsItem(id: "autoArchive", title: L("Archivia le chat inattive"), detail: L("Dopo questi giorni senza messaggi. Le fissate mai."), keywords: "archivia automatico inattive vecchie pulizia", section: .sessions, sub: 0),
    SettingsItem(id: "archived", title: L("Chat archiviate"), detail: L("Ripristina per riportarle tra le sessioni."), keywords: "archiviate archivio ripristina", section: .sessions, sub: 1),
    SettingsItem(id: "projectsFolder", title: L("Cartella dei progetti nuovi"), detail: L("Dove si apre la scelta della cartella quando importi un progetto."), keywords: L("cartella progetti nuovi importa predefinita"), section: .sessions, sub: 2),
    SettingsItem(id: "workFolder", title: L("Cartella di lavoro"), detail: L("Dove si apre il terminale quando non c’è un progetto."), keywords: L("cartella lavoro predefinita terminale"), section: .workspace, sub: 0),
    SettingsItem(id: "repoRoots", title: L("Cerca repository in"), detail: L("Le cartelle in cui Earendel cerca i repository git."), keywords: "git repository cerca cartelle radici", section: .workspace, sub: 1),
    SettingsItem(id: "repoExcludes", title: L("Escludi"), detail: L("Nomi di cartelle da saltare, separati da virgole."), keywords: "escludi esclusioni node_modules", section: .workspace, sub: 1),
    SettingsItem(id: "repoList", title: L("Repository trovati"), detail: L("Fai clic su Importa per farne un progetto di Arc."), keywords: "repository trovati importa", section: .workspace, sub: 1),
    SettingsItem(id: "terminalFont", title: L("Carattere del terminale"), detail: L("Con i simboli dei prompt (Nerd Font): quello incluso o uno installato sul Mac."), keywords: "carattere font terminale prompt nerd powerline simboli zsh", section: .workspace, sub: 2),
    SettingsItem(id: "terminalEnv", title: L("Variabili del terminale"), detail: L("Una per riga, NOME=valore. Mai chiavi o password."), keywords: "variabili ambiente env terminale shell", section: .workspace, sub: 2),
    SettingsItem(id: "commandPolicy", title: L("Comandi di Arc"), detail: L("In chat Arc esegue i comandi nel suo spazio isolato, senza rete, e solo i programmi permessi. Nei lavori su un progetto vale il livello del terminale scelto qui sotto."), keywords: "approvazione comandi sandbox sicurezza permessi", section: .security, sub: 0),
    SettingsItem(id: "terminalLevel", title: L("Terminale di Arc"), detail: L("Quanto è aperto il terminale in cui Arc lavora a un progetto. Aperto (predefinito): il tuo terminale del Mac, con i tuoi programmi, la rete e le tue cartelle; i comandi di Arc possono fare quello che può il tuo terminale. Se manca uno strumento, Arc ti chiede se scaricarlo. Protetto: un terminale nella cartella del progetto, chiuso verso l’esterno (in rete raggiunge solo i registri ufficiali dei pacchetti per pip, npm e cargo; niente fuori dal progetto). Chiedi: come Protetto, e per uscire chiede il tuo sì, un comando alla volta."), keywords: "terminale livello protetto chiedi aperto sandbox rete cartelle shell comandi", section: .security, sub: 0),
    SettingsItem(id: "approvalMode", title: L("Approvazione dei comandi"), detail: L("Quando Arc chiede il tuo sì prima di eseguire un comando. Rischiosi: cancella, sposta o sovrascrive file."), keywords: "approvazione comandi conferma rischiosi sempre mai sandbox rm", section: .security, sub: 0),
    SettingsItem(id: "allowedCommands", title: L("Comandi sempre permessi"), detail: L("Quelli per cui hai scelto «Consenti sempre». Togline uno per farlo chiedere di nuovo."), keywords: "permessi sempre consenti allowlist comandi", section: .security, sub: 0),
    SettingsItem(id: "approvalTimeout", title: L("Attesa dell’approvazione"), detail: L("Quanto aspetta un comando o una modifica a un servizio collegato prima di valere come no."), keywords: "approvazione attesa timeout scadenza conferma", section: .security, sub: 0),
    SettingsItem(id: "redactSecrets", title: L("Oscura i segreti"), detail: L("Chiavi, token e password nei testi diventano [segreto] prima di arrivare al modello cloud."), keywords: "segreti oscura chiavi token password privacy", section: .security, sub: 1),
    SettingsItem(id: "customEndpoint", title: L("Endpoint personalizzati"), detail: L("Un server compatibile con OpenAI: LM Studio sul Mac o un proxy della tua azienda."), keywords: "endpoint personalizzato openai compatibile lm studio server proxy indirizzo", section: .models, sub: 1),
    SettingsItem(id: "accounts", title: L("Account con abbonamento"), detail: L("ChatGPT con il tuo piano; Anthropic e xAI solo con la chiave API, con il motivo."), keywords: "account abbonamento chatgpt openai plus pro accedi anthropic claude xai grok", section: .models, sub: 1),
    SettingsItem(id: "fallbackModel", title: L("Modello di riserva"), detail: L("Risponde quando un modello cloud non può: senza rete, budget finito, servizio fermo."), keywords: L("riserva fallback modello principale non risponde"), section: .models, sub: 3),
    SettingsItem(id: "maxHelpers", title: L("Sotto-agenti in parallelo"), detail: L("Quanti sotto-agenti di Arc lavorano insieme. La memoria del Mac può permetterne meno."), keywords: "sotto-agenti sottoagenti subagenti paralleli delega", section: .models, sub: 2),
    SettingsItem(id: "helperEffort", title: L("Quanto pensa un sotto-agente"), detail: L("Quanto pensa un sotto-agente prima di agire. Profondo è più lento."), keywords: "sotto-agenti sottoagenti ragionamento sforzo pensiero subagenti", section: .models, sub: 2),
    SettingsItem(id: "dictationShortcut", title: L("Scorciatoia della dettatura"), detail: L("In Quick Entry: avvia e ferma la dettatura."), keywords: "dettatura scorciatoia microfono", section: .voice, sub: 0),
    SettingsItem(id: "voiceLanguage", title: L("Lingua della dettatura"), detail: L("Automatica riconosce da sola italiano e inglese."), keywords: "lingua dettatura whisper italiano inglese", section: .voice, sub: 0),
    SettingsItem(id: "voiceMax", title: L("Durata massima della registrazione"), detail: L("Poi la dettatura si ferma da sola."), keywords: "durata registrazione massima secondi", section: .voice, sub: 0),
    SettingsItem(id: "readAloud", title: L("Leggi le risposte ad alta voce"), detail: L("Arc legge ogni risposta appena arriva."), keywords: "leggi alta voce sintesi kokoro", section: .voice, sub: 1),
    SettingsItem(id: "voiceName", title: L("Voce"), detail: L("La voce di Kokoro che legge le risposte."), keywords: "voce kokoro sara nicola", section: .voice, sub: 1),
] + ArcHostSettings.jobModels.map { model in
    SettingsItem(id: "jobThinking." + model.id, title: model.slot, detail: L("Quanto pensa Arc mentre lavora con questo modello. Automatico segue le regole misurate; nella chat puoi sceglierlo per un lavoro."),
                 keywords: "ragionamento pensa lavori lavoro progetto livello automatico profondo massimo", section: .models, sub: 2)
} + ArcHostSettings.limits.map { limit in
    SettingsItem(id: "limit." + limit.key, title: limit.title, detail: L("Da \(limit.range.lowerBound) a \(limit.range.upperBound). Di solito \(limit.standard)."),
                 keywords: ArcHostSettings.helperKeys.contains(limit.key) ? "sotto-agenti sottoagenti subagenti passi tempo minuti" : "limiti passi tentativi lettura comandi",
                 section: ArcHostSettings.helperKeys.contains(limit.key) ? .models : .advanced, sub: ArcHostSettings.helperKeys.contains(limit.key) ? 2 : 1)
}.filter { $0.id != "limit.max_helpers" }

// MARK: - «Questo Mac» (Fornitori › Arc, final26 point 46)

/// The engine's `GET /earendel/machine` in words: the Mac's memory, what all models together may
/// take, what is free now and what the loaded models take. «Libera adesso» is the engine's own
/// reading (memory.rs: the counters its budget uses), less what the loaded models take back.
struct MachineInfo: Equatable {
    var memoryGB: Double?
    var budgetGB: Double?
    var availableGB: Double?
    var usedGB: Double
    var loaded: [(label: String, gb: Double)]
    /// «llama.cpp b11960»: the engine inside the app.
    var runtime: String?
    /// Levels given another file by «Usa per» (role → its path).
    var changed: [String: String]
    /// Free space on the disk that holds the models.
    var diskFreeGB: Double?
    var swapUsedGB: Double?
    var swapTotalGB: Double?
    /// The engine's verdict (memory.rs `swap_almost_full`): the page warns, the engine counts only
    /// vm_stat's pages as free.
    var swapAlmostFull: Bool

    static let footnote = L("«Libera adesso» viene dagli stessi contatori di macOS che usa il motore per decidere cosa caricare, tolto quello che i modelli caricati riprendono alla prossima richiesta.")

    static func == (a: MachineInfo, b: MachineInfo) -> Bool {
        a.memoryGB == b.memoryGB && a.budgetGB == b.budgetGB && a.availableGB == b.availableGB && a.usedGB == b.usedGB && a.loaded.map(\.label) == b.loaded.map(\.label)
            && a.loaded.map(\.gb) == b.loaded.map(\.gb) && a.runtime == b.runtime && a.changed == b.changed && a.diskFreeGB == b.diskFreeGB
            && a.swapUsedGB == b.swapUsedGB && a.swapTotalGB == b.swapTotalGB && a.swapAlmostFull == b.swapAlmostFull
    }

    init?(_ value: [String: Any]?) {
        guard let value, value["roles"] != nil || value["memory_gb"] != nil else { return nil }
        memoryGB = (value["memory_gb"] as? NSNumber)?.doubleValue
        budgetGB = (value["budget_gb"] as? NSNumber)?.doubleValue
        availableGB = (value["available_gb"] as? NSNumber)?.doubleValue
        usedGB = (value["used_gb"] as? NSNumber)?.doubleValue ?? 0
        loaded = (value["loaded"] as? [[String: Any]] ?? []).compactMap { row in
            guard let label = row["label"] as? String else { return nil }
            return (engineLabel(label), (row["gb"] as? NSNumber)?.doubleValue ?? 0)
        }
        runtime = value["runtime"] as? String
        diskFreeGB = (value["disk_free_gb"] as? NSNumber)?.doubleValue
        changed = Dictionary((value["roles"] as? [[String: Any]] ?? []).compactMap { row in
            guard let role = row["role"] as? String, let file = row["file"] as? String, !file.isEmpty else { return nil }
            return (role, file)
        }, uniquingKeysWith: { a, _ in a })
        swapUsedGB = (value["swap_used_gb"] as? NSNumber)?.doubleValue
        swapTotalGB = (value["swap_total_gb"] as? NSNumber)?.doubleValue
        swapAlmostFull = value["swap_almost_full"] as? Bool ?? false
    }

    /// «Questo Mac» on one line: (symbol, what it says).
    var facts: [(String, String)] {
        var out: [(String, String)] = []
        if let memoryGB { out.append(("memorychip", Self.gb(memoryGB) + L(" di memoria"))) }
        out.append(("square.stack.3d.up", loaded.isEmpty ? L("Nessun modello caricato") : L("In uso dai modelli ") + Self.gb(usedGB)))
        if let freeGB { out.append(("gauge.with.dots.needle.33percent", L("Libera adesso ") + Self.gb(freeGB))) }
        if let diskFreeGB { out.append(("internaldrive", L("Disco libero ") + Self.gb(diskFreeGB))) }
        return out
    }

    /// Free beside the loaded models: never, with them, more than the Mac (an older engine sent the
    /// raw reading, which counts the files of models macOS paged out).
    var freeGB: Double? {
        guard let availableGB else { return nil }
        guard let memoryGB else { return availableGB }
        return min(availableGB, max(memoryGB - usedGB, 0))
    }

    /// Said in orange on «Questo Mac» when swap is almost full.
    var warning: String? {
        guard swapAlmostFull else { return nil }
        var amount = ""
        if let used = swapUsedGB {
            amount = L(" macOS ne usa ") + Self.gb(used)
            if let total = swapTotalGB { amount += L(" su ") + Self.gb(total).replacingOccurrences(of: " GB", with: "") }
            amount += "."
        }
        return L("Swap quasi pieno:") + amount + L(" Il Mac rallenta; chiudi qualche app o un modello.")
    }

    static func gb(_ value: Double) -> String { L10n.number(value, digits: 1) + " GB" }

    /// The rows of «Questo Mac»: (title, what it says).
    var rows: [(String, String)] {
        var out: [(String, String)] = []
        if let memoryGB { out.append((L("Memoria unificata"), Self.gb(memoryGB))) }
        if let budgetGB { out.append((L("Per i modelli di Arc"), L("Fino a \(Self.gb(budgetGB)) insieme: il resto resta a macOS e alle tue app."))) }
        if let freeGB { out.append((L("Libera adesso"), Self.gb(freeGB))) }
        out.append((L("In uso dai modelli"), loaded.isEmpty ? L("Nessun modello caricato.") : Self.gb(usedGB) + ": " + loaded.map { "\($0.label) \(Self.gb($0.gb))" }.joined(separator: ", ")))
        return out
    }
}

/// One model of the engine's verified catalog (`GET /earendel/models/catalog`), with its badges.
/// What «Usa per» (and «Torna al modello di Arc») says after the engine's answer: the level
/// changes at once when it is free, after the running job or turn otherwise; an engine that does
/// not say (`applied` missing) applies the saved choice at the next start.
func levelChangeText(_ answer: [String: Any]?, level: String, model: String?) -> String {
    let what = model.map { L("Arc \(level) usa \($0)") } ?? L("Arc \(level) torna al modello di Arc")
    switch answer?["applied"] as? Bool {
    case true?: return what + L(" da ora.")
    case false?: return what + L(": si applica appena finisce il lavoro in corso.")
    case nil: return what + L(" dal prossimo avvio di Earendel.")
    }
}

/// The level a catalog model is for, from the catalog's own data: the one rule, checked in
/// SettingsCheck. Under 10 GB it answers fast: Light. A mixture of experts (a few billion active per
/// word, «35B-A3B», «esperti misti») or a model made for code: Heavy, Arc's coding level. The dense
/// rest reasons at length: Medium.
func arcTier(sizeBytes: Int64, params: String, name: String) -> String {
    if sizeBytes > 0 && sizeBytes < 10_000_000_000 { return "light" }
    let lower = (name + " " + params).lowercased()
    let experts = lower.contains("attivi") || lower.contains("esperti") || name.range(of: "[0-9]B-A[0-9]+B", options: .regularExpression) != nil
    return experts || lower.contains("coder") || lower.contains("coding") ? "heavy" : "medium"
}

/// «Light», «Medium», «Heavy».
func levelName(_ role: String) -> String { ["light": "Light", "medium": "Medium", "heavy": "Heavy"][role] ?? role }

/// A tier group's header: the range of its models' sizes, «5,0–6,1 GB».
func tierSizeRange(_ offers: [ModelOffer]) -> String {
    let sizes = offers.map(\.size).filter { $0 > 0 }
    guard let low = sizes.min(), let high = sizes.max() else { return "" }
    let lowText = MachineInfo.gb(Double(low) / 1e9)
    return low == high ? lowText : lowText.replacingOccurrences(of: " GB", with: "") + "–" + MachineInfo.gb(Double(high) / 1e9)
}

/// One model of the engine's catalog as this Mac would run it (`choices` of `/earendel/models/catalog`,
/// catalog.rs `choices`): most capable first, with its quantisation, the window it gets here, the memory and
/// disk it costs, whether Arc Light fits beside it, and whether it is this Mac's default.
struct ModelChoice: Equatable {
    var title: String
    var role: String
    var quant: String
    var window: Int
    var gb: Double
    var diskBytes: Int64?
    var file: String?
    var fits: Bool
    var lightBeside: Bool
    var isDefault: Bool

    init?(_ v: [String: Any]) {
        guard let title = v["title"] as? String, let role = v["role"] as? String else { return nil }
        self.title = title
        self.role = role
        quant = v["quant"] as? String ?? ""
        window = (v["window"] as? NSNumber)?.intValue ?? 0
        gb = (v["gb"] as? NSNumber)?.doubleValue ?? 0
        diskBytes = (v["disk_bytes"] as? NSNumber)?.int64Value
        file = v["file"] as? String
        fits = v["fits"] as? Bool ?? false
        lightBeside = v["light_beside"] as? Bool ?? false
        isDefault = v["default"] as? Bool ?? false
    }

    static func list(_ value: [String: Any]?) -> [ModelChoice] {
        (value?["choices"] as? [[String: Any]] ?? []).compactMap(ModelChoice.init)
    }

    /// «Q8_0 · contesto 256K · 38,8 GB di memoria · 27,8 GB su disco · Arc Light accanto».
    var facts: String {
        var out = [quant, L("contesto \(window / 1024)K"), L("\(MachineInfo.gb(gb)) di memoria")].filter { !$0.isEmpty }
        if let disk = diskBytes { out.append(L("\(L10n.size(disk)) su disco")) }
        if fits && role != "light" { out.append(lightBeside ? L("Arc Light accanto") : L("da solo, senza Arc Light")) }
        return out.joined(separator: " · ")
    }
}

struct ModelOffer: Equatable {
    let estimatedGB: Double?
    let referenceWindow: Int?
    let quant: String?
    var role: String
    var name: String
    var about: String
    var file: String
    var size: Int64
    var license: String
    var params: String
    var fits: Bool?
    var badges: [String]
    var source: String
    /// Downloaded and verified on this Mac (offer_downloads.rs), with its files for «Usa per».
    var installed: Bool
    var path: String?
    var mmprojPath: String?
    var embeddedMTP: Bool
    var inUse: Bool
    /// The level whose own model this is, on the Mac in Arc's file (offers.rs `arc`): nothing to download.
    var arcLevel: String?
    /// downloading, verifying, failed, cancelled, installed; done and total bytes.
    struct Transfer: Equatable {
        let state: String
        let done: Int64
        let total: Int64
        let error: String?
    }
    var download: Transfer?
    /// The level using it now (`arc_level`, or the level whose file it is in Questo Mac's roles),
    /// set by the page; nil when no level uses it.
    var usedBy: String?

    /// Its group on the page and the level its action gives it: the level the engine's catalog
    /// offers it for (offers.rs `role`). Prova guidata 2026-11-27: guessed from its size and
    /// «esperti misti» ([`arcTier`]), Gemma 4 26B-A4B, Arc Medium's model, sat under Heavy.
    var tier: String { role }


    init?(_ value: [String: Any]) {
        guard let role = value["role"] as? String, ["light", "medium", "heavy"].contains(role), let name = value["name"] as? String,
              let file = value["file"] as? String else { return nil }
        self.role = role
        self.name = name
        estimatedGB = (value["need_gb"] as? NSNumber)?.doubleValue
        referenceWindow = (value["context"] as? NSNumber)?.intValue
        quant = value["quant"] as? String
        about = value["about"] as? String ?? ""
        self.file = file
        size = (value["size_bytes"] as? NSNumber)?.int64Value ?? 0
        license = (value["license"] as? String ?? "").uppercased().replacingOccurrences(of: "APACHE-2.0", with: "Apache 2.0")
        params = value["params"] as? String ?? ""
        fits = value["fits"] as? Bool
        badges = value["badges"] as? [String] ?? []
        source = value["source"] as? String ?? ""
        installed = value["installed"] as? Bool ?? false
        path = value["path"] as? String
        mmprojPath = value["mmproj_path"] as? String
        embeddedMTP = value["mtp"] as? Bool ?? false
        inUse = value["in_use"] as? Bool ?? false
        arcLevel = value["arc_level"] as? String
        download = (value["download"] as? [String: Any]).map { d in
            Transfer(state: d["state"] as? String ?? "", done: (d["done"] as? NSNumber)?.int64Value ?? 0, total: (d["total"] as? NSNumber)?.int64Value ?? 0, error: d["error"] as? String)
        }
    }

    func assignment(to role: String) -> [String: Any]? {
        guard let path else { return nil }
        var body: [String: Any] = ["role": role, "gguf": path]
        if let mmprojPath { body["mmproj"] = mmprojPath }
        if embeddedMTP { body["mtp"] = true }
        return body
    }

    var downloading: Bool { ["downloading", "verifying"].contains(download?.state ?? "") }

    /// What the row says on the right: in use, ready, the download's percent, or its error.
    var stateText: String {
        if inUse { return L("In uso come \(levelName(usedBy ?? arcLevel ?? tier))") }
        if let level = arcLevel { return L("Già sul Mac · Arc ") + levelName(level) }
        if installed { return L("Scaricato e verificato") }
        if let d = download {
            switch d.state {
            case "verifying": return L("Verifica e installazione dei file scaricati…")
            case "downloading": return L10n.downloadPercent(done: d.done, total: d.total).map { L("Scarico… \($0)%") } ?? L("Scarico…")
            case "failed": return L("Non riuscito: ") + (d.error ?? "")
            case "cancelled": return L("Annullato")
            default: break
            }
        }
        return fits == false ? L("Troppo grande") : fits == true ? L("Ci sta") : ""
    }

    var roleTitle: String { ["light": "Light", "medium": "Medium", "heavy": "Heavy"][role] ?? role }

    var recommended: Bool { badges.contains("Consigliato") }

    /// The badges under the row, coloured: green when it fits, red when it does not, the facts
    /// quiet; «Consigliato» goes beside the name. The licence is the last fact.
    var toned: [(String, SettingsTone, String?)] {
        var out: [(String, SettingsTone, String?)] = badges.filter { $0 != "Consigliato" }.map { badge in
            switch badge {
            case "Ci sta sul tuo Mac": return (catalogText(badge), .good, "checkmark.circle")
            case "Troppo grande per questo Mac": return (catalogText(badge), .warning, "exclamationmark.triangle")
            default: return (catalogText(badge), .neutral, nil)
            }
        }
        if !license.isEmpty { out.append((license, .neutral, nil)) }
        return out
    }

    /// The level its action gives it: Arc's own model goes back to its level, any other to its tier.
    var target: String { arcLevel ?? tier }

    /// The one action's title, naming its effect: «Usa come Light», «Scarica e usa come Heavy»,
    /// «Annulla · 45 %»; nil when in use («In uso come Medium» is said instead).
    var actionTitle: String? {
        if inUse { return nil }
        if downloading, let d = download { return L10n.downloadPercent(done: d.done, total: d.total).map { L("Annulla · \($0) %") } ?? L("Annulla") }
        if installed || arcLevel != nil { return L("Usa come \(levelName(target))") }
        return L("Scarica e usa come \(levelName(target))")
    }

    static func list(_ value: [String: Any]?) -> [ModelOffer] {
        (value?["offers"] as? [[String: Any]] ?? []).compactMap(ModelOffer.init)
    }

    /// "Di Mistral: veloce… \n Ci sta sul tuo Mac · Contesto 256K pieno \n 6,1 GB · 8,9 miliardi · Apache 2.0"
    var detail: String {
        let facts = [L10n.size(size), params, license].filter { !$0.isEmpty }.joined(separator: " · ")
        return [catalogText(about), badges.map(catalogText).joined(separator: " · "), facts].filter { !$0.isEmpty }.joined(separator: "\n")
    }
}
