import Carbon.HIToolbox
import Cocoa
import SwiftUI

/// Impostazioni without the app (tests/test_settings_window.py compiles and runs it): every Earendel
/// menu entry opens its section and tab, the saved settings round-trip, the engine file keeps its
/// other keys, the local models read the host's answers, and each button reaches its hook. Set
/// EARENDEL_SETTINGS_RENDER to a directory to also get a PNG of every section, light and dark.
/// No app launch, no host, no network: `fetch` answers from fixtures.
@main
enum SettingsCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func render(_ view: NSView, _ url: URL) {
        view.layoutSubtreeIfNeeded()
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try? bitmap.representation(using: .png, properties: [:])?.write(to: url)
    }

    /// Reopen on a download started elsewhere; a later successful read owns the displayed state.
    static func checkCatalogPolling(_ settings: SettingsWindowController) {
        var pending: [(Int, [String: Any]?) -> Void] = []
        settings.fetch = { path, done in
            if path == "/earendel/models/catalog" { pending.append(done) } else { done(200, [:]) }
        }
        let file: [String: Any] = ["role": "heavy", "name": "Test", "file": "test.gguf"]
        var active = file
        active["download"] = ["state": "downloading", "done": 60, "total": 100]
        var finished = file
        finished["installed"] = true
        settings.close()
        settings.show(.models, pane: 0)
        pending.removeFirst()(200, ["offers": [active]])
        expect(settings.downloadsTimer?.isValid == true, "an active download found on reopening arms the poll")
        settings.downloadsTimer?.fire()
        pending.removeFirst()(503, nil)
        expect(settings.offers.first?.downloading == true, "an unavailable catalog preserves the active transfer")
        settings.downloadsTimer?.fire()
        var verifying = file
        verifying["download"] = ["state": "verifying", "done": 60, "total": 100]
        pending.removeFirst()(200, ["offers": [verifying]])
        expect(settings.libraryStore.models.first { $0.id == "test.gguf" }?.offer?.download?.state == "verifying",
               "a transfer that changes phase without receiving another byte updates the library")
        expect(settings.libraryStore.models.first { $0.id == "test.gguf" }?.offer?.stateText == L("Verifica e installazione dei file scaricati…"),
               "verification is visible even though the number of bytes stays the same")
        settings.downloadsTimer?.fire()
        settings.refreshModels()
        let older = pending.removeFirst()
        pending.removeFirst()(200, ["offers": [finished]])
        older(200, ["offers": [active]])
        settings.downloadsTimer?.fire()
        expect(settings.offers.first?.installed == true && settings.downloadsTimer == nil && pending.isEmpty,
               "a verified download stays terminal when an older percent arrives late")
        settings.close()
    }

    static func main() {
        let badOffer = ModelOffer(["role": "medium", "name": "test", "file": "test", "download": ["state": "downloading", "done": Int64.max, "total": 1]])!
        expect(!badOffer.stateText.contains("%") && badOffer.actionTitle == L("Annulla"), "inconsistent offer counters have no percentage")
        _ = NSApplication.shared
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent("settings-check-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: temp) }
        let defaults = UserDefaults(suiteName: "earendel-settings-\(UUID().uuidString)")!
        let prefs = AvatarPrefs(defaults: defaults, folder: temp.appendingPathComponent("support"))

        // The sections, in order, each with a title and a symbol that exists.
        expect(SettingsSection.allCases.map(\.title) == ["Generale", "Aspetto", "Notifiche", "Scorciatoie", "Chat", "Sessioni", "Modelli", "Progetti", "Spazio di lavoro", "Sicurezza", "Connessioni", "Voce", "Memoria e copia", "Diagnostica", "Avanzate"],
               "sections: \(SettingsSection.allCases.map(\.title))")
        for section in SettingsSection.allCases {
            expect(NSImage(systemSymbolName: section.symbol, accessibilityDescription: nil) != nil, "symbol of \(section): \(section.symbol)")
        }

        // The menu keeps its entries, in the old order; each lands on the section that holds it.
        let landing = Dictionary(uniqueKeysWithValues: settingsMenuEntries.map { ($0.title, $0) })
        let expected: [(String, SettingsSection, Int)] = [
            ("Lingua", .general, 0), ("Copia di sicurezza", .memory, 1), ("Modelli di Arc…", .models, 0),
            ("Esporta diagnostica runtime (24 ore)…", .diagnostics, 1), ("Verifica Earendel…", .diagnostics, 0),
            ("Modelli cloud…", .models, 1), ("Progetti locali…", .projects, 0), ("App collegate…", .connections, 1),
            ("Sviluppo con un piano per giro…", .advanced, 0), ("Avvisa quando Arc finisce un lavoro…", .notifications, 0),
            ("Tieni sveglio il Mac mentre Arc lavora…", .general, 1),
        ]
        expect(settingsMenuEntries.map(\.title) == expected.map(\.0), "menu order: \(settingsMenuEntries.map(\.title))")
        for (title, section, pane) in expected {
            expect(landing[title]?.section == section && landing[title]?.pane == pane, "\(title) → \(section) \(pane)")
        }
        expect(!settingsMenuEntries.contains { $0.title.contains("precedente") || $0.title.isEmpty }, "the engine entry says what it does; no empty menu title")

        var fixtures: [String: (Int, [String: Any]?)] = [
            "/earendel/models/catalog": (200, ["verified_on": "2026-11-01", "choices": [
                ["title": "Inkling 2 Mini", "role": "heavy", "quant": "Q8_0", "window": 262_144, "gb": 38.8, "disk_bytes": 27_820_099_264,
                 "file": "Inkling-2-Mini-Q8_0.gguf", "fits": true, "light_beside": false, "default": true],
                ["title": "Qwen3.6 35B-A3B", "role": "heavy", "quant": "Q8_0", "window": 262_144, "gb": 42.1, "fits": false, "light_beside": false, "default": false],
                ["title": "Gemma 4 E4B", "role": "light", "quant": "Q8_0", "window": 32_768, "gb": 6.0, "fits": true, "light_beside": false, "default": false],
            ], "offers": [
                ["role": "heavy", "name": "Qwen3.6 35B-A3B", "about": "La base di Arc Heavy.", "file": "Qwen3.6-35B-A3B-Q4_K_M.gguf", "size_bytes": 21_033_759_872,
                 "license": "apache-2.0", "params": "36 miliardi, 3 attivi", "fits": true, "badges": ["Ci sta sul tuo Mac", "Contesto 256K pieno", "Consigliato"], "source": "https://huggingface.co/x"],
                ["role": "light", "name": "Granite 4.2 8B", "file": "granite-4.2-8b-Q4_K_M.gguf", "size_bytes": 5_347_917_952, "license": "apache-2.0", "fits": false,
                 "badges": ["Troppo grande per questo Mac"]],
            ]]),
            "/earendel/machine": (200, ["memory_gb": 68.72, "budget_gb": 41.23, "available_gb": 30.0, "used_gb": 11.09,
                                        "loaded": [["name": "qwen3.5:9b", "label": "Arc Light", "gb": 11.09]], "roles": []]),
            "/earendel/status": (200, ["downloads": ["downloads_on": true, "working": "qwen3.6:35b-coding", "models": [
                ["name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true, "model": "qwen3.5:9b", "title": "Qwen3.5 9B", "quant": "Q4_K_M", "ctx": 262_144,
                 "slots": 1, "path": "/Users/x/Library/Application Support/Earendel/engine/models/qwen3.5-9b.gguf", "size_bytes": 5_680_000_000],
                ["name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "downloaded", "usable": true],
                ["name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "paused", "usable": false, "model": "qwen3.6:35b-coding", "title": "Inkling 2 Mini", "quant": "Q4_K_M", "ctx": 262_144, "slots": 2],
            ]]]),
        ]
        var asked: [String] = []
        let settings = SettingsWindowController(prefs: prefs, defaults: defaults)
        // The check's window opens at its least size (no work window, no screen).
        settings.anchorFrame = { nil }
        settings.screenFrame = { nil }
        settings.fetch = { path, done in asked.append(path); let answer = fixtures[path] ?? (0, nil); done(answer.0, answer.1) }
        settings.arc.hostURL = temp.appendingPathComponent("support/arc-settings.json")
        expect(settings.current == .general, "a first open shows Generale")
        expect(settings.window?.title == "Impostazioni" && settings.window?.titlebarAppearsTransparent == true, "Impostazioni, no grey title bar")
        expect(settings.rows.count == SettingsSection.allCases.count && settings.panes.count == SettingsSection.allCases.count, "a row and a pane per section")

        // Each menu entry: that section only, open in the sidebar with its subsection selected, the
        // breadcrumb saying where, the subsection's page (paged sections) shown.
        for entry in settingsMenuEntries {
            settings.show(entry.section, pane: entry.pane)
            expect(settings.current == entry.section && settings.sub == entry.pane, "\(entry.title): \(settings.current) \(settings.sub)")
            for (section, pane) in settings.panes { expect(pane.isHidden == (section != entry.section), "\(entry.title): only \(entry.section) shown") }
            expect(settings.rows[entry.section]!.expanded && settings.rows.filter { $0.value.expanded }.count == 1, "\(entry.title): its section open")
            if entry.section.subsections.count > 1 {
                expect(settings.subRows.map(\.title.stringValue) == entry.section.subsections && settings.subRows[entry.pane].selected
                       && settings.subRows.filter(\.selected).count == 1, "\(entry.title): subsections \(settings.subRows.map(\.title.stringValue))")
            }
            expect(settings.breadcrumb.text == settingsBreadcrumb(entry.section, sub: entry.pane).joined(separator: " › "), "\(entry.title): \(settings.breadcrumb.text)")
            if entry.section.paged {
                for (index, page) in settings.pages[entry.section]!.enumerated() { expect(page.isHidden == (index != entry.pane), "\(entry.title): page \(index)") }
            }
            if entry.section == .memory { expect(settings.memory.view.isHidden == (entry.pane == 1), "\(entry.title): Memoria page \(entry.pane == 0 ? "shown" : "hidden")") }
            if entry.section != .connections { expect(!settings.connectors.isShown, "\(entry.title): Connettori stops polling") }
        }
        expect(settings.breadcrumb.text == "Impostazioni › Generale › Lavoro di Arc", "breadcrumb: \(settings.breadcrumb.text)")
        settings.show(.models, pane: 1)
        expect(settings.breadcrumb.text == "Impostazioni › Modelli › Fornitori cloud", "breadcrumb: \(settings.breadcrumb.text)")
        settings.show(.projects)
        expect(settings.breadcrumb.text == "Impostazioni › Progetti" && settings.subRows.isEmpty, "one subsection: no children, no third part")
        settings.show(.connections, pane: 0)
        settings.subClicked(settings.subRows[1])
        expect(settings.sub == 1 && !settings.connectors.isShown && !settings.pages[.connections]![1].isHidden, "a subsection click: App collegate")
        // Live on b17 (2026-12-04) this page left the page column: it started left of the breadcrumb and
        // its long line did not wrap. Like every page, it sits in the column the breadcrumb starts.
        // A window as wide as the one on the M2 (1445 pt): narrower ones hide it.
        let (anchorFrame, screenFrame) = (settings.anchorFrame, settings.screenFrame)
        settings.close()
        settings.anchorFrame = { NSRect(x: 0, y: 0, width: 1525, height: 870) }
        settings.screenFrame = { NSRect(x: 0, y: 0, width: 1800, height: 1100) }
        settings.show(.connections, pane: 1)
        let appsPage = settings.pages[.connections]![1]
        appsPage.window?.contentView?.layoutSubtreeIfNeeded()
        let column = settings.breadcrumb.convert(settings.breadcrumb.bounds, to: nil).minX
        func labels(_ node: NSView) -> [NSTextField] {
            node.subviews.flatMap { ($0 as? NSTextField).map { [$0] } ?? [] + labels($0) }
        }
        for label in labels(appsPage) where !label.isHidden && !label.stringValue.isEmpty {
            let box = label.convert(label.alignmentRect(forFrame: label.bounds), to: nil)
            expect(abs(box.minX - column) < 1.5 && box.maxX <= column + SettingsStyle.contentWidth + 1.5,
                   "App collegate in the page column: \(label.stringValue.prefix(20)) \(Int(box.minX))...\(Int(box.maxX)), column from \(Int(column))")
        }
        // Every page's title starts in that column (live: Aspetto › Finestra shrank to its cards).
        for section in SettingsSection.allCases {
            for sub in section.paged ? Array(section.subsections.indices) : [0] {
                settings.select(section, pane: sub)
                settings.window?.contentView?.layoutSubtreeIfNeeded()
                // Connettori and Memoria sit beside their slot, not inside it.
                let titles = (settings.pages[section]! + [settings.connectors.view, settings.memory.view]).flatMap(labels).filter { !$0.isHiddenOrHasHiddenAncestor && ($0.font?.pointSize ?? 0) >= 20 }
                expect(!titles.isEmpty, "\(section) \(sub): a page title")
                for title in titles {
                    let at = title.convert(title.alignmentRect(forFrame: title.bounds), to: nil).minX
                    expect(abs(at - column) < 1.5, "\(section) \(sub): «\(title.stringValue)» at \(Int(at)), column from \(Int(column))")
                }
            }
        }
        settings.close()
        (settings.anchorFrame, settings.screenFrame) = (anchorFrame, screenFrame)
        settings.show(.connections, pane: 1)
        settings.subClicked(settings.subRows[0])
        expect(settings.connectors.isShown && settings.connectors.view.superview != nil && settings.connectors.view.close.isHidden,
               "Connettori embedded, without its back button")
        settings.close()
        settings.windowWillClose(Notification(name: NSWindow.willCloseNotification))
        expect(!settings.connectors.isShown, "closing the window stops Connettori's poll")

        // A click on a row, and the last section opens again next time.
        settings.rowClicked(settings.rows[.diagnostics]!)
        expect(settings.current == .diagnostics && SettingsSection.last(defaults) == .diagnostics, "row click; remembered")
        expect(SettingsWindowController(prefs: prefs, defaults: defaults).current == .diagnostics, "a new window opens on the last section")

        defaults.set("providers", forKey: SettingsSection.lastKey)
        let restored = SettingsWindowController(prefs: prefs, defaults: defaults)
        expect(restored.current == .models && restored.sub == 1, "an RC3 saved Providers page reopens the cloud providers pane")

        // Modelli di Arc: the three local models as the engine describes them; Heavy like the others.
        asked = []
        settings.show(.models, pane: 0)
        expect(asked == ["/earendel/status", "/earendel/machine", "/earendel/models/catalog"], "asked: \(asked)")
        expect(settings.offers.map(\.name) == ["Qwen3.6 35B-A3B", "Granite 4.2 8B"] && settings.offers[0].detail.contains("Ci sta sul tuo Mac · Contesto 256K pieno")
               && settings.offers[0].detail.contains("Apache 2.0") && settings.libraryStore.models.contains { $0.id == "granite-4.2-8b-Q4_K_M.gguf" }, "catalog: \(settings.offers.map(\.detail))")
        // «Modelli per questo Mac» (founder, 2026-11-29): the models that fit first, most capable first, then
        // those that need a larger Mac; each with its facts here.
        expect(settings.choices.map(\.title) == ["Inkling 2 Mini", "Qwen3.6 35B-A3B", "Gemma 4 E4B"], "choices: \(settings.choices.map(\.title))")
        expect(settings.choices[0].facts == "Q8_0 · contesto 256K · 38,8 GB di memoria · 27,8 GB su disco · da solo, senza Arc Light", "facts: \(settings.choices[0].facts)")
        let choices = settings.libraryStore.models.filter { $0.choice != nil }
        expect(choices.filter(\.compatible).map(\.name) == ["Inkling 2 Mini", "Gemma 4 E4B"] &&
               choices.filter { !$0.compatible }.map(\.name) == ["Qwen3.6 35B-A3B"], "choices retain compatibility")
        expect(settings.localRows.map(\.title) == ["Arc Light", "Arc Medium", "Arc Heavy"], "rows: \(settings.localRows.map(\.title))")
        expect(settings.localRows[0].status == "in memoria, pronto" && settings.localRows[2].status.hasPrefix("in pausa"), "states: \(settings.localRows.map(\.status))")
        expect(settings.localRows[0].facts.hasPrefix("Qwen3.5 9B · Q4_K_M · 5") && settings.localRows[0].facts.hasSuffix("contesto 256K · 1 richiesta alla volta")
               && settings.localRows[0].path?.hasSuffix("qwen3.5-9b.gguf") == true, "facts: \(settings.localRows[0].facts)")
        expect(settings.localRows[2].facts == "Inkling 2 Mini · Q4_K_M · contesto 256K · 2 richieste insieme" && settings.localRows[2].canDownload, "Heavy stopped: download here")
        let levels = settings.libraryStore.levels
        expect(levels[0].model == "Qwen3.5 9B" && levels[0].cardFacts == "5,7 GB · 256K" && levels[0].cardState == "in memoria",
               "role cards expose the current model, size, context and loaded state")
        expect(levels[1].cardState == "scaricato" && levels[2].cardState == "da scaricare" && levels[2].canDownload,
               "downloaded and configurable roles")
        expect(levels.filter(\.working).map(\.role) == ["heavy"] && levels[1].purpose == "lavori e chat lunghe",
               "working level and purpose come from the engine")
        // The engine's name for the model when it gives one (`title`).
        var titled = fixtures["/earendel/status"]!.1!
        var titledModels = (titled["downloads"] as! [String: Any])["models"] as! [[String: Any]]
        titledModels[2]["title"] = "Qwen3.6 35B-A3B coding"
        titled["downloads"] = ["downloads_on": true, "models": titledModels]
        expect(localModelRows(DownloadsStatus(status: titled))[2].model == "Qwen3.6 35B-A3B coding", "the engine's title on the card")
        // The tier of a catalog model comes from its data, one rule for every row (arcTier).
        let tiers = [(5_198_911_904 + 858_283_168, "8,9 miliardi", "Ministral 3 8B", "light"), (5_027_783_488, "8,2 miliardi", "Qwen3 8B", "light"),
                     (19_603_117_536, "27,8 miliardi", "Qwen3.8 27B", "medium"), (14_334_432_256, "24 miliardi", "Magistral Small 2509", "medium"),
                     (17_721_455_328, "29,3 miliardi", "Granite 4.2 30B", "medium"),
                     (21_033_759_872, "36 miliardi, 3 attivi", "Qwen3.6 35B-A3B", "heavy"), (17_988_419_552, "30,5 miliardi, 3 attivi", "Qwen3-Coder 30B-A3B", "heavy"),
                     (18_244_193_920, "31,2 miliardi, esperti misti", "GLM-4.7-Flash", "heavy"), (18_000_000_000, "", "Some Coder 20B", "heavy")]
        for (size, params, name, tier) in tiers {
            expect(arcTier(sizeBytes: Int64(size), params: params, name: name) == tier, "\(name) is for \(tier): \(arcTier(sizeBytes: Int64(size), params: params, name: name))")
        }
        expect(settings.machine?.rows.map(\.0) == ["Memoria unificata", "Per i modelli di Arc", "Libera adesso", "In uso dai modelli"]
               && settings.machine?.rows[3].1 == "11,1 GB: Arc Light 11,1 GB", "Questo Mac: \(settings.machine?.rows ?? [])")
        expect(settings.machine?.warning == nil, "no swap word when swap has room")
        // final26: «Libera adesso 48,8 GB» beside «In uso dai modelli 36,4 GB» on a 68.7 GB Mac, and
        // swap almost full with no word. Free and used never add up past the Mac; full swap is said.
        let paged = MachineInfo(["memory_gb": 68.72, "budget_gb": 41.23, "available_gb": 48.8, "used_gb": 36.4,
                                 "loaded": [["label": "Arc Light", "gb": 11.09], ["label": "Arc Heavy", "gb": 25.31]], "roles": [],
                                 "swap_used_gb": 37.74, "swap_total_gb": 38.66, "swap_almost_full": true])!
        expect(paged.rows.first { $0.0 == "Libera adesso" }?.1 == "32,3 GB", "free beside the models: \(paged.rows)")
        expect(paged.warning == "Swap quasi pieno: macOS ne usa 37,7 GB su 38,7. Il Mac rallenta; chiudi qualche app o un modello.", "swap: \(paged.warning ?? "none")")
        // First start 2026-12-01: «14.6 GB su 16.1» on an English run.
        let (spoken, table) = (L10n.language, L10n.table)
        L10n.language = "en"
        L10n.table = NSDictionary(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("en.lproj/Localizable.strings")) as? [String: String] ?? [:]
        expect(paged.warning?.contains(" of 38") == true && paged.warning?.contains(" su ") == false, "swap in English: \(paged.warning ?? "none")")
        let italianDescription = "Il Light di prima: più lento del 4B e quasi il doppio della memoria."
        let englishOffer = ModelOffer(["file": "light.gguf", "name": "Light", "role": "light", "about": italianDescription])!
        expect(settings.libraryStore.pairingSummary(for: LibraryModel(choice: nil, offer: englishOffer, note: nil)) ==
               "The previous Light: slower than the 4B and almost twice the memory.", "catalog descriptions use the selected language")
        let endpointView = CloudSettingsView(client: WorkspaceClient(), custom: true)
        expect(endpointView.sections["custom"]?.key.placeholderString == "Paste the key (optional)", "custom key placeholder is completely localized")
        // The sidebar's sections say «collapsed»/«expanded» to VoiceOver, not «chiusa»/«aperta».
        let nav = SettingsNavRow(section: .models, sub: nil, title: "Models")
        nav.expanded = true
        let states = [nav.accessibilityValue() as? String]
        nav.expanded = false
        expect(states + [nav.accessibilityValue() as? String] == ["expanded", "collapsed"], "sidebar states in English: \(states)")
        (L10n.language, L10n.table) = (spoken, table)
        fixtures["/earendel/machine"] = (200, ["memory_gb": 68.72, "available_gb": 3.9, "used_gb": 36.4, "loaded": [], "roles": [],
                                               "swap_used_gb": 37.74, "swap_total_gb": 38.66, "swap_almost_full": true])
        settings.refreshModels()
        expect(settings.libraryStore.warning?.hasPrefix("Swap quasi pieno") == true && MachineInfo.footnote.contains("stessi contatori di macOS"),
               "the page explains free memory and warns about swap")
        // final27 (2026-11-02, live at 1100 pt): «Libera adesso 5,8» without «GB»: the one-line facts
        // squeezed the text. Every fact is whole at the least window size.
        fixtures["/earendel/machine"] = (200, ["memory_gb": 68.72, "budget_gb": 41.23, "available_gb": 5.8, "used_gb": 36.4, "disk_free_gb": 166.2,
                                               "loaded": [["label": "Arc Medium", "gb": 25.3], ["label": "Arc Light", "gb": 11.1]], "roles": []])
        settings.refreshModels()
        // With a mouse, macOS shows the scroll bar beside the page (15 pt less for the column).
        (settings.pages[.models]![0] as? NSScrollView)?.scrollerStyle = .legacy
        settings.window?.layoutIfNeeded()
        expect(settings.window?.contentView?.frame.width == 1100, "the least width: \(String(describing: settings.window?.contentView?.frame.width))")
        let factTexts = settings.libraryStore.info?.facts.map { $0.1 } ?? []
        expect(factTexts == ["68,7 GB di memoria", "In uso dai modelli 36,4 GB", "Libera adesso 5,8 GB", "Disco libero 166,2 GB"],
               "memory and disk measures on this Mac: \(factTexts)")
        // final27: «Qwen3.8 27B · Il modello di Arc Medium» offered «Scarica · 19,6 GB» with Arc Medium
        // on the Mac. The engine says the level has it (`arc_level`): no download, said as present.
        fixtures["/earendel/models/catalog"] = (200, ["offers": [
            ["role": "medium", "name": "Qwen3.8 27B", "file": "q38.gguf", "size_bytes": 19_603_117_536, "fits": true, "badges": ["Consigliato"],
             "installed": false, "in_use": false, "arc_level": "medium"],
            ["role": "medium", "name": "Qwen3.8 27B in uso", "file": "q38-used.gguf", "size_bytes": 19_603_117_536, "fits": true, "badges": [],
             "installed": false, "in_use": true, "arc_level": "medium"],
        ]])
        settings.refreshModels()
        expect(settings.libraryStore.installed.isSuperset(of: ["q38.gguf", "q38-used.gguf"]) &&
               settings.offers.map(\.stateText) == ["Già sul Mac · Arc Medium", "In uso come Medium"],
               "Arc's shipped files are installed and never offered for download")
        fixtures["/earendel/status"] = (0, nil)
        settings.refreshModels()
        expect(settings.localRows.map(\.status) == ["Stato non disponibile", "Stato non disponibile", "Stato non disponibile"], "no downloads: \(settings.localRows.map(\.status))")

        // Generale: language and the two work settings, saved where the app reads them.
        var locale = ""
        var workChanged = 0
        settings.onLanguage = { locale = $0 }
        settings.onWorkSettingsChanged = { workChanged += 1 }
        settings.load()
        expect(settings.notify.state == .on && settings.awake.state == .on, "both on by default")
        settings.language.selectItem(at: 1)
        settings.languageChanged(nil)
        expect(locale == "en-US" && SettingsWindowController.chatLocale(defaults) == "en-US", "English")
        settings.language.selectItem(at: 0)
        settings.languageChanged(nil)
        expect(locale == "it-IT" && SettingsWindowController.chatLocale(defaults) == "it-IT", "Italiano")
        settings.notify.state = .off
        settings.workSettingChanged(nil)
        expect(settings.notify is SettingsSwitch && settings.awake is SettingsSwitch && settings.onePlan is SettingsSwitch, "on/off is a switch")

        // final26 #5–#8: not resizable by hand; a page per subsection; only Impostazioni's own
        // controls on its pages; every row's words stop at the same column.
        expect(settings.window?.styleMask.contains(.resizable) == false && settings.window?.contentView?.frame.size == SettingsStyle.windowSize,
               "the least size without a work window: \(String(describing: settings.window?.contentView?.frame.size))")
        // As large as the work window less 50 pt a side, at least 1100×760, at most the screen.
        let screen = NSRect(x: 0, y: 0, width: 1728, height: 1080)
        expect(SettingsWindowController.size(anchor: NSRect(x: 0, y: 0, width: 1600, height: 1000), screen: screen) == NSSize(width: 1500, height: 900), "the work window's size less the margins")
        expect(SettingsWindowController.size(anchor: NSRect(x: 0, y: 0, width: 900, height: 600), screen: screen) == SettingsStyle.windowSize, "never below the least size")
        expect(SettingsWindowController.size(anchor: nil, screen: screen) == NSSize(width: 1628, height: 980), "alone: the screen less the margins")
        expect(SettingsWindowController.size(anchor: NSRect(x: 0, y: 0, width: 3000, height: 2000), screen: screen) == NSSize(width: 1728, height: 1080), "never above the screen")
        expect(SettingsStyle.windowSize.width >= 1100 && SettingsStyle.windowSize.height >= 760, "the least size: \(SettingsStyle.windowSize)")
        // Centred on the work window, but whole on the screen: a 760×650 work window at the screen's
        // corner would put a 1100×760 Impostazioni 170 pt past the left edge and 55 pt below.
        expect(SettingsWindowController.origin(size: NSSize(width: 1500, height: 900), anchor: NSRect(x: 100, y: 50, width: 1600, height: 1000), screen: screen) == NSPoint(x: 150, y: 100),
               "centred on the work window")
        expect(SettingsWindowController.origin(size: SettingsStyle.windowSize, anchor: NSRect(x: 0, y: 0, width: 760, height: 650), screen: screen) == NSPoint(x: 0, y: 0),
               "kept on the screen at its corner")
        expect(SettingsWindowController.origin(size: SettingsStyle.windowSize, anchor: NSRect(x: 1700, y: 900, width: 760, height: 650), screen: screen) == NSPoint(x: 628, y: 320),
               "kept on the screen at the far corner")
        expect(settings.close.symbol == "xmark" && settings.close.superview != nil, "✕ at the top right")
        // Prova guidata 2026-11-27: the ✕ did nothing. The strip that moves the window lies over the
        // title bar area, above every view, and took the click. A click at the ✕ reaches the ✕.
        if let window = settings.window, let content = window.contentView, let frameView = content.superview {
            window.layoutIfNeeded()
            let centre = settings.close.convert(NSPoint(x: settings.close.bounds.midX, y: settings.close.bounds.midY), to: nil)
            let hit = content.hitTest(frameView.convert(centre, from: nil))
            expect(hit === settings.close, "a click at the ✕ reaches it, not \(String(describing: hit))")
        }
        for section in SettingsSection.allCases {
            for sub in section.subsections.indices {
                settings.select(section, pane: sub)
                settings.window?.layoutIfNeeded()
                expect(settings.window?.contentView?.frame.size == SettingsStyle.windowSize, "\(section) \(sub) keeps the size: \(String(describing: settings.window?.contentView?.frame.size))")
            }
        }
        for section in SettingsSection.allCases where section.subsections.count > 1 {
            expect(settings.pages[section]?.count == section.subsections.count, "\(section): a page per subsection (\(settings.pages[section]?.count ?? 0))")
        }
        func views(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(views) }
        settings.window?.layoutIfNeeded()
        for (section, list) in settings.pages {
            // Every page, the embedded ones too (Account, Chiavi API, Endpoint personalizzati, Connettori, Memoria).
            for page in list {
                for view in views(page) {
                    let isLibrarySearch = (view as? NSTextField).map { field in
                        field.placeholderString == L("Cerca un modello") && !field.isBezeled && !field.isBordered
                            && sequence(first: view, next: \.superview).contains { $0 is NSHostingView<LocalModelLibrary> }
                    } ?? false
                    let native = (view is NSSwitch) || (view is NSPopUpButton && !(view is SettingsPopUp))
                        || (view is NSSegmentedControl && !(view is SettingsPills))
                        || ((view as? NSButton).map { !($0 is SettingsButton) && !($0 is SettingsPopUp) && ($0.isBordered || $0.bezelStyle == .rounded) } ?? false)
                        || (view is NSTextField && (view as! NSTextField).isEditable && !(view is SettingsField) && !(view is SettingsSecureField) && !isLibrarySearch)
                        || (view is NSTextView && (view as! NSTextView).isEditable && !sequence(first: view, next: \.superview).contains { $0 is SettingsTextArea || $0 is NSTextField })
                        || ((view as? NSScrollView).map { $0.borderType != .noBorder } ?? false)
                    expect(!native, "\(section): a native control on the page: \(type(of: view)) \((view as? NSButton)?.title ?? "")")
                }
                for case let row as SettingsRow in views(page) where row.control != nil && row.bounds.width > 0 {
                    let words = row.titleLabel.convert(row.titleLabel.bounds, to: row)
                    // A label's frame reaches 2 pt past its text on each side.
                    expect(words.maxX - 2 <= row.bounds.width - SettingsStyle.rowInset.right - SettingsStyle.controlColumn - SettingsStyle.controlGap + 0.5,
                           "\(section) \(row.titleLabel.stringValue): the words stop before the control column: \(words) in \(row.bounds)")
                }
            }
        }
        expect(defaults.bool(forKey: ArcWorkSettings.notifyKey) == false && defaults.bool(forKey: ArcWorkSettings.awakeKey) && workChanged == 1, "notify off, awake on")
        settings.load()
        expect(settings.notify.state == .off, "notify off shown again")

        // Avanzate: the earlier engine, written to developer-settings.json without losing the other keys.
        let file = temp.appendingPathComponent("support/developer-settings.json")
        try! FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try! #"{"skill_learning": false}"#.write(to: file, atomically: true, encoding: .utf8)
        settings.engine = DeveloperEngineSetting(url: file)
        settings.load()
        expect(settings.onePlan.state == .off, "the tool loop is the default")
        settings.onePlan.state = .on
        settings.onePlanChanged(nil)
        let written = try! JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
        expect(written["engine"] as? String == "plan" && written["skill_learning"] as? Bool == false, "plan saved, other keys kept: \(written)")
        let mode = (try! FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions] as! NSNumber).intValue
        expect(mode == 0o600, "owner only: \(String(mode, radix: 8))")
        expect(DeveloperEngineSetting(url: file).onePlanPerRound, "read back")
        settings.onePlan.state = .off
        settings.onePlanChanged(nil)
        expect(!DeveloperEngineSetting(url: file).onePlanPerRound, "off again")
        for text in ["not json", "[]", #"{"engine": "goose"}"#, "{}"] {
            try! text.write(to: file, atomically: true, encoding: .utf8)
            expect(!DeveloperEngineSetting(url: file).onePlanPerRound, "only an explicit plan: \(text)")
        }
        expect(!DeveloperEngineSetting(url: temp.appendingPathComponent("manca.json")).onePlanPerRound, "no file: the default")
        let blocked = DeveloperEngineSetting(url: URL(fileURLWithPath: "/dev/null/developer-settings.json"))
        settings.engine = blocked
        settings.onePlan.state = .on
        settings.onePlanChanged(nil)
        expect(settings.onePlan.state == .off && settings.onePlanNote.stringValue.contains("non salvata"), "a failed save puts the box back")

        // The buttons reach the work window's hooks; the checks get this window for their sheets.
        var called: [String] = []
        settings.onOpenProjects = { called.append("projects") }
        settings.onBackup = { called.append("backup") }
        settings.onVerify = { called.append($0 === settings.window ? "verify" : "verify-elsewhere") }
        settings.onExportDiagnostics = { called.append($0 === settings.window ? "export" : "export-elsewhere") }
        for button in [settings.openProjects, settings.backup, settings.verify, settings.export] { button.performClick(nil) }
        expect(settings.removeImage.identifier?.rawValue == "role-danger", "button roles")
        expect(called == ["projects", "backup", "verify", "export"], "hooks: \(called)")
        settings.latestBackup = { "1 novembre 2026, 10:00" }
        settings.load()
        expect(settings.backupLine.stringValue == "Ultima copia: 1 novembre 2026, 10:00", "latest backup: \(settings.backupLine.stringValue)")

        // Italian on every control the window adds.
        for title in [settings.openProjects.title, settings.backup.title, settings.verify.title, settings.export.title]
                      + settingsIndex.flatMap { [$0.title, $0.detail] } + SettingsSection.allCases.flatMap { [$0.title, $0.summary] + $0.subsections } {
            expect(title.range(of: #"\b(the|download|open|settings|backup|verify|export|models|general)\b"#, options: [.regularExpression, .caseInsensitive]) == nil, "Italian: \(title)")
        }

        arcPages(settings, defaults: defaults, temp: temp)
        design(settings, defaults: defaults, temp: temp)

        if let folder = ProcessInfo.processInfo.environment["EARENDEL_SETTINGS_HERMES"] {
            renderProviders(URL(fileURLWithPath: folder), temp: temp)
        }
        if let folder = ProcessInfo.processInfo.environment["EARENDEL_SETTINGS_RENDER"] {
            let window = settings.window!
            expect(window.contentView!.frame.size == SettingsStyle.windowSize, "render size \(window.contentView!.frame.size)")
            for (look, suffix) in [(NSAppearance(named: .aqua)!, "chiaro"), (NSAppearance(named: .darkAqua)!, "scuro")] {
                window.appearance = look
                for section in SettingsSection.allCases {
                    for sub in section.paged ? Array(section.subsections.indices) : [0] {
                        settings.select(section, pane: sub)
                        render(window.contentView!, URL(fileURLWithPath: folder).appendingPathComponent("impostazioni-\(section.rawValue)\(section.paged ? "-\(sub)" : "")-\(suffix).png"))
                    }
                }
                settings.search.stringValue = "budget"
                settings.searchChanged("budget")
                render(window.contentView!, URL(fileURLWithPath: folder).appendingPathComponent("impostazioni-ricerca-\(suffix).png"))
                settings.search.stringValue = ""
                settings.searchChanged("")
            }
        }
        checkCatalogPolling(settings)
        print("PASS")
    }

    /// The pages of ai/settings-complete: each control saves where the app or the host reads it.
    static func arcPages(_ settings: SettingsWindowController, defaults: UserDefaults, temp: URL) {
        let arc = settings.arc
        let host = arc.hostURL
        var sent: [(String, String, [String: Any]?)] = []
        var answers: [String: (Int, [String: Any]?)] = [
            "/api/v1/chats/archived?page=1": (200, ["chats": [["id": "c-1", "title": "Vecchia chat"], ["id": "x y", "title": "rotta"]]]),
            "/earendel/cloud": (200, ["config": ["fallback_model": "qwen3.8:27b"]]),
            "/earendel/cloud/config": (200, [:]),
        ]
        arc.request = { method, path, body, done in sent.append((method, path, body)); let a = answers[path] ?? (200, nil); done(a.0, a.1) }

        // Notifiche: the main switch greys the kinds; each kind saved; Prova notifica says what happened.
        settings.show(.notifications)
        expect(arc.notices.count == 5 && arc.notices[.replyReady]?.state == .on && arc.notices[.approval]?.state == .off, "kinds start as today")
        arc.notify.state = .on
        arc.notices[.approval]?.state = .on
        arc.noticeChanged(nil)
        expect(ArcNotice.approval.allowed(defaults), "approval on")
        arc.notify.state = .off
        arc.noticeChanged(nil)
        expect(!ArcNotice.replyReady.allowed(defaults) && arc.notices.values.allSatisfy { !$0.isEnabled }, "main switch off")
        arc.notify.state = .on
        arc.noticeChanged(nil)
        settings.onTestNotification = nil
        arc.testNotice.performClick(nil)
        expect(arc.testRow.detailLabel.stringValue.contains("finestra di Earendel"), "no hook: \(arc.testRow.detailLabel.stringValue)")
        var opened = 0
        arc.openNotificationSettings = { opened += 1 }
        settings.onTestNotification = { done in done(.denied) }
        arc.testNotice.performClick(nil)
        expect(arc.testRow.detailLabel.stringValue.contains("Impostazioni di Sistema") && opened == 1, "refused: \(arc.testRow.detailLabel.stringValue)")
        settings.onTestNotification = { done in done(.silent) }
        arc.testNotice.performClick(nil)
        expect(arc.testRow.detailLabel.stringValue.contains("Nessuno") && opened == 2, "silent style")
        settings.onTestNotification = { done in done(.notDelivered) }
        arc.testNotice.performClick(nil)
        expect(arc.testRow.detailLabel.stringValue.contains("non l’ha mostrata") && opened == 2, "not delivered")
        settings.onTestNotification = { done in done(.shown) }
        arc.testNotice.performClick(nil)
        expect(arc.testRow.detailLabel.stringValue.hasPrefix("Inviata"), "sent")

        // Scorciatoie: record a new key, a conflict refused, search, reset after asking.
        settings.show(.shortcuts)
        var changed = 0
        settings.onShortcutsChanged = { changed += 1 }
        arc.systemShortcuts = { [] }
        arc.quickEntryShortcut = { QuickEntryShortcut.standard }
        expect(arc.shortcutRows.count == AppShortcuts.all.count && arc.shortcutButtons["newSession"]?.title == "⌘N", "every shortcut listed")
        arc.startRecording("newSession")
        expect(arc.shortcutButtons["newSession"]?.title == "Premi la combinazione…", "recording")
        arc.pressed(QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_T), modifiers: [.command, .option]))
        expect(AppShortcuts.current("newSession", defaults)?.title == "⌥⌘T" && changed == 1 && arc.shortcutButtons["newSession"]?.title == "⌥⌘T", "remapped")
        arc.startRecording("closeTab")
        arc.pressed(QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_V), modifiers: [.command]))
        expect(AppShortcuts.current("closeTab", defaults)?.title == "⌘W" && arc.shortcutRows["closeTab"]!.detailLabel.stringValue.contains("Incolla") && changed == 1, "conflict refused")
        arc.startRecording("closeTab")
        arc.pressed(QuickEntryShortcut.standard)
        expect(arc.shortcutRows["closeTab"]!.detailLabel.stringValue.contains("Quick Entry"), "Quick Entry's key refused")
        arc.shortcutSearch.stringValue = "incolla"
        arc.showShortcuts()
        expect(arc.shortcutRows.keys.sorted() == ["paste"], "search: \(arc.shortcutRows.keys)")
        arc.shortcutSearch.stringValue = ""
        SettingsConfirm.answer = { _ in true }
        arc.resetShortcuts.performClick(nil)
        expect(AppShortcuts.current("newSession", defaults)?.title == "⌘N" && changed == 2, "reset all")
        SettingsConfirm.answer = nil

        // Chat and Avanzate › Limiti: arc-settings.json, only the changes.
        settings.show(.chat)
        arc.personality.selectItem(at: 1)
        arc.hostChanged(arc.personality)
        if let zone = arc.timeZone.itemArray.firstIndex(where: { $0.representedObject as? String == "Asia/Tokyo" }) { arc.timeZone.selectItem(at: zone) }
        arc.hostChanged(arc.timeZone)
        let turns = arc.limitPopups["max_turns"]!
        turns.selectItem(at: turns.itemArray.firstIndex { $0.representedObject as? Int == 120 }!)
        arc.hostChanged(turns)
        expect(arc.redactSecrets.state == .on, "«Oscura i segreti» on from the start")
        arc.redactSecrets.state = .off
        arc.hostChanged(arc.redactSecrets)
        arc.approvalTimeout.selectItem(at: 1)
        arc.hostChanged(arc.approvalTimeout)
        expect(arc.approvalMode.titleOfSelectedItem == "Mai" && arc.approvalMode.itemTitles.contains("Solo rischiosi (consigliato)"), "today's default, the advised one named")
        arc.approvalMode.selectItem(at: 1)
        arc.hostChanged(arc.approvalMode)
        // Terminale di Arc (founder decision 2026-11-29; it pinned «Protetto» as the default until then):
        // open from the start; Protetto and Chiedi are saved at once; going back to «Aperto» asks once.
        expect(arc.terminalLevel.titleOfSelectedItem == "Aperto (predefinito)" && arc.terminalLevel.itemTitles == ["Aperto (predefinito)", "Protetto", "Chiedi"], "three levels, the first is the default")
        expect(ArcHostSettings(url: host).terminalLevel == "open", "no choice: open")
        var asked: [String] = []
        SettingsConfirm.answer = { title in asked.append(title); return false }
        arc.terminalLevel.selectItem(at: 1)
        arc.terminalLevelChanged(arc.terminalLevel)
        expect(asked.isEmpty && ArcHostSettings(url: host).terminalLevel == "protected", "Protetto is saved without a question")
        // First start 2026-12-01: the package copy is the fenced levels' only, fetched when one is turned
        // on; the line says what, how big and why.
        let fencedLine = arc.hostRows["terminalLevel"]?.detailLabel.stringValue ?? ""
        expect(fencedLine.contains("copia dei pacchetti") && fencedLine.contains("0,25 GB") && fencedLine.contains("senza rete"), "turning Protetto on says what downloads: \(fencedLine)")
        arc.terminalLevel.selectItem(at: 0)
        arc.terminalLevelChanged(arc.terminalLevel)
        expect(asked == ["Aprire il terminale di Arc?"] && SettingsConfirm.lastText.contains("tutto quello che può il tuo account") && SettingsConfirm.lastText.contains("«Rivedi o annulla» copre solo la cartella del progetto"), "the warning says what opens and what the undo covers: \(SettingsConfirm.lastText)")
        expect(arc.terminalLevel.indexOfSelectedItem == 1 && ArcHostSettings(url: host).terminalLevel == "protected", "Annulla leaves the chosen Protetto")
        SettingsConfirm.answer = { title in asked.append(title); return true }
        arc.terminalLevel.selectItem(at: 0)
        arc.terminalLevelChanged(arc.terminalLevel)
        expect(asked.count == 2 && arc.terminalLevel.indexOfSelectedItem == 0 && ArcHostSettings(url: host).terminalLevel == "open", "confirmed: open, saved")
        arc.terminalLevel.selectItem(at: 2)
        arc.terminalLevelChanged(arc.terminalLevel)
        expect(asked.count == 2 && ArcHostSettings(url: host).terminalLevel == "ask", "the other levels are saved without a question")
        expect(arc.hostRows["terminalLevel"]?.detailLabel.stringValue.contains("copia dei pacchetti") == true, "Chiedi from open downloads it too")
        SettingsConfirm.answer = nil
        var file = try! JSONSerialization.jsonObject(with: Data(contentsOf: host)) as! [String: Any]
        expect(file["terminal_level"] as? String == "ask", "the level is in the host's file: \(file)")
        expect(file["personality"] as? String == "concisa" && file["time_zone"] as? String == "Asia/Tokyo" && file["max_turns"] as? Int == 120
               && file["redact_secrets"] as? Bool == false && file["approval_minutes"] as? Int == 5 && file["max_helpers"] == nil
               && file["approval_mode"] as? String == "risky", "host file: \(file)")
        // «Consenti sempre» as the host writes it: listed, Togli asks again.
        var withList = file
        withList["allow_commands"] = ["rm -rf build", "mv a b"]
        try! JSONSerialization.data(withJSONObject: withList).write(to: host)
        settings.show(.security)
        expect(arc.allowedRows.map(\.titleLabel.stringValue) == ["rm -rf build", "mv a b"], "allowed: \(arc.allowedRows.map(\.titleLabel.stringValue))")
        (arc.allowedRows[0].control as? NSButton)?.performClick(nil)
        file = try! JSONSerialization.jsonObject(with: Data(contentsOf: host)) as! [String: Any]
        expect(file["allow_commands"] as? [String] == ["mv a b"] && arc.allowedRows.count == 1 && file["personality"] as? String == "concisa", "Togli: \(file)")
        expect(arc.helperNumbers["max_helpers"]?.intValue == 4 && arc.helperNumbers["max_helpers"]?.plus.isEnabled == false, "helpers default shown")
        settings.load()
        expect(arc.personality.indexOfSelectedItem == 1 && arc.limitPopups["max_turns"]?.selectedItem?.representedObject as? Int == 120, "shown again")

        // Sessioni: the archived list with Ripristina; the days saved.
        settings.show(.sessions)
        expect(arc.archivedRows.map(\.titleLabel.stringValue) == ["Vecchia chat"], "archived: \(arc.archivedRows.map(\.titleLabel.stringValue))")
        (arc.archivedRows[0].control as? NSButton)?.performClick(nil)
        expect(sent.contains { $0.0 == "POST" && $0.1 == "/api/v1/chats/c-1/archive" }, "restore: \(sent.map(\.1))")
        arc.autoArchive.selectItem(at: 3)
        arc.sessionsChanged(nil)
        expect(SessionSettings.archiveDays(defaults) == 30, "30 days")
        arc.pickFolder = { _, done in done(temp) }
        arc.projectsFolder.performClick(nil)
        expect(defaults.string(forKey: SessionSettings.projectsFolderKey) == temp.path, "projects folder")

        // Spazio di lavoro: a root, the repositories under it, Importa reaches the hook.
        let repo = temp.appendingPathComponent("code/sito/.git")
        try! FileManager.default.createDirectory(at: repo, withIntermediateDirectories: true)
        settings.show(.workspace)
        arc.pickFolder = { _, done in done(temp.appendingPathComponent("code")) }
        arc.repoRoots.performClick(nil)
        var imported: URL?
        settings.onImportRepository = { imported = $0 }
        expect(arc.repoRows.map(\.titleLabel.stringValue) == ["sito"], "repos: \(arc.repoRows.map(\.titleLabel.stringValue))")
        (arc.repoRows[0].control as? NSButton)?.performClick(nil)
        expect(imported?.lastPathComponent == "sito", "import hook")
        arc.terminalEnv.string = "LANGUAGE=it\nGITHUB_TOKEN=x"
        arc.saveTerminalEnv()
        expect(WorkspaceSettings.env(defaults) == ["LANGUAGE": "it"] && arc.terminalEnvRow.detailLabel.stringValue.contains("segreto"), "env saved, secret refused")

        // Modelli › Riserva: the engine's cloud configuration.
        // Modelli › Sotto-agenti: steps and thinking in arc-settings.json, today's shown first; no minutes
        // (founder, 2026-11-29: no time cap cuts a slow model).
        settings.show(.models, pane: 2)
        expect(arc.helperNumbers["helper_turns"]?.intValue == 10 && arc.limitPopups["helper_minutes"] == nil
               && arc.helperEffort.indexOfSelectedItem == 0, "helpers as today")
        let helperTurns = arc.helperNumbers["helper_turns"]!
        helperTurns.set(20)
        arc.helperEffort.selectItem(at: 1)
        arc.hostChanged(arc.helperEffort)
        let helpersFile = try! JSONSerialization.jsonObject(with: Data(contentsOf: host)) as! [String: Any]
        expect(helpersFile["helper_turns"] as? Int == 20 && helpersFile["helper_effort"] as? String == "off" && helpersFile["helper_minutes"] == nil, "helpers file: \(helpersFile)")
        answers["/earendel/reasoning"] = (200, ["models": Dictionary(uniqueKeysWithValues: ArcHostSettings.jobModels.map { ($0.id, ["title": $0.slot]) })])
        settings.show(.models, pane: 3)
        expect(arc.selectedFallback == "qwen3.8:27b", "the engine's reserve shown")
        arc.fallbackButtons[0].performClick(nil)
        expect(sent.last?.1 == "/earendel/cloud/config" && sent.last?.2?["fallback_model"] as? String == "qwen3.5:9b", "fallback sent")
        answers["/earendel/cloud/config"] = (0, nil)
        arc.fallbackButtons[1].performClick(nil)
        expect(arc.fallbackRow.detailLabel.stringValue.contains("non ha risposto"), "engine down said")

        // Modelli › Sul Mac: a stopped Medium offers «Scarica e configura», which resumes the download.
        settings.fetch = { path, done in
            done(path == "/earendel/status" ? 200 : 0, path == "/earendel/status" ? ["downloads": ["models": [
                ["name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true],
                ["name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "paused", "usable": false, "percent": 40],
            ]]] : nil)
        }
        settings.show(.models, pane: 0)
        expect(settings.localRows.map(\.canDownload) == [false, true, false], "only the stopped Medium: \(settings.localRows.map(\.canDownload))")
        settings.libraryStore.configure("medium")
        expect(sent.contains { $0.0 == "POST" && $0.1 == "/earendel/downloads/resume" }, "download resumed: \(sent.map(\.1))")
        // 64 GB: Arc Heavy is downloaded when the person chooses it; its card's button starts it.
        settings.fetch = { path, done in
            done(path == "/earendel/status" ? 200 : 0, path == "/earendel/status" ? ["downloads": ["models": [
                ["name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true],
                ["name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "on_request", "usable": false],
            ]]] : nil)
        }
        settings.show(.models, pane: 0)
        expect(settings.localRows.map(\.canDownload) == [false, false, true], "Heavy on request: \(settings.localRows.map(\.canDownload))")
        sent.removeAll()
        settings.libraryStore.configure("heavy")
        expect(sent.contains { $0.0 == "POST" && $0.1 == "/earendel/models/download" && $0.2?["role"] as? String == "heavy" }, "Heavy's download asked: \(sent.map { ($0.1, $0.2 ?? [:]) })")
        expect(settings.footerStatus.isHidden || !settings.footerStatus.stringValue.contains("Non scaricato"), "a started download says nothing wrong: \(settings.footerStatus.stringValue)")
        // The engine refuses, or does not answer: the person reads why, not a card that stays the same.
        answers["/earendel/models/download"] = (400, ["error": "unknown level"])
        settings.libraryStore.configure("heavy")
        expect(settings.footerStatus.stringValue == "Non scaricato: unknown level" && !settings.footerStatus.isHidden, "a refused download said: \(settings.footerStatus.stringValue)")
        answers["/earendel/models/download"] = nil
        answers["/earendel/downloads/resume"] = (0, nil)
        settings.libraryStore.configure("heavy")
        expect(settings.footerStatus.stringValue.contains("non ha risposto") && !settings.footerStatus.isHidden, "an engine that does not answer said: \(settings.footerStatus.stringValue)")
        answers["/earendel/downloads/resume"] = nil
        sent.removeAll()

        // Nel cloud (final26 point 25): key, then «Collega», the provider's models with the table's
        // prices, a first choice of the suggested one, a switch per model, the budget at a click.
        let cloud = settings.cloud
        var cloudSent: [(String, [String: Any]?)] = []
        var cloudState: [String: Any] = ["enabled": true, "daily_budget_usd": 2.0, "today": ["spent_usd": 0.0, "calls": 0],
                                         "providers": ["anthropic": ["enabled": false, "has_key": true, "models": []], "openai": ["enabled": false, "has_key": false, "models": []],
                                                       "xai": ["enabled": false, "has_key": false, "models": []]]]
        cloud.request = { method, path, body, done in
            cloudSent.append((path, body))
            switch path {
            case "/earendel/cloud/connect":
                done(200, ["provider": "anthropic", "models": [
                    ["id": "claude-opus-5-5", "label": "Claude Opus 5.5", "about": "Per la maggior parte dei lavori.", "input_per_mtok": 4, "output_per_mtok": 20, "price_known": true, "default": true],
                    ["id": "claude-haiku-5-5", "label": "Claude Haiku 5.5", "about": "Il più rapido.", "input_per_mtok": 0.1, "output_per_mtok": 0.5, "price_known": true]]])
            case "/earendel/cloud/config":
                if let budget = body?["daily_budget_usd"] { cloudState["daily_budget_usd"] = budget }
                done(200, cloudState)
            default: done(200, cloudState)
            }
        }
        settings.show(.models, pane: 1)
        // final27d: «Attivo» was greyed with nothing saying why. The page's «Usa i modelli cloud»
        // stays the one gate (founder decision); while it is off, each provider's row says to turn
        // it on first. With it on, a saved key's «Attivo» works; a provider without a key says so.
        cloudState["enabled"] = false
        cloud.reload()
        let anthropic = cloud.sections["anthropic"]!
        for (id, section) in cloud.sections {
            expect(!section.enabled.isEnabled && section.activeRow.detailLabel.stringValue.contains("Accendi prima «Usa i modelli cloud»"),
                   "\(id): the cloud off, Attivo says to turn it on: \(section.activeRow.detailLabel.stringValue)")
        }
        // final27f: «Usa i modelli cloud» said «Spenti finché non li accendi.» while on.
        expect(cloud.message.hasPrefix("Spenti"), "the master's detail, off: \(cloud.message)")
        cloudState["enabled"] = true
        cloud.reload()
        expect(cloud.message.hasPrefix("Accesi"), "the master's detail, on: \(cloud.message)")
        expect(anthropic.enabled.isEnabled && !cloud.sections["openai"]!.enabled.isEnabled
               && cloud.sections["openai"]!.activeRow.detailLabel.stringValue.contains("Salva prima la chiave"), "the cloud on: Attivo needs the key")
        anthropic.enabled.state = .on
        cloud.perform(anthropic.enabled.action!, with: anthropic.enabled)
        let turnedOn = cloudSent.last { $0.0 == "/earendel/cloud/config" }?.1
        expect(turnedOn?["enabled"] == nil && (turnedOn?["anthropic"] as? [String: Any])?["enabled"] as? Bool == true,
               "Attivo turns on its provider only: \(turnedOn ?? [:])")
        // final27: after a provider's action the first row said only «Anthropic acceso…», not whether
        // the cloud itself is on.
        expect(cloud.message.hasSuffix("Modelli cloud: accesi."), "the master's state after a provider's action: \(cloud.message)")
        // «Salva chiave» and «Rimuovi» whole inside their row and the page, at the window's least
        // width and with a mouse's scroll bar beside the page.
        expect(anthropic.key.isHidden && !anthropic.edit.isHidden, "a saved key stays closed")
        anthropic.edit.performClick(nil)
        anthropic.keyRow.enclosingScrollView?.scrollerStyle = .legacy
        settings.window!.layoutIfNeeded()
        expect(settings.window!.contentView!.frame.width == SettingsStyle.windowSize.width, "the least width")
        let clip = anthropic.keyRow.enclosingScrollView!.contentView
        let shown = clip.convert(clip.bounds, to: nil)
        for button in [anthropic.save, anthropic.remove] {
            let frame = button.convert(button.bounds, to: anthropic.keyRow)
            let inWindow = button.convert(button.bounds, to: nil)
            expect(!button.isHidden && frame.width >= button.intrinsicContentSize.width - 0.5 && anthropic.keyRow.bounds.contains(frame) && inWindow.minX >= shown.minX && inWindow.maxX <= shown.maxX + 0.5,
                   "«\(button.title)» whole: \(frame) of \(button.intrinsicContentSize.width) in \(anthropic.keyRow.bounds), \(inWindow) in \(shown)")
        }
        // «Crea una chiave…» (final27l): each provider's own API-key page, from the one table, whole in
        // its row at the least width.
        var keyPages: [URL] = []
        cloud.open = { keyPages.append($0) }
        for (id, section) in cloud.sections {
            let frame = section.create.convert(section.create.bounds, to: section.keyRow)
            let inWindow = section.create.convert(section.create.bounds, to: nil)
            expect(!section.create.isHidden && frame.width >= section.create.intrinsicContentSize.width - 0.5 && section.keyRow.bounds.contains(frame)
                   && inWindow.minX >= shown.minX && inWindow.maxX <= shown.maxX + 0.5, "\(id): «\(section.create.title)» whole: \(frame) in \(section.keyRow.bounds)")
            let field = section.key.convert(section.key.bounds, to: nil)
            let save = section.save.convert(section.save.bounds, to: nil)
            expect(abs(field.midY - save.midY) <= 2 && save.minX >= field.maxX - 1,
                   "save sits next to the key field: \(field), \(save)")
            expect(inWindow.maxY <= field.minY + 1 && field.minY - inWindow.maxY <= 18,
                   "the key creation link sits just below the field: \(inWindow), \(field)")
            section.create.performClick(nil)
            expect(keyPages.last == cloudKeyPages[id] && keyPages.last != nil, "\(id): opens its key page: \(keyPages.last?.absoluteString ?? "nothing")")
        }
        expect(Set(keyPages.compactMap { $0.host }) == ["platform.claude.com", "platform.openai.com", "console.x.ai"], "the providers' own sites: \(keyPages)")
        let key = anthropic.key.convert(anthropic.key.bounds, to: anthropic.keyRow)
        expect(anthropic.keyRow.bounds.contains(key) && key.width >= SettingsStyle.fieldWidth - 0.5, "the key field whole: \(key)")
        expect(anthropic.connect.isEnabled && !cloud.sections["openai"]!.connect.isEnabled, "Collega needs the key")
        anthropic.connect.performClick(nil)
        expect(anthropic.offers.map(\.id) == ["claude-opus-5-5", "claude-haiku-5-5"] && anthropic.offerSwitches.map(\.state) == [.on, .off], "the suggested one first")
        let firstSave = cloudSent.last { $0.0 == "/earendel/cloud/config" }?.1?["anthropic"] as? [String: Any]
        expect((firstSave?["models"] as? [[String: Any]])?.map { $0["id"] as? String } == ["claude-opus-5-5"] && firstSave?["enabled"] as? Bool == true, "saved: \(firstSave ?? [:])")
        anthropic.offerSwitches[1].state = .on
        cloud.offerToggled(anthropic.offerSwitches[1])
        let second = (cloudSent.last?.1?["anthropic"] as? [String: Any])?["models"] as? [[String: Any]]
        expect(second?.count == 2 && second?.allSatisfy { $0["input_per_mtok"] == nil } == true, "no price typed or sent")
        cloud.budget.selectItem(at: 1)
        cloud.budgetChosen(nil)
        expect(cloudSent.last?.1?["daily_budget_usd"] as? Double == 5, "budget at a click")
        // «Altro…» shows the field and «Salva»: both whole inside the row (Salva was squeezed to a sliver).
        cloud.budget.selectItem(at: cloud.budget.numberOfItems - 1)
        cloud.budgetChosen(nil)
        cloud.budgetRow.window?.layoutIfNeeded()
        let budgetLine = cloud.budgetRow.control as! NSStackView
        for part in budgetLine.arrangedSubviews {
            let frame = part.convert(part.bounds, to: cloud.budgetRow)
            expect(!part.isHidden && frame.width >= part.intrinsicContentSize.width - 0.5 && frame.maxX <= cloud.budgetRow.bounds.width + 0.5,
                   "budget «Altro…»: \(type(of: part)) whole, \(frame) in \(cloud.budgetRow.bounds.width)")
        }
        cloud.budget.selectItem(at: 1)
        cloud.budgetChosen(nil)

        // Fornitori › Arc's catalog: Scarica, Annulla while it downloads, Usa per once verified, back to Arc's model.
        // The engine's answers follow what was sent: Qwen3.6 27B in use for Medium after «Usa per»,
        // Granite back to Arc's model for Light after «Torna al modello di Arc».
        let mediumInUse = { sent.contains { $0.1 == "/earendel/models/use" && $0.2?["role"] as? String == "medium" } }
        // The last choice for Light decides: «Torna al modello di Arc» (reset) or a file again.
        let lightOwn = { sent.last { $0.1 == "/earendel/models/use" && $0.2?["role"] as? String == "light" }?.2?["reset"] as? Bool == true }
        var catalogReads = 0
        var coderInstalled = false
        settings.fetch = { path, done in
            switch path {
            case "/earendel/status":
                done(200, ["downloads": ["models": [
                    ["name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true,
                     "model": lightOwn() ? "qwen3.5:9b" : "Granite 4.2 8B", "path": lightOwn() ? "/own/qwen3.5-9b.gguf" : "/m/g8.gguf"],
                    ["name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "downloaded", "usable": true,
                     "model": mediumInUse() ? "Qwen3.6 27B" : "qwen3.8:27b", "path": mediumInUse() ? "/m/q27.gguf" : "/own/qwen3.8-27b.gguf"],
                ]]])
            case "/earendel/models/catalog":
                catalogReads += 1
                done(200, ["offers": [
                    ["role": "heavy", "name": "Qwen3-Coder 30B-A3B", "file": "coder.gguf", "size_bytes": 18_000_000_000, "fits": true,
                     "badges": ["Ci sta sul tuo Mac", "Contesto 256K pieno", "Consigliato"], "license": "apache-2.0", "installed": coderInstalled, "path": "/m/coder.gguf", "mtp": true],
                    ["role": "heavy", "name": "Big One", "file": "big.gguf", "size_bytes": 91_900_000_000, "fits": false, "badges": ["Troppo grande per questo Mac"], "installed": false],
                    ["role": "heavy", "name": "GLM-4.7-Flash", "file": "glm.gguf", "size_bytes": 18_000_000_000, "params": "31,2 miliardi, esperti misti", "fits": true, "badges": [],
                     "download": ["state": "downloading", "done": 9_000_000_000, "total": 18_000_000_000]],
                    ["role": "medium", "name": "Qwen3.6 27B", "file": "q27.gguf", "size_bytes": 19_000_000_000, "fits": true, "badges": [], "installed": true,
                     "path": "/m/q27.gguf", "mmproj_path": "/m/p.gguf", "in_use": mediumInUse()],
                    ["role": "light", "name": "Granite 4.2 8B", "file": "g8.gguf", "size_bytes": 5_000_000_000, "fits": true, "badges": [], "installed": true,
                     "path": "/m/g8.gguf", "in_use": !lightOwn()],
                ]])
            case "/earendel/machine":
                done(200, ["memory_gb": 68.7, "budget_gb": 41.2, "available_gb": 18.0, "used_gb": 23.1, "runtime": "llama.cpp b11960",
                           "loaded": [["label": "Arc Light", "gb": 11.1]], "roles": [["role": "light", "file": lightOwn() ? "" : "/m/g8.gguf"], ["role": "medium", "file": mediumInUse() ? "/m/q27.gguf" : ""], ["role": "heavy"]]])
            default: done(0, nil)
            }
        }
        settings.show(.models, pane: 0)
        let library = settings.libraryStore
        expect(library.models.contains { $0.id == "big.gguf" && !$0.compatible }, "library retains incompatible models")
        expect(library.transfers.contains { $0.id == "glm.gguf" && $0.offer?.download?.done != nil }, "library shows the active transfer from the host")
        expect(library.installed.contains("q27.gguf"), "library exposes installed files")
        let page2 = settings.pages[.models]![0]
        expect(settings.modelSearch.view.isDescendant(of: page2) && !settings.modelSearch.view.isHiddenOrHasHiddenAncestor,
               "GGUF search is part of On the Mac itself")
        let model = { (file: String) in library.models.first { $0.id == file }! }
        let coder = model("coder.gguf")
        expect(settings.offers.map(\.stateText) == ["Ci sta", "Troppo grande", "Scarico… 50%", "Scaricato e verificato", "In uso come Light"], "states: \(settings.offers.map(\.stateText))")
        let download = model("glm.gguf").offer?.download
        expect(download?.done == 9_000_000_000 && download?.total == 18_000_000_000,
               "active transfer has received and total bytes")
        expect(coder.offer?.recommended == true && coder.offer?.toned.contains { $0.0 == "Ci sta sul tuo Mac" && $0.1 == .good } == true &&
               coder.offer?.detail.contains("Apache 2.0") == true, "recommendation, compatibility and license")
        expect(model("big.gguf").offer?.toned.contains { $0.0 == "Troppo grande per questo Mac" && $0.1 == .warning } == true, "incompatible model has a warning")
        expect(library.engine == "llama.cpp b11960" && library.machine.contains("68,7 GB di memoria") &&
               library.machine.contains("In uso dai modelli 23,1 GB") && library.machine.contains("Libera adesso 18,0 GB"),
               "local engine and memory measures: \(library.engine), \(library.machine)")
        expect(library.models.filter { $0.role == "Heavy" }.map(\.id) == ["coder.gguf", "big.gguf", "glm.gguf"] &&
               library.selected["Light"] == "g8.gguf", "group by engine tier and identify the selected model")
        let gemma = ModelOffer(["role": "medium", "name": "Gemma 4 26B-A4B", "file": "gemma.gguf", "params": "25,2 miliardi, 3,8 attivi", "size_bytes": 27_000_000_000])!
        expect(gemma.tier == "medium", "a catalog model is under the level the engine gives it: \(gemma.tier)")
        let unknown = LibraryModel(choice: nil, offer: ModelOffer(["role": "heavy", "name": "Unmeasured", "file": "unknown.gguf"]), note: nil)
        let exampleGroup = [model("big.gguf"), unknown, model("glm.gguf"), coder]
        expect(exampleGroup.sorted(by: LibraryOrder.recommended.precedes).map(\.id) ==
               ["coder.gguf", "glm.gguf", "unknown.gguf", "big.gguf"], "recommended: known fit and recommendation before unknown and excluded")
        expect(exampleGroup.sorted(by: LibraryOrder.size.precedes).map(\.id) ==
               ["glm.gguf", "coder.gguf", "big.gguf", "unknown.gguf"], "download size: numeric bytes, stable ties and missing size last")
        expect(exampleGroup.sorted(by: LibraryOrder.name.precedes).map(\.id) ==
               ["big.gguf", "glm.gguf", "coder.gguf", "unknown.gguf"], "name: alphabetical within the model group")
        let page = page2 as! SettingsPageView
        page.reveal(page.stack)
        settings.window?.layoutIfNeeded()
        let libraryView = all(page).first { $0.identifier?.rawValue == "localModels" }!
        let heading = (page.stack.arrangedSubviews.first as! NSStackView).arrangedSubviews.first!
        for width in [SettingsStyle.windowSize.width, CGFloat(1500)] {
            let window = settings.window!
            window.setContentSize(NSSize(width: width, height: window.contentView!.bounds.height))
            window.layoutIfNeeded()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            window.layoutIfNeeded()
            let measured = libraryView.constraints.first { $0.identifier == "localLibraryContentHeight" && $0.isActive }
            let titleFrame = heading.convert(heading.bounds, to: page.documentView!)
            let libraryFrame = libraryView.convert(libraryView.bounds, to: page.documentView!)
            expect(measured != nil && abs(libraryFrame.height - measured!.constant) <= 1
                   && libraryFrame.minY >= titleFrame.maxY + 12, "model content fits below the title: \(titleFrame) \(libraryFrame) at \(width)")
        }
        settings.window!.setContentSize(SettingsStyle.windowSize)
        settings.window!.layoutIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
        // Press the center of the third role card through the real window hit-test path.
        let point = NSPoint(x: libraryView.bounds.width * 5 / 6, y: libraryView.isFlipped ? 25 : libraryView.bounds.height - 25)
        let window = settings.window!
        let location = libraryView.convert(point, to: nil)
        func clickRole() {
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let click = NSEvent.mouseEvent(with: type, location: location, modifierFlags: [],
                                               timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                               context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
                window.sendEvent(click)
            }
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        clickRole()
        expect(library.activeRole == "Heavy", "role selector opens its models on the same page: \(String(describing: library.activeRole)), \(point), \(location)")
        clickRole()
        expect(library.activeRole == nil, "pressing the same role returns to all models")
        let priorRequests = sent.count
        var repeatConfirmation = false
        SettingsConfirm.answer = { _ in repeatConfirmation = true; return true }
        for state in ["downloading", "verifying"] {
            let transfer = ModelOffer(["file": "glm.gguf", "role": "heavy", "name": "GLM", "download": ["state": state, "done": 60, "total": 100]])!
            let active = LibraryModel(choice: nil, offer: transfer, note: nil)
            library.select(active)
            library.download(active)
        }
        expect(!repeatConfirmation && sent.count == priorRequests, "active and verifying downloads cannot trigger duplicate confirmation or POST")
        // «Scarica e usa come Heavy» asks first, with the GB and the level; declined, nothing starts.
        SettingsConfirm.answer = { _ in false }
        library.select(coder)
        expect(SettingsConfirm.lastText.contains("18,0 GB") && SettingsConfirm.lastText.contains("Arc Heavy usa questo modello")
               && !sent.contains { $0.1 == "/earendel/models/download" }, "asks before downloading: \(SettingsConfirm.lastText)")
        SettingsConfirm.answer = { _ in true }
        library.select(coder)
        SettingsConfirm.answer = nil
        expect(sent.contains { $0.1 == "/earendel/models/download" && $0.2?["file"] as? String == "coder.gguf" }, "Scarica")
        // Downloaded and verified: Arc Heavy uses it, once.
        coderInstalled = true
        answers["/earendel/models/use"] = (200, ["applied": true])
        settings.refreshModels()
        let usedCoder = sent.filter { $0.1 == "/earendel/models/use" && $0.2?["gguf"] as? String == "/m/coder.gguf" }
        expect(usedCoder.count == 1 && usedCoder[0].2?["role"] as? String == "heavy" && usedCoder[0].2?["mtp"] as? Bool == true, "after the download Arc Heavy uses it: \(usedCoder.map { $0.2 ?? [:] })")
        coderInstalled = false
        settings.refreshModels()
        // Download without assignment must never switch the selected model once the file arrives.
        let beforeDownloadOnly = sent.count
        SettingsConfirm.answer = { _ in true }
        library.download(model("coder.gguf"))
        SettingsConfirm.answer = nil
        coderInstalled = true
        settings.refreshModels()
        let operations = sent.dropFirst(beforeDownloadOnly)
        expect(operations.contains { $0.1 == "/earendel/models/download" && $0.2?["file"] as? String == "coder.gguf" }
               && !operations.contains { $0.1 == "/earendel/models/use" }, "download only keeps the role unchanged")
        coderInstalled = false
        settings.refreshModels()
        library.cancel(model("glm.gguf"))
        expect(sent.contains { $0.1 == "/earendel/models/download/cancel" }, "Annulla")
        // Audit 2026-11-29: «Usa per» measures the file in the engine for longer than the old 8 s; a
        // reply that never came said «Non scelto: errore 0» while the engine went on and saved the
        // choice. Now the measuring routes wait for it, and a missing reply reads the models again.
        expect(WorkspaceClient.timeout(for: "/earendel/models/use") >= 150 && WorkspaceClient.timeout(for: "/earendel/models/inspect") >= 150
               && WorkspaceClient.timeout(for: "/earendel/status") == 8 && WorkspaceClient.timeout(for: "/earendel/models/catalog") == 8,
               "only the measuring routes wait longer")
        answers["/earendel/models/use"] = (0, nil)
        var readsBefore = catalogReads
        library.assign(model("q27.gguf"), "light")
        let unanswered = model("q27.gguf").note ?? ""
        expect(catalogReads == readsBefore + 1 && !unanswered.contains("errore 0") && unanswered.contains("rileggo"),
               "no reply: the page reads the engine again instead of declaring failure: reads \(catalogReads - readsBefore), «\(unanswered)»")
        answers["/earendel/models/use"] = (502, ["reason": "engine_unavailable"])
        library.assign(model("q27.gguf"), "light")
        expect(model("q27.gguf").note?.contains("engine_unavailable") == true,
               "a host refusal names its reason: \(model("q27.gguf").note ?? "")")
        answers["/earendel/models/use"] = (200, ["applied": true])
        readsBefore = catalogReads
        library.assign(model("q27.gguf"), "medium")
        let used = sent.last { $0.1 == "/earendel/models/use" }?.2
        expect(used?["role"] as? String == "medium" && used?["gguf"] as? String == "/m/q27.gguf" && used?["mmproj"] as? String == "/m/p.gguf" && used?["mtp"] == nil, "Usa per: \(used ?? [:])")
        expect(model("q27.gguf").note?.contains("Arc Medium usa Qwen3.6 27B da ora.") == true, "a free level changes at once")
        // final26: the button stayed «Usa per Light», «In uso» and «Torna al modello di Arc» came only
        // after reopening, the Arc card kept the old model: the page reads the engine again at once.
        expect(catalogReads == readsBefore + 1 && library.selected["Medium"] == "q27.gguf" &&
               model("q27.gguf").offer?.stateText == "In uso come Medium", "assignment refreshed immediately")
        expect(settings.localRows.first { $0.role == "medium" }?.facts.hasPrefix("Qwen3.6 27B") == true && settings.localRows.first { $0.role == "medium" }?.path == "/m/q27.gguf",
               "the Arc Medium card follows: \(settings.localRows.map(\.facts))")
        expect(levelChangeText(["applied": false], level: "Heavy", model: "m.gguf") == "Arc Heavy usa m.gguf: si applica appena finisce il lavoro in corso."
               && levelChangeText(nil, level: "Light", model: nil) == "Arc Light torna al modello di Arc dal prossimo avvio di Earendel.", "during a job, and an engine that does not say")
        readsBefore = catalogReads
        library.reset("light")
        expect(sent.contains { $0.1 == "/earendel/models/use" && $0.2?["reset"] as? Bool == true && $0.2?["role"] as? String == "light" }, "Torna al modello di Arc")
        expect(catalogReads == readsBefore + 1 && library.selected["Light"] != "g8.gguf"
               && settings.localRows.first { $0.role == "light" }?.facts.hasPrefix("qwen3.5:9b") == true, "after Torna al modello di Arc: \(settings.localRows.map(\.facts))")

        // «Rimuovi»: a trash beside each downloaded model, never on Arc's own levels; it asks with the
        // name and the GB freed; a model in use waits for the work in progress, which the row says.
        settings.useOffer("g8.gguf", role: "light")
        settings.show(.models, pane: 0)
        expect(library.installed.contains("q27.gguf") && library.installed.contains("g8.gguf") &&
               !library.installed.contains("coder.gguf") && !library.installed.contains("glm.gguf"), "on-disk filter matches removable files")
        let priorRemovals = sent.filter { $0.1 == "/earendel/models/remove" }.count
        SettingsConfirm.answer = { _ in false }
        library.remove(model("q27.gguf"))
        expect(sent.filter { $0.1 == "/earendel/models/remove" }.count == priorRemovals, "cancel leaves the disk unchanged")
        SettingsConfirm.answer = { _ in true }
        answers["/earendel/models/remove"] = (200, ["removed": false, "waiting": true, "role": "light", "bytes": 5_000_000_000])
        library.remove(model("g8.gguf"))
        let removed = sent.last { $0.1 == "/earendel/models/remove" }?.2
        expect(removed?["gguf"] as? String == "/m/g8.gguf" && SettingsConfirm.lastText.contains("5,0 GB") && SettingsConfirm.lastText.contains("Arc Light lo sta usando"),
               "asks with the GB and the level: \(SettingsConfirm.lastText)")
        expect(model("g8.gguf").note?.contains("appena finisce il lavoro in corso") == true, "in use: waits for the work")
        answers["/earendel/models/remove"] = (200, ["removed": true, "freed_bytes": 19_000_000_000])
        library.remove(model("q27.gguf"))
        expect(model("q27.gguf").note == "Rimosso: liberati 19,0 GB.", "removed: \(model("q27.gguf").note ?? "")")
        SettingsConfirm.answer = nil

        // Fornitori (t3code proposal, 2026-11-23): one card per provider, each with its icon, a line of
        // state and its action; the name and chevron open its rows.
        settings.select(.models, pane: 1)
        let providers = settings.providers
        expect(Array(providers.cards.keys).sorted() == ["anthropic", "chatgpt", "custom", "openai", "xai"], "cards: \(providers.cards.keys.sorted())")
        let order = all(providers).compactMap { ($0 as? SettingsProviderCard)?.id }
        expect(order == ["chatgpt", "openai", "anthropic", "xai", "custom"], "order: \(order)")
        expect(providers.cards.values.allSatisfy { !$0.isOpen }, "cards start closed")
        let anthropicCard = providers.cards["anthropic"]!
        let detailButton = all(anthropicCard.header).compactMap { $0 as? NSButton }.first { $0.identifier?.rawValue == "provider-details-anthropic" }!
        detailButton.performClick(nil)
        expect(anthropicCard.isOpen && all(anthropicCard.body).contains { $0 === settings.cloud.sections["anthropic"]?.keyRow }, "Anthropic opens on its key row")
        expect(all(anthropicCard.body).contains { ($0 as? NSTextField)?.stringValue.contains("qui serve la chiave") == true }, "the Claude subscription note sits in Anthropic's card")
        anthropicCard.chevron.performClick(nil)
        expect(!anthropicCard.isOpen, "and closes")
        if let state = CloudState(["enabled": true, "daily_budget_usd": 2.0, "providers": ["anthropic": ["label": "Anthropic", "enabled": true, "has_key": true,
            "models": [["id": "claude-opus-5-5", "label": "Claude Opus 5.5"], ["id": "claude-sonnet-5-5", "label": "Claude Sonnet 5.5"]]],
            "openai": ["label": "OpenAI", "enabled": false, "has_key": false, "models": []]],
            "chatgpt": ["state": "connected", "email": "persona@example.com", "plan_usage": true]]) {
            settings.cloud.request = { _, _, _, done in done(200, ["enabled": true, "daily_budget_usd": 2.0, "providers": ["anthropic": ["label": "Anthropic", "enabled": true, "has_key": true,
                "models": [["id": "claude-opus-5-5", "label": "Claude Opus 5.5"], ["id": "claude-sonnet-5-5", "label": "Claude Sonnet 5.5"]]], "openai": ["label": "OpenAI", "enabled": false, "has_key": false, "models": []]]]) }
            settings.cloud.reload()
            providers.accounts.render(state)
        }
        expect(anthropicCard.header.detailLabel.stringValue == "Claude Opus 5.5 · Claude Sonnet 5.5" && anthropicCard.actions.arrangedSubviews.first === settings.cloud.sections["anthropic"]?.enabled,
               "a provider with a key: its models and its switch: \(anthropicCard.header.detailLabel.stringValue)")
        let providerWindow = settings.window!
        let originalSize = providerWindow.contentView!.bounds.size
        for width in [SettingsStyle.windowSize.width, CGFloat(1500)] {
            providerWindow.setContentSize(NSSize(width: width, height: originalSize.height))
            providerWindow.layoutIfNeeded()
            var chevrons: [CGFloat] = []
            for cardID in order {
                let card = providers.cards[cardID]!
                let arrow = card.chevron.convert(card.chevron.bounds, to: providerWindow.contentView!)
                let row = card.header.convert(card.header.bounds, to: providerWindow.contentView!)
                let controls = card.actions.arrangedSubviews.filter { $0 !== card.chevron }
                let actionFrame = controls.first.map { $0.convert($0.bounds, to: providerWindow.contentView!) }
                FileHandle.standardError.write(Data("provider layout \(width) \(cardID) row=\(row) arrow=\(arrow) action=\(String(describing: actionFrame))\n".utf8))
                chevrons.append(arrow.midX)
                expect(abs(row.maxX - SettingsStyle.rowInset.right - arrow.maxX) <= 1, "chevron at the trailing inset: \(cardID), \(row), \(arrow)")
                if let actionFrame {
                    expect(abs(arrow.minX - actionFrame.maxX - 8) <= 1, "provider action beside chevron: \(cardID) \(actionFrame), \(arrow)")
                }
            }
            expect(chevrons.max()! - chevrons.min()! <= 1, "all five chevrons share a column at \(width): \(chevrons)")
        }
        providerWindow.setContentSize(originalSize)
        let openaiCard = providers.cards["openai"]!
        expect(openaiCard.header.detailLabel.stringValue == "Nessuna chiave" && (openaiCard.actions.arrangedSubviews.first as? NSButton)?.title == "Collega", "no key: Collega")
        (openaiCard.actions.arrangedSubviews.first as? NSButton)?.performClick(nil)
        expect(openaiCard.isOpen, "Collega opens the card on its key")
        openaiCard.open(false)
        expect(providers.cards["chatgpt"]!.header.detailLabel.stringValue == "Collegato · persona@example.com", "ChatGPT: \(providers.cards["chatgpt"]!.header.detailLabel.stringValue)")
        expect(settings.cloud.state?.providers.first(where: { $0.id == "anthropic" })?.models.contains(where: { $0.id == "claude-opus-5-5" }) == true, "model selection comes from the active provider")
        // Prova guidata 2026-11-27 (defect 10): connected without the plan permission, the row said
        // «Ricollega e consenti…» and showed only «Gestisci l'utilizzo»: the card had taken the row's
        // button and, ChatGPT being connected, put it nowhere. The row has Ricollega (which signs in
        // again asking for the plan) and Scollega, each in a window, and the card its own button.
        let chatgptRowButtons = { () -> [NSButton] in
            all(providers.accounts.chatgptRow).compactMap { $0 as? NSButton }.filter { !$0.isHiddenOrHasHiddenAncestor && $0.window != nil }
        }
        providers.cards["chatgpt"]!.open(true)
        var sentPaths: [String] = []
        providers.accounts.send = { path, done in sentPaths.append(path); done(0, nil) }
        let accountSent = { () -> [String] in sentPaths }
        providers.accounts.render(CloudState(["enabled": true, "providers": [:], "chatgpt": ["state": "plan_disabled", "email": "persona@example.com", "plan_usage": false]]))
        expect(chatgptRowButtons().map(\.title) == ["Gestisci l’utilizzo", "Scollega", "Ricollega"], "plan not granted: \(chatgptRowButtons().map(\.title))")
        chatgptRowButtons().first { $0.title == "Ricollega" }?.performClick(nil)
        expect(accountSent() == ["/earendel/cloud/chatgpt/connect"], "Ricollega signs in again: \(accountSent())")
        expect((providers.cards["chatgpt"]!.actions.arrangedSubviews.first as? NSButton)?.title == "Ricollega", "the card says it too")
        providers.accounts.render(CloudState(["enabled": true, "providers": [:], "chatgpt": ["state": "connected", "email": "persona@example.com", "plan_usage": true]]))
        expect(chatgptRowButtons().map(\.title) == ["Gestisci l’utilizzo", "Scollega"], "connected: \(chatgptRowButtons().map(\.title))")
        providers.accounts.render(CloudState(["enabled": true, "providers": [:], "chatgpt": ["state": "needs_sign_in", "email": "persona@example.com"]]))
        expect(chatgptRowButtons().map(\.title) == ["Ricollega"], "signed out by OpenAI: \(chatgptRowButtons().map(\.title))")
        providers.cards["chatgpt"]!.open(false)
        providers.accounts.render(nil)
        settings.subClicked(settings.subRows[0])
        expect(settings.current == .models && settings.sub == 0, "Sul Mac opens the local model pane")
        settings.subClicked(settings.subRows[1])
        expect(settings.current == .models && settings.sub == 1 && !providers.isHiddenOrHasHiddenAncestor, "Fornitori cloud opens the live provider controls")

        // Trova altri modelli and I tuoi modelli (ModelSearch.swift): search, a repository's files,
        // Scarica with its size and SHA-256, a file added from the Mac measured, Usa per where it fits.
        let search = settings.modelSearch
        var searchSent: [(String, [String: Any]?)] = []
        search.request = { _, path, body, done in
            searchSent.append((path, body))
            if path.hasPrefix("/earendel/models/search") { return done(200, ["repos": [["repo": "org/Some-GGUF", "license": "apache-2.0", "license_ok": true], ["repo": "org/Other-GGUF", "license": "llama3", "license_ok": false]]]) }
            if path.hasPrefix("/earendel/models/files") { return done(200, ["repo": "org/Some-GGUF", "revision": String(repeating: "a", count: 40),
                "files": [["file": "some-Q4_K_M.gguf", "size_bytes": 5_000_000_000, "sha256": String(repeating: "b", count: 64)]], "projectors": []]) }
            if path == "/earendel/models/found" { return done(200, ["found": []]) }
            if path == "/earendel/models/inspect" { return done(200, ["architecture": "llama", "gb": 9.5, "ctx": 131_072, "fits": ["light": true, "medium": true, "heavy": false]]) }
            done(200, [:])
        }
        search.query.stringValue = "some model"
        search.searchPressed(nil)
        expect(searchSent.last?.0 == "/earendel/models/search?q=some%20model" && search.results.count == 2, "search: \(searchSent.last?.0 ?? "")")
        let filesButton = all(search.view).compactMap { $0 as? NSButton }.first { $0.identifier?.rawValue == "org/Some-GGUF" }
        filesButton?.performClick(nil)
        expect(search.files?.list.count == 1, "files of a repository")
        all(search.view).compactMap { $0 as? NSButton }.first { $0.identifier?.rawValue == "some-Q4_K_M.gguf" }?.performClick(nil)
        let started = searchSent.last { $0.0 == "/earendel/models/download" }?.1
        expect(started?["repo"] as? String == "org/Some-GGUF" && started?["sha256"] as? String == String(repeating: "b", count: 64), "Scarica a found model: \(started ?? [:])")
        search.pickFile = { $0(URL(fileURLWithPath: "/Users/x/m.gguf")) }
        search.addFile.performClick(nil)
        expect(defaults.stringArray(forKey: ModelSearchSection.addedKey) == ["/Users/x/m.gguf"] && search.mine.first?["inspect"] != nil, "added and measured")
        expect(search.query.isDescendant(of: search.searchRow) && search.searchButton.isDescendant(of: search.searchRow), "the search field stays in its row after the list is drawn again")
        let useButtons = all(search.view).compactMap { $0 as? NSButton }.filter { $0.identifier?.rawValue.hasSuffix("|/Users/x/m.gguf") == true && $0.identifier?.rawValue.hasPrefix("remove|") == false }
        expect(useButtons.map(\.title) == ["Usa per Light", "Usa per Medium"], "Usa per only where it fits: \(useButtons.map(\.title))")
        let mineRow = all(search.view).compactMap { $0 as? SettingsRow }.first { $0.identifier?.rawValue == "mine-/Users/x/m.gguf" }
        expect(mineRow?.detailLabel.stringValue.contains("/") == false && mineRow?.toolTip == "/Users/x/m.gguf",
               "a model's file is a hover away (final26 point 7): \(mineRow?.detailLabel.stringValue ?? "no row")")
        readsBefore = catalogReads
        useButtons[1].performClick(nil)
        // The page reads the engine again right after, so the use call is not the last request.
        expect(searchSent.last { $0.0 == "/earendel/models/use" }?.1?["role"] as? String == "medium", "Usa per Medium: \(searchSent.map(\.0))")
        expect(catalogReads == readsBefore + 1, "Usa per from I tuoi modelli reads the models again too: \(catalogReads - readsBefore)")
        // A file added from the Mac leaves the list only: nothing is deleted, the confirmation says so.
        SettingsConfirm.answer = { _ in true }
        let sentBefore = searchSent.count
        all(search.view).compactMap { $0 as? SettingsButton }.first { $0.identifier?.rawValue == "remove|/Users/x/m.gguf" }?.performClick(nil)
        expect(SettingsConfirm.lastText.contains("il file resta sul Mac") && defaults.stringArray(forKey: ModelSearchSection.addedKey) == []
               && !searchSent.dropFirst(sentBefore).contains { $0.0 == "/earendel/models/remove" }, "an added file is only forgotten: \(SettingsConfirm.lastText)")
        SettingsConfirm.answer = nil
        // Audit 2026-11-29: every found file was measured at once, each with its own llama-server in the
        // engine. Now one at a time, the next after the previous answer; a missing reply to «Usa per»
        // reads the models again (the engine may have saved the choice after all).
        let serial = ModelSearchSection(defaults: UserDefaults(suiteName: "earendel-serial-\(UUID().uuidString)")!)
        var held: [(String, (Int, [String: Any]?) -> Void)] = []
        var serialReads = 0
        serial.onLevelChanged = { serialReads += 1 }
        serial.request = { _, path, _, done in
            if path == "/earendel/models/found" { return done(200, ["found": [["path": "/m/a.gguf", "file": "a.gguf"], ["path": "/m/b.gguf", "file": "b.gguf"]]]) }
            if path == "/earendel/models/inspect" { return held.append((path, done)) }
            if path == "/earendel/models/use" { return done(0, nil) }
            done(200, [:])
        }
        serial.refresh()
        expect(held.count == 1, "one measure at a time: \(held.count) in flight")
        let fit: [String: Any] = ["architecture": "llama", "gb": 9.5, "ctx": 131_072, "fits": ["light": true, "medium": false, "heavy": false]]
        held.removeFirst().1(200, fit)
        expect(held.count == 1 && serial.mine.first?["inspect"] != nil && serial.mine.last?["inspect"] == nil, "the second after the first: \(held.count)")
        held.removeFirst().1(200, fit)
        expect(held.isEmpty && serial.mine.allSatisfy { $0["inspect"] != nil }, "both measured")
        all(serial.view).compactMap { $0 as? NSButton }.first { $0.identifier?.rawValue == "light|/m/a.gguf" }?.performClick(nil)
        expect(serialReads == 1 && serial.searchRow.detailLabel.stringValue.contains("rileggo"),
               "Usa per without a reply reads the models again: \(serialReads), «\(serial.searchRow.detailLabel.stringValue)»")

        // Fornitori › Endpoint personalizzati: the address first, then Collega; no budget group here.
        let custom = settings.customCloud
        var customSent: [(String, [String: Any]?)] = []
        var customState: [String: Any] = ["enabled": true, "daily_budget_usd": 2.0, "providers": ["custom": ["enabled": false, "has_key": false, "base_url": "", "models": []]]]
        custom.request = { _, path, body, done in
            customSent.append((path, body))
            if path == "/earendel/cloud/config", let base = (body?["custom"] as? [String: Any])?["base_url"] {
                customState["providers"] = ["custom": ["enabled": true, "has_key": true, "base_url": base, "models": []]]
            }
            done(200, path == "/earendel/cloud/connect" ? ["models": [["id": "local-q4", "label": "local-q4", "input_per_mtok": 0, "output_per_mtok": 0, "price_known": false]]] : customState)
        }
        settings.show(.models, pane: 1)
        custom.reload()
        let endpoint = custom.sections["custom"]!
        expect(!endpoint.connect.isEnabled && custom.addressRow != nil && custom.budgetRow == nil, "the address first, no budget here")
        custom.address.stringValue = "http://example.com"
        custom.saveAddressPressed(nil)
        expect(!customSent.contains { $0.0 == "/earendel/cloud/config" } && custom.addressRow!.detailLabel.stringValue.contains("https://"), "plain http only on this Mac")
        custom.address.stringValue = "http://127.0.0.1:1234"
        custom.saveAddressPressed(nil)
        expect((customSent.last?.1?["custom"] as? [String: Any])?["base_url"] as? String == "http://127.0.0.1:1234" && endpoint.connect.isEnabled, "address saved, Collega on")
        endpoint.connect.performClick(nil)
        expect(customSent.contains { $0.0 == "/earendel/cloud/connect" && $0.1?["provider"] as? String == "custom" } && endpoint.offers.map(\.id) == ["local-q4"], "Collega lists the endpoint's models")

        // Voce: saved where Quick Entry and the chat read it.
        var voice = 0
        settings.onVoiceChanged = { voice += 1 }
        settings.show(.voice)
        arc.voiceLanguage.selectItem(at: 1)
        arc.readAloud.state = .on
        arc.voiceChanged(nil)
        expect(VoiceSettings.language(defaults) == "it" && defaults.bool(forKey: VoiceSettings.readAloudKey) && voice == 1, "voice saved")
        let chosen = (try? JSONSerialization.jsonObject(with: Data(contentsOf: arc.hostURL))) as? [String: Any]
        expect(chosen?["voice"] as? Bool == true && chosen?["terminal_level"] as? String == "ask", "reading aloud on chooses the voice for the engine's downloads, the rest kept: \(String(describing: chosen))")
        expect(arc.dictationShortcut.title == "⌘D", "dictation key: \(arc.dictationShortcut.title)")

        // Esporta carries the new keys and the host's choices; Importa puts them back.
        let out = temp.appendingPathComponent("tutte.json")
        settings.pickExport = { $0(out) }
        settings.exportSettings.performClick(nil)
        let exported = try! JSONSerialization.jsonObject(with: Data(contentsOf: out)) as! [String: Any]
        let values = exported["settings"] as! [String: Any]
        expect((exported["arc"] as? [String: Any])?["max_turns"] as? Int == 120 && values[SessionSettings.archiveDaysKey] != nil
               && values[VoiceSettings.languageKey] as? String == "it" && values[ArcNotice.approval.key] as? Bool == true
               && values[WorkspaceSettings.envKey] == nil, "export: \(exported["arc"] ?? "")")
        expect((exported["arc"] as? [String: Any])?["allow_commands"] == nil, "the allowed commands never leave the Mac")
        try! #"{"allow_commands": ["ls"]}"#.write(to: host, atomically: true, encoding: .utf8)
        SettingsConfirm.answer = { _ in true }
        settings.pickImport = { $0(out) }
        settings.importSettings.performClick(nil)
        SettingsConfirm.answer = nil
        file = try! JSONSerialization.jsonObject(with: Data(contentsOf: host)) as! [String: Any]
        expect(file["max_turns"] as? Int == 120 && file["personality"] as? String == "concisa" && file["approval_mode"] as? String == "risky"
               && file["allow_commands"] as? [String] == ["ls"], "import: host file \(file)")
    }

    static func luminance(_ color: NSColor) -> Double {
        let c = color.usingColorSpace(.sRGB)!
        func channel(_ v: CGFloat) -> Double { let v = Double(v); return v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * channel(c.redComponent) + 0.7152 * channel(c.greenComponent) + 0.0722 * channel(c.blueComponent)
    }

    static func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }

    /// The design system: rows measured, every indexed row on its page, search, AA colours,
    /// dangerous actions confirmed, export, import and reset.
    /// Fornitori › Arc and Account drawn with made-up data (no engine, no app): a 1500×900 window, as
    /// over a work window of 1600×1000, in both appearances.
    static func renderProviders(_ folder: URL, temp: URL) {
        let defaults = UserDefaults(suiteName: "earendel-render-\(ProcessInfo.processInfo.processIdentifier)")!
        defaults.removePersistentDomain(forName: "earendel-render-\(ProcessInfo.processInfo.processIdentifier)")
        let settings = SettingsWindowController(prefs: AvatarPrefs(defaults: defaults, folder: temp), defaults: defaults)
        settings.anchorFrame = { NSRect(x: 0, y: 0, width: 1600, height: 1000) }
        settings.screenFrame = { NSRect(x: 0, y: 0, width: 1728, height: 1080) }
        func offer(_ role: String, _ name: String, _ about: String, _ gb: Double, fits: Bool, ctx: String, images: Bool, recommended: Bool = false, installed: Bool = false, inUse: Bool = false) -> [String: Any] {
            var badges = [fits ? "Ci sta sul tuo Mac" : "Troppo grande per questo Mac", ctx] + (images ? ["Vede le immagini"] : [])
            if recommended { badges.append("Consigliato") }
            var row: [String: Any] = ["role": role, "name": name, "about": about, "file": name.lowercased().replacingOccurrences(of: " ", with: "-") + ".gguf",
                                      "size_bytes": Int64(gb * 1e9), "fits": fits, "badges": badges, "license": "apache-2.0", "installed": installed, "in_use": inUse]
            if installed { row["path"] = "/m/" + (row["file"] as! String) }
            return row
        }
        let catalog: [String: Any] = ["offers": [
            offer("light", "Qwen3.5 4B", "Il modello di Arc Light: veloce, smista le richieste; usato a 32K con la sua testa MTP.", 4.5, fits: true, ctx: "Contesto fino a 32K", images: false, recommended: true, installed: true, inUse: true),
            offer("light", "Qwen3.5 9B", "Il Light di prima: più lento del 4B e quasi il doppio della memoria.", 5.7, fits: true, ctx: "Contesto 256K pieno", images: false),
            offer("light", "Ministral 3 8B", "Di Mistral: veloce, vede le immagini, contesto lungo.", 6.1, fits: true, ctx: "Contesto 256K pieno", images: true),
            offer("medium", "Gemma 4 26B-A4B", "Il modello di Arc Medium: esperti misti, veloce, con la sua testa MTP.", 26.9, fits: true, ctx: "Contesto 256K pieno", images: false, recommended: true, installed: true, inUse: true),
            offer("medium", "Qwen3.8 27B", "Il Medium di prima: ragiona, vede le immagini; denso, 5-7 parole al secondo.", 19.6, fits: true, ctx: "Contesto 256K pieno", images: true),
            offer("heavy", "Qwen3.6 35B-A3B", "Il modello di Arc Heavy in Q4_K_M: meno memoria, meno compiti risolti del Q8_0.", 21.0, fits: true, ctx: "Contesto 256K pieno", images: true, recommended: true),
            offer("heavy", "Flint 40B", "Di RecursiveSI: denso, testo soltanto; risolve meno compiti di Qwen3.6.", 36.3, fits: true, ctx: "Contesto 256K pieno", images: false),
            offer("heavy", "Qwen3-Coder 30B-A3B", "Di Qwen, fatto per il codice; testo soltanto.", 18.6, fits: true, ctx: "Contesto 256K pieno", images: false),
            offer("heavy", "Granite 4.2 30B", "Di IBM: denso, quindi più lento per parola delle versioni a esperti.", 91.9, fits: false, ctx: "Contesto fino a 128K", images: false),
        ]]
        let blob = "/Users/persona/Library/Application Support/Earendel/models/blobs/sha256-"
        let offers = "/Users/persona/Library/Application Support/Earendel/models/offers/"
        let downloads: [String: Any] = ["downloads": ["downloads_on": true, "paused": false, "models": [
            ["name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "downloaded", "usable": true, "quant": "Q8_0", "ctx": 32_768, "slots": 1, "size_bytes": 5_296_963_968, "title": "Qwen3.5 4B", "path": offers + "ggml-org--Qwen3.5-4B-GGUF/Qwen3.5-4B-Q8_0.gguf"],
            ["name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "downloaded", "usable": true, "quant": "Q8_0", "ctx": 262_144, "slots": 1, "size_bytes": 27_321_627_776, "title": "Gemma 4 26B-A4B", "path": offers + "ggml-org--gemma-4-26B-A4B-it-GGUF/gemma-4-26B-A4B-it-Q8_0.gguf"],
            ["name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "loaded", "usable": true, "quant": "Q8_0", "ctx": 262_144, "slots": 1, "size_bytes": 38_705_794_976, "title": "Qwen3.6 35B-A3B", "path": blob + "e143bcc4"],
        ]]]
        let machine: [String: Any] = ["memory_gb": 68.7, "budget_gb": 45.0, "available_gb": 20.1, "used_gb": 48.6, "runtime": "llama.cpp b11960", "disk_free_gb": 412.6,
                                      "loaded": [["label": "Arc Heavy", "gb": 42.1]],
                                      "roles": [["role": "light"], ["role": "medium"], ["role": "heavy"]]]
        settings.fetch = { path, done in
            switch path {
            case "/earendel/models/catalog": done(200, catalog)
            case "/earendel/machine": done(200, machine)
            case "/earendel/status": done(200, downloads)
            default: done(0, nil)
            }
        }
        settings.modelSearch.request = { _, path, _, done in
            path == "/earendel/models/found" ? done(200, ["found": [["repo": "org/Some-GGUF", "file": "some-Q4_K_M.gguf", "path": "/m/offers/org--Some-GGUF/some-Q4_K_M.gguf", "size_bytes": 5_200_000_000]]])
            : path == "/earendel/models/inspect" ? done(200, ["architecture": "llama", "gb": 9.5, "ctx": 131_072, "fits": ["light": true, "medium": true, "heavy": false]]) : done(0, nil)
        }
        let cloud: [String: Any] = ["enabled": true, "daily_budget_usd": 2.0, "providers": ["anthropic": ["label": "Anthropic", "enabled": false, "has_key": false, "models": []]],
                                    "chatgpt": ["state": "connected", "email": "persona@example.com", "plan_usage": true, "usage_url": "https://chatgpt.com/settings/usage"]]
        settings.show(.models, pane: 0)
        let window = settings.window!
        expect(window.contentView!.frame.size == NSSize(width: 1500, height: 900), "rendered at the work window's size less the margins: \(window.contentView!.frame.size)")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for (look, suffix) in [(NSAppearance(named: .darkAqua)!, "scuro"), (NSAppearance(named: .aqua)!, "chiaro")] {
            window.appearance = look
            settings.select(.models, pane: 0)
            render(window.contentView!, folder.appendingPathComponent("modelli-sul-mac-\(suffix).png"))
            if let page = settings.pages[.models]?[0] as? SettingsPageView {
                page.reveal(settings.modelSearch.view)
                render(window.contentView!, folder.appendingPathComponent("modelli-sul-mac-fondo-\(suffix).png"))
                page.reveal(page.stack)
            }
            settings.select(.models, pane: 1)
            render(window.contentView!, folder.appendingPathComponent("modelli-cloud-\(suffix).png"))
            settings.select(.models, pane: 1)
            if let state = CloudState(cloud) { settings.providers.accounts.render(state) }
            settings.providers.refresh()
            render(window.contentView!, folder.appendingPathComponent("fornitori-\(suffix).png"))
            settings.providers.cards["anthropic"]?.open(true)
            render(window.contentView!, folder.appendingPathComponent("fornitori-anthropic-\(suffix).png"))
            settings.providers.cards["anthropic"]?.open(false)
        }
    }

    static func design(_ settings: SettingsWindowController, defaults: UserDefaults, temp: URL) {
        let window = settings.window!
        // Every row the index names is on its page (the embedded pages and the footer are elsewhere).
        let elsewhere: Set<String> = ["modelSearch", "cloud", "connectors", "apps", "memory", "settingsExport", "settingsImport", "settingsReset", "localModels", "archived", "accounts", "customEndpoint"]
        for item in settingsIndex where !elsewhere.contains(item.id) {
            settings.select(item.section, pane: item.sub)
            expect(settings.row(item.id) != nil, "row \(item.id) on its page")
        }
        expect(Set(settingsIndex.map(\.id)).count == settingsIndex.count, "row ids are unique")
        for item in settingsIndex { expect(item.section.subsections.indices.contains(item.sub), "\(item.id): its subsection exists") }
        // The window never grows for its pages: squeezed at 501 (above windowSizeStayPut), no page
        // needs more than the fixed window leaves it.
        let room = SettingsStyle.windowSize.width - SettingsStyle.sidebarWidth - 1
        for (section, views) in settings.pages {
            for (index, view) in views.enumerated() {
                let parent = view.superview
                let box = NSView(frame: NSRect(x: 0, y: 0, width: 3_000, height: 900))
                view.removeFromSuperview()
                box.addSubview(view)
                let zero = view.widthAnchor.constraint(equalToConstant: 0)
                zero.priority = NSLayoutConstraint.Priority(501)
                NSLayoutConstraint.activate([view.leadingAnchor.constraint(equalTo: box.leadingAnchor), view.topAnchor.constraint(equalTo: box.topAnchor),
                                             view.bottomAnchor.constraint(equalTo: box.bottomAnchor), zero])
                box.layoutSubtreeIfNeeded()
                expect(view.frame.width <= room, "\(section) page \(index) fits the window: \(view.frame.width) > \(room)")
                zero.isActive = false
                view.removeFromSuperview()
                if let parent {
                    parent.addSubview(view)
                    NSLayoutConstraint.activate([view.leadingAnchor.constraint(equalTo: parent.leadingAnchor), view.trailingAnchor.constraint(equalTo: parent.trailingAnchor),
                                                 view.topAnchor.constraint(equalTo: parent.topAnchor), view.bottomAnchor.constraint(equalTo: parent.bottomAnchor)])
                }
            }
        }
        // Rows: at least 44 pt, text 16 pt from the left, the control 16 pt from the right, centred.
        settings.select(.general)
        window.contentView!.layoutSubtreeIfNeeded()
        for id in ["language", "awake", "name", "initials", "image", "arcKind"] {
            let row = settings.row(id)!
            row.layoutSubtreeIfNeeded()
            let control = row.control!.alignmentRect(forFrame: row.control!.frame)
            let words = row.titleLabel.convert(row.titleLabel.bounds, to: row)
            expect(row.frame.height >= SettingsStyle.rowMinHeight, "\(id): row height \(row.frame.height)")
            // A label draws its text 2 pt inside its frame.
            expect(abs(words.minX + 2 - 16) < 1 && abs(row.bounds.maxX - control.maxX - 16) < 1.5 && abs(control.midY - row.bounds.midY) < 1,
                   "\(id): text at 16, control 16 from the right and centred: \(words) \(control) in \(row.bounds)")
            expect(row.titleLabel.font == SettingsStyle.rowTitle && row.detailLabel.font == SettingsStyle.rowDetail, "\(id): fonts")
        }
        // Generale: a page per subsection, each titled with it and holding its group (header hidden).
        let generalPages = settings.pages[.general]!.compactMap { $0 as? SettingsPageView }
        let groups = generalPages.flatMap(\.groups)
        expect(generalPages.map { ($0.stack.arrangedSubviews.first as? NSStackView)?.arrangedSubviews.first.flatMap { ($0 as? NSTextField)?.stringValue } ?? "" }
               == SettingsSection.general.subsections, "Generale's pages are its subsections")
        expect(groups.map(\.title) == SettingsSection.general.subsections && groups.allSatisfy { $0.header.isHidden }, "Generale's groups: \(groups.map(\.title))")
        expect(groups.allSatisfy { $0.card.layer?.cornerRadius == SettingsStyle.cornerRadius }, "cards are rounded")
        // Colours: AA in both appearances.
        for name in [NSAppearance.Name.aqua, .darkAqua] {
            let look = NSAppearance(named: name)!
            for (label, fore, back) in SettingsPalette.pairs {
                let ratio: Double = { var r = 0.0; look.performAsCurrentDrawingAppearance {
                    let (a, b) = (luminance(fore.usingColorSpace(.sRGB)!), luminance(back.usingColorSpace(.sRGB)!))
                    r = (max(a, b) + 0.05) / (min(a, b) + 0.05) }; return r }()
                expect(ratio >= 4.5, "\(label) \(name.rawValue): \(ratio)")
            }
        }
        // Search: words without accents or case, every word must match, titles first.
        expect(searchSettings("budget").first?.id == "cloud", "budget → cloud")
        expect(searchSettings("SVEGLIO").map(\.id) == ["awake"], "case: \(searchSettings("SVEGLIO").map(\.id))")
        expect(searchSettings("attivita").isEmpty && searchSettings("diagnostica").first?.id == "export", "diagnostica: \(searchSettings("diagnostica").map(\.id))")
        expect(searchSettings("avatar arc").first?.id == "arcKind", "two words: \(searchSettings("avatar arc").map(\.id))")
        expect(searchSettings("lingua").first?.id == "language" && searchSettings("   ").isEmpty, "lingua")
        expect(searchSettings("perche").isEmpty, "no match")
        expect(settingsFold("Attività") == "attivita", "fold")
        expect(settingsItem("cloud").place == "Modelli › Fornitori cloud" && settingsItem("projects").place == "Progetti", "place")
        // final26: «Ripristina i predefiniti» said «Generale › Lingua», but it (with Esporta and
        // Importa) sits at the bottom of the left column, under the sections, on every page.
        for id in ["settingsExport", "settingsImport", "settingsReset"] {
            expect(settingsItem(id).place == "In basso a sinistra, sotto le sezioni", "\(id) place: \(settingsItem(id).place)")
        }
        // In the window: typing replaces the sections with results; a result opens its row, which flashes.
        settings.select(.advanced)
        settings.search.stringValue = "iniziali"
        settings.searchChanged("iniziali")
        let found = all(settings.window!.contentView!).compactMap { $0 as? SettingsNavRow }.filter { !$0.isHiddenOrHasHiddenAncestor && $0.superview != nil }
        expect(found.first?.title.stringValue == "Iniziali" && found.count == searchSettings("iniziali").count && found[0].detail.stringValue == "Generale › Il tuo avatar", "results: \(found.map(\.title.stringValue))")
        settings.openFirstResult()
        expect(settings.current == .general && settings.sub == 2 && settings.row("initials")!.isFlashing && settings.search.stringValue.isEmpty,
               "Invio opens the row: \(settings.current) \(settings.sub)")
        expect(settings.rows.count == SettingsSection.allCases.count && settings.subRows.count == SettingsSection.general.subsections.count, "the sections are back")
        settings.search.stringValue = "zzz"
        settings.searchChanged("zzz")
        expect(all(settings.window!.contentView!).contains { ($0 as? NSTextField)?.stringValue.hasPrefix("Nessuna impostazione trovata") == true }, "an empty search says so")
        settings.search.stringValue = "budget"
        settings.searchChanged("budget")
        settings.openFirstResult()
        expect(settings.current == .models && settings.sub == 1, "an embedded page opens")
        for (term, cardID) in [("endpoint", "custom"), ("chatgpt", "chatgpt")] {
            settings.search.stringValue = term
            settings.searchChanged(term)
            settings.openFirstResult()
            expect(settings.current == .models && settings.sub == 1 && settings.providers.cards[cardID]?.isOpen == true,
                   "search for \(term) opens the matching provider")
        }
        settings.search.stringValue = "hugging face"
        settings.searchChanged("hugging face")
        settings.openFirstResult()
        let ggufPage = settings.pages[.models]![0] as! SettingsPageView
        let ggufResult = settings.modelSearch.view
        expect(settings.current == .models && settings.sub == 0 && !ggufResult.isHiddenOrHasHiddenAncestor &&
               ggufResult.isDescendant(of: ggufPage) && ggufPage.contentView.bounds.minY > 0,
               "search lands on the GGUF controls inside the same scrolled local library")
        // ⌘F and ⌘K reach the field.
        settings.focusSearch()
        // Export: the listed keys only, never anything else in the defaults.
        defaults.set("TestUser", forKey: AvatarPrefs.nameKey)
        defaults.set(false, forKey: ArcWorkSettings.awakeKey)
        defaults.set(333.0, forKey: PaneWidths.sidebarKey)
        defaults.set("segreto", forKey: "cloudKeyAnthropic")
        let file = temp.appendingPathComponent("esportate.json")
        settings.pickExport = { $0(file) }
        settings.exportSettings.performClick(nil)
        let exported = try! JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
        let values = exported["settings"] as! [String: Any]
        expect(exported["format"] as? String == "earendel-impostazioni" && values["EarendelPersonName"] as? String == "TestUser"
               && values["keepMacAwakeWhileArcWorks"] as? Bool == false && values["EarendelSidebarWidth"] as? Double == 333 && values["cloudKeyAnthropic"] == nil,
               "export: \(values)")
        expect(settings.footerStatus.stringValue == "Impostazioni esportate in esportate.json." && !settings.footerStatus.isHidden, "export said: \(settings.footerStatus.stringValue)")
        // Reset asks first; "Annulla" keeps everything.
        var asked: [String] = []
        // The allowed commands survive a reset unless the second action is chosen (final26 point 45).
        let hostFile = settings.arc.hostURL
        try! #"{"allow_commands": ["rm -rf build"], "personality": "concisa"}"#.write(to: hostFile, atomically: true, encoding: .utf8)
        SettingsConfirm.choice = { asked.append($0); return nil }
        settings.resetSettings.performClick(nil)
        expect(asked == ["Ripristinare i predefiniti?"] && defaults.string(forKey: AvatarPrefs.nameKey) == "TestUser", "reset asks first")
        SettingsConfirm.choice = { asked.append($0); return 0 }
        settings.resetSettings.performClick(nil)
        expect(defaults.object(forKey: AvatarPrefs.nameKey) == nil && defaults.object(forKey: PaneWidths.sidebarKey) == nil
               && defaults.string(forKey: "cloudKeyAnthropic") == "segreto" && settings.awake.state == .on, "reset: only the listed keys")
        let kept = ArcHostSettings(url: hostFile)
        expect(kept.allowCommands == ["rm -rf build"] && kept.personality == "" && settings.footerStatus.stringValue.contains("restano"), "reset keeps the allowed commands")
        SettingsConfirm.choice = { _ in 1 }
        settings.resetSettings.performClick(nil)
        expect(ArcHostSettings(url: hostFile).allowCommands.isEmpty, "the second action takes them away")
        SettingsConfirm.choice = nil
        SettingsConfirm.answer = { asked.append($0); return true }
        // Import: asks, applies the listed keys with the right type, refuses another file.
        try! #"{"format":"earendel-impostazioni","version":1,"settings":{"EarendelPersonName":"Ada","keepMacAwakeWhileArcWorks":false,"EarendelSidebarWidth":"largo","cloudKeyAnthropic":"x","EarendelRightColumn":true}}"#
            .write(to: file, atomically: true, encoding: .utf8)
        settings.pickImport = { $0(file) }
        settings.importSettings.performClick(nil)
        expect(asked.last == "Importare queste impostazioni?" && defaults.string(forKey: AvatarPrefs.nameKey) == "Ada" && !defaults.bool(forKey: ArcWorkSettings.awakeKey)
               && defaults.object(forKey: PaneWidths.sidebarKey) == nil && defaults.string(forKey: "cloudKeyAnthropic") == "segreto" && defaults.bool(forKey: "EarendelRightColumn"),
               "import: listed keys, right types")
        expect(settings.footerStatus.stringValue.hasPrefix("3 impostazioni importate") && settings.nameField.stringValue == "Ada", "import said: \(settings.footerStatus.stringValue)")
        try! #"{"hello": 1}"#.write(to: file, atomically: true, encoding: .utf8)
        settings.importSettings.performClick(nil)
        expect(settings.footerStatus.stringValue == "Questo file non è un’esportazione delle impostazioni di Earendel.", "another file is refused")
        // Removing the avatar's image asks first.
        let before = asked.count
        SettingsConfirm.answer = { asked.append($0); return false }
        settings.removeImage.isEnabled = true
        settings.removeImage.performClick(nil)
        expect(asked.count == before + 1 && asked.last == "Rimuovere l’immagine?", "a dangerous action asks")
        SettingsConfirm.answer = nil
        // The footer: export and import quiet, reset red.
        expect(settings.resetSettings.contentTintColor == SettingsPalette.danger && settings.exportSettings.contentTintColor == SettingsPalette.quiet, "reset in red")
    }
}
