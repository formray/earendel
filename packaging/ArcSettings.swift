import Foundation

/// The settings the host reads at each request or job, in `arc-settings.json` beside
/// developer-settings.json (host/crates/host/src/arc_settings.rs reads it; the chat filter
/// scripts/context_budget.py reads the chat's two). A missing key means today's behaviour, so a
/// Mac that never opens these pages works as before. Numbers are clamped on both sides to the
/// same ranges. Never keys or secrets.
struct ArcHostSettings: Equatable {
    /// One short line of tone, never a long prompt: "" is Arc as it is.
    static let personalities: [(id: String, title: String)] = [
        ("", L("Come sempre")), ("concisa", L("Concisa")), ("calorosa", L("Calorosa")), ("didattica", L("Didattica")), ("tecnica", L("Tecnica")),
    ]

    /// A number with its safe range and today's value.
    struct Limit {
        var key: String
        var title: String
        var range: ClosedRange<Int>
        var standard: Int
        var step: Int
    }

    static let limits: [Limit] = [
        Limit(key: "max_turns", title: L("Passi massimi di un lavoro"), range: 20...200, standard: 80, step: 10),
        Limit(key: "generation_retries", title: L("Tentativi se il modello si interrompe"), range: 0...3, standard: 1, step: 1),
        Limit(key: "read_limit_kb", title: L("Lettura massima di un file (KB)"), range: 8...128, standard: 32, step: 8),
        Limit(key: "output_excerpt_bytes", title: L("Uscita di un comando mostrata ad Arc (byte)"), range: 1024...32768, standard: 16384, step: 1024),
        Limit(key: "max_helpers", title: L("Sotto-agenti in parallelo"), range: 1...4, standard: 4, step: 1),
        Limit(key: "helper_turns", title: L("Passi massimi di un sotto-agente"), range: 4...40, standard: 10, step: 2),
    ]
    /// The keys of Modelli › Sotto-agenti; the others are Avanzate › Limiti di Arc. No minutes since
    /// 2026-11-29 (founder: no time cap cuts a slow model): turns, conversation and Stop bound a helper.
    static let helperKeys: Set<String> = ["max_helpers", "helper_turns"]
    /// A helper's thinking (arc_settings.rs HELPER_EFFORTS).
    static let helperEfforts: [(id: String, title: String)] = [("normal", L("Normale")), ("off", L("Spento: risponde subito")), ("deep", L("Profondo: pensa di più"))]
    var helperEffort = "normal"
    /// How much Arc thinks while it works, per model (host arc_settings.rs `job_thinking`, the levels of
    /// earendel_core::thinking): Automatico keeps the job's measured rules and is not written.
    /// Founder, 2026-11-29: a model with only on and off has no levels of ours; one whose template reads
    /// named efforts adds them, by name, from the engine's table (`effort:<value>`; the page fills them).
    static let jobLevels: [(id: String, title: String)] = [
        ("auto", L("Automatico (predefinito)")), ("spento", L("Spento: risponde subito")), ("acceso", L("Acceso: ragiona quanto gli serve")),
    ]
    /// The chat's token levels of older builds: they only capped thinking, so a stored one is Automatico.
    static let oldLevels: Set<String> = ["minimo", "basso", "medio", "alto", "massimo"]
    /// The three levels by the name the host gives their model; the page shows each model's real name.
    static let jobModels: [(id: String, slot: String)] = [("qwen3.5:9b", "Arc Light"), ("qwen3.8:27b", "Arc Medium"), ("qwen3.6:35b-coding", "Arc Heavy")]
    var jobThinking: [String: String] = [:]

    var personality = ""
    /// An IANA zone ("Europe/Rome"); "" is the Mac's.
    var timeZone = ""
    /// On from the start (founder decision 2026-11-02, as in Hermes); the file keeps only an «off».
    var redactSecrets = true
    /// How long a write to a connected service waits for the person's yes (connectors.rs PENDING_TTL):
    /// 30 minutes as before, or shorter; an unanswered request is a no.
    var approvalMinutes = 30
    static let approvalRange = 2...30
    /// Approvazione dei comandi (host/crates/host/src/command_approval.rs): "never" is today's.
    static let approvalModes: [(id: String, title: String)] = [("never", L("Mai")), ("risky", L("Solo rischiosi (consigliato)")), ("always", L("Sempre"))]
    var approvalMode = "never"
    /// Terminale di Arc (host arc_settings.rs `terminal_level`, sandbox terminal.rs `DEFAULT_LEVEL`):
    /// how open the terminal of a job is. "open" is the default (founder decision 2026-11-29; it was
    /// "protected"), listed first; the file keeps only another choice, so «Protetto» and «Chiedi»
    /// chosen by the person stay chosen.
    static let terminalLevels: [(id: String, title: String)] = [("open", L("Aperto (predefinito)")), ("protected", L("Protetto")), ("ask", L("Chiedi"))]
    var terminalLevel = "open"
    /// «Consenti sempre», written by the host when the person answers a card. Never exported or
    /// imported: only the person's own answers on this Mac add to it.
    var allowCommands: [String] = []
    var numbers: [String: Int] = [:]

    func number(_ key: String) -> Int {
        guard let limit = Self.limits.first(where: { $0.key == key }) else { return 0 }
        return min(max(numbers[key] ?? limit.standard, limit.range.lowerBound), limit.range.upperBound)
    }

    static var defaultURL: URL {
        FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Earendel/arc-settings.json")
    }

    /// The Automatico row's title for a model whose table line sets a measured job default (Gemma 4: Off,
    /// measured 2026-11-29), so the person sees what Automatico does; plain otherwise.
    static func autoTitle(_ jobDefault: String?) -> String {
        switch jobDefault {
        case "spento": return L("Automatico (predefinito: spento)")
        case "acceso": return L("Automatico (predefinito: acceso)")
        case "medium": return L("Medio (consigliato)")
        default: return L("Automatico (predefinito)")
        }
    }

    /// A model's named effort (`effort:<value>`), as the host reads it.
    static func isEffort(_ level: String) -> Bool {
        guard level.hasPrefix("effort:") else { return false }
        let value = level.dropFirst("effort:".count)
        return !value.isEmpty && value.count <= 16 && value.allSatisfy { ($0.isLowercase && $0.isASCII) || $0.isNumber || "._-".contains($0) }
    }

    /// Zones the page offers: the Mac's list, which is what the host can read in /usr/share/zoneinfo.
    static func validZone(_ zone: String) -> Bool { zone.isEmpty || TimeZone(identifier: zone) != nil }

    init() {}

    init(url: URL) {
        let data = try? Data(contentsOf: url)
        self.init(data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:])
    }

    init(_ value: [String: Any]) {
        if let text = value["personality"] as? String, Self.personalities.contains(where: { $0.id == text }) { personality = text }
        if let zone = value["time_zone"] as? String, zone.count <= 64, Self.validZone(zone) { timeZone = zone }
        if let on = value["redact_secrets"] as? NSNumber, CFGetTypeID(on) == CFBooleanGetTypeID() { redactSecrets = on.boolValue }
        if let effort = value["helper_effort"] as? String, Self.helperEfforts.contains(where: { $0.id == effort }) { helperEffort = effort }
        if let levels = value["job_thinking"] as? [String: Any] {
            for (model, level) in levels {
                if let level = level as? String, level != "auto", !Self.oldLevels.contains(level), model.count <= 200,
                   Self.jobLevels.contains(where: { $0.id == level }) || Self.isEffort(level) { jobThinking[model] = level }
            }
        }
        if let mode = value["approval_mode"] as? String, Self.approvalModes.contains(where: { $0.id == mode }) { approvalMode = mode }
        if let level = value["terminal_level"] as? String, Self.terminalLevels.contains(where: { $0.id == level }) { terminalLevel = level }
        if let list = value["allow_commands"] as? [String] { allowCommands = Array(list.filter { !$0.isEmpty && $0.count <= 300 }.prefix(100)) }
        if let n = value["approval_minutes"] as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() {
            approvalMinutes = min(max(n.intValue, Self.approvalRange.lowerBound), Self.approvalRange.upperBound)
        }
        for limit in Self.limits {
            if let n = value[limit.key] as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() {
                numbers[limit.key] = min(max(n.intValue, limit.range.lowerBound), limit.range.upperBound)
            }
        }
    }

    /// Only what differs from today, so the file stays small and a default stays a default.
    var json: [String: Any] {
        var value: [String: Any] = [:]
        if !personality.isEmpty { value["personality"] = personality }
        if !timeZone.isEmpty { value["time_zone"] = timeZone }
        if !redactSecrets { value["redact_secrets"] = false }
        let minutes = min(max(approvalMinutes, Self.approvalRange.lowerBound), Self.approvalRange.upperBound)
        if minutes != 30 { value["approval_minutes"] = minutes }
        if approvalMode != "never" { value["approval_mode"] = approvalMode }
        if terminalLevel != "open" { value["terminal_level"] = terminalLevel }
        if helperEffort != "normal" { value["helper_effort"] = helperEffort }
        let chosen = jobThinking.filter { $0.value != "auto" }
        if !chosen.isEmpty { value["job_thinking"] = chosen }
        for limit in Self.limits where number(limit.key) != limit.standard { value[limit.key] = number(limit.key) }
        return value
    }

    /// Writes the file whole, keeping keys this app does not know (a newer host's), owner only.
    func save(to url: URL = ArcHostSettings.defaultURL) -> Bool {
        var value: [String: Any] = [:]
        if let data = try? Data(contentsOf: url), let old = try? JSONSerialization.jsonObject(with: data) as? [String: Any] { value = old }
        for key in ["personality", "time_zone", "redact_secrets", "approval_minutes", "approval_mode", "terminal_level", "allow_commands", "helper_effort", "job_thinking"] + Self.limits.map(\.key) { value.removeValue(forKey: key) }
        value.merge(json) { _, new in new }
        if !allowCommands.isEmpty { value["allow_commands"] = allowCommands }
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            return true
        } catch {
            return false
        }
    }
}

extension ArcHostSettings {
    /// The person chose the voice (`voice` in arc-settings.json, read by the engine's downloads,
    /// engine/src/pieces.rs `wanted`): its models download only then, after the working model. Every
    /// other key is kept, owner only. False takes the choice back; what was downloaded stays.
    @discardableResult
    static func chooseVoice(_ on: Bool, url: URL = ArcHostSettings.defaultURL) -> Bool {
        var value: [String: Any] = [:]
        if let data = try? Data(contentsOf: url), let old = try? JSONSerialization.jsonObject(with: data) as? [String: Any] { value = old }
        if on { value["voice"] = true } else { value.removeValue(forKey: "voice") }
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]).write(to: url, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            return true
        } catch {
            return false
        }
    }

    /// What turning on a fenced level downloads, said once in Settings › Security: the package copy only
    /// the fenced levels use (engine/src/mirror.rs; about 0.25 GB to download, 1.2 GB on disk).
    static let packagesLine = L("Vale dal prossimo lavoro. Ora scarico la copia dei pacchetti che usa il terminale protetto quando il Mac è senza rete: librerie Python, Node e Rust, circa 0,25 GB (1,2 GB sul disco).")
}

// MARK: - App-side stores

/// Impostazioni › Sessioni: chats untouched for `days` days go to the archive (pinned ones never);
/// 0 is off, the default. The import panel of Progetti starts in `projectsFolder` when set.
enum SessionSettings {
    static let archiveDaysKey = "EarendelAutoArchiveDays"
    static let projectsFolderKey = "EarendelProjectsFolder"
    static let choices = [0, 7, 14, 30, 60, 90]

    static func archiveDays(_ defaults: UserDefaults = .standard) -> Int {
        let days = defaults.integer(forKey: archiveDaysKey)
        return choices.contains(days) ? days : 0
    }

    /// The chats to archive now: older than the limit, not pinned, not working or waiting.
    static func toArchive(_ rows: [(chat: String, updatedAt: Double, pinned: Bool, state: String)], days: Int, now: Date = Date()) -> [String] {
        guard days > 0 else { return [] }
        let limit = now.timeIntervalSince1970 - Double(days) * 86_400
        return rows.filter { !$0.pinned && $0.updatedAt > 0 && $0.updatedAt < limit && !["working", "needs_input"].contains($0.state) }.map(\.chat)
    }
}

/// Impostazioni › Spazio di lavoro: where the terminal opens without a project, the folders whose
/// git repositories are listed, the folder names skipped, and the variables the terminal gets.
enum WorkspaceSettings {
    static let folderKey = "EarendelWorkFolder"
    static let rootsKey = "EarendelRepoRoots"
    static let excludesKey = "EarendelRepoExcludes"
    static let envKey = "EarendelTerminalEnv"
    static let standardExcludes = ["node_modules", ".build", "build", "target", "Library", ".Trash"]

    /// Variables the terminal never takes from here: the shell and the app set them.
    static let reserved: Set<String> = ["PATH", "HOME", "SHELL", "PWD", "OLDPWD", "TERM", "TERM_PROGRAM", "USER", "LOGNAME", "TMPDIR"]

    /// "NOME=valore" lines; a bad name, a reserved one or a value that looks like a secret's name is
    /// refused with the reason (secrets belong in the Keychain, not in a plain preference).
    static func parse(_ text: String) -> (env: [String: String], problems: [String]) {
        var env: [String: String] = [:]
        var problems: [String] = []
        for raw in text.split(whereSeparator: \.isNewline) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            guard !line.isEmpty, !line.hasPrefix("#") else { continue }
            guard let eq = line.firstIndex(of: "=") else { problems.append(L("«\(line)»: manca =.")); continue }
            let name = String(line[..<eq]).trimmingCharacters(in: .whitespaces)
            let value = String(line[line.index(after: eq)...])
            guard name.range(of: #"^[A-Za-z_][A-Za-z0-9_]{0,63}$"#, options: .regularExpression) != nil else { problems.append(L("«\(name)» non è un nome di variabile.")); continue }
            if reserved.contains(name) || name.hasPrefix("EARENDEL_") { problems.append(L("\(name) lo imposta Earendel.")); continue }
            if runsCode(name) { problems.append(L("\(name) fa eseguire programmi alla shell: impostala nel tuo .zshrc se ti serve.")); continue }
            if name.range(of: #"(KEY|TOKEN|SECRET|PASSWORD|PASSWD)"#, options: [.regularExpression, .caseInsensitive]) != nil {
                problems.append(L("\(name) sembra un segreto: le chiavi non si salvano qui.")); continue
            }
            env[name] = String(value.prefix(1000))
        }
        return (env, problems)
    }

    /// Variables that make the shell or a program load and run code (a library, a startup file, an
    /// interpreter's options): never from a preference.
    static func runsCode(_ name: String) -> Bool {
        let upper = name.uppercased()
        return ["DYLD_", "LD_", "PYTHON", "PERL", "RUBY", "NODE_", "GIT_", "BASH_", "ZDOTDIR", "PROMPT_COMMAND", "PS4"].contains { upper.hasPrefix($0) }
            || ["ENV", "PAGER", "MANPAGER", "EDITOR", "VISUAL", "SHELLOPTS", "IFS", "FPATH", "LESSOPEN", "LESSCLOSE"].contains(upper)
            || upper.hasSuffix("_PAGER") || upper.hasSuffix("_EDITOR")
    }

    static func env(_ defaults: UserDefaults = .standard) -> [String: String] { parse(defaults.string(forKey: envKey) ?? "").env }

    /// The git repositories under `roots`, at most `depth` folders down, skipping `excludes` and
    /// hidden folders; a repository's own folders are not searched further.
    static func repositories(roots: [URL], excludes: [String], depth: Int = 3, limit: Int = 200) -> [URL] {
        let skip = Set(excludes.map { $0.lowercased() })
        var found: [URL] = []
        func walk(_ folder: URL, _ level: Int) {
            guard found.count < limit else { return }
            if FileManager.default.fileExists(atPath: folder.appendingPathComponent(".git").path) { found.append(folder); return }
            guard level < depth, let children = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey]) else { return }
            for child in children.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
                let name = child.lastPathComponent
                guard !name.hasPrefix("."), !skip.contains(name.lowercased()),
                      let values = try? child.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
                      values.isDirectory == true, values.isSymbolicLink != true else { continue }
                walk(child, level + 1)
            }
        }
        roots.forEach { walk($0.standardizedFileURL, 0) }
        return found
    }
}

/// Impostazioni › Voce. Keys shared with the onboarding (ai/onboarding): `EarendelVoiceReadAloud`
/// and `EarendelVoiceDictation`.
enum VoiceSettings {
    static let dictationKey = "EarendelVoiceDictation"
    static let languageKey = "EarendelVoiceLanguage"
    static let readAloudKey = "EarendelVoiceReadAloud"
    static let voiceKey = "EarendelVoiceName"
    static let maxSecondsKey = "EarendelVoiceMaxSeconds"
    static let languages: [(id: String, title: String)] = [("auto", L("Automatica")), ("it", "Italiano"), ("en", "English")]
    /// Kokoro's voices (engine/src/tts.rs kokoro_voice). Until the person picks one the chat's default
    /// speaks: Sara in Italian, Heart in English (host chat_server.rs voice_default).
    static let voices: [(id: String, title: String)] = [("it", L("Sara, italiana")), ("im_nicola", L("Nicola, italiano")),
                                                        ("af_heart", L("Heart, inglese")), ("am_michael", L("Michael, inglese"))]
    static let durations = [0, 30, 60, 120, 300]

    static func register(_ defaults: UserDefaults) {
        // No voice registered: "never picked" must differ from "picked Sara" (the default follows the
        // app's language, a choice stays whatever the language).
        defaults.register(defaults: [dictationKey: true, languageKey: "auto", readAloudKey: false, maxSecondsKey: 0])
    }

    /// The language whisper is told, nil for auto-detection (today's behaviour).
    static func language(_ defaults: UserDefaults = .standard) -> String? {
        register(defaults)
        let id = defaults.string(forKey: languageKey) ?? "auto"
        return ["it", "en"].contains(id) ? id : nil
    }

    /// Seconds after which a recording stops by itself; nil is no limit (today's behaviour).
    static func maxSeconds(_ defaults: UserDefaults = .standard) -> Int? {
        register(defaults)
        let value = defaults.integer(forKey: maxSecondsKey)
        return durations.contains(value) && value > 0 ? value : nil
    }

    /// The voice the person picked in Impostazioni › Voce; nil when they never picked a known one.
    static func chosenVoice(_ defaults: UserDefaults = .standard) -> String? {
        register(defaults)
        guard let id = defaults.string(forKey: voiceKey), voices.contains(where: { $0.id == id }) else { return nil }
        return id
    }

    /// The chat's default voice for a language: Heart in English, Sara in Italian.
    static func defaultVoice(language: String = L10n.language) -> String { language == "en" ? "af_heart" : "it" }

    /// The voice Arc reads with: the person's choice, else the language's default.
    static func voice(_ defaults: UserDefaults = .standard, language: String = L10n.language) -> String {
        chosenVoice(defaults) ?? defaultVoice(language: language)
    }

    /// The chat's own settings for reading aloud and the voice, set in its page the way a person
    /// would in Open WebUI's Impostazioni › Audio (localStorage is per browser; the server keeps
    /// the user's settings, and Open WebUI reads both).
    static func chatScript(_ defaults: UserDefaults = .standard) -> String {
        register(defaults)
        let auto = defaults.bool(forKey: readAloudKey) ? "true" : "false"
        // Open WebUI reads the person's voice only while `defaultVoice` equals the chat's default
        // (ResponseMessage.svelte getVoiceId), so a choice carries it; no choice leaves the chat's.
        let voiceLine = chosenVoice(defaults).map { voice in
            "const config = await fetch('/api/config', {headers}).then(r => r.ok ? r.json() : {}).catch(() => ({}));\n" +
            "  ui.audio = Object.assign({}, ui.audio || {}, {tts: Object.assign({}, (ui.audio || {}).tts || {}, {voice: '\(voice)', defaultVoice: (((config || {}).audio || {}).tts || {}).voice || ''})});"
        } ?? "if (ui.audio && ui.audio.tts) { const tts = Object.assign({}, ui.audio.tts); delete tts.voice; delete tts.defaultVoice; ui.audio = Object.assign({}, ui.audio, {tts}); }"
        return """
        (async () => {
          const token = localStorage.token; if (!token) return false;
          const headers = {'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'};
          const current = await fetch('/api/v1/users/user/settings', {headers}).then(r => r.ok ? r.json() : {}).catch(() => ({}));
          const ui = Object.assign({}, (current && current.ui) || {});
          ui.responseAutoPlayback = \(auto);
          \(voiceLine)
          const saved = await fetch('/api/v1/users/user/settings/update', {method: 'POST', headers, body: JSON.stringify({ui})}).then(r => r.ok).catch(() => false);
          return saved;
        })();
        """
    }
}
