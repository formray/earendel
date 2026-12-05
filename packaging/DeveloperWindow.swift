import Cocoa
import WebKit
import Darwin
import UniformTypeIdentifiers

/// Native project controls are kept separate from the untrusted project preview.
final class DeveloperWindow: NSObject, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate, URLSessionTaskDelegate {
    private struct SelectedData {
        let id: String
        let generation: Int
        let version: Int
        let tables: [(name: String, rows: Int)]

        static func integer(_ value: Any?, maximum: Int = 2_147_483_647) -> Int? {
            guard let number = value as? NSNumber,
                  CFGetTypeID(number) != CFBooleanGetTypeID(),
                  number.doubleValue.isFinite, number.doubleValue >= 0,
                  number.doubleValue <= Double(maximum),
                  number.doubleValue.rounded(.down) == number.doubleValue else { return nil }
            return number.intValue
        }

        init?(_ value: [String: Any]) {
            guard Set(value.keys) == Set(["data_id", "generation", "original_sha256", "current"]),
                  let id = value["data_id"] as? String,
                  id.range(of: "^data-[a-f0-9]{32}$", options: .regularExpression) != nil,
                  let generation = Self.integer(value["generation"]), generation > 0,
                  let original = value["original_sha256"] as? String,
                  original.range(of: "^[a-f0-9]{64}$", options: .regularExpression) != nil,
                  let current = value["current"] as? [String: Any],
                  let version = Self.integer(current["user_version"], maximum: 2_147_483_646),
                  let hash = current["sha256"] as? String,
                  hash.range(of: "^[a-f0-9]{64}$", options: .regularExpression) != nil,
                  let values = current["tables"] as? [[String: Any]], values.count <= 64 else { return nil }
            var tables: [(name: String, rows: Int)] = []
            for table in values {
                guard let name = table["name"] as? String,
                      name.range(of: "^[A-Za-z_][A-Za-z0-9_]{0,63}$", options: .regularExpression) != nil,
                      let rows = Self.integer(table["row_count"], maximum: 8_388_608) else { return nil }
                tables.append((name, rows))
            }
            self.id = id; self.generation = generation; self.version = version; self.tables = tables
        }

        var summary: String {
            var counts = tables.prefix(3).map {
                let name = $0.name.count > 24 ? String($0.name.prefix(24)) + "…" : $0.name
                return $0.rows == 1 ? L("\(name): 1 riga") : L("\(name): \($0.rows) righe")
            }
            if tables.count > 3 { counts.append(tables.count == 4 ? L("un’altra tabella") : L("altre \(tables.count - 3) tabelle")) }
            let summary = tables.count == 1
                ? L("SQLite · versione \(version) · 1 tabella · generazione \(generation)")
                : L("SQLite · versione \(version) · \(tables.count) tabelle · generazione \(generation)")
            return summary
                + (counts.isEmpty ? "" : "\n" + counts.joined(separator: " · "))
        }
    }

    private struct Project {
        let id: String
        let name: String
        let files: Int
        let excluded: Int
        /// What the import left out, each path with its reason (only in the import reply).
        let leftOut: [(path: String, reason: String)]
        /// "web", "node", "python", "rust" or "other", from the copy's files (host project_kind).
        let kind: String
        /// Imported from a folder of the person's (host `imported`); false for a project Arc made.
        let imported: Bool
        var selectedData: SelectedData?

        init?(_ value: [String: Any]) {
            guard let id = value["project_id"] as? String,
                  id.range(of: "^[a-zA-Z0-9][a-zA-Z0-9_-]{0,79}$", options: .regularExpression) != nil,
                  let name = value["name"] as? String,
                  let files = SelectedData.integer(value["file_count"]),
                  let excluded = SelectedData.integer(value["excluded_count"]) else { return nil }
            self.id = id; self.name = name; self.files = files; self.excluded = excluded
            leftOut = (value["excluded"] as? [Any] ?? []).compactMap { row in
                guard let row = row as? [String: Any], let path = row["path"] as? String, let reason = row["reason"] as? String else { return nil }
                return (path, reason)
            }
            kind = value["kind"] as? String ?? "other"
            imported = value["imported"] as? Bool ?? true
            if let raw = value["selected_data"], !(raw is NSNull) {
                guard let data = raw as? [String: Any], let selected = SelectedData(data) else { return nil }
                selectedData = selected
            }
        }
    }

    private let panel = WindowChrome.panel(NSRect(x: 0, y: 0, width: 1020, height: 980), style: [.titled, .closable, .resizable])
    private let projectsMenu = NSPopUpButton(frame: .zero, pullsDown: false)
    private let importButton = NSButton(title: L("Importa cartella…"), target: nil, action: nil)
    private let refreshButton = NSButton(title: L("Aggiorna"), target: nil, action: nil)
    private let copyButton = NSButton(title: L("Copia nome per la chat"), target: nil, action: nil)
    private let recipeButton = NSButton(title: L("Ricetta…"), target: nil, action: nil)
    private let undoButton = NSButton(title: L("Annulla questo lavoro…"), target: nil, action: nil)
    /// Annulla questo lavoro: the files of Arc's last job, then their restore (UndoJob.swift).
    private let undoFlow = UndoJobFlow()
    private let analyzeButton = NSButton(title: L("Analizza staticamente…"), target: nil, action: nil)
    private let analysisHelp = NSTextField(wrappingLabelWithString: DeveloperWindow.analysis(imported: true).help)
    private let previewButton = NSButton(title: L("Avvia anteprima"), target: nil, action: nil)
    private let stopButton = NSButton(title: L("Stop anteprima"), target: nil, action: nil)
    private let importDataButton = NSButton(title: L("Copia database…"), target: nil, action: nil)
    private let inspectDataButton = NSButton(title: L("Stato dati"), target: nil, action: nil)
    private let rollbackDataButton = NSButton(title: L("Ripristina versione precedente"), target: nil, action: nil)
    /// Whether a cloud model chosen in chat may work on this project (host cloud_projects.rs): the
    /// project's folder leaves the Mac only with this consent, given here after seeing the folder.
    private let cloudButton = NSButton(title: L("Consenti il cloud…"), target: nil, action: nil)
    /// Each project's consent and the folder that would leave the Mac (`GET /earendel/cloud/projects`).
    private var cloudConsent: [String: (allowed: Bool, folder: String)] = [:]
    private let status = NSTextField(wrappingLabelWithString: L("Seleziona una cartella per creare una copia di lavoro locale."))
    private let projectDetails = NSTextField(wrappingLabelWithString: L("Nessun progetto selezionato."))
    private let dataDetails = NSTextField(wrappingLabelWithString: L("Nessuna copia SQLite selezionata."))
    private let activity = NSProgressIndicator()
    private let preview: WKWebView
    /// What the previewed page writes to its console, under the preview.
    private let previewConsole: WebConsoleView
    private var projects: [Project] = []
    private var token = ""
    private var windowID = ""
    private var busy = false
    private var pickerOpen = false
    private var folderPicker: NSOpenPanel?
    private var confirmationAlert: NSAlert?
    private var dialogGeneration = UUID()
    private var previewActive = false
    private var apiConnected = false
    private var previewOrigin: URL?
    private var stopRequested = false
    private var closeRequested = false
    private var stopCompletions: [() -> Void] = []
    private lazy var session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        return URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
    }()

    override init() {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController = WKUserContentController()
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        let console = WebConsoleView(frame: .zero)
        console.attach(to: configuration.userContentController)
        previewConsole = console
        preview = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        panel.title = "Progetti · Earendel"
        panel.isReleasedWhenClosed = false
        panel.minSize = NSSize(width: 760, height: 930)
        panel.delegate = self
        preview.navigationDelegate = self
        preview.uiDelegate = self
        preview.setAccessibilityLabel(L("Anteprima isolata del progetto"))
        activity.style = .spinning; activity.isDisplayedWhenStopped = false
        projectsMenu.setAccessibilityLabel(L("Progetto di lavoro"))
        projectsMenu.target = self; projectsMenu.action = #selector(selectProject)
        projectDetails.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        dataDetails.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        let introduction = NSTextField(wrappingLabelWithString: L("Earendel lavora su copie locali: gli originali restano invariati. Scegli un progetto, copia il suo nome e chiedi ad Arc in chat cosa cambiare. Le spiegazioni sul codice possono contenere errori: controllale sui file."))
        let projectRow = NSStackView(views: [projectsMenu, refreshButton, importButton])
        projectRow.orientation = .horizontal; projectRow.spacing = 10
        let actionRow = NSStackView(views: [copyButton, recipeButton, undoButton, previewButton, stopButton, activity])
        actionRow.orientation = .horizontal; actionRow.spacing = 10
        let analysisRow = NSStackView(views: [analyzeButton, analysisHelp])
        analysisRow.orientation = .horizontal; analysisRow.spacing = 10
        let dataRow = NSStackView(views: [importDataButton, inspectDataButton, rollbackDataButton, cloudButton])
        dataRow.orientation = .horizontal; dataRow.spacing = 10
        let stack = NSStackView(views: [introduction, projectRow, projectDetails, analysisRow, dataRow, dataDetails, actionRow, status, preview, previewConsole])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 14
        stack.translatesAutoresizingMaskIntoConstraints = false
        panel.contentView!.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: panel.contentView!.leadingAnchor, constant: 22),
            stack.trailingAnchor.constraint(equalTo: panel.contentView!.trailingAnchor, constant: -22),
            stack.topAnchor.constraint(equalTo: panel.contentView!.safeAreaLayoutGuide.topAnchor, constant: 22),
            stack.bottomAnchor.constraint(equalTo: panel.contentView!.bottomAnchor, constant: -22),
            introduction.widthAnchor.constraint(equalTo: stack.widthAnchor),
            projectRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            projectDetails.widthAnchor.constraint(equalTo: stack.widthAnchor),
            analysisRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            dataDetails.widthAnchor.constraint(equalTo: stack.widthAnchor),
            status.widthAnchor.constraint(equalTo: stack.widthAnchor),
            preview.widthAnchor.constraint(equalTo: stack.widthAnchor),
            preview.heightAnchor.constraint(greaterThanOrEqualToConstant: 300),
            previewConsole.widthAnchor.constraint(equalTo: stack.widthAnchor),
            previewConsole.heightAnchor.constraint(equalToConstant: 140),
            projectsMenu.widthAnchor.constraint(greaterThanOrEqualToConstant: 320)
        ])
        projectsMenu.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for button in [importButton, refreshButton, copyButton, recipeButton, undoButton, analyzeButton, previewButton, stopButton,
                       importDataButton, inspectDataButton, rollbackDataButton, cloudButton] { button.target = self }
        importButton.action = #selector(importProject)
        refreshButton.action = #selector(refreshProjects)
        copyButton.action = #selector(copyProjectName)
        recipeButton.action = #selector(showRecipe)
        recipeButton.setAccessibilityLabel(L("Mostra e modifica come Earendel costruisce e controlla il progetto"))
        undoButton.action = #selector(undoLastJob)
        undoButton.setAccessibilityLabel(L("Mostra i file cambiati dall’ultimo lavoro di Arc e riportali come erano prima"))
        analyzeButton.action = #selector(copyStaticAnalysisRequest)
        analyzeButton.setAccessibilityLabel(L("Prepara richiesta di analisi statica del progetto selezionato"))
        previewButton.action = #selector(startPreview)
        stopButton.action = #selector(stopPreview)
        importDataButton.action = #selector(importData)
        inspectDataButton.action = #selector(inspectData)
        rollbackDataButton.action = #selector(rollbackData)
        cloudButton.action = #selector(toggleCloud)
        cloudButton.setAccessibilityLabel(L("Consenti o ritira il permesso di far lavorare un modello cloud su questo progetto"))
        renderSelection(); updateControls(); WindowChrome.place(panel)
    }

    func show(token: String, windowID: String) {
        panel.makeKeyAndOrderFront(nil)
        // Do not change ownership while a request or an owned preview is alive.
        guard !busy, !previewActive, !pickerOpen else { return }
        self.token = token; self.windowID = windowID
        refreshProjects()
    }

    /// Clears the renderer immediately; serializes backend Stop after any pending start/import.
    /// Completion means the request finished; status still reports an unacknowledged Stop honestly.
    func stop(completion: (() -> Void)? = nil) {
        if let completion = completion { stopCompletions.append(completion) }
        stopRequested = true
        dialogGeneration = UUID()
        let picker = folderPicker; let alert = confirmationAlert
        folderPicker = nil; confirmationAlert = nil; pickerOpen = false
        picker?.cancel(nil)
        if let alert = alert, panel.attachedSheet === alert.window {
            panel.endSheet(alert.window, returnCode: .cancel)
        }
        clearPreview()
        status.stringValue = L("Arresto dell’anteprima locale…")
        updateControls()
        if !busy { performStop() }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        closeRequested = true
        stop()
        return false
    }

    /// Analizza staticamente reads an imported project's owner receipt: on a project Arc made the chat
    /// refuses it («Progetto importato non disponibile…»), so the button is off and the help says why
    /// (0.4.0, coordinator 2026-12-04).
    static func analysis(imported: Bool) -> (enabled: Bool, help: String) {
        imported ? (true, L("Prepara una domanda sui sorgenti, senza avviare il progetto."))
            : (false, L("L’analisi statica è per i progetti importati: questo l’ha creato Arc."))
    }

    private var selectedProject: Project? {
        let index = projectsMenu.indexOfSelectedItem
        return projects.indices.contains(index) ? projects[index] : nil
    }

    private func updateControls() {
        let available = !busy && !pickerOpen && !stopRequested
        importButton.isEnabled = available && !previewActive
        refreshButton.isEnabled = available
        projectsMenu.isEnabled = available && !previewActive
        copyButton.isEnabled = available && selectedProject != nil
        recipeButton.isEnabled = available && selectedProject != nil && !previewActive
        undoButton.isEnabled = available && selectedProject != nil && !previewActive
        let analysis = Self.analysis(imported: selectedProject?.imported ?? true)
        analyzeButton.isEnabled = available && selectedProject != nil && !previewActive && analysis.enabled
        analysisHelp.stringValue = analysis.help
        previewButton.isEnabled = available && selectedProject != nil && !previewActive
        importDataButton.isEnabled = available && selectedProject != nil && !previewActive
        inspectDataButton.isEnabled = available && selectedProject != nil && !previewActive
        rollbackDataButton.isEnabled = available && selectedProject?.selectedData != nil && !previewActive
        cloudButton.isEnabled = available && selectedProject.map { cloudConsent[$0.id] != nil } == true
        cloudButton.title = selectedProject.flatMap { cloudConsent[$0.id] }?.allowed == true ? L("Ritira il consenso cloud") : L("Consenti il cloud…")
        stopButton.isEnabled = !stopRequested && (previewActive || busy || pickerOpen)
        if busy || stopRequested { activity.startAnimation(nil) } else { activity.stopAnimation(nil) }
    }

    private func renderSelection() {
        if let project = selectedProject {
            let guidance = project.selectedData == nil
                ? Self.suggestion(kind: project.kind, id: project.id)
                : L("Modifica il backend del progetto chiamato \(project.id) e migra la copia SQLite selezionata …")
            projectDetails.stringValue = L("\(project.id) · File copiati: \(project.files) · File esclusi: \(project.excluded)\nIn chat: \(guidance)")
            if let selected = project.selectedData {
                dataDetails.stringValue = selected.summary + L("\nOriginale preservato; le migrazioni conservano la versione precedente della copia.")
            } else { dataDetails.stringValue = L("Nessuna copia SQLite selezionata. Arresta l’anteprima prima di copiare un database chiuso.") }
        } else {
            projectDetails.stringValue = L("Nessun progetto selezionato. Importa una cartella locale o chiedi ad Arc di crearne uno in chat.")
            dataDetails.stringValue = L("Seleziona un progetto per lavorare su una copia SQLite.")
        }
    }

    /// The example request under the name, worded for what the project is.
    static func suggestion(kind: String, id: String) -> String {
        switch kind {
        case "web": return L("Modifica la pagina o il backend del progetto chiamato \(id) …")
        case "node": return L("Modifica il backend Node del progetto chiamato \(id) …")
        case "python": return L("Modifica il programma Python del progetto chiamato \(id) …")
        case "rust": return L("Modifica il programma Rust del progetto chiamato \(id) …")
        default: return L("Modifica il progetto chiamato \(id) …")
        }
    }

    @objc private func selectProject() { renderSelection(); updateControls() }

    @objc private func copyProjectName() {
        guard !busy, !pickerOpen, !stopRequested, let project = selectedProject else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(project.id, forType: .string)
        status.stringValue = L("Nome copiato: \(project.id). Incollalo nella richiesta in chat.")
    }

    @objc private func copyStaticAnalysisRequest() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, !closeRequested,
              let project = selectedProject, project.imported else { return }
        let alert = NSAlert()
        alert.messageText = L("Quale caratteristica vuoi analizzare?")
        alert.informativeText = L("Descrivi una sola caratteristica di \(project.id). La richiesta verrà copiata: incollala e inviala in chat per ottenere una spiegazione con riferimenti e un rapporto esportabile. Il progetto non viene avviato.")
        let question = NSTextField(frame: NSRect(x: 0, y: 0, width: 480, height: 56))
        question.placeholderString = L("Descrivi la caratteristica e la domanda sui sorgenti")
        question.setAccessibilityLabel(L("Domanda per l’analisi statica"))
        question.maximumNumberOfLines = 2
        alert.accessoryView = question
        alert.addButton(withTitle: L("Copia richiesta")); alert.addButton(withTitle: L("Annulla"))
        confirmationAlert = alert; pickerOpen = true
        let generation = dialogGeneration
        updateControls()
        alert.beginSheetModal(for: panel) { [weak self] response in
            guard let self = self, self.dialogGeneration == generation else { return }
            self.confirmationAlert = nil; self.pickerOpen = false
            guard response == .alertFirstButtonReturn, !self.stopRequested, !self.closeRequested,
                  self.selectedProject?.id == project.id else { self.updateControls(); return }
            let text = question.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty, text.utf8.count <= 4096 else {
                self.status.stringValue = L("Indica una domanda per l’analisi statica, massimo 4096 byte.")
                self.updateControls(); return
            }
            NSPasteboard.general.clearContents()
            let request = L("Analizza staticamente il progetto \(project.id): \(text)")
            if NSPasteboard.general.setString(request, forType: .string) {
                self.status.stringValue = L("Richiesta statica copiata. Incollala e inviala in chat per analizzare \(project.id).")
            } else {
                self.status.stringValue = L("Copia non riuscita. Riprova a preparare la richiesta statica.")
            }
            self.updateControls()
        }
        alert.window.makeFirstResponder(question)
    }

    @objc private func refreshProjects() {
        guard !busy, !pickerOpen, !stopRequested else { return }
        let previous = selectedProject?.id
        begin(L("Caricamento dei progetti locali…"))
        request("", method: "GET") { [weak self] code, value in
            guard let self = self else { return }
            if code == 200, let values = value["projects"] as? [[String: Any]] {
                let parsed = values.compactMap(Project.init)
                if parsed.count == values.count {
                    self.replaceProjects(parsed, selectedID: previous)
                    self.refreshCloud()
                    self.status.stringValue = parsed.isEmpty ? L("Nessuna copia di lavoro. Importa una cartella Frontend o Backend.") : L("Progetti locali aggiornati.")
                } else { self.status.stringValue = L("Elenco progetti non valido. Riprova.") }
            } else { self.status.stringValue = self.failure(code, value) }
            self.endAction()
        }
    }

    @objc private func importProject() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested else { return }
        let picker = NSOpenPanel()
        picker.title = L("Crea una copia del progetto Frontend o Backend")
        picker.message = L("Scegli una sola cartella. Earendel copia i sorgenti ammessi nella propria area di lavoro, escludendo dipendenze, segreti e file non ammessi. L’originale resta invariato.")
        picker.prompt = L("Crea copia")
        picker.canChooseDirectories = true; picker.canChooseFiles = false
        picker.allowsMultipleSelection = false; picker.canCreateDirectories = false
        // Impostazioni › Sessioni › Cartella dei progetti nuovi, or the one chosen in la presentazione
        // (the same key: OnboardingStore.projectsFolderKey).
        // Impostazioni › Sessioni › Cartella dei progetti nuovi.
        if let start = UserDefaults.standard.string(forKey: SessionSettings.projectsFolderKey) { picker.directoryURL = URL(fileURLWithPath: start, isDirectory: true) }
        folderPicker = picker
        let generation = dialogGeneration
        pickerOpen = true; updateControls()
        picker.beginSheetModal(for: panel) { [weak self] result in
            guard let self = self else { return }
            guard self.dialogGeneration == generation else { return }
            self.folderPicker = nil
            self.pickerOpen = false
            guard result == .OK, let folder = picker.url, folder.isFileURL,
                  !self.closeRequested, !self.stopRequested else { self.updateControls(); return }
            self.copy(folder)
        }
    }

    /// A repository chosen in Impostazioni › Spazio di lavoro: the same copy as Importa, without the panel.
    func importFolder(_ folder: URL, token: String, windowID: String) {
        panel.makeKeyAndOrderFront(nil)
        guard folder.isFileURL, !busy, !pickerOpen, !previewActive, !stopRequested else { return }
        self.token = token; self.windowID = windowID
        copy(folder, thenRefresh: true)
    }

    private func copy(_ folder: URL, thenRefresh: Bool = false) {
        begin(L("Creazione della copia di lavoro…"))
        request("/import", method: "POST", body: ["path": folder.path]) { [weak self] code, value in
            guard let self = self else { return }
            if (200...201).contains(code), let project = Project(value) {
                var list = self.projects.filter { $0.id != project.id }; list.append(project)
                self.replaceProjects(list, selectedID: project.id)
                self.status.stringValue = L("Copia pronta. File copiati: \(project.files). File esclusi: \(project.excluded). Originale preservato.")
                let (summary, full) = self.leftOutText(project.leftOut)
                if !summary.isEmpty { self.status.stringValue += " " + L("Lasciati fuori: \(summary).") }
                // Every path by name, for the person who wants the whole list.
                self.status.toolTip = full.isEmpty ? nil : full
            } else { self.status.stringValue = self.failure(code, value) }
            self.endAction()
            if thenRefresh && (200...201).contains(code) { self.refreshProjects() }
        }
    }

    /// What an import left out, grouped by reason: a line for the status (the first names of each
    /// reason, then how many more) and every path by name for its tooltip.
    private func leftOutText(_ rows: [(path: String, reason: String)]) -> (String, String) {
        let order = ["secret", "binary", "too_large", "link", "hard_link", "not_a_file", "name_clash", "unsupported_name",
                     "hidden", "reserved_name", "dependencies", "build_output", "version_control"]
        var groups: [String: [String]] = [:]
        for row in rows { groups[row.reason, default: []].append(row.path) }
        var short: [String] = []
        var long: [String] = []
        for reason in order + groups.keys.filter({ !order.contains($0) }).sorted() {
            guard let paths = groups[reason], !paths.isEmpty else { continue }
            let label = leftOutReason(reason)
            let first = paths.prefix(5).joined(separator: ", ")
            short.append(label + ": " + first + (paths.count == 6 ? " " + L("e un altro") : paths.count > 6 ? " " + L("e altri \(paths.count - 5)") : ""))
            long.append(label + ":\n" + paths.map { "  " + $0 }.joined(separator: "\n"))
        }
        return (short.joined(separator: "; "), long.joined(separator: "\n"))
    }

    private func leftOutReason(_ reason: String) -> String {
        switch reason {
        case "secret": return L("file riservati (.env, chiavi, credenziali)")
        case "binary": return L("file non di testo")
        case "too_large": return L("testo oltre 8 MB")
        case "link": return L("collegamenti")
        case "hard_link": return L("file con un secondo nome altrove")
        case "not_a_file": return L("file speciali")
        case "name_clash": return L("nomi che differiscono solo per le maiuscole")
        case "unsupported_name": return L("nomi che un progetto non può avere")
        case "hidden": return L("file nascosti")
        case "reserved_name": return L("nomi riservati a Earendel")
        case "dependencies": return L("dipendenze installate")
        case "build_output": return L("file generati dalla build")
        case "version_control": return L("cronologia di versione")
        default: return reason
        }
    }

    private func refreshCloud() {
        cloudRequest(method: "GET", body: nil) { [weak self] code, value in
            guard let self = self, code == 200, let rows = value["projects"] as? [[String: Any]] else { return }
            var consent: [String: (allowed: Bool, folder: String)] = [:]
            for row in rows {
                if let id = row["project"] as? String, let folder = row["folder"] as? String {
                    consent[id] = (row["cloud_consent"] as? Bool == true, folder)
                }
            }
            self.cloudConsent = consent
            self.updateControls()
        }
    }

    @objc private func toggleCloud() {
        guard let project = selectedProject, let current = cloudConsent[project.id] else { return }
        let send = { [weak self] (allow: Bool) in
            guard let self = self else { return }
            self.begin(allow ? L("Salvo il consenso…") : L("Ritiro il consenso…"))
            self.cloudRequest(method: "POST", body: ["project": project.id, "allow": allow]) { [weak self] code, value in
                guard let self = self else { return }
                if code == 200, let allowed = value["cloud_consent"] as? Bool {
                    self.cloudConsent[project.id] = (allowed, current.folder)
                    self.status.stringValue = allowed
                        ? L("Consenso dato: un modello cloud scelto in chat può lavorare su \(current.folder).")
                        : L("Consenso ritirato: questo progetto resta sul Mac.")
                } else { self.status.stringValue = self.failure(code, value) }
                self.endAction()
            }
        }
        if current.allowed { send(false); return }
        confirm(L("Far lavorare un modello cloud su questo progetto?"),
                message: L("Quando in chat scegli un modello cloud e gli chiedi di lavorare su questo progetto, i file di questa cartella usciranno dal Mac verso il suo fornitore:\n\n\(current.folder)\n\nOgni chiamata resta registrata e conta nel budget del giorno. Puoi ritirare il consenso qui in ogni momento."),
                button: L("Consenti")) { send(true) }
    }

    /// `/earendel/cloud/projects` on the host, with the same login as the other project requests.
    private func cloudRequest(method: String, body: [String: Any]?, completion: @escaping (Int, [String: Any]) -> Void) {
        guard !token.isEmpty else { DispatchQueue.main.async { completion(401, [:]) }; return }
        var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/cloud/projects")!)
        request.httpMethod = method; request.timeoutInterval = 30
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        if let body = body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        session.dataTask(with: request) { data, response, _ in
            let value = data.flatMap { bytes -> [String: Any]? in
                guard bytes.count <= 1_048_576 else { return nil }
                return try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
            } ?? [:]
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }

    private func replaceProjects(_ list: [Project], selectedID: String?) {
        projects = list.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        projectsMenu.removeAllItems()
        projectsMenu.addItems(withTitles: projects.map { "\($0.name) · \($0.id)" })
        if let index = projects.firstIndex(where: { $0.id == selectedID }) { projectsMenu.selectItem(at: index) }
        renderSelection()
    }

    @objc private func importData() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested,
              let project = selectedProject else { return }
        let picker = NSOpenPanel()
        picker.title = L("Copia un database SQLite chiuso")
        picker.message = L("Scegli un solo file SQLite, massimo 8 MiB. Earendel userà una copia separata dai sorgenti e dagli ZIP; il database originale resta invariato.")
        picker.prompt = L("Seleziona database")
        picker.canChooseFiles = true; picker.canChooseDirectories = false
        picker.allowsMultipleSelection = false; picker.canCreateDirectories = false
        picker.allowedContentTypes = ["sqlite", "sqlite3", "db"].compactMap { UTType(filenameExtension: $0) }
        folderPicker = picker
        pickerOpen = true
        let generation = dialogGeneration
        updateControls()
        picker.beginSheetModal(for: panel) { [weak self] response in
            guard let self = self, self.dialogGeneration == generation else { return }
            self.folderPicker = nil; self.pickerOpen = false
            guard response == .OK, let file = picker.url, file.isFileURL,
                  !self.stopRequested, !self.closeRequested,
                  self.selectedProject?.id == project.id else { self.updateControls(); return }
            self.confirm(L("Il database è chiuso in tutte le app?"),
                         message: L("Prima di continuare, chiudi tutte le app e i processi che usano questo database. Conferma soltanto quando è davvero chiuso. Earendel copia il file nella propria area dati; l’originale resta invariato."),
                         button: L("È chiuso: crea copia")) { [weak self] in
                guard let self = self, self.selectedProject?.id == project.id else { return }
                self.dataAction("/data/import", projectID: project.id,
                    body: ["project_id": project.id, "path": file.path, "closed_confirmed": true],
                    progress: L("Creazione della copia SQLite…"), success: L("Copia SQLite pronta."))
            }
        }
    }

    /// The recipe the host detected on import (build, test, run commands), shown and editable.
    @objc private func showRecipe() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, let project = selectedProject else { return }
        begin(L("Lettura della ricetta…"))
        request("/recipe", method: "POST", body: ["project_id": project.id]) { [weak self] code, value in
            guard let self = self else { return }
            self.endAction()
            guard code == 200, value["project_id"] as? String == project.id,
                  let recipe = value["recipe"] as? [String: Any], let text = value["text"] as? String else {
                self.status.stringValue = self.failure(code, value); return
            }
            self.presentRecipe(project: project, recipe: recipe, text: text)
        }
    }

    /// The project's last Arc job: its files and differences first, the restore only on confirmation.
    @objc private func undoLastJob() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, let project = selectedProject else { return }
        pickerOpen = true
        status.stringValue = L("Lettura dell’ultimo lavoro di Arc…")
        updateControls()
        undoFlow.start(projectID: project.id, over: panel, send: { [weak self] suffix, body, completion in
            guard let self else { return }
            self.request(suffix, method: "POST", body: body, completion: completion)
        }, report: { [weak self] text in
            guard let self else { return }
            self.pickerOpen = false
            self.status.stringValue = text
            self.updateControls()
        })
    }

    private func presentRecipe(project: Project, recipe: [String: Any], text: String) {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, !closeRequested, selectedProject?.id == project.id else { return }
        let commands = recipe["commands"] as? [String: Any] ?? [:]
        let steps = [("build", "Build"), ("test", "Test"), ("run", L("Avvio"))]
        var fields: [String: NSTextField] = [:]
        let document = NSTextView(frame: NSRect(x: 0, y: 0, width: 560, height: 220))
        document.isEditable = false; document.string = text
        document.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 560, height: 220))
        scroll.documentView = document; scroll.hasVerticalScroller = true; scroll.borderType = .bezelBorder
        let form = NSStackView(views: [scroll])
        form.orientation = .vertical; form.alignment = .leading; form.spacing = 8
        for (step, label) in steps {
            let field = NSTextField(string: (commands[step] as? [String: Any])?["line"] as? String ?? "")
            field.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            field.placeholderString = L("nessun comando")
            field.setAccessibilityLabel(L("Comando \(label)"))
            field.widthAnchor.constraint(equalToConstant: 480).isActive = true
            let row = NSStackView(views: [NSTextField(labelWithString: label), field])
            row.orientation = .horizontal; row.spacing = 8
            form.addArrangedSubview(row); fields[step] = field
        }
        form.frame = NSRect(x: 0, y: 0, width: 560, height: 330)
        let alert = NSAlert()
        alert.messageText = L("Ricetta di \(project.name)")
        alert.informativeText = L("Comandi che Earendel usa per costruire e controllare questa copia, ricavati dai suoi file. Modificali se servono altri comandi; lascia vuoto un campo per toglierlo.")
        alert.accessoryView = form
        alert.addButton(withTitle: L("Salva")); alert.addButton(withTitle: L("Chiudi"))
        confirmationAlert = alert; pickerOpen = true
        let generation = dialogGeneration
        updateControls()
        alert.beginSheetModal(for: panel) { [weak self] response in
            guard let self = self, self.dialogGeneration == generation else { return }
            self.confirmationAlert = nil; self.pickerOpen = false
            guard response == .alertFirstButtonReturn, !self.stopRequested, !self.closeRequested,
                  self.selectedProject?.id == project.id else { self.updateControls(); return }
            var changes: [String: String] = [:]
            for (step, _) in steps { changes[step] = fields[step]?.stringValue ?? "" }
            self.begin(L("Salvataggio della ricetta…"))
            self.request("/recipe/edit", method: "POST", body: ["project_id": project.id, "commands": changes]) { [weak self] code, value in
                guard let self = self else { return }
                self.status.stringValue = code == 200 && value["project_id"] as? String == project.id
                    ? L("Ricetta salvata. Le prossime richieste su questo progetto usano questi comandi.")
                    : self.failure(code, value)
                self.endAction()
            }
        }
    }

    @objc private func inspectData() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested,
              let project = selectedProject else { return }
        dataAction("/data/inspect", projectID: project.id, body: ["project_id": project.id],
                   progress: L("Verifica della copia SQLite…"), success: L("Stato dati aggiornato."), allowEmpty: true)
    }

    @objc private func rollbackData() {
        guard !busy, !pickerOpen, !previewActive, !stopRequested,
              let project = selectedProject, project.selectedData != nil else { return }
        confirm(L("Ripristinare la versione precedente della copia?"),
                message: L("Se è disponibile una versione precedente, Earendel la rende corrente e conserva anche la copia attuale. Il database originale resta invariato. Questo cambia la versione usata dalle prossime migrazioni."),
                button: L("Ripristina copia precedente")) { [weak self] in
            guard let self = self, self.selectedProject?.id == project.id else { return }
            self.dataAction("/data/rollback", projectID: project.id, body: ["project_id": project.id],
                            progress: L("Ripristino della copia SQLite…"), success: L("Versione precedente ripristinata."))
        }
    }

    private func confirm(_ title: String, message: String, button: String, action: @escaping () -> Void) {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, !closeRequested else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title; alert.informativeText = message
        alert.addButton(withTitle: button); alert.addButton(withTitle: L("Annulla"))
        confirmationAlert = alert; pickerOpen = true
        let generation = dialogGeneration
        updateControls()
        alert.beginSheetModal(for: panel) { [weak self] response in
            guard let self = self, self.dialogGeneration == generation else { return }
            self.confirmationAlert = nil; self.pickerOpen = false
            guard response == .alertFirstButtonReturn, !self.stopRequested, !self.closeRequested else {
                self.updateControls(); return
            }
            action()
            self.updateControls()
        }
    }

    private func dataAction(_ suffix: String, projectID: String, body: [String: Any],
                            progress: String, success: String, allowEmpty: Bool = false) {
        guard !busy, !pickerOpen, !previewActive, !stopRequested, !closeRequested,
              selectedProject?.id == projectID else { return }
        begin(progress)
        request(suffix, method: "POST", body: body) { [weak self] code, value in
            guard let self = self else { return }
            if (200...201).contains(code), self.applyData(value, projectID: projectID, allowEmpty: allowEmpty) {
                if let data = self.selectedProject?.selectedData {
                    self.status.stringValue = success + " " + data.summary.replacingOccurrences(of: "\n", with: " · ")
                } else { self.status.stringValue = L("Nessuna copia SQLite selezionata per questo progetto.") }
            } else if (200...299).contains(code) {
                self.status.stringValue = L("Il runtime non ha restituito uno stato dati valido. Riprova Stato dati.")
            } else { self.status.stringValue = self.failure(code, value) }
            self.endAction()
        }
    }

    private func applyData(_ value: [String: Any], projectID: String, allowEmpty: Bool) -> Bool {
        guard value["project_id"] as? String == projectID,
              let index = projects.firstIndex(where: { $0.id == projectID }),
              let raw = value["selected_data"] else { return false }
        let selected: SelectedData?
        if raw is NSNull {
            guard allowEmpty else { return false }
            selected = nil
        } else {
            guard let metadata = raw as? [String: Any], let data = SelectedData(metadata) else { return false }
            selected = data
        }
        projects[index].selectedData = selected
        renderSelection()
        return true
    }

    @objc private func startPreview() {
        guard !busy, !previewActive, !stopRequested, let project = selectedProject else { return }
        begin(L("Avvio dell’anteprima locale…"))
        request("/preview", method: "POST", body: ["project_id": project.id]) { [weak self] code, value in
            guard let self = self else { return }
            if code == 200, let raw = value["url"] as? String, let url = URL(string: raw), self.validPreviewURL(url),
               let fingerprint = value["source_fingerprint"] as? String,
               fingerprint.range(of: "^[a-f0-9]{64}$", options: .regularExpression) != nil {
                self.previewActive = true
                self.apiConnected = value["api_connected"] as? Bool ?? false
                if !self.stopRequested {
                    self.previewConsole.reset()
                    self.previewOrigin = url
                    self.preview.load(URLRequest(url: url))
                    self.status.stringValue = L("Caricamento dell’anteprima di \(project.name)…")
                }
            } else {
                self.status.stringValue = self.failure(code, value)
                // A malformed success response may still have started a process. Always clean it up.
                if code == 0 || (200...299).contains(code) {
                    self.previewActive = true
                    self.stopRequested = true
                }
            }
            self.endAction()
        }
    }

    @objc private func stopPreview() { stop() }

    private func begin(_ message: String) { busy = true; status.stringValue = message; updateControls() }
    private func endAction() {
        busy = false
        if stopRequested { performStop() } else { updateControls() }
    }

    private func clearPreview() {
        previewOrigin = nil
        preview.stopLoading()
        preview.loadHTMLString("", baseURL: nil)
    }

    private func performStop() {
        guard !busy else { return }
        busy = true; updateControls()
        request("/preview/stop", method: "POST", body: [:]) { [weak self] code, value in
            guard let self = self else { return }
            let acknowledged = code == 200 && value["stopped"] as? Bool == true
            if acknowledged { self.previewActive = false }
            self.busy = false; self.stopRequested = false
            self.status.stringValue = acknowledged ? L("Anteprima arrestata. Puoi modificare il progetto e riavviarla.") : L("Arresto non confermato dal runtime. Riprova Stop.")
            self.updateControls()
            let completions = self.stopCompletions; self.stopCompletions.removeAll()
            if self.closeRequested { self.closeRequested = false; self.panel.orderOut(nil) }
            completions.forEach { $0() }
        }
    }

    private func request(_ suffix: String, method: String, body: [String: Any]? = nil,
                         completion: @escaping (Int, [String: Any]) -> Void) {
        guard !token.isEmpty, !windowID.isEmpty, let nativeKey = nativeAccessKey() else {
            DispatchQueue.main.async { completion(401, [:]) }; return
        }
        var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/projects" + suffix)!)
        request.httpMethod = method; request.timeoutInterval = 60
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        request.setValue(windowID, forHTTPHeaderField: "X-Earendel-Window")
        request.setValue(nativeKey, forHTTPHeaderField: "X-Earendel-Native")
        if let body = body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        session.dataTask(with: request) { data, response, _ in
            let value = data.flatMap { bytes -> [String: Any]? in
                guard bytes.count <= 1_048_576 else { return nil }
                return try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
            } ?? [:]
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }

    private func nativeAccessKey() -> String? { earendelNativeAccessKey() }

    private func failure(_ code: Int, _ value: [String: Any]) -> String {
        if code == 0 { return L("Runtime locale non raggiungibile. Riprova quando Earendel è disponibile.") }
        if code == 401 || code == 403 { return L("Accesso nativo ai progetti non disponibile. Riapri il pannello dalla chat autenticata.") }
        let reasons = ["runtime_busy": L("Il runtime è occupato. Attendi la fine del lavoro attuale."),
                       "project_busy": L("Il progetto è in lavorazione. Attendi il risultato prima di cambiare la copia o avviare l’anteprima."),
                       "missing_node": L("Node non è disponibile sul Mac. Prepara gli strumenti locali prima di avviare l’API."),
                       "sandbox_unavailable": L("L’esecuzione protetta dell’API non è disponibile su questo Mac."),
                       "api_entry_missing": L("Il progetto non contiene il backend server.mjs."),
                       "api_startup_failed": L("API non avviata. Controlla che server.mjs esporti handleRequest e che le dipendenze siano disponibili localmente."),
                       "api_startup_timeout": L("L’API non ha completato l’avvio. Controlla il backend e riprova."),
                       "api_source_changed": L("Il progetto è cambiato durante l’avvio. Riavvia l’anteprima dopo aver completato le modifiche."),
                       "api_stop_pending": L("Arresto dell’API ancora da confermare. Riprova Stop."),
                       "project_not_found": L("La copia del progetto non è disponibile. Aggiorna l’elenco."),
                       "preview_prerequisite": L("Anteprima non avviata: verifica nel progetto i comandi frontend/API e le dipendenze locali."),
                       "unsafe_project": L("Il percorso della cartella passa per un collegamento (symlink), o una sua cartella è diventata un collegamento durante la copia: Earendel non li segue. Scegli la cartella vera e riprova."),
                       "file_too_large": L("Un file è cresciuto oltre 8 MB durante la copia. Riprova quando il progetto non cambia."),
                       "no_sources": L("In questa cartella non ci sono file sorgente di testo da importare."),
                       "not_a_project_folder": L("Questa cartella contiene molto più di un progetto (la cartella Inizio, un disco o una cartella principale del Mac). Scegli la cartella del progetto."),
                       "source_changed": L("Il progetto è cambiato durante la copia. Riprova quando non lo stai modificando."),
                       "project_operation_failed": L("Operazione sul progetto non completata. Seleziona un progetto locale valido e riprova."),
                       "workspace_busy": L("Il progetto è in lavorazione o ha un’anteprima attiva. Arrestala e attendi prima di modificare la copia dati."),
                       "data_busy": L("La copia SQLite è in lavorazione. Attendi la fine della migrazione prima di riprovare."),
                       "closed_source_required": L("Chiudi tutte le app e i processi che usano il database, poi conferma la copia del file chiuso."),
                       "sqlite_sidecar": L("Il database ha file di lavoro SQLite associati. Chiudilo completamente in tutte le app prima di riprovare."),
                       "unsafe_file": L("File non ammesso. Scegli un database SQLite locale di tua proprietà, senza collegamenti."),
                       "unsafe_path": L("Percorso non ammesso. Scegli un database locale senza collegamenti simbolici."),
                       "file_changed": L("Il file è cambiato durante l’operazione. Chiudi il database in tutte le app e riprova."),
                       "file_limit": L("Database oltre il limite di 8 MiB o file vuoto. Scegli un database SQLite più piccolo."),
                       "invalid_sqlite": L("Il file non è un database SQLite valido o non ha superato il controllo di integrità."),
                       "unsupported_schema": L("Questo schema SQLite contiene trigger o tabelle virtuali, attualmente non supportati."),
                       "schema_identifier": L("Lo schema SQLite usa nomi o tipi non supportati da questa copia di lavoro."),
                       "schema_limit": L("Lo schema SQLite supera i limiti di tabelle o colonne supportati."),
                       "selected_data_required": L("Seleziona prima una copia SQLite con Copia database."),
                       "invalid_selected_data": L("La selezione SQLite non è più valida. Aggiorna Stato dati prima di riprovare."),
                       "invalid_receipt": L("Il runtime non ha confermato l’integrità dello stato dati. Nessun ripristino confermato."),
                       "invalid_recipe_line": L("Comando non valido: una sola riga, al massimo 500 caratteri."),
                       "invalid_recipe_step": L("Passo della ricetta non riconosciuto."),
                       "invalid_recipe_edit": L("Modifica della ricetta non valida."),
                       "previous_unavailable": L("La copia SQLite non ha ancora una versione precedente da ripristinare."),
                       "receipt_publication_failed": L("Aggiornamento dello stato dati non confermato. Usa Stato dati per verificare la versione effettiva.")]
        return reasons[value["reason"] as? String ?? ""] ?? L("Operazione non riuscita (HTTP \(code)). Il runtime non ha confermato il risultato.")
    }

    private func validPreviewURL(_ url: URL) -> Bool {
        guard url.scheme == "http", url.host == "127.0.0.1", url.user == nil, url.password == nil,
              let port = url.port, (1024...65535).contains(port),
              ![47321, 47322, EngineAddress.defaultPort, EngineAddress.port].contains(port) else { return false }
        return true
    }

    private func allowedNavigation(_ url: URL?) -> Bool {
        guard let url = url else { return false }
        if url.absoluteString == "about:blank" { return true }
        guard let origin = previewOrigin else { return false }
        return validPreviewURL(url) && url.scheme == origin.scheme && url.host == origin.host && url.port == origin.port
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let allowed = navigationAction.targetFrame != nil && !navigationAction.shouldPerformDownload && allowedNavigation(navigationAction.request.url)
        decisionHandler(allowed ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse,
                 decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        let response = navigationResponse.response as? HTTPURLResponse
        let disposition = response?.value(forHTTPHeaderField: "Content-Disposition") ?? ""
        let attachment = disposition.lowercased().contains("attachment")
        let failed = (response?.statusCode ?? 200) >= 400
        if failed && navigationResponse.isForMainFrame && previewOrigin != nil {
            status.stringValue = L("Il frontend ha risposto con un errore HTTP. Arresta l’anteprima e controlla il progetto.")
        }
        decisionHandler(!failed && !attachment && navigationResponse.canShowMIMEType && allowedNavigation(navigationResponse.response.url) ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard previewOrigin != nil, previewActive, !stopRequested else { return }
        status.stringValue = apiConnected
            ? L("Anteprima caricata. API locale avviata (durata massima 5 minuti).")
            : L("Anteprima caricata. Nessuna API locale avviata (durata massima 5 minuti).")
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { previewFailed(error) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { previewFailed(error) }
    private func previewFailed(_ error: Error) {
        guard previewOrigin != nil, !stopRequested, (error as NSError).code != NSURLErrorCancelled else { return }
        status.stringValue = L("Anteprima non caricata. Arresta l’anteprima, controlla il progetto e riprova.")
    }
}

/// The local key that lets the app's own windows use `/earendel/projects` (0600, one link, 64 hex).
func earendelNativeAccessKey() -> String? {
    let path = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/Earendel/native-project-access").path
    let fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
    guard fd >= 0 else { return nil }
    defer { Darwin.close(fd) }
    var attributes = stat()
    guard fstat(fd, &attributes) == 0,
          attributes.st_mode & mode_t(S_IFMT) == mode_t(S_IFREG),
          attributes.st_mode & 0o7777 == 0o600,
          attributes.st_uid == getuid(), attributes.st_nlink == 1,
          (64...65).contains(attributes.st_size) else { return nil }
    var bytes = [UInt8](repeating: 0, count: Int(attributes.st_size))
    guard Darwin.read(fd, &bytes, bytes.count) == bytes.count,
          let value = String(bytes: bytes, encoding: .utf8) else { return nil }
    let key = value.hasSuffix("\n") ? String(value.dropLast()) : value
    guard key.range(of: "^[a-fA-F0-9]{64}$", options: .regularExpression) != nil else { return nil }
    return key
}

// MARK: - The page's console (previews of web frontends)

/// What a previewed page writes to its console, its uncaught errors and its failed loads, posted to
/// the app. The same hook as `check_web` (scripts/developer-support/web_check.swift), with every
/// console level, so the person sees what the job's checker saw. Installed before any page script.
let webConsoleHook = """
(() => {
  const post = (level, text) => { try { window.webkit.messageHandlers.earendelConsole.postMessage({level, text: String(text).slice(0, 2000)}); } catch (_) {} };
  const show = (v) => { try { return typeof v === 'string' ? v : (v instanceof Error ? (v.name + ': ' + v.message) : JSON.stringify(v)); } catch (_) { return String(v); } };
  for (const level of ['log', 'info', 'warn', 'error', 'debug']) {
    const original = console[level].bind(console);
    console[level] = (...args) => { post(level, args.map(show).join(' ')); original(...args); };
  }
  window.addEventListener('error', (e) => {
    if (e.target && e.target !== window && (e.target.src || e.target.href)) { post('error', 'non caricato: ' + (e.target.src || e.target.href)); return; }
    post('error', (e.message || 'errore') + (e.lineno ? ' (riga ' + e.lineno + ')' : ''));
  }, true);
  window.addEventListener('unhandledrejection', (e) => post('error', 'promessa rifiutata: ' + show(e.reason)));
})();
"""

/// One console line as the person reads it.
struct WebConsoleEntry: Equatable {
    let level: String
    let text: String

    /// Only the levels the hook sends; anything else is a plain log line.
    init(level: String, text: String) {
        self.level = ["log", "info", "warn", "error", "debug"].contains(level) ? level : "log"
        self.text = String(text.prefix(2000))
    }

    var prefix: String {
        switch level {
        case "error": return L("errore")
        case "warn": return "avviso"
        case "info": return "info"
        case "debug": return "debug"
        default: return "log"
        }
    }
}

/// The message handler kept apart from the view: WKUserContentController holds its handlers strongly.
private final class WebConsoleRelay: NSObject, WKScriptMessageHandler {
    weak var console: WebConsoleView?

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any] else { return }
        console?.append(WebConsoleEntry(level: body["level"] as? String ?? "log", text: body["text"] as? String ?? ""))
    }
}

/// The console pane under a preview: newest line last, errors and warnings marked, a bounded log.
final class WebConsoleView: NSView {
    static let limit = 500
    private(set) var entries: [WebConsoleEntry] = []
    let heading = NSTextField(labelWithString: "Console")
    let counts = NSTextField(labelWithString: "")
    let clear = NSButton(title: L("Pulisci"), target: nil, action: nil)
    let text: NSTextView
    private let scroll: NSScrollView
    private let relay = WebConsoleRelay()

    override init(frame: NSRect) {
        scroll = NSTextView.scrollableTextView()
        text = scroll.documentView as! NSTextView
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        relay.console = self
        heading.font = .systemFont(ofSize: 11, weight: .semibold)
        heading.textColor = EarendelPalette.accent
        counts.font = .systemFont(ofSize: 11)
        counts.textColor = .secondaryLabelColor
        clear.bezelStyle = .inline
        clear.controlSize = .small
        clear.target = self
        clear.action = #selector(clearAll(_:))
        text.isEditable = false
        text.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        text.textContainerInset = NSSize(width: 6, height: 4)
        text.setAccessibilityLabel(L("Console della pagina"))
        scroll.borderType = .bezelBorder
        [heading, counts, clear, scroll].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        NSLayoutConstraint.activate([
            heading.topAnchor.constraint(equalTo: topAnchor),
            heading.leadingAnchor.constraint(equalTo: leadingAnchor),
            counts.firstBaselineAnchor.constraint(equalTo: heading.firstBaselineAnchor),
            counts.leadingAnchor.constraint(equalTo: heading.trailingAnchor, constant: 8),
            clear.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            clear.trailingAnchor.constraint(equalTo: trailingAnchor),
            clear.leadingAnchor.constraint(greaterThanOrEqualTo: counts.trailingAnchor, constant: 8),
            scroll.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 4),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        render()
    }

    required init?(coder: NSCoder) { nil }

    /// Installs the hook and the handler in a preview's configuration (before its first load).
    func attach(to controller: WKUserContentController) {
        controller.addUserScript(WKUserScript(source: webConsoleHook, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        controller.add(relay, name: "earendelConsole")
    }

    func append(_ entry: WebConsoleEntry) {
        entries.append(entry)
        if entries.count > Self.limit { entries.removeFirst(entries.count - Self.limit) }
        render()
    }

    func reset() {
        entries.removeAll()
        render()
    }

    @objc private func clearAll(_ sender: Any?) { reset() }

    private func render() {
        let errors = entries.filter { $0.level == "error" }.count
        let warnings = entries.filter { $0.level == "warn" }.count
        let countsText = [
            errors == 1 ? L("1 errore") : L("\(errors) errori"),
            warnings == 1 ? L("1 avviso") : L("\(warnings) avvisi"),
            entries.count == 1 ? L("1 riga") : L("\(entries.count) righe"),
        ]
        counts.stringValue = entries.isEmpty ? L("nessun messaggio") : countsText.joined(separator: " · ")
        let output = NSMutableAttributedString()
        let font = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)
        for entry in entries {
            let color: NSColor = entry.level == "error" ? .systemRed : entry.level == "warn" ? .systemOrange : .labelColor
            output.append(NSAttributedString(string: "[\(entry.prefix)] \(entry.text)\n", attributes: [.font: font, .foregroundColor: color]))
        }
        text.textStorage?.setAttributedString(output)
        text.scrollToEndOfDocument(nil)
        setAccessibilityLabel(L("Console: \(counts.stringValue)"))
    }
}

/// A live preview of a web page Arc delivered: the host serves a snapshot of the project's files on
/// a private 127.0.0.1 port, the page runs with its scripts, every load outside that origin is
/// blocked (as in `check_web`), nothing is stored, and the console shows under the page.
final class LivePreviewWindow: NSObject, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate {
    let panel = WindowChrome.panel(NSRect(x: 0, y: 0, width: 1000, height: 760), style: [.titled, .closable, .resizable, .miniaturizable])
    let page: WKWebView
    let console = WebConsoleView(frame: .zero)
    let origin: String
    var onClose: (() -> Void)?

    init(url: URL, title: String) {
        origin = "\(url.scheme ?? "http")://\(url.host ?? "127.0.0.1"):\(url.port ?? 80)"
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController = WKUserContentController()
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        console.attach(to: configuration.userContentController)
        page = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        panel.title = L("Anteprima dal vivo · \(title)")
        panel.isReleasedWhenClosed = false
        panel.minSize = NSSize(width: 640, height: 480)
        panel.delegate = self
        page.navigationDelegate = self
        page.uiDelegate = self
        page.setAccessibilityLabel(L("Anteprima dal vivo di \(title)"))
        let content = panel.contentView!
        [page, console].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; content.addSubview($0) }
        NSLayoutConstraint.activate([
            page.topAnchor.constraint(equalTo: content.safeAreaLayoutGuide.topAnchor, constant: 8),
            page.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            page.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            console.topAnchor.constraint(equalTo: page.bottomAnchor, constant: 8),
            console.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 12),
            console.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -12),
            console.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -12),
            console.heightAnchor.constraint(equalToConstant: 170),
        ])
        // Only the snapshot's origin loads: the rules go in before the page does.
        let escaped = NSRegularExpression.escapedPattern(for: origin + "/").replacingOccurrences(of: "\\", with: "\\\\")
        let rules = """
        [{"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
         {"trigger": {"url-filter": "^\(escaped)"}, "action": {"type": "ignore-previous-rules"}},
         {"trigger": {"url-filter": "^data:"}, "action": {"type": "ignore-previous-rules"}},
         {"trigger": {"url-filter": "^blob:"}, "action": {"type": "ignore-previous-rules"}},
         {"trigger": {"url-filter": "^about:"}, "action": {"type": "ignore-previous-rules"}}]
        """
        WKContentRuleListStore.default()?.compileContentRuleList(forIdentifier: "earendel-live-preview", encodedContentRuleList: rules) { [weak self] list, _ in
            guard let self else { return }
            guard let list else {
                self.console.append(WebConsoleEntry(level: "error", text: L("Anteprima non avviata: le regole che bloccano la rete non sono pronte.")))
                return
            }
            self.page.configuration.userContentController.add(list)
            self.page.load(URLRequest(url: url))
        }
        WindowChrome.place(panel)
    }

    func show() {
        panel.makeKeyAndOrderFront(nil)
    }

    /// The page's own origin only: a link elsewhere never starts, a new window never opens.
    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = navigationAction.request.url else { return decisionHandler(.cancel) }
        let same = url.absoluteString.hasPrefix(origin + "/") || url.absoluteString == "about:blank"
        if !same { console.append(WebConsoleEntry(level: "warn", text: L("bloccato: \(url.absoluteString)"))) }
        decisionHandler(same ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        console.append(WebConsoleEntry(level: "warn", text: L("finestra bloccata: \(navigationAction.request.url?.absoluteString ?? "")")))
        return nil
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        console.append(WebConsoleEntry(level: "info", text: "alert: \(message)"))
        completionHandler()
    }

    func windowWillClose(_ notification: Notification) {
        page.stopLoading()
        page.configuration.userContentController.removeAllScriptMessageHandlers()
        onClose?()
    }
}
