import Foundation

/// The first-start screen's state (design EAR-131-UX01, docs/design/setup-screen.md), kept apart
/// from AppKit so SetupCheck.swift can run it. Events are the `EARENDEL_SETUP` bodies setup-runner
/// emits: `stage`, `phase`, `message`, `detail`, `percent`, and on a model download the engine's
/// `model`, `label`, `done_bytes`, `total_bytes`.

enum SetupStepState: Equatable { case waiting, active, done, warning, failed }

struct SetupStep: Equatable {
    let id: String
    let title: String
    var state: SetupStepState = .waiting
}

/// One model download. Bytes and the percentage are the engine's measurements; speed and time
/// remaining are measured here from successive byte counts, because the engine sends neither.
struct DownloadProgress: Equatable {
    var name: String
    var done: Double?
    var total: Double?
    var percent: Double?
    var rate: Double?
    var remaining: Double?
    /// Bytes already on this Mac when the download (re)started: a resume after a quit or a failure.
    var resumedFrom: Double?

    /// "Arc Light · 3.200 di 6.550 MB"
    var amountText: String {
        guard let done else { return name }
        if let total, total > 0 { return L("\(name) · \(megabytes(done)) di \(megabytes(total)) MB") }
        return "\(name) · \(megabytes(done)) MB"
    }
    /// "48%", or empty when nothing was measured.
    var percentText: String { percent.map { "\(Int($0.rounded(.down)))%" } ?? "" }
    /// "21,3 MB/s · circa 3 min" (KB/s below 1 MB/s), or empty until two samples are apart.
    var paceText: String {
        var parts: [String] = []
        if let rate, rate > 0 {
            parts.append(rate < 1_000_000 ? "\(max(1, Int((rate / 1_000).rounded()))) KB/s" : "\(decimal(rate / 1_000_000, digits: 1)) MB/s")
        }
        if let remaining { parts.append(remainingText(remaining)) }
        return parts.joined(separator: " · ")
    }
}

/// Setup stages onto the five steps a person sees. The native build reports "nessun Docker" under
/// `docker`: that is still the check of this Mac. `ready` closes every step.
let setupStageStep: [String: String] = [
    "check": "mac", "docker": "mac", "ollama": "engine", "engine": "engine", "models": "models",
    "chat": "chat", "search": "search",
]

struct SetupState {
    static let steps = [("mac", L("Questo Mac")), ("engine", L("Motore AI")), ("models", L("Modelli")),
                        ("chat", L("La tua chat")), ("search", L("Ricerca web"))]

    var steps = Self.steps.map { SetupStep(id: $0.0, title: $0.1) }
    var heading = L("Prepariamo Earendel.")
    var detail = L("Controllo questo Mac.")
    var download: DownloadProgress?
    var error: String?
    var ready = false
    private var samples: [(time: Double, bytes: Double)] = []
    /// More than this within a second (or in the first line of a model) is the partial file read
    /// back from the disk, not the network: 500 MB/s is beyond a home connection.
    static let fromDisk = 500_000_000.0

    var current: Int? { steps.firstIndex { $0.state == .active || $0.state == .failed } }

    mutating func apply(_ event: [String: Any], now: Double) {
        let stage = event["stage"] as? String ?? ""
        let phase = event["phase"] as? String ?? "active"
        // The setup's lines are written in Italian; in English the known ones are translated here.
        let message = setupText((event["message"] as? String ?? "").trimmingCharacters(in: .whitespaces))
        let detail = setupText((event["detail"] as? String ?? "").trimmingCharacters(in: .whitespaces))
        if stage == "ready" {
            for index in steps.indices where steps[index].state != .warning { steps[index].state = .done }
            ready = true; download = nil; error = nil
            heading = message.isEmpty ? L("Earendel è pronto.") : message
            self.detail = L("Apro la finestra di lavoro.")
            return
        }
        if phase == "error" {
            // The engine's message is a heading ("Preparazione dei modelli interrotta."); its detail
            // says what happened and what to do. Setup's own failures carry only a message.
            fail(detail.isEmpty ? (message.isEmpty ? nil : message) : detail)
            return
        }
        guard let id = setupStageStep[stage], let index = steps.firstIndex(where: { $0.id == id }) else {
            if !message.isEmpty { self.detail = message }
            return
        }
        for earlier in steps.indices where earlier < index && steps[earlier].state != .warning {
            steps[earlier].state = .done
        }
        error = nil
        switch phase {
        case "done", "installed", "ready": steps[index].state = .done
        case "warning": steps[index].state = .warning
        default: steps[index].state = .active
        }
        if !message.isEmpty { heading = message }
        self.detail = detail
        if let progress = downloadProgress(event, message: message, now: now) {
            download = progress
        } else {
            download = nil
            samples = []
        }
    }

    mutating func fail(_ message: String? = nil) {
        let index = current ?? steps.firstIndex(where: { $0.state == .waiting }) ?? steps.firstIndex(where: { $0.id == "chat" }) ?? 0
        steps[index].state = .failed
        if let message { error = message }
        if error == nil {
            error = L("Non ho completato il passo «\(steps[index].title)». Puoi riprovare: quello che è già scaricato resta.")
        }
        heading = L("Preparazione interrotta.")
        detail = ""
        download = nil; ready = false; samples = []
    }

    /// A download with bytes. Older engines sent only `percent` with a detail such as
    /// "Parte corrente: 8,24 / 17,74 GB"; both come from measured bytes, so both still draw a bar.
    private mutating func downloadProgress(_ event: [String: Any], message: String, now: Double) -> DownloadProgress? {
        var done = number(event["done_bytes"])
        var total = number(event["total_bytes"])
        let percentField = number(event["percent"])
        if done == nil, let pair = gigabytePair(event["detail"] as? String ?? "") { (done, total) = pair }
        guard event["phase"] as? String == "downloading", done != nil || percentField != nil else { return nil }
        let name = (event["label"] as? String).map(engineLabel) ?? (event["model"] as? String)
            ?? (message.isEmpty ? download?.name : nil) ?? modelName(in: event["message"] as? String ?? "")
        var progress = DownloadProgress(name: name, done: done, total: total)
        if let done, let total, total > 0 {
            progress.percent = min(100, max(0, 100 * done / total))
        } else if let percentField {
            progress.percent = min(100, max(0, percentField))
        }
        if let done {
            if download?.name != name || (samples.last?.bytes ?? 0) > done {
                samples = []
                progress.resumedFrom = done > Self.fromDisk ? done : nil
            } else {
                progress.resumedFrom = download?.resumedFrom
            }
            // A resume reads the partial file back at once: more than 500 MB within a second is the
            // disk, not the network, so the speed is measured from there (and the screen says so).
            if let last = samples.last, done - last.bytes > Self.fromDisk, now - last.time < 1 {
                samples = []
                progress.resumedFrom = done
            }
            samples.append((now, done))
            samples.removeAll { now - $0.time > 20 }
            progress.rate = measuredRate()
            if let rate = progress.rate, let total, total > done { progress.remaining = (total - done) / rate }
        }
        return progress
    }

    private func measuredRate() -> Double? {
        guard let first = samples.first, let last = samples.last, last.time - first.time >= 2 else { return nil }
        let rate = (last.bytes - first.bytes) / (last.time - first.time)
        return rate > 0 ? rate : nil
    }
}

private func number(_ value: Any?) -> Double? {
    if let value = value as? Double { return value }
    if let value = value as? Int { return Double(value) }
    if let value = value as? NSNumber { return value.doubleValue }
    return nil
}

/// "Scarico Arc Medium…" -> "Arc Medium"
private func modelName(in message: String) -> String {
    var name = message
    // The setup script's words, in either language: matched, not shown.
    for prefix in ["Scarico ", "Download di ", "Downloading "] where name.hasPrefix(prefix) { name.removeFirst(prefix.count) }  // i18n: keep
    name = name.trimmingCharacters(in: CharacterSet(charactersIn: ".… "))
    return name.isEmpty ? L("Modello") : name
}

func legacyBackupRecovery() -> String {
    L("Su un Mac di recupero con Docker, GnuPG ed Earendel 0.3.0 avviato, apri in Terminale ~/Library/Application Support/Earendel, metti lì il backup.key originale e un file VERSION contenente 0.3.0, esegui ./scripts/restore.sh --yes con il percorso completo della copia e apri Earendel 0.3.1 con Docker attivo per importare le conversazioni; impostazioni, allegati e indici dei documenti restano nell’installazione 0.3.0.")
}

/// The setup's own lines (mac-setup.sh, earendel-setup prepare-models, the engine's download
/// errors) are written in Italian. In English a known line is shown through its table entry, a line
/// with values through its pattern (each value translated too: an engine error inside a download
/// failure); an unknown line as it came.
func setupText(_ line: String, depth: Int = 0) -> String {
    guard L10n.isEnglish, !line.isEmpty else { return line }
    guard depth < 12 else {
        NSLog("Earendel: keeping the original text of a deeply nested setup message")
        return line
    }
    if let known = setupLine(line) { return known }
    for (template, text) in setupPatterns {
        guard let values = captures(template, in: line) else { continue }
        return text(values.map { setupText(englishNumber($0), depth: depth + 1) })
    }
    return line
}

private func setupLine(_ line: String) -> String? {
    switch line {
    // mac-setup.sh: steps, the web search, failures.
    case "Controllo questo Mac.": return L("Controllo questo Mac.")
    case "Preparo i servizi locali.": return L("Preparo i servizi locali.")
    case "Servizi locali nel pacchetto: nessun Docker.": return L("Servizi locali nel pacchetto: nessun Docker.")
    case "Servizi locali disponibili.": return L("Servizi locali disponibili.")
    case "Motore e modelli pronti: l'app avvia il servizio locale.": return L("Motore e modelli pronti: l'app avvia il servizio locale.")
    case "Preparo il motore dei modelli.": return L("Preparo il motore dei modelli.")
    case "Motore dei modelli disponibile.": return L("Motore dei modelli disponibile.")
    case "Preparo Arc Heavy e Arc Light.": return L("Preparo Arc Heavy e Arc Light.")
    case "Preparo i modelli di Arc.": return L("Preparo i modelli di Arc.")
    case "Preparo Light e Medium.": return L("Preparo Light e Medium.")
    case "Avvio la chat.": return L("Avvio la chat.")
    case "Configuro la chat e verifico i collegamenti.": return L("Configuro la chat e verifico i collegamenti.")
    case "Preparo la ricerca web.": return L("Preparo la ricerca web.")
    case "Ricerca web pronta.": return L("Ricerca web pronta.")
    case "Cerca in rete solo quando lo chiedi.": return L("Cerca in rete solo quando lo chiedi.")
    case "Ricerca web disattivata.": return L("Ricerca web disattivata.")
    case "La chat funziona senza ricerca in rete.": return L("La chat funziona senza ricerca in rete.")
    case "Ricerca web non disponibile adesso.": return L("Ricerca web non disponibile adesso.")
    case "La chat non accetta la password del primo accesso.": return L("La chat non accetta la password del primo accesso.")
    case "La chat non accetta la password del primo accesso: la configuro con la sessione di questo Mac.": return L("La chat non accetta la password del primo accesso: la configuro con la sessione di questo Mac.")
    case "Se la password è stata cambiata nella chat, entra con quella nuova. Il menu della chat resta quello dell'avvio precedente.": return L("Se la password è stata cambiata nella chat, entra con quella nuova. Il menu della chat resta quello dell'avvio precedente.")
    case "La chat funziona. Riprovo al prossimo avvio.": return L("La chat funziona. Riprovo al prossimo avvio.")
    case "Chiudi le app che non ti servono prima che il modello si carichi: intanto il download va avanti.": return L("Chiudi le app che non ti servono prima che il modello si carichi: intanto il download va avanti.")
    // earendel-setup backup restore (native_backup.rs), shown by the restore's alert.
    case "Questa copia non si apre con la chiave di questo Mac: è stata fatta su un altro Mac, o è danneggiata. Scegli il file backup.key del Mac che l'ha fatta.":
        return L("Questa copia non si apre con la chiave di questo Mac: è stata fatta su un altro Mac, o è danneggiata. Scegli il file backup.key del Mac che l'ha fatta.")
    case "Su un Mac di recupero con Docker, GnuPG ed Earendel 0.3.0 avviato, apri in Terminale ~/Library/Application Support/Earendel, metti lì il backup.key originale e un file VERSION contenente 0.3.0, esegui ./scripts/restore.sh --yes con il percorso completo della copia e apri Earendel 0.3.1 con Docker attivo per importare le conversazioni; impostazioni, allegati e indici dei documenti restano nell’installazione 0.3.0.": return legacyBackupRecovery()
    case "Questo file non è una copia di Earendel: scegli un file .earendel-backup.": return L("Questo file non è una copia di Earendel: scegli un file .earendel-backup.")
    case "Il servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.": return L("Il servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.")
    case "Una copia è già in corso.": return L("Una copia è già in corso.")
    case "la chat non ha ancora un account": return L("la chat non ha ancora un account")
    // mac-setup.sh import_docker_chats: the conversations of the earlier install.
    case "Le conversazioni della versione precedente non sono ancora qui.": return L("Le conversazioni della versione precedente non sono ancora qui.")
    case "Sono in Application Support/Earendel/data/postgres. Appena si apre la chat ti dico come portarle qui.":
        return L("Sono in Application Support/Earendel/data/postgres. Appena si apre la chat ti dico come portarle qui.")
    case "Gli allegati e i documenti caricati là restano in Application Support/Earendel/data.": return L("Gli allegati e i documenti caricati là restano in Application Support/Earendel/data.")
    case "il database della versione precedente (il contenitore earendel-postgres) non è acceso: avvialo da Docker Desktop e riapri Earendel": return L("il database della versione precedente (il contenitore earendel-postgres) non è acceso: avvialo da Docker Desktop e riapri Earendel")
    case "il database della versione precedente (il contenitore earendel-postgres) non è più in Docker": return L("il database della versione precedente (il contenitore earendel-postgres) non è più in Docker")
    case "Earendel è pronto.": return L("Earendel è pronto.")
    case "Earendel, in questa versione, si installa su un Mac.": return L("Earendel, in questa versione, si installa su un Mac.")
    case "Questa versione di Earendel richiede un Mac con chip Apple Silicon.": return L("Questa versione di Earendel richiede un Mac con chip Apple Silicon.")
    case "Questa versione richiede macOS 14 o successivo.": return L("Questa versione richiede macOS 14 o successivo.")
    case "Manca Python 3. La chat su questo Mac ne ha bisogno.": return L("Manca Python 3. La chat su questo Mac ne ha bisogno.")
    case "Manca earendel-host nel pacchetto.": return L("Manca earendel-host nel pacchetto.")
    case "Manca earendel-setup nel pacchetto. Scarica di nuovo Earendel.": return L("Manca earendel-setup nel pacchetto. Scarica di nuovo Earendel.")
    case "Il pacchetto di Earendel è incompleto. Scarica di nuovo Earendel.": return L("Il pacchetto di Earendel è incompleto. Scarica di nuovo Earendel.")
    case "Il pacchetto di Earendel è incompleto: manca la chat. Scarica di nuovo Earendel.": return L("Il pacchetto di Earendel è incompleto: manca la chat. Scarica di nuovo Earendel.")
    // How a failure says to try again (mac-setup.sh `again`): a value of the templates below.
    case "premi Riprova": return L("premi Riprova")
    case "avvia di nuovo Earendel": return L("avvia di nuovo Earendel")
    case "Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log.":
        return L("Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log.")
    case "Il motore scelto è Ollama, ma Ollama non è su questo Mac e Earendel non installa Ollama. Togli model-engine.json da Application Support/Earendel per usare il motore integrato.":
        return L("Il motore scelto è Ollama, ma Ollama non è su questo Mac e Earendel non installa Ollama. Togli model-engine.json da Application Support/Earendel per usare il motore integrato.")
    case "La configurazione della chat non è completa. Riapri Earendel per riprovare.": return L("La configurazione della chat non è completa. Riapri Earendel per riprovare.")
    // earendel-setup prepare-models.
    case "Preparazione dei modelli interrotta.": return L("Preparazione dei modelli interrotta.")
    case "La prima preparazione richiede Internet. Il tempo dipende dalla connessione.": return L("La prima preparazione richiede Internet. Il tempo dipende dalla connessione.")
    case "Chiedo al registro l’elenco dei file…": return L("Chiedo al registro l’elenco dei file…")
    case "Verifica e installazione dei file scaricati…": return L("Verifica e installazione dei file scaricati…")
    case "I pesi MLX precedenti non sono affidabili su questo Mac.": return L("I pesi MLX precedenti non sono affidabili su questo Mac.")
    case "Lo carico e controllo che risponda a una domanda breve.": return L("Lo carico e controllo che risponda a una domanda breve.")
    case "I download sono terminati. Lo carico e controllo che risponda a una domanda breve.": return L("I download sono terminati. Lo carico e controllo che risponda a una domanda breve.")
    case "Arc Light non è disponibile dopo il download. Premi Riprova.": return L("Arc Light non è disponibile dopo il download. Premi Riprova.")
    case "Arc Light si è caricato ma il motore non lo tiene in memoria. Premi Riprova.": return L("Arc Light si è caricato ma il motore non lo tiene in memoria. Premi Riprova.")
    case "Arc Heavy pronto.": return L("Arc Heavy pronto.")
    case "La memoria del Mac adesso non basta per Arc Heavy e Arc Light insieme: Arc Heavy instrada e risponde, Arc Light torna da solo appena c'è spazio.":
        return L("La memoria del Mac adesso non basta per Arc Heavy e Arc Light insieme: Arc Heavy instrada e risponde, Arc Light torna da solo appena c'è spazio.")
    case "Arc Heavy e Arc Light pronti.": return L("Arc Heavy e Arc Light pronti.")
    case "Entrambi sono caricati in memoria con contesto da 262144 token.": return L("Entrambi sono caricati in memoria con contesto da 262144 token.")
    case "Arc Light pronto.": return L("Arc Light pronto.")
    case "Arc Heavy non è pronto in questo avvio: rispondo con Arc Light.": return L("Arc Heavy non è pronto in questo avvio: rispondo con Arc Light.")
    case "Gli altri modelli si scaricano in background: Arc Heavy risponderà appena pronto, intanto rispondo con Arc Light.":
        return L("Gli altri modelli si scaricano in background: Arc Heavy risponderà appena pronto, intanto rispondo con Arc Light.")
    case "Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log. Premi Riprova.":
        return L("Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log. Premi Riprova.")
    case "Arc Light e Arc Medium pronti.": return L("Arc Light e Arc Medium pronti.")
    case "Entrambi sono scaricati e caricati in memoria.": return L("Entrambi sono scaricati e caricati in memoria.")
    case "Arc Light pronto. Arc Medium scaricato.": return L("Arc Light pronto. Arc Medium scaricato.")
    case "Ciao.": return L("Ciao.")
    case "Preparo Earendel su questo Mac. La prima volta può volerci un po'.": return L("Preparo Earendel su questo Mac. La prima volta può volerci un po'.")
    case "Lascia questa finestra aperta.": return L("Lascia questa finestra aperta.")
    case "Uso un modello alla volta per contenere la memoria.": return L("Uso un modello alla volta per contenere la memoria.")
    case "La chat è pronta.": return L("La chat è pronta.")
    case "Per lasciare libera la memoria, caricherò il modello alla prima richiesta.":
        return L("Per lasciare libera la memoria, caricherò il modello alla prima richiesta.")
    case "Ho aperto la chat nel browser. Puoi chiudere questa finestra.": return L("Ho aperto la chat nel browser. Puoi chiudere questa finestra.")
    case "La chat ora gira dentro l'app e Docker non serve più: apri Earendel senza EARENDEL_CHAT=docker.": return L("La chat ora gira dentro l'app e Docker non serve più: apri Earendel senza EARENDEL_CHAT=docker.")
    case "EARENDEL_CHAT può valere solo native.": return L("EARENDEL_CHAT può valere solo native.")
    case "Avvio il motore integrato.": return L("Avvio il motore integrato.")
    case "Ho messo un limite alla memoria, così il Mac resta usabile.": return L("Ho messo un limite alla memoria, così il Mac resta usabile.")
    case "Avvio Ollama.": return L("Avvio Ollama.")
    case "Aspetto che la chat sia pronta.": return L("Aspetto che la chat sia pronta.")
    case "Email e password sono in questo file:": return L("Email e password sono in questo file:")
    case "Apri la chat prima di installare Arc Heavy.": return L("Apri la chat prima di installare Arc Heavy.")
    case "Arc Heavy installato.": return L("Arc Heavy installato.")
    case "La disponibilità si aggiorna automaticamente. Heavy non viene caricato in memoria.": return L("La disponibilità si aggiorna automaticamente. Heavy non viene caricato in memoria.")
    case "Earendel è già acceso. Apro la chat.": return L("Earendel è già acceso. Apro la chat.")
    case "Il modulo risponde, ma la chat o Ollama no. Riprendo i servizi.": return L("Il modulo risponde, ma la chat o Ollama no. Riprendo i servizi.")
    case "Dimensione verificata dal catalogo Ollama.": return L("Dimensione verificata dal catalogo Ollama.")
    case "Medium non è pronto in questo avvio. Verrà caricato quando lo scegli.": return L("Medium non è pronto in questo avvio. Verrà caricato quando lo scegli.")
    case "La memoria disponibile consente di tenere pronto Light. Medium verrà caricato quando lo scegli.": return L("La memoria disponibile consente di tenere pronto Light. Medium verrà caricato quando lo scegli.")
    case "Arc Heavy non aggiornato in questo avvio.": return L("Arc Heavy non aggiornato in questo avvio.")
    case "Arc Heavy scaricato.": return L("Arc Heavy scaricato.")
    case "Aggiorno il menu dei modelli. Non lo carico in memoria.": return L("Aggiorno il menu dei modelli. Non lo carico in memoria.")
    case "poi Ollama lo ha tolto dalla memoria": return L("poi Ollama lo ha tolto dalla memoria")
    case "Documenti": return L("Documenti")
    case "Immagini": return L("Immagini")
    default: return nil
    }
}

/// The lines with values, as prepare-models and the engine write them (`%@` is a value).
private let setupPatterns: [(String, ([String]) -> String)] = [
    // mac-setup.sh ensure_task_loop: Earendel's own port (47321) held by another program; port, program, pid, how to try again.
    ("Nel Terminale esegui «sudo lsof -nP -iTCP:%@ -sTCP:LISTEN» per identificare il programma che occupa la porta, poi chiudilo e riapri Earendel.",  // i18n: keep, matched, not shown
     { L("Nel Terminale esegui «sudo lsof -nP -iTCP:\($0[0]) -sTCP:LISTEN» per identificare il programma che occupa la porta, poi chiudilo e riapri Earendel.") }),
    ("Per liberare la porta %@ di Earendel, chiudi %@ (pid %@) e %@.",  // i18n: keep, matched, not shown
     { L("Per liberare la porta \($0[0]) di Earendel, chiudi \($0[1]) (pid \($0[2])) e \($0[3]).") }),
    // mac-setup.sh: lines that end with how to try again (`again`: press Retry in the window, start Earendel again from a terminal).
    ("Qualcosa è andato storto: %@, riprende da dove era arrivato.", { L("Qualcosa è andato storto: \($0[0]), riprende da dove era arrivato.") }),  // i18n: keep, matched, not shown
    ("Ollama non risponde. Aprilo dalle app e %@.", { L("Ollama non risponde. Aprilo dalle app e \($0[0]).") }),  // i18n: keep, matched, not shown
    ("La chat non si è aperta: %@.", { L("La chat non si è aperta: \($0[0]).") }),  // i18n: keep, matched, not shown
    ("Mi fermo qui. Quando vuoi, %@.", { L("Mi fermo qui. Quando vuoi, \($0[0]).") }),  // i18n: keep, matched, not shown
    // mac-setup.sh ensure_task_loop: the host did not start; the value is how to try again.
    ("Il servizio locale di Earendel non è partito. Il registro è in Application Support/Earendel/task-loop.log. Per riprovare, %@.", { L("Il servizio locale di Earendel non è partito. Il registro è in Application Support/Earendel/task-loop.log. Per riprovare, \($0[0]).") }),  // i18n: keep, matched, not shown
    // mac-setup.sh check_memory: a Mac whose memory can never hold Arc Light (GB needed, GB it has).
    ("Earendel ha bisogno di un Mac con almeno %@ GB di memoria; questo ne ha %@ GB. I modelli di Arc non possono caricarsi qui.",  // i18n: keep, matched, not shown
     { L("Earendel ha bisogno di un Mac con almeno \($0[0]) GB di memoria; questo ne ha \($0[1]) GB. I modelli di Arc non possono caricarsi qui.") }),
    // mac-setup.sh check_memory: Light fits this Mac but not the memory free now (GB needed, GB free).
    ("Arc Light ha bisogno di %@ GB liberi per caricarsi; macOS ne ha liberi %@ adesso.",  // i18n: keep, matched, not shown
     { L("Arc Light ha bisogno di \($0[0]) GB liberi per caricarsi; macOS ne ha liberi \($0[1]) adesso.") }),
    ("Scarico %@…", { L("Scarico \($0[0])…") }),  // i18n: keep, matched, not shown
    ("Carico %@ in memoria…", { L("Carico \($0[0]) in memoria…") }),  // i18n: keep, matched, not shown
    ("Download completato: %@.", { L("Download completato: \($0[0]).") }),  // i18n: keep, matched, not shown
    ("Download già completato: %@.", { L("Download già completato: \($0[0]).") }),  // i18n: keep, matched, not shown
    ("Download di %@ incompleto. Premi Riprova per riprenderlo.", { L("Download di \($0[0]) incompleto. Premi Riprova per riprenderlo.") }),  // i18n: keep, matched, not shown
    ("Download di %@ non riuscito: %@", { L("Download di \($0[0]) non riuscito: \($0[1])") }),  // i18n: keep, matched, not shown
    ("Sostituisco %@ con la versione compatibile…", { L("Sostituisco \($0[0]) con la versione compatibile…") }),  // i18n: keep, matched, not shown
    ("Spazio insufficiente per %@: servono circa %@ GB liberi, sul disco ne restano %@. Libera spazio e premi Riprova: i dati già scaricati vengono riutilizzati.",  // i18n: keep, matched, not shown
     { L("Spazio insufficiente per \($0[0]): servono circa \($0[1]) GB liberi, sul disco ne restano \($0[2]). Libera spazio e premi Riprova: i dati già scaricati vengono riutilizzati.") }),
    ("%@ non entra in memoria con quello che il Mac ha aperto adesso (servono %@ GB compreso il margine, macOS ne ha liberi %@). Chiudi le app che usano più memoria e premi Riprova.",  // i18n: keep, matched, not shown
     { L("\($0[0]) non entra in memoria con quello che il Mac ha aperto adesso (servono \($0[1]) GB compreso il margine, macOS ne ha liberi \($0[2])). Chiudi le app che usano più memoria e premi Riprova.") }),
    ("%@ non si è caricato: %@. Premi Riprova.", { L("\($0[0]) non si è caricato: \($0[1]). Premi Riprova.") }),  // i18n: keep, matched, not shown
    ("%@ non raggiungibile (%@). Controlla la connessione a internet e premi Riprova: i dati già scaricati vengono riutilizzati.",  // i18n: keep, matched, not shown
     { L("\($0[0]) non raggiungibile (\($0[1])). Controlla la connessione a internet e premi Riprova: i dati già scaricati vengono riutilizzati.") }),
    ("Arc Heavy non è pronto in questo avvio: %@. Intanto rispondo con Arc Light.",  // i18n: keep, matched, not shown
     { L("Arc Heavy non è pronto in questo avvio: \($0[0]). Intanto rispondo con Arc Light.") }),
    ("Download: %@ GB; margine Earendel: 5 GB. Spazio libero richiesto: %@ GB. I file già presenti vengono riutilizzati.",  // i18n: keep, matched, not shown
     { L("Download: \($0[0]) GB; margine Earendel: 5 GB. Spazio libero richiesto: \($0[1]) GB. I file già presenti vengono riutilizzati.") }),
    ("Arc Light non si è caricato: %@. Controlla Ollama e premi Riprova.",  // i18n: keep, matched, not shown
     { L("Arc Light non si è caricato: \($0[0]). Controlla Ollama e premi Riprova.") }),
    ("Arc Light si è caricato ma non risponde: %@. Controlla Ollama e premi Riprova.",  // i18n: keep, matched, not shown
     { L("Arc Light si è caricato ma non risponde: \($0[0]). Controlla Ollama e premi Riprova.") }),
    ("Ollama non risponde dopo aver caricato Arc Light: %@. Controlla Ollama e premi Riprova.",  // i18n: keep, matched, not shown
     { L("Ollama non risponde dopo aver caricato Arc Light: \($0[0]). Controlla Ollama e premi Riprova.") }),
    ("Light si è caricato correttamente, %@. Verrà ricaricato alla prima risposta: qualche secondo in più.",  // i18n: keep, matched, not shown
     { L("Light si è caricato correttamente, \($0[0]). Verrà ricaricato alla prima risposta: qualche secondo in più.") }),
    ("ora Ollama tiene in memoria %@ per un'altra richiesta",  // i18n: keep, matched, not shown
     { L("ora Ollama tiene in memoria \($0[0]) per un'altra richiesta") }),
    ("%@ Light e Medium restano utilizzabili; riprova da Scarica Arc Heavy.",  // i18n: keep, matched, not shown
     { L("\($0[0]) Light e Medium restano utilizzabili; riprova da Scarica Arc Heavy.") }),
    ("il file scaricato per %@ non corrisponde al checksum sha256 fissato (%@ di %@ byte, sha256:%@ invece di %@); l'ho scartato. Premi Riprova.",  // i18n: keep, matched, not shown
     { L("il file scaricato per \($0[0]) non corrisponde al checksum sha256 fissato (\($0[1]) di \($0[2]) byte, sha256:\($0[3]) invece di \($0[4])); l'ho scartato. Premi Riprova.") }),
    ("il manifest di %@ nel registro è sha256:%@, non quello fissato sha256:%@: non lo scarico. Serve una versione di Earendel che fissi il nuovo manifest.",  // i18n: keep, matched, not shown
     { L("il manifest di \($0[0]) nel registro è sha256:\($0[1]), non quello fissato sha256:\($0[2]): non lo scarico. Serve una versione di Earendel che fissi il nuovo manifest.") }),
    // The reason inside «… non raggiungibile (…)» when the connection closed early (pull.rs `layer`).
    ("connessione chiusa dopo %@ di %@ byte",  // i18n: keep, matched, not shown
     { L("connessione chiusa dopo \($0[0]) di \($0[1]) byte") }),
    // 2026-11-26: the level that stands in while the planned one does not fit (prepare-models
    // `wait_for_level`), each level named with its model.
    ("Carico il livello più grande che entra adesso nella memoria libera…", { _ in L("Carico il livello più grande che entra adesso nella memoria libera…") }),  // i18n: keep, matched, not shown
    ("%@ non entra adesso nella memoria libera del Mac: rispondo con %@, il livello più grande che entra. %@ prende il suo posto da solo appena c'è spazio.",  // i18n: keep, matched, not shown
     { L("\($0[0]) non entra adesso nella memoria libera del Mac: rispondo con \($0[1]), il livello più grande che entra. \($0[2]) prende il suo posto da solo appena c'è spazio.") }),
    ("%@ usa %@ GB di memoria: chiudi %@ per fare spazio ad Arc.",  // i18n: keep, matched, not shown
     { L("\($0[0]) usa \($0[1]) GB di memoria: chiudi \($0[2]) per fare spazio ad Arc.") }),
    ("%@ usa %@ GB di memoria: chiudi %@ e premi Riprova.",  // i18n: keep, matched, not shown
     { L("\($0[0]) usa \($0[1]) GB di memoria: chiudi \($0[2]) e premi Riprova.") }),
    ("Nessun livello di Arc entra adesso nella memoria libera del Mac: %@. Chiudi le app che usano più memoria e premi Riprova.",  // i18n: keep, matched, not shown
     { L("Nessun livello di Arc entra adesso nella memoria libera del Mac: \($0[0]). Chiudi le app che usano più memoria e premi Riprova.") }),
    ("%@ non entra nella memoria di questo Mac e non lo scarico: rispondo con %@.",  // i18n: keep, matched, not shown
     { L("\($0[0]) non entra nella memoria di questo Mac e non lo scarico: rispondo con \($0[1]).") }),
    // 2026-11-26 15:40: the level the engine keeps (Medium on 64 GB, Light on smaller Macs), named with its model.
    ("Rispondo con %@, il livello che entra nella memoria di questo Mac. %@ è per i Mac con più memoria: lo uso quando lo scegli.",  // i18n: keep, matched, not shown
     { L("Rispondo con \($0[0]), il livello che entra nella memoria di questo Mac. \($0[1]) è per i Mac con più memoria: lo uso quando lo scegli.") }),
    ("Rispondo con %@, il livello che entra nella memoria di questo Mac.",  // i18n: keep, matched, not shown
     { L("Rispondo con \($0[0]), il livello che entra nella memoria di questo Mac.") }),
    ("%@ non è pronto in questo avvio: %@. Intanto rispondo con %@.",  // i18n: keep, matched, not shown
     { L("\($0[0]) non è pronto in questo avvio: \($0[1]). Intanto rispondo con \($0[2]).") }),
    ("%@ si scarica in background: intanto rispondo con %@, poi %@ prende il suo posto da solo.",  // i18n: keep, matched, not shown
     { L("\($0[0]) si scarica in background: intanto rispondo con \($0[1]), poi \($0[2]) prende il suo posto da solo.") }),
    ("%@ pronto.", { L("\($0[0]) pronto.") }),  // i18n: keep, matched, not shown
    // earendel-setup backup restore: a port held by another program; a damaged archive.
    ("La porta %@ è usata da un altro programma (%@, pid %@): chiudilo e riprova il ripristino.",  // i18n: keep, matched, not shown
     { L("La porta \($0[0]) è usata da un altro programma (\($0[1]), pid \($0[2])): chiudilo e riprova il ripristino.") }),
    ("La copia è danneggiata: %@ non corrisponde al suo elenco dei file.",  // i18n: keep, matched, not shown
     { L("La copia è danneggiata: \($0[0]) non corrisponde al suo elenco dei file.") }),
    // mac-setup.sh import_docker_chats.
    ("Ho portato nella chat %@ conversazioni della versione precedente.",  // i18n: keep, matched, not shown
     { $0[0] == "1" ? L("Ho portato nella chat una conversazione della versione precedente.") : L("Ho portato nella chat \($0[0]) conversazioni della versione precedente.") }),
    ("Non sono riuscito a portarle nella chat: %@. Riprovo al prossimo avvio; intanto la vecchia chat resta ferma e non si perde niente.",  // i18n: keep, matched, not shown
     { L("Non sono riuscito a portarle nella chat: \($0[0]). Riprovo al prossimo avvio; intanto la vecchia chat resta ferma e non si perde niente.") }),
    ("la chat non ha preso le conversazioni (%@)", { L("la chat non ha preso le conversazioni (\($0[0]))") }),  // i18n: keep, matched, not shown
    // docker-chats' other reasons (docker_chats.rs, session.rs), inside «Non sono riuscito a portarle nella chat: …».
    ("non riesco a spegnere la vecchia chat in Docker (%@): %@", { L("non riesco a spegnere la vecchia chat in Docker (\($0[0])): \($0[1])") }),  // i18n: keep, matched, not shown
    ("non riesco a entrare nella chat (%@)", { L("non riesco a entrare nella chat (\($0[0]))") }),  // i18n: keep, matched, not shown
    // prepare-models watch: a load or an answer still pending, how long and what the engine says.
    ("Da %@: il motore lo sta ancora caricando. Aspetto finché il motore lavora, senza limite di tempo.",  // i18n: keep, matched, not shown
     { L("Da \($0[0]): il motore lo sta ancora caricando. Aspetto finché il motore lavora, senza limite di tempo.") }),
    ("Da %@: il motore ci sta lavorando. Aspetto la sua risposta, senza limite di tempo.",  // i18n: keep, matched, not shown
     { L("Da \($0[0]): il motore ci sta lavorando. Aspetto la sua risposta, senza limite di tempo.") }),
    ("Da %@: il motore non risponde adesso. Aspetto la sua risposta.",  // i18n: keep, matched, not shown
     { L("Da \($0[0]): il motore non risponde adesso. Aspetto la sua risposta.") }),
    // prepare-models ready: the engine died while it loaded a model.
    ("il motore dei modelli si è fermato mentre caricava %@ (il registro è in Application Support/Earendel/engine.log)",  // i18n: keep, matched, not shown
     { L("il motore dei modelli si è fermato mentre caricava \($0[0]) (il registro è in Application Support/Earendel/engine.log)") }),
    // prepare-models too_big: a level larger than all the memory this Mac gives the models.
    ("%@ ha bisogno di %@ GB, più dei %@ che questo Mac dà ai modelli di Arc: chiudere le app non basta. In Impostazioni › Modelli scegli per %@ un modello più piccolo, poi premi Riprova.",  // i18n: keep, matched, not shown
     { L("\($0[0]) ha bisogno di \($0[1]) GB, più dei \($0[2]) che questo Mac dà ai modelli di Arc: chiudere le app non basta. In Impostazioni › Modelli scegli per \($0[3]) un modello più piccolo, poi premi Riprova.") }),
    // prepare-models not_loaded with the engine's reason already in English (last: the lines above win).
    ("%@. Chiudi le app che usano più memoria e premi Riprova.",  // i18n: keep, matched, not shown
     { L("\($0[0]). Chiudi le app che usano più memoria e premi Riprova.") }),
]

/// The values of `template` (its `%@`) in `line`, or nil when the line is not that template.
private func captures(_ template: String, in line: String) -> [String]? {
    let pattern = "^" + NSRegularExpression.escapedPattern(for: template).replacingOccurrences(of: "%@", with: "(.+?)") + "$"
    guard let regex = try? NSRegularExpression(pattern: pattern, options: [.dotMatchesLineSeparators]),
          let match = regex.firstMatch(in: line, range: NSRange(line.startIndex..., in: line)) else { return nil }
    let source = line as NSString
    return (1..<match.numberOfRanges).map { source.substring(with: match.range(at: $0)) }
}

/// "9,4" -> "9.4": an Italian decimal inside a translated line.
private func englishNumber(_ value: String) -> String {
    value.range(of: #"^[0-9]+,[0-9]+$"#, options: .regularExpression) == nil ? value : value.replacingOccurrences(of: ",", with: ".")
}

/// "8,24 / 17,74 GB" -> (8.24e9, 17.74e9)
private func gigabytePair(_ text: String) -> (Double, Double)? {
    let pattern = #"([0-9]+(?:[.,][0-9]+)?)\s*/\s*([0-9]+(?:[.,][0-9]+)?)\s*GB"#
    guard let regex = try? NSRegularExpression(pattern: pattern),
          let match = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)),
          let a = Range(match.range(at: 1), in: text), let b = Range(match.range(at: 2), in: text),
          let done = Double(text[a].replacingOccurrences(of: ",", with: ".")),
          let total = Double(text[b].replacingOccurrences(of: ",", with: ".")) else { return nil }
    return (done * 1e9, total * 1e9)
}

/// Whole megabytes (10^6 bytes) grouped in the app's language: 17740000000 bytes -> "17.740"
/// ("17,740" in English).
func megabytes(_ bytes: Double) -> String {
    guard let amount = L10n.measuredInteger((bytes / 1_000_000).rounded(.down), field: "download size") else { return "—" }
    var digits = String(amount)
    var groups: [String] = []
    while digits.count > 3 {
        groups.insert(String(digits.suffix(3)), at: 0)
        digits.removeLast(3)
    }
    groups.insert(digits, at: 0)
    return groups.joined(separator: englishNumbers ? "," : ".")
}

/// "21,3" ("21.3" in English).
func decimal(_ value: Double, digits: Int) -> String {
    let text = String(format: "%.\(digits)f", value)
    return englishNumbers ? text : text.replacingOccurrences(of: ".", with: ",")
}

/// Numbers follow the words: English only when the English texts are there.
private var englishNumbers: Bool { L10n.englishNumbers }

func remainingText(_ seconds: Double) -> String {
    guard let s = L10n.measuredInteger(max(0, seconds.rounded()), field: "setup time remaining") else { return "—" }
    if s < 60 { return L("meno di un minuto") }
    if s < 3600 { return L("circa \((s + 30) / 60) min") }
    let hours = s / 3600, minutes = (s % 3600 + 30) / 60
    return minutes == 0 ? L("circa \(hours) h") : L("circa \(hours) h \(minutes) min")
}

// MARK: - Background (decorative; it never reads or writes the state above)

enum SetupSky: String, CaseIterable {
    case nebulosa, polvere
    static let preferenceKey = "EarendelSetupSky"

    var title: String { self == .nebulosa ? L("Nebulosa") : L("Polvere stellare") }
    var caption: String { self == .nebulosa ? L("NEBULOSA ANALOGICA") : L("POLVERE STELLARE") }
    var mood: String {
        self == .nebulosa ? L("Una lenta deriva, come una pellicola cosmica.") : L("Una corrente di luce, in profondità.")
    }
    /// The variant number of the approved shader (Orbite, 1, is not an option).
    var variant: Float { self == .nebulosa ? 0 : 2 }

    /// Nebulosa unless a choice was saved.
    static func load(_ defaults: UserDefaults) -> SetupSky {
        SetupSky(rawValue: defaults.string(forKey: preferenceKey) ?? "") ?? .nebulosa
    }
    func save(_ defaults: UserDefaults) { defaults.set(rawValue, forKey: Self.preferenceKey) }
}

/// When the background moves. Reduced motion (the system's or the screen's own) and pause give a
/// static frame; a hidden window or a missing renderer stops it too.
struct BackdropMotion: Equatable {
    var systemReduced = false
    var manualReduced = false
    var paused = false
    var visible = true
    var renderer = true

    var reduced: Bool { systemReduced || manualReduced }
    var running: Bool { renderer && !paused && !reduced && visible }
    var pauseEnabled: Bool { renderer && !reduced }
    var pauseTitle: String { paused ? L("Riprendi sfondo") : L("Pausa sfondo") }
    /// The crossfade between backgrounds: about 0.9 s, immediate with reduced motion.
    func fadeDuration(changing: Bool) -> Double { changing && renderer && !reduced ? 0.9 : 0 }
    var status: String {
        if !renderer { return L("Sfondo statico di riserva · animazione non disponibile") }
        if reduced { return L("Movimento ridotto · composizione statica") }
        if paused { return L("Sfondo in pausa") }
        if !visible { return L("Animazione sospesa mentre la finestra non è visibile") }
        return L("Sfondo animato")
    }
}
