import Cocoa

/// Checks of the work window's sidebar (SidebarControls.swift, SessionsSidebarView): the
/// "Nuova sessione" row, the search field, section headers and the selected row
/// (tests/test_sidebar.py compiles and runs it). Laid out in a window that is never shown; with a
/// directory argument it also writes sidebar-light.png and sidebar-dark.png there.
@main
enum SidebarCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func descendants(_ view: NSView) -> [NSView] { view.subviews + view.subviews.flatMap(descendants) }

    static func frame(_ view: NSView, in root: NSView) -> NSRect { view.convert(view.bounds, to: root) }

    static func luminance(_ color: NSColor) -> Double {
        let c = color.usingColorSpace(.sRGB)!
        func channel(_ v: CGFloat) -> Double { let v = Double(v); return v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * channel(c.redComponent) + 0.7152 * channel(c.greenComponent) + 0.0722 * channel(c.blueComponent)
    }

    static func contrast(_ a: NSColor, _ b: NSColor) -> Double {
        let (x, y) = (luminance(a), luminance(b))
        return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }

    /// The colour `top` makes when drawn over the opaque `base`.
    static func over(_ top: NSColor, _ base: NSColor) -> NSColor {
        let t = top.usingColorSpace(.sRGB)!, b = base.usingColorSpace(.sRGB)!
        let a = t.alphaComponent
        return NSColor(srgbRed: t.redComponent * a + b.redComponent * (1 - a), green: t.greenComponent * a + b.greenComponent * (1 - a),
                       blue: t.blueComponent * a + b.blueComponent * (1 - a), alpha: 1)
    }

    static func row(_ id: String, _ title: String, ago: Double, pinned: Bool = false) -> SessionRow {
        SessionRow(["chat_id": id, "title": title, "updated_at": Date().timeIntervalSince1970 - ago, "pinned": pinned, "state": "idle"])!
    }

    static func main() {
        let caller = "qwen3.8:27b"
        let resident = [["role": "Medium", "model": caller]]
        let details = statusDetails(["resident": resident, "downloads": ["models": [["name": caller, "title": "Inkling 2 Mini"]]]])
        expect(details.contains("Medium (Inkling 2 Mini)") && !details.contains(caller), "resident title")
        expect(!statusDetails(["resident": resident]).contains(caller), "missing title must not reveal a slot id")

        _ = NSApplication.shared
        let suite = "earendel-sidebar-check-\(getpid())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let sidebar = SessionsSidebarView(frame: .zero)
        sidebar.useDefaults(defaults)
        var newChats = 0
        sidebar.onNew = { newChats += 1 }
        let root = NSView()
        root.addSubview(sidebar)
        NSLayoutConstraint.activate([
            sidebar.topAnchor.constraint(equalTo: root.topAnchor), sidebar.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            sidebar.leadingAnchor.constraint(equalTo: root.leadingAnchor), sidebar.widthAnchor.constraint(equalToConstant: 260)  // the app's width (EarendelWindow),
        ])
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 260, height: 560),
                              styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        WindowChrome.apply(window)
        window.contentView = root
        sidebar.show(rows: [row("a", "Ciao Arc", ago: 3600), row("b", "Piano del giardino", ago: 7200, pinned: true),
                            row("c", "Script di backup", ago: 90_000), row("d", "Lettera al Comune", ago: 400_000)])
        sidebar.select("a")
        root.layoutSubtreeIfNeeded()

        let ambiguous = descendants(sidebar).filter { $0.hasAmbiguousLayout && !NSStringFromClass(type(of: $0)).hasPrefix("_") }
        expect(ambiguous.isEmpty, "ambiguous layout: \(ambiguous.map { type(of: $0) })")

        // Nuova sessione: a 36 pt row, a 20 pt icon box, ⌘ and N as separate keycaps.
        let new = sidebar.newRow
        expect(new.frame.height == 36, "new row height: \(new.frame.height)")
        let box = new.icon.alignmentRect(forFrame: new.icon.frame).size
        expect(box == NSSize(width: 20, height: 20), "icon box: \(box)")
        expect(new.title.intrinsicContentSize.width <= new.title.frame.width, "title not truncated: \(new.title.frame.width)")
        expect(new.keycaps.map(\.key) == ["⌘", "N"], "keycaps: \(new.keycaps.map(\.key))")
        expect(new.keycaps.allSatisfy { $0.frame.width >= 19 && $0.frame.height == 19 }, "keycap size")
        // 45 (final26): the drawn keys follow a changed shortcut, and go when it is turned off.
        new.show(keys: ["⌃", "⌥", "T"])
        expect(new.keycaps.map(\.key) == ["⌃", "⌥", "T"] && new.toolTip == "Nuova sessione (⌃⌥T)" && new.subviews.contains { $0 is NSStackView && $0.subviews.count == 3 },
               "redrawn: \(new.keycaps.map(\.key)) \(new.toolTip ?? "")")
        new.show(keys: [])
        expect(new.keycaps.isEmpty && new.toolTip == "Nuova sessione", "no shortcut, no keys")
        new.show(keys: ["⌘", "N"])
        root.layoutSubtreeIfNeeded()
        let titleFrame = frame(new.title, in: new), capsStart = new.keycaps.map { frame($0, in: new).minX }.min()!
        // A label's frame carries 2 pt of padding past its glyphs: 6 between frames is 8 to the text.
        expect(titleFrame.maxX + 6 <= capsStart, "title clear of the keycaps: \(titleFrame.maxX) \(capsStart)")
        expect(new.accessibilityRole() == .button && new.accessibilityLabel() == "Nuova sessione"
               && new.toolTip == "Nuova sessione (⌘N)", "VoiceOver and help")
        expect(new.accessibilityPerformPress() && newChats == 1, "press opens a new conversation")
        // The founder, final28n: scrolling the list under a still pointer left five rows lit at once; a row
        // got its enter and never its exit. One row shows hover at a time, whatever events arrive.
        let sessionRows = descendants(sidebar).compactMap { $0 as? SessionRowView }
        expect(sessionRows.count >= 3, "session rows: \(sessionRows.count)")
        let event = NSEvent.enterExitEvent(with: .mouseEntered, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                           context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
        sessionRows[0].mouseEntered(with: event)
        sessionRows[1].mouseEntered(with: event)
        sessionRows[2].mouseEntered(with: event)
        expect(sessionRows.filter(\.hovered).map(\.row.chatID) == [sessionRows[2].row.chatID],
               "one hovered row: \(sessionRows.filter(\.hovered).map(\.row.chatID))")
        sessionRows[2].mouseExited(with: event)
        expect(!sessionRows.contains(where: \.hovered), "none once the pointer left")
        expect(sessionRows.filter(\.selected).count == 1, "one selected row")
        new.showHover(true)
        expect(new.hovered, "hover look")
        new.showHover(false)
        new.showPressed(true)
        expect(new.pressed, "pressed look")
        new.showPressed(false)

        // The places under it: same size, same icon box, 2 pt apart, quieter than the primary action.
        let places = [sidebar.agentsRow, sidebar.artifactsRow, sidebar.capabilitiesRow, sidebar.routinesRow, sidebar.memoryRow, sidebar.terminalRow, sidebar.connectorsRow]
        let column = [new] + places
        expect(new.prominent && places.allSatisfy { !$0.prominent }, "one primary action")
        expect(column.allSatisfy { $0.frame.height == 36 && $0.frame.width == new.frame.width }, "same row size")
        expect(column.allSatisfy { $0.icon.alignmentRect(forFrame: $0.icon.frame).size == NSSize(width: 20, height: 20)
                                   && $0.icon.symbolConfiguration == new.icon.symbolConfiguration }, "same icon box and symbol size")
        expect(column.allSatisfy { frame($0.title, in: $0).minX == frame(new.title, in: new).minX }, "titles on one line")
        let gaps = zip(column, column.dropFirst()).map { frame($0, in: sidebar).minY - frame($1, in: sidebar).maxY }
        expect(gaps.allSatisfy { $0 == 2 }, "rows 2 pt apart: \(gaps)")
        expect(frame(places.last!, in: sidebar).minY - frame(sidebar.search, in: sidebar).maxY == 8, "8 pt before the search")
        expect(places.allSatisfy { $0.title.font?.fontDescriptor.symbolicTraits.contains(.bold) == false && $0.keycaps.isEmpty }, "places: regular, no keycaps")
        // Arc's avatar on Agenti, the person's on Impostazioni at the bottom: images, in the same box.
        for row in [sidebar.agentsRow, sidebar.settingsRow] {
            expect(row.icon.image?.isTemplate == false && row.icon.image?.size == NSSize(width: 20, height: 20), "\(row.title.stringValue) shows an avatar")
        }
        let settings = sidebar.settingsRow
        // The person's name stays on Impostazioni after the window draws the shortcut in use
        // (final27: show(keys:) rewrote the tooltip, VoiceOver heard only «Scorciatoia ⌘,»).
        sidebar.avatars = AvatarPrefs(defaults: defaults)
        sidebar.avatars.name = "Ada Rossi"
        sidebar.showAvatars()
        settings.show(keys: ["⌘", ","])
        expect(settings.toolTip == "Ada Rossi · Impostazioni (⌘,)", "tooltip keeps the name: \(settings.toolTip ?? "")")
        expect(settings.accessibilityHelp() == "Ada Rossi · Scorciatoia ⌘,", "help keeps the name: \(settings.accessibilityHelp() ?? "")")
        sidebar.avatars.name = ""
        sidebar.showAvatars()
        expect(settings.toolTip == "Impostazioni (⌘,)" && settings.accessibilityHelp() == "Scorciatoia ⌘,", "no name: \(settings.toolTip ?? "")")
        expect(settings.frame.height == 36 && settings.icon.alignmentRect(forFrame: settings.icon.frame).size == NSSize(width: 20, height: 20)
               && frame(settings, in: sidebar).minY == 8, "Impostazioni at the bottom, a row like the others: \(frame(settings, in: sidebar))")
        for (name, appearance) in [("light", NSAppearance(named: .aqua)!), ("dark", NSAppearance(named: .darkAqua)!)] {
            let icon = SidebarPalette.quiet.resolved(for: appearance)
            for value in name == "light" ? [0xffffff, 0xececee, 0xdcdcde] : [0x171717, 0x262626, 0x323234] {
                expect(contrast(icon, EarendelPalette.rgb(value)) >= 4.5, "\(name) place icons on #\(String(value, radix: 16))")
            }
        }

        // Search: as tall as a regular control, the icon apart from the text, AA placeholder.
        let search = sidebar.search
        expect(search.frame.height == 32, "search height: \(search.frame.height)")
        expect(frame(search, in: sidebar).minY < frame(new, in: sidebar).minY - 6 || frame(search, in: sidebar).maxY < frame(new, in: sidebar).minY,
               "search sits below the new row")
        let gap = frame(search.text, in: search).minX - search.icon.alignmentRect(forFrame: search.icon.frame).maxX
        expect(gap >= 8, "magnifier to text: \(gap)")
        expect(search.text.placeholderAttributedString?.string == "Cerca…", "placeholder")
        expect(search.text.font?.pointSize == 14, "search text size")
        for (name, appearance, backgrounds) in [
            ("light", NSAppearance(named: .aqua)!, [0xffffff, 0xf5f5f7, 0xececee, 0xdcdcde]),
            ("dark", NSAppearance(named: .darkAqua)!, [0x171717, 0x1c1c1e, 0x262626, 0x323234]),
        ] {
            let quiet = SidebarPalette.quiet.resolved(for: appearance)
            for value in backgrounds {
                let ground = over(SidebarPalette.field.resolved(for: appearance), EarendelPalette.rgb(value))
                let ratio = contrast(quiet, ground)
                expect(ratio >= 4.5, "\(name) placeholder on #\(String(value, radix: 16)): \(ratio)")
                expect(contrast(EarendelPalette.accent.resolved(for: appearance), EarendelPalette.rgb(value)) >= 4.5,
                       "\(name) section labels and their ring on #\(String(value, radix: 16))")
                let selected = over(SidebarPalette.selection.resolved(for: appearance), EarendelPalette.rgb(value))
                expect(contrast(NSColor.labelColor.resolved(for: appearance), selected) >= 4.5, "\(name) title on the selected row")
            }
        }
        expect(window.makeFirstResponder(search.text) && search.focused, "focus ring shows")
        search.stringValue = "giardino"
        search.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
        expect(!search.clear.isHidden, "clear button while there is text")
        let filtered = descendants(sidebar).compactMap { ($0 as? NSTextField)?.stringValue }
        expect(filtered.contains("Piano del giardino") && !filtered.contains("Ciao Arc"), "search filters: \(filtered)")
        search.clearSearch(nil)
        expect(search.stringValue.isEmpty && search.clear.isHidden, "cleared")
        window.makeFirstResponder(nil)
        search.controlTextDidEndEditing(Notification(name: NSControl.textDidEndEditingNotification))
        expect(!search.focused, "focus ring goes")
        root.layoutSubtreeIfNeeded()

        // Section headers: label, then a rule to the edge; the selected row has the petrol wash.
        let rules = descendants(sidebar).compactMap { $0 as? SectionRule }
        for rule in rules {
            let header = rule.superview!, label = header.subviews.compactMap { $0 as? NSTextField }.first!
            expect(header.bounds.contains(label.frame) && label.frame.height >= 13, "the label fits its header: \(label.frame) in \(header.bounds)")
            // The mark is a ring of particles, level with the label, not a filled square or disc.
            let rings = header.subviews.compactMap { $0 as? ParticleRing }
            expect(rings.count == 1 && rings[0].frame.size == NSSize(width: 9, height: 9), "one 9 pt particle ring per header")
            let ring = rings[0]
            expect(ring.particles.count == 8 && ring.particles.allSatisfy { ring.bounds.insetBy(dx: -0.01, dy: -0.01).contains(
                NSRect(x: $0.center.x - $0.diameter / 2, y: $0.center.y - $0.diameter / 2, width: $0.diameter, height: $0.diameter)) },
                   "eight particles inside the ring's box")
            expect(abs(ring.frame.midY - label.frame.midY) < 1.5 && ring.frame.maxX < label.frame.minX, "the ring sits before the label, level with it")
            expect(abs(rule.frame.midY - label.frame.midY) < 1.5, "the rule is level with the label: \(rule.frame) \(label.frame)")
        }
        expect(rules.count == sessionSections(sidebar.rows, now: Date()).count && rules.count >= 3, "one rule per section: \(rules.count)")
        expect(rules.allSatisfy { $0.frame.width > 60 && $0.frame.height == 1 }, "rules span: \(rules.map(\.frame))")
        let rows = descendants(sidebar).filter { NSStringFromClass(type(of: $0)).hasSuffix("SessionRowView") }
        expect(rows.count == 4 && rows.allSatisfy { $0.frame.height >= 32 }, "rows are taller: \(rows.map(\.frame.height))")

        // Nothing overlaps in the top block.
        let top = [frame(new, in: sidebar), frame(search, in: sidebar)]
        expect(!top[0].intersects(top[1]), "new row and search overlap")

        if CommandLine.arguments.count > 1 {
            let directory = URL(fileURLWithPath: CommandLine.arguments[1])
            for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
                window.appearance = NSAppearance(named: appearance)
                // The material draws only behind a shown window: a flat stand-in for the render.
                root.wantsLayer = true
                root.layer?.backgroundColor = (name == "light" ? EarendelPalette.rgb(0xe8e6e4) : EarendelPalette.rgb(0x26282a)).cgColor
                if name == "dark" { new.showHover(true) }
                root.layoutSubtreeIfNeeded()
                root.displayIfNeeded()
                let rep = root.bitmapImageRepForCachingDisplay(in: root.bounds)!
                root.cacheDisplay(in: root.bounds, to: rep)
                try! rep.representation(using: .png, properties: [:])!.write(to: directory.appendingPathComponent("sidebar-\(name).png"))
            }
        }
        // The work window with the column expanded and collapsed (the traffic lights are drawn by the
        // window frame, outside this render; the toggle sits after them).
        if CommandLine.arguments.count > 1 {
            let directory = URL(fileURLWithPath: CommandLine.arguments[1])
            let work = NSView()
            let side = SessionsSidebarView(frame: .zero)
            let chat = ChatStandIn()
            let right = { let panel = NSView(); panel.translatesAutoresizingMaskIntoConstraints = false; return panel }()
            right.isHidden = true  // closed, as applyLayout leaves it in the simple view
            let layout = layoutWorkspace(root: work, sidebar: side, chat: chat, right: right, status: StatusBarView(frame: .zero))
            let workWindow = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 560),
                                      styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
            workWindow.title = "Earendel"
            WindowChrome.apply(workWindow)
            workWindow.contentView = work
            layout.alignToggle(in: workWindow)
            side.show(rows: [row("a", "Ciao Arc", ago: 3600), row("b", "Piano del giardino", ago: 7200, pinned: true),
                             row("c", "Script di backup", ago: 90_000)])
            side.select("a")
            for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
                workWindow.appearance = NSAppearance(named: appearance)
                work.wantsLayer = true
                work.layer?.backgroundColor = (name == "light" ? EarendelPalette.rgb(0xe8e6e4) : EarendelPalette.rgb(0x26282a)).cgColor
                for shown in [true, false] {
                    layout.showSidebar(shown, side, animated: false)
                    work.layoutSubtreeIfNeeded()
                    work.displayIfNeeded()
                    let rep = work.bitmapImageRepForCachingDisplay(in: work.bounds)!
                    work.cacheDisplay(in: work.bounds, to: rep)
                    try! rep.representation(using: .png, properties: [:])!
                        .write(to: directory.appendingPathComponent("work-\(name)-\(shown ? "expanded" : "collapsed").png"))
                }
            }
        }
        longTitles(sidebar, root: root)
        filterMenu(sidebar, root: root, defaults: defaults)
        print("PASS")
    }

    /// A routine monitor's title, many lines long (final22): one line with "…", as tall as the others.
    static func longTitles(_ sidebar: SessionsSidebarView, root: NSView) {
        sidebar.show(rows: [row("long", String(repeating: "Monitor della routine sul server di casa\n", count: 40), ago: 10),
                            row("short", "Breve", ago: 20)])
        root.layoutSubtreeIfNeeded()
        let rows = descendants(sidebar).filter { $0.accessibilityRole() == .button && $0.className.hasSuffix("SessionRowView") }
        expect(rows.count == 2, "two rows: \(rows.count)")
        let heights = Set(rows.map(\.frame.height))
        expect(heights.count == 1, "the long title's row is as tall as the short one's: \(heights)")
        let long = rows.first { ($0.accessibilityLabel() ?? "").hasPrefix("Monitor") }!
        let title = long.subviews.compactMap { $0 as? NSTextField }.first { $0.stringValue.hasPrefix("Monitor") }!
        expect(!title.stringValue.contains("\n") && title.maximumNumberOfLines == 1 && title.lineBreakMode == .byTruncatingTail
               && frame(title, in: root).maxX <= frame(sidebar, in: root).maxX, "one line, cut with … inside the column: \(frame(title, in: root))")
    }

    static func item(_ menu: NSMenu, _ title: String) -> NSMenuItem? {
        menu.items.first { $0.title == title || $0.title.hasPrefix(title + "  ") }
    }

    static func pick(_ menu: NSMenu, _ path: String...) {
        var current = menu
        for (index, title) in path.enumerated() {
            guard let entry = item(current, title) else { return expect(false, "menu item \(path[...index])") }
            if index == path.count - 1 {
                expect(entry.isEnabled, "\(title) is enabled")
                _ = (entry.target as? NSObject)?.perform(entry.action, with: entry)
            } else {
                current = entry.submenu!
            }
        }
    }

    static func titles(_ sidebar: SessionsSidebarView) -> [String] {
        descendants(sidebar).compactMap { ($0 as? NSTextField)?.stringValue }
    }

    /// The filter menu beside the search field: grouping, order, state, archived, fold, read, and
    /// the rows' right-click menu.
    static func filterMenu(_ sidebar: SessionsSidebarView, root: NSView, defaults: UserDefaults) {
        let now = Date().timeIntervalSince1970
        func session(_ id: String, _ title: String, _ ago: Double, project: String?, state: String, pinned: Bool = false) -> SessionRow {
            SessionRow(["chat_id": id, "title": title, "updated_at": now - ago, "pinned": pinned, "project": project as Any, "state": state])!
        }
        sidebar.show(rows: [session("a", "Orto in balcone", 60, project: "orto", state: "working"),
                            session("b", "Spese di casa", 120, project: "spese", state: "unread"),
                            session("c", "Irrigazione", 3 * 86_400, project: "orto", state: "failed"),
                            session("d", "Ciao Arc", 30, project: nil, state: "done"),
                            session("p", "Piano del giardino", 10, project: "orto", state: "idle", pinned: true)])
        root.layoutSubtreeIfNeeded()
        let button = frame(sidebar.filterButton, in: root), field = frame(sidebar.search, in: root)
        expect(abs(button.width - 28) < 1 && abs(button.midY - field.midY) < 1 && button.minX >= field.maxX && button.maxX <= frame(sidebar, in: root).maxX - 7.5,
               "the filter button sits right of the search field: \(button) \(field)")
        expect(sidebar.filterButton.toolTip == "Raggruppa e filtra le sessioni" && sidebar.filterButton.accessibilityLabel() == "Raggruppa e filtra le sessioni",
               "the filter button says what it does")
        var menu = sidebar.filterMenu()
        let top = menu.items.map { $0.title.components(separatedBy: "  ")[0] }
        expect(top == ["Raggruppa", "Ordina", "Stato", "Mostra le archiviate", "", "Comprimi tutto", "Segna tutte come lette"],
               "menu: \(top)")
        expect(item(menu, "Raggruppa")?.attributedTitle?.string == "Raggruppa  Per data", "the grouping shows its value")
        var changes: [SessionFilter] = []
        sidebar.onFilterChange = { changes.append($0) }
        pick(menu, "Raggruppa", "Per progetto")
        var shown = titles(sidebar)
        expect(["FISSATE", "ORTO", "SPESE", "SENZA PROGETTO"].allSatisfy(shown.contains) && !shown.contains("OGGI"), "grouped by project: \(shown)")
        expect(changes.last?.grouping == .project && SessionFilter.load(defaults).grouping == .project, "the grouping is saved")
        expect(sidebar.filterButton.contentTintColor == EarendelPalette.accent, "a custom filter lights the button")
        menu = sidebar.filterMenu()
        expect(menu.items.last?.title == "Ripristina i filtri", "a custom filter can be reset")
        pick(menu, "Stato", "Da guardare")
        shown = titles(sidebar)
        expect(shown.contains("Irrigazione") && !shown.contains("Orto in balcone") && !shown.contains("Spese di casa"), "only the failed or waiting: \(shown)")
        pick(sidebar.filterMenu(), "Stato", "Tutte")
        pick(sidebar.filterMenu(), "Ordina", "Titolo (A–Z)")
        let orto = titles(sidebar).filter { ["Orto in balcone", "Irrigazione"].contains($0) }
        expect(orto == ["Irrigazione", "Orto in balcone"], "A–Z inside a project: \(orto)")
        // Comprimi tutto folds every section to its header and a count; a header click unfolds it.
        pick(sidebar.filterMenu(), "Comprimi tutto")
        shown = titles(sidebar)
        expect(!shown.contains("Irrigazione") && !shown.contains("Ciao Arc") && shown.contains("ORTO"), "folded: \(shown)")
        expect(item(sidebar.filterMenu(), "Espandi tutto") != nil, "then the menu offers to unfold")
        let header = descendants(sidebar).first { view in
            view.accessibilityRole() == .button && (view.accessibilityLabel() ?? "").hasPrefix("Orto")
        }
        expect(header?.accessibilityLabel() == "Orto, compressa", "a folded header says so: \(header?.accessibilityLabel() ?? "none")")
        _ = header?.accessibilityPerformPress()
        shown = titles(sidebar)
        expect(shown.contains("Irrigazione") && !shown.contains("Spese di casa"), "one section unfolded: \(shown)")
        expect(item(sidebar.filterMenu(), "Comprimi tutto") != nil, "with one section open the menu offers to fold again")
        pick(sidebar.filterMenu(), "Comprimi tutto")
        pick(sidebar.filterMenu(), "Espandi tutto")
        expect(titles(sidebar).contains("Spese di casa") && titles(sidebar).contains("Irrigazione"), "all unfolded")
        expect(SessionFilter.load(defaults).collapsed.isEmpty, "folding is not saved")
        // A project's readable name is spoken as it is, never capitalized word by word (final27c:
        // «Main.Py, Testo.Txt E Altri 4»); the fixed sections in sentence case.
        let named = "Arc · 2026-11-02 11:21 · main.py, testo.txt e altri 4"
        sidebar.projectNames = ["orto": named]
        let spoken = descendants(sidebar).filter { $0.accessibilityRole() == .button }.compactMap { $0.accessibilityLabel() }
        expect(spoken.contains(named + ", espansa") && spoken.contains("Senza progetto, espansa"), "headers spoken: \(spoken)")
        sidebar.projectNames = [:]
        // Archived: shown last when asked; the window fetches them on the change.
        sidebar.show(archived: [session("x", "Vecchio progetto", 40 * 86_400, project: nil, state: "idle")])
        expect(!titles(sidebar).contains("Vecchio progetto"), "archived hidden by default")
        pick(sidebar.filterMenu(), "Mostra le archiviate")
        expect(changes.last?.showArchived == true && titles(sidebar).contains("ARCHIVIATE") && titles(sidebar).contains("Vecchio progetto"), "archived shown")
        expect(sidebar.filterMenu().items.first { $0.title == "Mostra le archiviate" }?.state == .on, "the item is ticked")
        // Segna tutte come lette: the unread ones.
        var read: [String] = []
        sidebar.onMarkRead = { read = $0 }
        pick(sidebar.filterMenu(), "Segna tutte come lette")
        expect(read == ["b"], "mark read: \(read)")
        // Right click: pin, archive; an archived row restores.
        var pinned: [String] = [], archived: [String] = []
        sidebar.onPin = { pinned.append($0) }
        sidebar.onArchive = { archived.append($0) }
        let rows = descendants(sidebar).filter { $0.accessibilityRole() == .button && $0.menu(for: NSEvent()) != nil }
        expect(rows.count == 6, "every session row has a menu: \(rows.count)")
        let event = NSEvent.mouseEvent(with: .rightMouseDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
                                       context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        let live = rows.first { $0.accessibilityLabel() == "Spese di casa, " || ($0.accessibilityLabel() ?? "").hasPrefix("Spese di casa") }!
        let liveMenu = live.menu(for: event)!
        expect(liveMenu.items.map(\.title) == ["Apri", "Fissa in alto", "Archivia", "Rinomina…", "", "Elimina…"], "a row's menu: \(liveMenu.items.map(\.title))")
        // 42: Rinomina and Elimina reach the window with the row (the window asks before deleting).
        var renamed: [String] = [], deleted: [String] = []
        sidebar.onRename = { renamed.append($0.chatID) }
        sidebar.onDelete = { deleted.append($0.chatID) }
        pick(liveMenu, "Rinomina…")
        pick(liveMenu, "Elimina…")
        expect(renamed == ["b"] && deleted == ["b"], "rename and delete: \(renamed) \(deleted)")
        expect(liveMenu.items.last?.attributedTitle?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor == .systemRed, "Elimina in red")
        pick(liveMenu, "Fissa in alto")
        pick(liveMenu, "Archivia")
        let pinnedRow = rows.first { ($0.accessibilityLabel() ?? "").hasPrefix("Piano del giardino") }!
        expect(pinnedRow.menu(for: event)!.items.map(\.title).contains("Togli dalle fissate"), "a pinned row can be unpinned")
        let old = rows.first { ($0.accessibilityLabel() ?? "").hasPrefix("Vecchio progetto") }!
        let oldMenu = old.menu(for: event)!
        expect(oldMenu.items.map(\.title) == ["Apri", "Ripristina dall’archivio", "Rinomina…", "", "Elimina…"], "an archived row restores: \(oldMenu.items.map(\.title))")
        pick(oldMenu, "Ripristina dall’archivio")
        expect(pinned == ["b"] && archived == ["b", "x"], "pin and archive reach the window: \(pinned) \(archived)")
        pick(sidebar.filterMenu(), "Ripristina i filtri")
        expect(!SessionFilter.load(defaults).isCustom && sidebar.filterButton.contentTintColor == SidebarPalette.quiet, "filters reset")
    }
}

/// The chat page's place in the renders: the page colour and one line of text.
final class ChatStandIn: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        let label = NSTextField(labelWithString: "Chat (pagina web)")
        label.font = .systemFont(ofSize: 14)
        label.textColor = .secondaryLabelColor
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([label.centerXAnchor.constraint(equalTo: centerXAnchor), label.centerYAnchor.constraint(equalTo: centerYAnchor)])
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        EarendelPalette.page.setFill()  // chat.css forces the page to this colour
        bounds.fill()
    }
}
