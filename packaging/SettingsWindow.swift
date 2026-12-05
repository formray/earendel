import Cocoa
import SwiftUI
import UniformTypeIdentifiers

/// Impostazioni (⌘, or the sidebar's Impostazioni): one window, built from SettingsKit.swift by the
/// rules in docs/ui-settings.md. Left: search (⌘F, ⌘K), the sections with their subsections, and
/// at the bottom Esporta, Importa, Ripristina i predefiniti. Right: the breadcrumb, then the page.
/// Every Earendel menu entry opens its section and subsection (SettingsSections.swift). The
/// embedded pages stay theirs: Modelli cloud (CloudSettingsView), Connettori (ConnectorsPresenter),
/// App collegate (ConnectedAppsView) and Memoria (MemoryPresenter). Actions that need the work
/// window (Heavy's download, Progetti locali, the checks, the backup) are the `on…` hooks it sets.
final class SettingsWindowController: NSWindowController, NSWindowDelegate, NSTextFieldDelegate {
    let prefs: AvatarPrefs
    let defaults: UserDefaults

    // Generale
    let personPreview = AvatarView(.person, side: 40)
    let arcPreview = AvatarView(.arc, side: 40)
    let personKind = SettingsControl.pills(PersonAvatar.allCases.map(\.title))
    let arcKind = SettingsControl.pills(ArcAvatar.allCases.map(\.title))
    let nameField = SettingsControl.field(L("Il tuo nome"))
    let initialsField = SettingsControl.field(L("Iniziali"), short: true)
    let chooseImage = SettingsControl.button(L("Scegli…"))
    let removeImage = SettingsControl.button(L("Rimuovi"), role: .danger)
    let language = SettingsControl.popup(AppLanguage.allCases.map(\.title), nil, nil)
    let restart = SettingsControl.button(L("Riavvia ora"), role: .primary)
    /// Impostazioni › Notifiche holds it now (SettingsArcPages.swift).
    var notify: SettingsSwitch { arc.notify }
    let awake = SettingsControl.toggle(nil, nil)
    let redoOnboarding = SettingsControl.button(L("Rifai…"))
    /// Aspetto › Finestra: the same three layouts as la presentazione (LayoutPresets.swift).
    let layoutPicker = LayoutPresetPicker(selected: nil, compact: true)
    private(set) var imageRow: SettingsRow!

    /// Notifiche, Scorciatoie, Chat, Sessioni, Spazio di lavoro, Sicurezza, Voce, Riserva, Limiti.
    let arc: ArcSettingsPages

    // Aspetto
    let appearancePreview = AppearancePreview()
    /// Light, dark or the Mac's, above the gallery (final26 #9).
    let theme = SettingsControl.pills([L("Sistema"), L("Chiaro"), L("Scuro")])
    let gallery = ThemeGallery()
    let accent = SettingsControl.popup(AccentChoice.allCases.map(\.title), nil, nil)
    let interfaceFont = SettingsControl.popup(InterfaceFont.allCases.map(\.title), nil, nil)
    let interfaceScale = SettingsControl.popup(AppearanceSettings.interfaceScales.map { "\($0) %" }, nil, nil)
    let chatText = SettingsControl.popup(AppearanceSettings.chatTextSizes.map { "\($0) %" }, nil, nil)
    private var appearanceObserver: NSObjectProtocol?
    let lineSpacing = SettingsControl.pills(LineSpacing.allCases.map(\.title))
    let codeFont = SettingsControl.popup(CodeFont.allCases.map(\.title), nil, nil)
    let codeSize = SettingsControl.popup(AppearanceSettings.codeSizes.map { "\($0) pt" }, nil, nil)
    let density = SettingsControl.pills(Density.allCases.map(\.title))
    let composerStyle = SettingsControl.pills([L("Sotto"), L("Sopra")])
    let chatWidth = SettingsControl.pills(ChatWidth.allCases.map(\.title))
    let reasoningOpen = SettingsControl.toggle(nil, nil)
    let toolView = SettingsControl.pills(ToolView.allCases.map(\.title))
    let transcriptView = SettingsControl.pills(TranscriptView.allCases.map(\.title))
    let diffView = SettingsControl.pills(DiffView.allCases.map(\.title))
    let reduceMotion = SettingsControl.toggle(nil, nil)
    private(set) var reduceMotionRow: SettingsRow!
    /// The Mac's Reduce motion; the check replaces it.
    var systemReduceMotion: () -> Bool = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    /// Applies the choices to the app and the chat (AppearanceSettings.swift); the check replaces it.
    var applyAppearance: (AppearanceSettings, Bool) -> Void = { settings, syncReasoning in applyEverywhere(settings, syncReasoning: syncReasoning) }

    // Modelli
    let cloud: CloudSettingsView
    /// Fornitori › Endpoint compatibile: the cloud rows for a server of one's own.
    let customCloud: CloudSettingsView
    /// Fornitori: one card per provider (ProvidersPage.swift), holding the rows of `cloud`,
    /// `customCloud` and the ChatGPT account (t3code-inspired proposal, 2026-11-23).
    let providers: ProvidersPage
    private(set) var machine: MachineInfo?
    private(set) var offers: [ModelOffer] = []
    /// Every catalog model for this Mac, most capable first (`choices`, catalog.rs).
    private(set) var choices: [ModelChoice] = []
    /// «Trova altri modelli» and «I tuoi modelli» (ModelSearch.swift).
    private(set) lazy var modelSearch = ModelSearchSection(defaults: defaults)
    private(set) var localRows: [LocalModelRow] = []

    // Progetti
    let openProjects = SettingsControl.button(L("Apri…"))

    // Connessioni
    let connectors = ConnectorsPresenter()
    let connectedApps = ConnectedAppsView(token: "")
    private let connectorsSlot = NSView()

    // Memoria e copia
    let memory = MemoryPresenter()
    let backup = SettingsControl.button(L("Fai una copia ora…"), role: .primary)
    private(set) var backupRow: SettingsRow!
    let restore = SettingsControl.button(L("Ripristina…"))
    private(set) var restoreRow: SettingsRow!
    private let memorySlot = NSView()

    // Diagnostica
    let verify = SettingsControl.button(L("Verifica…"))
    let export = SettingsControl.button(L("Esporta…"))

    // Avanzate
    let onePlan = SettingsControl.toggle(nil, nil)
    private(set) var onePlanRow: SettingsRow!
    var engine = DeveloperEngineSetting()

    // The left column
    let search = SidebarSearchField(placeholder: L("Cerca (⌘F)"))
    let exportSettings = NSButton()
    let importSettings = NSButton()
    let resetSettings = NSButton()
    let footerStatus = SettingsText.label("", font: .systemFont(ofSize: 11), color: SettingsPalette.quiet, wraps: true)
    let breadcrumb = SettingsBreadcrumb()
    private let nav = NSStackView()
    private(set) var results: [SettingsItem] = []
    private var keyMonitor: Any?

    /// Set by the work window. Without a hook its button does nothing.
    var token: () -> String = { "" } {
        didSet { connectors.token = token; memory.token = token }
    }
    var onLanguage: ((String) -> Void)?
    /// «Riavvia ora» after a language change: Earendel quits and opens again.
    var onRestart: (() -> Void)?
    var onLevelStatusChanged: (() -> Void)?
    var onWorkSettingsChanged: (() -> Void)?
    var onOpenProjects: (() -> Void)?
    /// Rifai la presentazione (OnboardingView.swift, over the work window's chat).
    var onRedoOnboarding: (() -> Void)?
    /// After a layout is chosen here: the work window lays itself out.
    var onLayout: ((LayoutPreset) -> Void)?
    var onVerify: ((NSWindow) -> Void)?
    var onExportDiagnostics: ((NSWindow) -> Void)?
    var onBackup: (() -> Void)?
    var onRestore: (() -> Void)?
    var latestBackup: () -> String? = { nil }
    /// One GET to the host (the work window's client); tests replace it.
    var fetch: (String, @escaping (Int, [String: Any]?) -> Void) -> Void = { _, done in done(0, nil) }
    /// Replaced by the check: the panel that picks a file.
    var pickImage: (@escaping (URL?) -> Void) -> Void = { done in
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .jpeg, .heic, .tiff]
        panel.allowsMultipleSelection = false
        panel.prompt = L("Usa questa immagine")
        panel.begin { done($0 == .OK ? panel.url : nil) }
    }
    /// Where Esporta writes and Importa reads; the check answers without panels.
    var pickExport: (@escaping (URL?) -> Void) -> Void = { done in
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = L("Impostazioni Earendel.json")
        panel.message = L("Le scelte di questa finestra, senza chiavi né password.")
        panel.begin { done($0 == .OK ? panel.url : nil) }
    }
    var pickImport: (@escaping (URL?) -> Void) -> Void = { done in
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.allowsMultipleSelection = false
        panel.prompt = L("Importa")
        panel.begin { done($0 == .OK ? panel.url : nil) }
    }

    private(set) var current: SettingsSection = .general
    private(set) var sub = 0
    private(set) var rows: [SettingsSection: SettingsNavRow] = [:]
    private(set) var subRows: [SettingsNavRow] = []
    private(set) var panes: [SettingsSection: NSView] = [:]
    /// The pages of a paged section, one per subsection; a plain section's single page.
    private(set) var pages: [SettingsSection: [NSView]] = [:]
    private let detail = SettingsSurface(SettingsPalette.page)
    /// ✕ at the top right, as in the main window's sheets.
    let close = SettingsControl.button("") as! SettingsButton
    private var contentWidth: NSLayoutConstraint?
    private var contentHeight: NSLayoutConstraint?
    /// The window Impostazioni sizes itself on: the work window (EarendelWindow sets it). Without
    /// one, the screen.
    var anchorFrame: () -> NSRect? = { nil }
    var screenFrame: () -> NSRect? = { NSScreen.main?.visibleFrame }

    /// The main window's size less `windowMargin` on each side (the screen's when it opens alone),
    /// at least `SettingsStyle.windowSize` and never more than the screen.
    static func size(anchor: NSRect?, screen: NSRect?) -> NSSize {
        let margin = SettingsStyle.windowMargin * 2
        let base = anchor?.size ?? screen?.size ?? SettingsStyle.windowSize
        var size = NSSize(width: max(SettingsStyle.windowSize.width, base.width - margin), height: max(SettingsStyle.windowSize.height, base.height - margin))
        if let screen {
            size.width = min(size.width, screen.width)
            size.height = min(size.height, screen.height)
        }
        return NSSize(width: floor(size.width), height: floor(size.height))
    }

    /// Centred on the work window, moved back inside `screen` where that would cut it (a small work
    /// window at the screen's edge).
    static func origin(size: NSSize, anchor: NSRect, screen: NSRect?) -> NSPoint {
        var point = NSPoint(x: anchor.midX - size.width / 2, y: anchor.midY - size.height / 2)
        if let screen {
            point.x = min(max(point.x, screen.minX), screen.maxX - size.width)
            point.y = min(max(point.y, screen.minY), screen.maxY - size.height)
        }
        return NSPoint(x: floor(point.x), y: floor(point.y))
    }

    /// Gives the window `size` and keeps it there: the same size as its least and most.
    private func fit(_ size: NSSize) {
        guard let window else { return }
        contentWidth?.constant = size.width
        contentHeight?.constant = size.height
        window.contentMinSize = size
        window.contentMaxSize = size
        window.setContentSize(size)
    }

    init(prefs: AvatarPrefs = AvatarPrefs(), client: WorkspaceClient = WorkspaceClient(), defaults: UserDefaults = .standard) {
        self.prefs = prefs
        self.defaults = defaults
        cloud = CloudSettingsView(client: client)
        customCloud = CloudSettingsView(client: client, custom: true)
        providers = ProvidersPage(client: client, cloud: cloud, custom: customCloud)
        arc = ArcSettingsPages(defaults: defaults)
        let window = WindowChrome.window(NSRect(origin: .zero, size: SettingsStyle.windowSize),
                                         style: [.titled, .closable, .miniaturizable, .fullSizeContentView])
        window.title = L("Impostazioni")
        window.isReleasedWhenClosed = false
        window.backgroundColor = SettingsPalette.page
        super.init(window: window)
        // Not resizable by hand: the size follows the main window at each opening (`fit`).
        // Required: no page can stretch or squeeze the window through its constraints.
        window.contentView.map { content in
            contentWidth = content.widthAnchor.constraint(equalToConstant: SettingsStyle.windowSize.width)
            contentHeight = content.heightAnchor.constraint(equalToConstant: SettingsStyle.windowSize.height)
            NSLayoutConstraint.activate([contentWidth!, contentHeight!])
        }
        fit(SettingsStyle.windowSize)
        window.delegate = self
        arc.window = window
        arc.onNoticesChanged = { [weak self] in self?.onWorkSettingsChanged?() }
        build()
        load()
        let legacyProviderPage = defaults.string(forKey: SettingsSection.lastKey) == "providers"
        select(SettingsSection.last(defaults), pane: legacyProviderPage ? 1 : nil)
    }

    required init?(coder: NSCoder) { nil }

    deinit {
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        if let appearanceObserver { NotificationCenter.default.removeObserver(appearanceObserver) }
        downloadsTimer?.invalidate()
    }

    /// Opens the window on `section` (the last one shown when nil); `pane` is its subsection.
    func show(_ section: SettingsSection? = nil, pane: Int? = nil) {
        load()
        if window?.isVisible != true {
            let (anchor, screen) = (anchorFrame(), screenFrame())
            fit(Self.size(anchor: anchor, screen: screen))
            if let anchor, let window {
                window.setFrameOrigin(Self.origin(size: window.frame.size, anchor: anchor, screen: screen))
            } else if let window {
                WindowChrome.place(window)
            }
        }
        select(section ?? current, pane: pane)
        showWindow(nil)
        window?.makeKeyAndOrderFront(nil)
        // The first key press searches (final26 #38).
        focusSearch()
    }

    func select(_ section: SettingsSection, pane: Int? = nil) {
        let changed = section != current
        current = section
        sub = min(max(0, pane ?? (changed ? 0 : sub)), section.subsections.count - 1)
        defaults.set(section.rawValue, forKey: SettingsSection.lastKey)
        for (key, view) in panes { view.isHidden = key != section }
        if (pages[section]?.count ?? 0) > 1 {
            for (index, page) in (pages[section] ?? []).enumerated() { page.isHidden = index != sub }
            (pages[section]?[sub] as? SettingsPageView)?.reveal((pages[section]?[sub] as? SettingsPageView)?.stack ?? NSView())
        } else if let page = pages[section]?.first as? SettingsPageView, page.groups.indices.contains(sub) {
            if sub == 0 { page.reveal(page.stack) } else { page.reveal(page.groups[sub]) }
        }
        breadcrumb.show(settingsBreadcrumb(section, sub: sub))
        if !(section == .connections && sub == 0) { connectors.hide() }
        if !(section == .memory && sub == 0) { memory.hide() }
        switch (section, sub) {
        case (.models, 0): refreshModels()
        case (.models, 1): providers.reload()
        case (.models, 2): arc.loadHelperModels()
        case (.connections, 0): connectors.show(over: connectorsSlot)
        case (.connections, 1): connectedApps.reload(token: token())
        case (.memory, 0): memory.show(over: memorySlot)
        case (.models, 3): arc.loadFallback()
        case (.sessions, _): arc.refreshArchived()
        default: break
        }
        rebuildNav()
    }

    func windowWillClose(_ notification: Notification) {
        connectors.hide()
        memory.hide()
        downloadsTimer?.invalidate()
        downloadsTimer = nil
        lastAppliedCatalogRead = catalogRead
    }

    // MARK: - Layout

    private func build() {
        guard let content = window?.contentView else { return }
        let sidebar = SettingsSurface(SettingsPalette.sidebar)
        let rule = SettingsSeparator()
        let edge = NSBox()
        edge.boxType = .custom
        edge.borderWidth = 0
        edge.fillColor = SettingsPalette.separator
        nav.orientation = .vertical
        nav.alignment = .leading
        nav.spacing = 2
        let navScroll = NSScrollView()
        navScroll.drawsBackground = false
        navScroll.hasVerticalScroller = true
        navScroll.autohidesScrollers = true
        let navDocument = SettingsNavDocument()
        navDocument.translatesAutoresizingMaskIntoConstraints = false
        nav.translatesAutoresizingMaskIntoConstraints = false
        navDocument.addSubview(nav)
        navScroll.documentView = navDocument
        search.onChange = { [weak self] text in self?.searchChanged(text) }
        search.onSubmit = { [weak self] in self?.openFirstResult() }
        for (button, title, symbol, action, danger) in [
            (exportSettings, L("Esporta le impostazioni…"), "square.and.arrow.up", #selector(exportPressed(_:)), false),
            (importSettings, L("Importa le impostazioni…"), "square.and.arrow.down", #selector(importPressed(_:)), false),
            (resetSettings, L("Ripristina i predefiniti…"), "arrow.counterclockwise", #selector(resetPressed(_:)), true),
        ] {
            button.isBordered = false
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
            button.imagePosition = .imageLeading
            button.symbolConfiguration = .init(pointSize: 11, weight: .regular)
            button.contentTintColor = danger ? SettingsPalette.danger : SettingsPalette.quiet
            button.attributedTitle = NSAttributedString(string: " " + title, attributes: [
                .font: NSFont.systemFont(ofSize: 12), .foregroundColor: danger ? SettingsPalette.danger : SettingsPalette.quiet,
            ])
            button.target = self
            button.action = action
            button.setAccessibilityLabel(title.replacingOccurrences(of: "…", with: ""))
            button.toolTip = settingsItem(["settingsExport", "settingsImport", "settingsReset"][[exportSettings, importSettings, resetSettings].firstIndex(of: button)!]).detail
        }
        let footer = NSStackView(views: [exportSettings, importSettings, resetSettings, footerStatus])
        footer.orientation = .vertical
        footer.alignment = .leading
        // Esporta and Importa apart (final26 #39): a full row each, 10 pt between, Ripristina after a gap.
        footer.spacing = 10
        footer.setCustomSpacing(18, after: importSettings)
        [sidebar, edge, detail].forEach { content.addSubview($0) }
        edge.translatesAutoresizingMaskIntoConstraints = false
        [search, navScroll, rule, footer].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; sidebar.addSubview($0) }
        detail.addSubview(breadcrumb)
        detail.addSubview(close)
        // The pages' centred column (SettingsPageView), for the breadcrumb to start where they do.
        let column = NSLayoutGuide()
        detail.addLayoutGuide(column)
        let columnWidth = column.widthAnchor.constraint(equalToConstant: SettingsStyle.contentWidth)
        columnWidth.priority = .wish
        close.symbol = "xmark"
        close.role = .link
        close.toolTip = L("Chiudi")
        close.setAccessibilityLabel(L("Chiudi le impostazioni"))
        close.target = self
        close.action = #selector(closePressed(_:))
        close.identifier = NSUserInterfaceItemIdentifier("settings-close")
        NSLayoutConstraint.activate([
            sidebar.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            sidebar.topAnchor.constraint(equalTo: content.topAnchor),
            sidebar.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            sidebar.widthAnchor.constraint(equalToConstant: SettingsStyle.sidebarWidth),
            edge.leadingAnchor.constraint(equalTo: sidebar.trailingAnchor),
            edge.topAnchor.constraint(equalTo: content.topAnchor),
            edge.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            edge.widthAnchor.constraint(equalToConstant: 1),
            // Under the transparent title bar: clear of the traffic lights.
            search.topAnchor.constraint(equalTo: sidebar.safeAreaLayoutGuide.topAnchor, constant: 12),
            search.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor, constant: 10),
            search.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: -10),
            navScroll.topAnchor.constraint(equalTo: search.bottomAnchor, constant: 10),
            navScroll.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor),
            navScroll.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor),
            navScroll.bottomAnchor.constraint(equalTo: rule.topAnchor, constant: -6),
            navDocument.leadingAnchor.constraint(equalTo: navScroll.contentView.leadingAnchor),
            navDocument.trailingAnchor.constraint(equalTo: navScroll.contentView.trailingAnchor),
            navDocument.topAnchor.constraint(equalTo: navScroll.contentView.topAnchor),
            nav.topAnchor.constraint(equalTo: navDocument.topAnchor),
            nav.bottomAnchor.constraint(equalTo: navDocument.bottomAnchor),
            nav.leadingAnchor.constraint(equalTo: navDocument.leadingAnchor, constant: 10),
            nav.trailingAnchor.constraint(equalTo: navDocument.trailingAnchor, constant: -10),
            rule.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor),
            footer.topAnchor.constraint(equalTo: rule.bottomAnchor, constant: 8),
            footer.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor, constant: 14),
            footer.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: -14),
            footer.bottomAnchor.constraint(equalTo: sidebar.bottomAnchor, constant: -12),
            footerStatus.widthAnchor.constraint(lessThanOrEqualToConstant: SettingsStyle.sidebarWidth - 28),
            detail.leadingAnchor.constraint(equalTo: edge.trailingAnchor),
            detail.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            detail.topAnchor.constraint(equalTo: content.topAnchor),
            detail.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            breadcrumb.topAnchor.constraint(equalTo: detail.safeAreaLayoutGuide.topAnchor, constant: 14),
            breadcrumb.leadingAnchor.constraint(equalTo: column.leadingAnchor),
            column.centerXAnchor.constraint(equalTo: detail.centerXAnchor),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: detail.leadingAnchor, constant: SettingsStyle.pageInset),
            columnWidth,
        ])
        footerStatus.isHidden = true
        breadcrumb.onPick = { [weak self] part in
            guard let self else { return }
            self.select(part == 0 ? .general : self.current, pane: 0)
        }
        for section in SettingsSection.allCases {
            let row = SettingsNavRow(section: section, sub: nil, title: section.title)
            row.target = self
            row.action = #selector(rowClicked(_:))
            rows[section] = row
        }
        add(.general, [generalPage()])
        add(.appearance, [appearancePage()])
        add(.notifications, [arc.notificationsPage()])
        add(.shortcuts, [arc.shortcutsPage()])
        add(.chat, [arc.chatPage()])
        add(.sessions, [arc.sessionsPage()])
        add(.workspace, [arc.workspacePage()])
        add(.security, [arc.securityPage()])
        add(.voice, [arc.voicePage()])
        add(.models, [modelsPage(), embedded(providers), arc.helpersPage(), arc.reservePage()])
        add(.projects, [projectsPage()])
        add(.connections, [embedded(connectorsSlot), embedded(connectedApps, inset: true)])
        add(.memory, [embedded(memorySlot), backupPage()])
        add(.diagnostics, [diagnosticsPage()])
        add(.advanced, [advancedPage()])
        // Above the pages, which are added after it.
        close.removeFromSuperview()
        detail.addSubview(close, positioned: .above, relativeTo: nil)
        NSLayoutConstraint.activate([close.topAnchor.constraint(equalTo: detail.topAnchor, constant: 12),
                                     close.trailingAnchor.constraint(equalTo: detail.trailingAnchor, constant: -14)])
        connectors.view.close.isHidden = true
        connectors.view.columnWidth = SettingsStyle.contentWidth
        connectors.view.close.keyEquivalent = ""
        memory.view.close.isHidden = true
        memory.view.columnWidth = SettingsStyle.contentWidth
        memory.view.close.keyEquivalent = ""
        _ = WindowChrome.addDragArea(to: content)
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, event.window === self.window, event.modifierFlags.contains(.command),
                  ["f", "k"].contains(event.charactersIgnoringModifiers?.lowercased() ?? "") else { return event }
            self.focusSearch()
            return nil
        }
    }

    /// The pane of a section under the breadcrumb: its pages stacked, one shown at a time.
    private func add(_ section: SettingsSection, _ views: [NSView]) {
        var views = views
        if views.count == 1, let page = views[0] as? SettingsPageView, let split = page.split(section.subsections, summary: section.summary) {
            views = split
        }
        let pane = NSView()
        pane.translatesAutoresizingMaskIntoConstraints = false
        pane.isHidden = true
        detail.addSubview(pane)
        NSLayoutConstraint.activate([
            pane.leadingAnchor.constraint(equalTo: detail.leadingAnchor),
            pane.trailingAnchor.constraint(equalTo: detail.trailingAnchor),
            pane.topAnchor.constraint(equalTo: breadcrumb.bottomAnchor, constant: 10),
            pane.bottomAnchor.constraint(equalTo: detail.bottomAnchor),
        ])
        for view in views {
            view.translatesAutoresizingMaskIntoConstraints = false
            pane.addSubview(view)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: pane.leadingAnchor),
                view.trailingAnchor.constraint(equalTo: pane.trailingAnchor),
                view.topAnchor.constraint(equalTo: pane.topAnchor),
                view.bottomAnchor.constraint(equalTo: pane.bottomAnchor),
            ])
        }
        panes[section] = pane
        pages[section] = views
    }

    /// An embedded page keeps its own layout; `inset` puts it in the page column every page uses:
    /// centred, `contentWidth` wide when the window allows it (SettingsPageView).
    private func embedded(_ view: NSView, inset: Bool = false) -> NSView {
        guard inset else { return view }
        let holder = NSView()
        view.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(view)
        let width = view.widthAnchor.constraint(equalToConstant: SettingsStyle.contentWidth)
        width.priority = .wish
        NSLayoutConstraint.activate([
            view.centerXAnchor.constraint(equalTo: holder.centerXAnchor),
            view.leadingAnchor.constraint(greaterThanOrEqualTo: holder.leadingAnchor, constant: SettingsStyle.pageInset),
            view.trailingAnchor.constraint(lessThanOrEqualTo: holder.trailingAnchor, constant: -SettingsStyle.pageInset),
            width,
            view.topAnchor.constraint(equalTo: holder.topAnchor, constant: 12),
            view.bottomAnchor.constraint(lessThanOrEqualTo: holder.bottomAnchor, constant: -24),
        ])
        return holder
    }

    private func wire(_ control: NSControl, _ action: Selector) {
        control.target = self
        control.action = action
    }

    /// Quick Entry in two rows of its own: on/off, then the combination and Ripristina, its message as
    /// the second row's description (QuickEntryShortcutControl keeps the logic).
    private(set) lazy var quickEntry = QuickEntryShortcutControl(toggle: SettingsControl.toggle(nil, nil),
                                                                 button: { SettingsControl.button($0) }, stacked: false)
    private(set) lazy var quickEntryRow: SettingsRow = {
        let keys = NSStackView(views: [quickEntry.record, quickEntry.reset])
        keys.spacing = 8
        let row = SettingsRow("quickEntryShortcut", control: keys)
        quickEntry.onMessage = { [weak row] text in row?.say(text) }
        row.say(quickEntry.message.stringValue)
        return row
    }()

    private(set) lazy var languageRow: SettingsRow = {
        let controls = NSStackView(views: [language, restart])
        controls.spacing = 8
        restart.isHidden = true
        return SettingsRow("language", control: controls)
    }()

    private func generalPage() -> NSView {
        wire(language, #selector(languageChanged(_:)))
        wire(restart, #selector(restartPressed(_:)))
        wire(awake, #selector(workSettingChanged(_:)))
        wire(personKind, #selector(personKindChanged(_:)))
        wire(arcKind, #selector(arcKindChanged(_:)))
        wire(chooseImage, #selector(choose(_:)))
        wire(removeImage, #selector(remove(_:)))
        wire(redoOnboarding, #selector(redoOnboardingPressed(_:)))
        personPreview.prefs = prefs
        arcPreview.prefs = prefs
        [nameField, initialsField].forEach { $0.delegate = self }
        let images = NSStackView(views: [chooseImage, removeImage])
        images.spacing = 8
        imageRow = SettingsRow("image", control: images)
        return SettingsPageView(title: L("Generale"), summary: SettingsSection.general.summary, groups: [
            SettingsGroup(L("Lingua"), [languageRow]),
            SettingsGroup(L("Lavoro di Arc"), [SettingsRow("awake", control: awake)]),
            SettingsGroup(L("Il tuo avatar"), footnote: L("Compare accanto ai tuoi messaggi e in fondo alla barra laterale."), [
                SettingsRow(title: L("Anteprima"), detail: L("Così compari in chat."), control: personPreview),
                SettingsRow("personKind", control: personKind), SettingsRow("name", control: nameField),
                SettingsRow("initials", control: initialsField), imageRow,
            ]),
            SettingsGroup(L("Avatar di Arc"), [
                SettingsRow(title: L("Anteprima"), detail: L("Così compare Arc."), control: arcPreview), SettingsRow("arcKind", control: arcKind),
            ]),
            // ai/quick-entry's group, kept on ai/settings-design's page structure (its last subsection).
            SettingsGroup("Quick Entry", footnote: L("Scrivi ad Arc da qualunque app, senza aprire la finestra."), [
                SettingsRow("quickEntry", control: quickEntry.enabled), quickEntryRow,
            ]),
            SettingsGroup(L("Presentazione"), footnote: L("Le risposte vanno nelle impostazioni e nella memoria, dove puoi cambiarle."), [
                SettingsRow("redoOnboarding", control: redoOnboarding),
            ]),
        ])
    }

    private func appearancePage() -> NSView {
        for control in [theme, gallery, accent, interfaceFont, interfaceScale, chatText, codeFont, codeSize] as [NSControl] { wire(control, #selector(appearanceChanged(_:))) }
        for control in [lineSpacing, density, composerStyle, chatWidth, toolView, diffView] { wire(control, #selector(appearanceChanged(_:))) }
        // ⌘+, ⌘− and ⌘0 change the scale from the View menu: the page shows it.
        appearanceObserver = NotificationCenter.default.addObserver(forName: EarendelLook.changed, object: nil, queue: .main) { [weak self] _ in
            self?.loadAppearance()
        }
        wire(reasoningOpen, #selector(reasoningChanged(_:)))
        wire(transcriptView, #selector(reasoningChanged(_:)))
        wire(reduceMotion, #selector(appearanceChanged(_:)))
        reduceMotionRow = SettingsRow("reduceMotion", control: reduceMotion)
        let themeRow = SettingsRow(title: settingsItem("palette").title, detail: settingsItem("palette").detail, control: nil)
        themeRow.identifier = NSUserInterfaceItemIdentifier("palette")
        themeRow.addSubview(gallery)
        themeRow.centering.isActive = false
        themeRow.titleLabel.topAnchor.constraint(equalTo: themeRow.topAnchor, constant: SettingsStyle.rowInset.top).isActive = true
        let theme = self.gallery
        NSLayoutConstraint.activate([
            theme.leadingAnchor.constraint(equalTo: themeRow.leadingAnchor, constant: SettingsStyle.rowInset.left),
            theme.trailingAnchor.constraint(equalTo: themeRow.trailingAnchor, constant: -SettingsStyle.rowInset.right),
            theme.topAnchor.constraint(equalTo: themeRow.detailLabel.bottomAnchor, constant: 12),
            theme.bottomAnchor.constraint(equalTo: themeRow.bottomAnchor, constant: -SettingsStyle.rowInset.bottom),
        ])
        let preview = SettingsRow(title: "", detail: "", control: nil)
        preview.identifier = NSUserInterfaceItemIdentifier("appearancePreview")
        preview.titleLabel.isHidden = true
        preview.addSubview(appearancePreview)
        NSLayoutConstraint.activate([
            appearancePreview.leadingAnchor.constraint(equalTo: preview.leadingAnchor, constant: 12),
            appearancePreview.trailingAnchor.constraint(equalTo: preview.trailingAnchor, constant: -12),
            appearancePreview.topAnchor.constraint(equalTo: preview.topAnchor, constant: 12),
            appearancePreview.bottomAnchor.constraint(equalTo: preview.bottomAnchor, constant: -12),
        ])
        return SettingsPageView(title: L("Aspetto"), summary: SettingsSection.appearance.summary, groups: [
            SettingsGroup(L("Anteprima"), footnote: L("Cambia mentre scegli. La chat aperta si aggiorna subito."), [preview]),
            SettingsGroup(L("Tema e colore"), [SettingsRow("theme", control: self.theme), SettingsRow("accent", control: accent), themeRow]),
            SettingsGroup(L("Testo"), footnote: L("Questa finestra resta nel carattere di sistema, perché resti sempre leggibile."), [
                SettingsRow("interfaceFont", control: interfaceFont), SettingsRow("interfaceScale", control: interfaceScale),
                SettingsRow("chatText", control: chatText),
                SettingsRow("lineSpacing", control: lineSpacing),
            ]),
            SettingsGroup(L("Codice"), [SettingsRow("codeFont", control: codeFont), SettingsRow("codeSize", control: codeSize)]),
            SettingsGroup(L("Densità"), [SettingsRow("density", control: density)]),
            SettingsGroup("Chat", [SettingsRow("composerStyle", control: composerStyle), SettingsRow("chatWidth", control: chatWidth), SettingsRow("transcriptView", control: transcriptView), SettingsRow("reasoningOpen", control: reasoningOpen),
                                     SettingsRow("toolView", control: toolView), SettingsRow("diffView", control: diffView)]),
            SettingsGroup(L("Movimento"), [reduceMotionRow]),
            SettingsGroup(L("Finestra"), footnote: L("Come si dispone la finestra: sessioni, chat e pannello con file e terminale. Le larghezze restano quelle che hai trascinato."), layoutRows()),
        ])
    }

    /// The choices on the Aspetto page, as the controls show them.
    var appearanceChoice: AppearanceSettings {
        var value = AppearanceSettings()
        value.theme = [Appearance.system, .light, .dark][max(0, theme.selectedSegment)]
        value.palette = gallery.selected
        value.accent = AccentChoice.allCases[max(0, accent.indexOfSelectedItem)]
        value.font = InterfaceFont.allCases[max(0, interfaceFont.indexOfSelectedItem)]
        value.interfaceScale = AppearanceSettings.interfaceScales[max(0, interfaceScale.indexOfSelectedItem)]
        value.chatText = AppearanceSettings.chatTextSizes[max(0, chatText.indexOfSelectedItem)]
        value.lineSpacing = LineSpacing.allCases[max(0, lineSpacing.selectedSegment)]
        value.codeFont = CodeFont.allCases[max(0, codeFont.indexOfSelectedItem)]
        value.codeSize = AppearanceSettings.codeSizes[max(0, codeSize.indexOfSelectedItem)]
        value.density = Density.allCases[max(0, density.selectedSegment)]
        value.composerStyle = composerStyle.selectedSegment == 1 ? .codex : .claude
        value.chatWidth = ChatWidth.allCases[max(0, chatWidth.selectedSegment)]
        value.reasoningOpen = reasoningOpen.state == .on
        value.reduceMotion = reduceMotion.state == .on
        value.toolView = ToolView.allCases[max(0, toolView.selectedSegment)]
        value.transcriptView = TranscriptView.allCases[max(0, transcriptView.selectedSegment)]
        value.diffView = DiffView.allCases[max(0, diffView.selectedSegment)]
        return value
    }

    /// One row: the three drawn layouts are the control; the group's title and footnote say what it is.
    private func layoutRows() -> [NSView] {
        layoutPicker.onChange = { [weak self] preset in
            guard let self else { return }
            preset.save(self.defaults)
            self.onLayout?(preset)
        }
        // As the preview row: the cards at the row's start, with their own width; the row, and so the
        // page, keeps the column's (a control pinned at both ends narrowed the whole page to the cards).
        let row = SettingsRow(title: "", detail: "", control: nil)
        row.identifier = NSUserInterfaceItemIdentifier("layoutPreset")
        row.titleLabel.isHidden = true
        row.detailLabel.isHidden = true
        layoutPicker.translatesAutoresizingMaskIntoConstraints = false
        row.addSubview(layoutPicker)
        NSLayoutConstraint.activate([
            layoutPicker.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: SettingsStyle.rowInset.left),
            layoutPicker.trailingAnchor.constraint(lessThanOrEqualTo: row.trailingAnchor, constant: -SettingsStyle.rowInset.right),
            layoutPicker.topAnchor.constraint(equalTo: row.topAnchor, constant: SettingsStyle.rowInset.top),
            layoutPicker.bottomAnchor.constraint(equalTo: row.bottomAnchor, constant: -SettingsStyle.rowInset.bottom),
        ])
        return [row]
    }

    private func loadAppearance() {
        let saved = AppearanceSettings(defaults)
        layoutPicker.select(LayoutPreset.current(defaults))
        theme.selectedSegment = [Appearance.system, .light, .dark].firstIndex(of: saved.theme) ?? 2
        gallery.selectItem(at: ThemeChoice.allCases.firstIndex(of: saved.palette) ?? 0)
        accent.selectItem(at: AccentChoice.allCases.firstIndex(of: saved.accent) ?? 0)
        interfaceFont.selectItem(at: InterfaceFont.allCases.firstIndex(of: saved.font) ?? 0)
        interfaceScale.selectItem(at: AppearanceSettings.interfaceScales.firstIndex(of: saved.interfaceScale) ?? 1)
        chatText.selectItem(at: AppearanceSettings.chatTextSizes.firstIndex(of: saved.chatText) ?? 1)
        lineSpacing.selectedSegment = LineSpacing.allCases.firstIndex(of: saved.lineSpacing) ?? 1
        codeFont.selectItem(at: CodeFont.allCases.firstIndex(of: saved.codeFont) ?? 0)
        codeSize.selectItem(at: AppearanceSettings.codeSizes.firstIndex(of: saved.codeSize) ?? 2)
        density.selectedSegment = Density.allCases.firstIndex(of: saved.density) ?? 0
        composerStyle.selectedSegment = saved.composerStyle == .claude ? 0 : 1
        chatWidth.selectedSegment = ChatWidth.allCases.firstIndex(of: saved.chatWidth) ?? 1
        reasoningOpen.state = saved.reasoningOpen ? .on : .off
        reduceMotion.state = saved.reduceMotion ? .on : .off
        toolView.selectedSegment = ToolView.allCases.firstIndex(of: saved.toolView) ?? 0
        transcriptView.selectedSegment = TranscriptView.allCases.firstIndex(of: saved.transcriptView) ?? 0
        diffView.selectedSegment = DiffView.allCases.firstIndex(of: saved.diffView) ?? 0
        appearancePreview.settings = saved
        gallery.accent = saved.accent
        accent.item(at: 0)?.title = saved.palette == .earendel ? AccentChoice.earendel.title : L("Del tema")
        let system = systemReduceMotion()
        reduceMotionRow?.say(system ? L("Riduci movimento è acceso sul Mac: le animazioni sono già ridotte.") : "")
    }

    /// A choice changed: saved, then applied to the app and the chat at once.
    @objc func appearanceChanged(_ sender: Any?) { appearanceSaved(syncReasoning: false) }
    @objc func reasoningChanged(_ sender: Any?) { appearanceSaved(syncReasoning: true) }

    private func appearanceSaved(syncReasoning: Bool) {
        let value = appearanceChoice
        value.save(defaults)
        appearancePreview.settings = value
        gallery.accent = value.accent
        accent.item(at: 0)?.title = value.palette == .earendel ? AccentChoice.earendel.title : L("Del tema")
        applyAppearance(value, syncReasoning)
    }

    let libraryStore = ModelLibraryStore()

    private func reloadModelLibrary() {
        let state = libraryStore
        var members: [LibraryModel] = []
        var represented = Set<String>()
        for choice in choices {
            let item = offers.first { ($0.file == choice.file && choice.file != nil) || $0.name == choice.title }
            if let item { represented.insert(item.file) }
            members.append(LibraryModel(choice: choice, offer: item, note: item.flatMap { offerNotes[$0.file]?.0 }))
        }
        for item in offers where !represented.contains(item.file) {
            members.append(LibraryModel(choice: nil, offer: item, note: offerNotes[item.file]?.0))
        }
        if state.levels != localRows { state.levels = localRows }
        if state.info != machine { state.info = machine }
        if state.models != members { state.models = members }
    }

    private func modelsPage() -> NSView {
        libraryStore.select = { [weak self] model in
            guard let self, let offer = model.offer, !offer.downloading else { return }
            if offer.installed { self.useOffer(offer.file, role: offer.target) }
            else if let level = offer.arcLevel { self.resetRole(level) }
            else { self.confirmDownload(offer) }
        }
        libraryStore.download = { [weak self] model in
            guard let self, let offer = model.offer, !offer.downloading else { return }
            SettingsConfirm.ask(self.window, title: L("Scaricare \(offer.name)?"),
                                text: L10n.size(offer.size) + " · Hugging Face", action: L("Scarica")) { [weak self] in
                self?.arc.request("POST", "/earendel/models/download", ["file": offer.file]) { code, value in
                    guard let self else { return }
                    if code == 200 { self.followDownloads() }
                    else { self.sayOffer(offer.file, L("Non partito: \(engineReason(code, value))"), problem: true) }
                }
            }
        }
        libraryStore.cancel = { [weak self] model in self?.cancelTransfer(model.id) }
        libraryStore.remove = { [weak self] model in
            if let self, let offer = model.offer { self.removeOffer(offer) }
        }
        libraryStore.assign = { [weak self] model, role in self?.useOffer(model.id, role: role) }
        libraryStore.reset = { [weak self] role in self?.resetRole(role) }
        libraryStore.configure = { [weak self] role in self?.downloadLevel(role) }
        let page = SettingsPageView(title: L("Modelli locali"), summary: "", groups: [])
        let library = NSHostingView(rootView: LocalModelLibrary(store: libraryStore))
        library.sizingOptions = [.intrinsicContentSize]
        library.translatesAutoresizingMaskIntoConstraints = false
        library.identifier = NSUserInterfaceItemIdentifier("localModels")
        // The ideal height changes with the actual width, model list and expanded rows.
        // Match the hosting view to that height so SwiftUI cannot draw over the page heading.
        let libraryHeight = library.heightAnchor.constraint(equalToConstant: 1)
        libraryHeight.identifier = "localLibraryContentHeight"
        library.rootView.onContentHeight = { height in
            guard height > 0 else { return }
            libraryHeight.constant = ceil(height)
            libraryHeight.isActive = true
        }
        page.stack.addArrangedSubview(library)
        library.widthAnchor.constraint(equalTo: page.stack.widthAnchor).isActive = true
        modelSearch.view.identifier = NSUserInterfaceItemIdentifier("modelSearch")
        modelSearch.request = { [weak self] method, path, body, done in self?.arc.request(method, path, body, done) ?? done(0, nil) }
        modelSearch.levelUsing = { [weak self] path in self?.machine?.changed.first { $0.value == path }?.key }
        modelSearch.onRemoved = { [weak self] in self?.refreshModels() }
        modelSearch.onLevelChanged = { [weak self] in
            self?.onLevelStatusChanged?()
            self?.refreshModels()
        }
        page.stack.addArrangedSubview(modelSearch.view)
        modelSearch.view.widthAnchor.constraint(equalTo: page.stack.widthAnchor).isActive = true
        showMachine(nil)
        showModels(localModelRows(nil))
        showOffers([])
        return page
    }

    private func projectsPage() -> NSView {
        wire(openProjects, #selector(openProjectsPressed(_:)))
        return SettingsPageView(title: L("Progetti"), summary: SettingsSection.projects.summary, groups: [
            SettingsGroup(L("Progetti locali"), footnote: L("Si aprono in una finestra a parte, più grande."), [SettingsRow("projects", control: openProjects)]),
        ])
    }

    private func backupPage() -> NSView {
        wire(backup, #selector(backupPressed(_:)))
        backupRow = SettingsRow("backup", control: backup)
        wire(restore, #selector(restorePressed(_:)))
        restoreRow = SettingsRow("restore", control: restore)
        return SettingsPageView(title: L("Copia di sicurezza"), summary: L("In Application Support/Earendel/backups. La chat resta aperta; i modelli restano dove sono."), groups: [
            SettingsGroup(L("Copia di sicurezza"), footnote: L("La copia si apre solo con la sua chiave, Application Support/Earendel/backup.key, che non è nell’archivio: se porti la copia fuori dal Mac, porta anche la chiave."), [backupRow, restoreRow]),
        ])
    }

    private func diagnosticsPage() -> NSView {
        wire(verify, #selector(verifyPressed(_:)))
        wire(export, #selector(exportDiagnosticsPressed(_:)))
        return SettingsPageView(title: L("Diagnostica"), summary: SettingsSection.diagnostics.summary, groups: [
            SettingsGroup(L("Verifica"), footnote: L("Parte quando la chat è pronta."), [SettingsRow("verify", control: verify)]),
            SettingsGroup(L("Diagnostica runtime"), footnote: L("Incluse le richieste parziali o annullate. Niente viene inviato: puoi guardarlo prima di condividerlo."),
                          [SettingsRow("export", control: export)]),
        ])
    }

    private func advancedPage() -> NSView {
        wire(onePlan, #selector(onePlanChanged(_:)))
        onePlanRow = SettingsRow("onePlan", control: onePlan)
        return SettingsPageView(title: L("Avanzate"), summary: SettingsSection.advanced.summary, groups: [
            SettingsGroup(L("Motore dei progetti"),
                          footnote: L("Di solito Arc lavora con gli strumenti: legge, scrive, esegue i controlli, e una revisione controlla ogni requisito. Il motore precedente resta finché il banco di prova non mostra che non serve più; migrazioni e verifiche senza modifiche lo usano sempre."),
                          [onePlanRow]),
            arc.limitsGroup(),
        ])
    }

    // MARK: - Sidebar: sections, subsections, search

    private func rebuildNav() {
        nav.arrangedSubviews.forEach { $0.removeFromSuperview() }
        subRows = []
        if !search.stringValue.trimmingCharacters(in: .whitespaces).isEmpty {
            if results.isEmpty {
                let none = SettingsText.label(L("Nessuna impostazione trovata. Prova con un’altra parola."), font: .systemFont(ofSize: 12),
                                              color: SettingsPalette.quiet, wraps: true)
                nav.addArrangedSubview(none)
                none.widthAnchor.constraint(lessThanOrEqualTo: nav.widthAnchor, constant: -10).isActive = true
            }
            for item in results {
                let row = SettingsNavRow(section: item.section, sub: item.sub, title: item.title, place: item.place)
                row.identifier = NSUserInterfaceItemIdentifier(item.id)
                row.target = self
                row.action = #selector(resultClicked(_:))
                append(row)
            }
            return
        }
        for section in SettingsSection.allCases {
            guard let row = rows[section] else { continue }
            row.selected = section == current && section.subsections.count == 1
            row.expanded = section == current
            append(row)
            guard section == current, section.subsections.count > 1 else { continue }
            for (index, title) in section.subsections.enumerated() {
                let child = SettingsNavRow(section: section, sub: index, title: title)
                child.selected = index == sub
                child.target = self
                child.action = #selector(subClicked(_:))
                subRows.append(child)
                append(child)
            }
        }
    }

    private func append(_ row: NSView) {
        nav.addArrangedSubview(row)
        row.widthAnchor.constraint(equalTo: nav.widthAnchor).isActive = true
    }

    func focusSearch() {
        window?.makeFirstResponder(search.text)
    }

    func searchChanged(_ text: String) {
        results = searchSettings(text)
        rebuildNav()
    }

    /// Invio: the first result.
    func openFirstResult() {
        guard let first = results.first else { return }
        go(first)
    }

    /// Opens the row's section and subsection and makes the row flash; the footer's actions are
    /// pointed at in the left column.
    func go(_ item: SettingsItem) {
        search.stringValue = ""
        results = []
        if let footer = ["settingsExport": exportSettings, "settingsImport": importSettings, "settingsReset": resetSettings][item.id] {
            rebuildNav()
            window?.makeFirstResponder(footer)
            footer.highlight(true)
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { footer.highlight(false) }
            return
        }
        select(item.section, pane: item.sub)
        if let provider = ["customEndpoint": "custom", "accounts": "chatgpt"][item.id],
           let card = providers.cards[provider] {
            card.open(true)
            card.layoutSubtreeIfNeeded()
            card.header.scrollToVisible(card.header.bounds)
            return
        }
        // Other embedded pages have no SettingsPageView rows.
        let targetPage = pages[item.section]?[(pages[item.section]?.count ?? 0) > 1 ? item.sub : 0] as? SettingsPageView
        guard let page = targetPage,
              let row = page.row(item.id) ?? page.documentView.flatMap({ find(item.id, in: $0) }) else { return }
        page.reveal(row)
        (row as? SettingsRow)?.flash()
    }

    /// A group with this id (Modelli's "Sul Mac").
    private func find(_ id: String, in view: NSView) -> NSView? {
        if view.identifier?.rawValue == id { return view }
        for child in view.subviews { if let hit = find(id, in: child) { return hit } }
        return nil
    }

    /// The row on screen for an id, for checks and for search.
    func row(_ id: String) -> SettingsRow? {
        for views in pages.values {
            for case let page as SettingsPageView in views { if let row = page.row(id) { return row } }
        }
        return nil
    }

    // MARK: - State

    /// Shows the saved choices.
    func load() {
        personKind.selectedSegment = PersonAvatar.allCases.firstIndex(of: prefs.person) ?? 0
        arcKind.selectedSegment = ArcAvatar.allCases.firstIndex(of: prefs.arc) ?? 0
        nameField.stringValue = prefs.name
        initialsField.stringValue = prefs.defaults.string(forKey: AvatarPrefs.initialsKey) ?? ""
        initialsField.placeholderString = avatarInitials(from: prefs.name).isEmpty ? L("Iniziali") : avatarInitials(from: prefs.name)
        removeImage.isEnabled = prefs.personImage != nil
        initialsField.isEnabled = prefs.person == .initials
        personPreview.needsDisplay = true
        arcPreview.needsDisplay = true
        language.selectItem(at: AppLanguage.allCases.firstIndex(of: L10n.choice(defaults)) ?? 0)
        defaults.register(defaults: [ArcWorkSettings.notifyKey: true, ArcWorkSettings.awakeKey: true])
        notify.state = defaults.bool(forKey: ArcWorkSettings.notifyKey) ? .on : .off
        awake.state = defaults.bool(forKey: ArcWorkSettings.awakeKey) ? .on : .off
        onePlan.state = engine.onePlanPerRound ? .on : .off
        onePlanRow?.say("")
        showLatestBackup()
        arc.load()
        loadAppearance()
    }

    /// «Ultima copia: …» from the backups folder: at load and when a backup ends (B-071).
    func showLatestBackup() {
        backupRow?.say(latestBackup().map { L("Ultima copia: \($0)") } ?? L("Nessuna copia ancora."))
    }

    /// The row's message after a change (an error in orange).
    var onePlanNote: NSTextField { onePlanRow.detailLabel }
    var backupLine: NSTextField { backupRow.detailLabel }
    var message: NSTextField { imageRow.detailLabel }

    /// The chat's language: Earendel's (L10n), «Come il Mac» resolved now.
    static let localeKey = L10n.legacyKey
    static func chatLocale(_ defaults: UserDefaults = .standard) -> String {
        L10n.resolve(L10n.choice(defaults)) == "en" ? "en-US" : "it-IT"
    }

    private func showModels(_ models: [LocalModelRow]) {
        localRows = models
        reloadModelLibrary()
    }

    private func showOffers(_ list: [ModelOffer]) {
        offers = list.map { offer in
            var offer = offer
            offer.usedBy = offer.inUse ? (offer.arcLevel ?? machine?.changed.first { $0.value == offer.path }?.key) : nil
            return offer
        }
        reloadModelLibrary()
        // A model downloaded with «Scarica e usa come»: its level changes once it is verified.
        for offer in offers {
            if offer.installed, let role = useAfterDownload.removeValue(forKey: offer.file) { useOffer(offer.file, role: role) }
            if ["failed", "cancelled"].contains(offer.download?.state ?? "") { useAfterDownload[offer.file] = nil }
        }
    }

    /// Models downloaded with «Scarica e usa come», and the level each one goes to once verified.
    private var useAfterDownload: [String: String] = [:]

    /// The row's message (an error in orange) after an action on an offer; it stays when the list
    /// is read again.
    private var offerNotes: [String: (String, Bool)] = [:]
    private func sayOffer(_ file: String, _ text: String, problem: Bool = false) {
        offerNotes[file] = (text, problem)
        reloadModelLibrary()
    }

    private func confirmDownload(_ offer: ModelOffer) {
        let level = levelName(offer.target)
        let text = L("Sono \(MachineInfo.gb(Double(offer.size) / 1e9)) da Hugging Face, controllati con la loro impronta SHA-256. Finito il download, Arc \(level) usa questo modello.")
        SettingsConfirm.ask(window, title: L("Scaricare \(offer.name)?"), text: text, action: L("Scarica e usa")) { [weak self] in
            self?.useAfterDownload[offer.file] = offer.target
            self?.arc.request("POST", "/earendel/models/download", ["file": offer.file]) { code, value in
                guard let self else { return }
                if code != 200 {
                    self.useAfterDownload[offer.file] = nil
                    return self.sayOffer(offer.file, L("Non partito: \(engineReason(code, value))"), problem: true)
                }
                self.followDownloads()
            }
        }
    }

    private func cancelTransfer(_ file: String) {
        useAfterDownload[file] = nil
        arc.request("POST", "/earendel/models/download/cancel", ["file": file]) { [weak self] _, _ in self?.refreshModels() }
    }

    /// «Rimuovi»: asks with the model's name and the GB freed; a level using it goes back to Arc's own
    /// model first (after the work in progress, which the answer says).
    private func removeOffer(_ offer: ModelOffer) {
        let file = offer.file
        guard offer.arcLevel == nil, let path = offer.path else { return }
        let level = machine?.changed.first { $0.value == path }.map { ["light": "Light", "medium": "Medium", "heavy": "Heavy"][$0.key] ?? $0.key }
        let text = L("Si liberano \(MachineInfo.gb(Double(offer.size) / 1e9)) sul disco. Puoi scaricarlo di nuovo quando vuoi.")
            + (level.map { L(" Arc \($0) lo sta usando: torna prima al modello di Arc e, se sta lavorando, la rimozione aspetta che finisca.") } ?? "")
        SettingsConfirm.ask(window, title: L("Rimuovere \(offer.name)?"), text: text, action: L("Rimuovi")) { [weak self] in
            self?.arc.request("POST", "/earendel/models/remove", ["gguf": path]) { code, value in
                guard let self else { return }
                if code != 200 {
                    self.sayOffer(file, L("Non rimosso: \(engineReason(code, value))"), problem: true)
                } else if value?["waiting"] as? Bool == true {
                    self.sayOffer(file, L("Si rimuove appena finisce il lavoro in corso; intanto Arc \(level ?? "") torna al modello di Arc."))
                } else {
                    let freed = (value?["freed_bytes"] as? NSNumber).map { MachineInfo.gb($0.doubleValue / 1e9) } ?? MachineInfo.gb(Double(offer.size) / 1e9)
                    self.sayOffer(file, L("Rimosso: liberati \(freed)."))
                }
                self.refreshModels()
            }
        }
    }

    /// «Usa per»: the engine checks the file and its fit, saves it and changes the level when it is free.
    func useOffer(_ file: String, role: String) {
        guard let offer = offers.first(where: { $0.file == file }), let body = offer.assignment(to: role) else { return }
        let level = ["light": "Light", "medium": "Medium", "heavy": "Heavy"][role] ?? role
        arc.request("POST", "/earendel/models/use", body) { [weak self] code, value in
            guard let self else { return }
            if code == 200 {
                self.onLevelStatusChanged?()
                self.sayOffer(offer.file, levelChangeText(value, level: level, model: offer.name))
                self.refreshModels()
            } else {
                self.sayOffer(offer.file, levelUseFailure(code, value), problem: true)
                // No reply at all: the engine may still have saved the choice, so the page reads it again.
                if code == 0 { self.refreshModels() }
            }
        }
    }

    /// «Torna al modello di Arc»: the level goes back to Arc's own model.
    private func resetRole(_ role: String) {
        arc.request("POST", "/earendel/models/use", ["role": role, "reset": true]) { [weak self] code, value in
            guard let self else { return }
            if code == 200 {
                self.onLevelStatusChanged?()
                for offer in self.offers where offer.role == role { self.offerNotes[offer.file] = nil }
            }
            self.say(code == 200 ? levelChangeText(value, level: role.prefix(1).uppercased() + role.dropFirst(), model: nil) : L("Non salvato: riprova."), problem: code != 200)
            self.refreshModels()
        }
    }

    /// While a download runs, the page reads the catalog every 2 s; it stops when none runs or the
    /// window closes.
    private(set) var downloadsTimer: Timer?
    private var catalogRead = 0
    private var lastAppliedCatalogRead = 0
    private func followDownloads() {
        refreshModels()
        watchDownloads()
    }

    private func watchDownloads() {
        guard downloadsTimer == nil else { return }
        downloadsTimer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] timer in
            guard let self, self.window?.isVisible == true else {
                timer.invalidate()
                self?.downloadsTimer = nil
                return
            }
            if self.offers.contains(where: \.downloading) {
                self.refreshModels()
            } else if self.current == .models && self.localRows.contains(where: { $0.state == "downloading" || $0.state == "queued" }) {
                self.refreshLevelStatus()
            } else {
                timer.invalidate()
                self.downloadsTimer = nil
            }
        }
    }

    /// «Motore locale» and «Questo Mac»: the engine inside the app with its version, and this
    /// Mac's memory on one line, going on to a second when the page is narrower.
    private func showMachine(_ info: MachineInfo?) {
        machine = info
        showOffers(offers)
    }

    /// The local models' state: the engine's models and downloads (`/earendel/status`).
    private func refreshLevelStatus() {
        fetch("/earendel/status") { [weak self] _, status in
            let rows = localModelRows(DownloadsStatus(status: status))
            self?.showModels(rows)
            if rows.contains(where: { $0.state == "downloading" || $0.state == "queued" }) { self?.watchDownloads() }
        }
    }

    func refreshModels() {
        refreshLevelStatus()
        fetch("/earendel/machine") { [weak self] code, value in
            self?.showMachine(code == 200 ? MachineInfo(value) : nil)
        }
        catalogRead += 1
        let thisRead = catalogRead
        fetch("/earendel/models/catalog") { [weak self] code, value in
            guard let self, code == 200, value?["offers"] is [[String: Any]],
                  thisRead > self.lastAppliedCatalogRead else { return }
            self.lastAppliedCatalogRead = thisRead
            self.choices = ModelChoice.list(value)
            self.showOffers(ModelOffer.list(value))
            if self.offers.contains(where: \.downloading) { self.watchDownloads() }
        }
        modelSearch.refresh()
    }

    // MARK: - Actions

    @objc func rowClicked(_ sender: SettingsNavRow) { select(sender.section, pane: 0) }
    @objc func subClicked(_ sender: SettingsNavRow) { select(sender.section, pane: sender.sub) }
    @objc func resultClicked(_ sender: SettingsNavRow) {
        guard let id = sender.identifier?.rawValue, let item = settingsIndex.first(where: { $0.id == id }) else { return }
        go(item)
    }

    @objc func closePressed(_ sender: Any?) { window?.performClose(sender) }

    @objc func redoOnboardingPressed(_ sender: Any?) {
        onRedoOnboarding?()
    }

    /// The chat reloads in the new language at once; windows and menus are built at launch, so they
    /// change when Earendel starts again, which «Riavvia ora» does.
    @objc func languageChanged(_ sender: Any?) {
        let choice = AppLanguage.allCases[max(0, language.indexOfSelectedItem)]
        L10n.save(choice, defaults: defaults)
        let resolved = L10n.resolve(choice)
        L10n.writeHostFile(resolved)
        onLanguage?(SettingsWindowController.chatLocale(defaults))
        let later = resolved != L10n.language
        restart.isHidden = !later
        languageRow.say(later ? L("La chat è già nella nuova lingua. Finestre e menu cambiano quando Earendel riparte.") : "")
    }

    @objc func restartPressed(_ sender: Any?) {
        onRestart?()
    }

    @objc func workSettingChanged(_ sender: Any?) {
        defaults.set(notify.state == .on, forKey: ArcWorkSettings.notifyKey)
        defaults.set(awake.state == .on, forKey: ArcWorkSettings.awakeKey)
        onWorkSettingsChanged?()
    }

    @objc func onePlanChanged(_ sender: Any?) {
        let on = onePlan.state == .on
        guard engine.save(onePlanPerRound: on) else {
            onePlan.state = on ? .off : .on
            onePlanRow.say(L("Impostazione non salvata: controlla i permessi di Application Support/Earendel."), problem: true)
            return
        }
        onePlanRow.say(on ? L("Attivo dalla prossima richiesta di progetto.") : L("Spento: dalla prossima richiesta di progetto Arc lavora con gli strumenti."))
    }


    /// «Scarica e configura» on a level's card: the engine resumes its downloads, then starts this level's
    /// when it is downloaded only when chosen (Heavy on a 64 GB Mac); the row shows the new state.
    private func downloadLevel(_ role: String) {
        arc.request("POST", "/earendel/downloads/resume", [:]) { [weak self] resumed, resumeAnswer in
            guard let self else { return }
            // The level's download is asked even when the resume was refused, as before (the two
            // routes are gated apart); the person reads the download's refusal, else the resume's.
            guard !role.isEmpty else {
                if resumed != 200 { self.sayDownloadFailure(resumed, resumeAnswer) }
                return self.refreshModels()
            }
            self.arc.request("POST", "/earendel/models/download", ["role": role]) { [weak self] code, value in
                if code != 200 { self?.sayDownloadFailure(code, value) } else if resumed != 200 { self?.sayDownloadFailure(resumed, resumeAnswer) }
                if code == 200 { self?.onLevelStatusChanged?() }
                self?.refreshModels()
            }
        }
    }

    /// A download the engine refused or did not answer: why, where the person reads it (a 200 with
    /// `started: false` is a level already downloading or downloaded, not a failure).
    private func sayDownloadFailure(_ code: Int, _ value: [String: Any]?) {
        if code == 0 { return say(L("Il motore non ha risposto: il download non è partito. Riprova tra poco."), problem: true) }
        say(L("Non scaricato: \(engineReason(code, value))"), problem: true)
    }
    @objc func openProjectsPressed(_ sender: Any?) { onOpenProjects?() }
    @objc func backupPressed(_ sender: Any?) { onBackup?() }
    @objc func restorePressed(_ sender: Any?) { onRestore?() }
    @objc func verifyPressed(_ sender: Any?) { if let window { onVerify?(window) } }
    @objc func exportDiagnosticsPressed(_ sender: Any?) { if let window { onExportDiagnostics?(window) } }

    private func say(_ text: String, problem: Bool = false) {
        footerStatus.stringValue = text
        footerStatus.textColor = problem ? SettingsPalette.warning : SettingsPalette.quiet
        footerStatus.isHidden = text.isEmpty
    }

    @objc func exportPressed(_ sender: Any?) {
        pickExport { [weak self] url in
            guard let self, let url else { return }
            do {
                try SettingsArchive.export(self.defaults, engine: self.engine, host: self.arc.hostURL).write(to: url, options: .atomic)
                self.say(L("Impostazioni esportate in \(url.lastPathComponent)."))
            } catch {
                self.say(L("Esportazione non riuscita: controlla la cartella scelta."), problem: true)
            }
        }
    }

    @objc func importPressed(_ sender: Any?) {
        pickImport { [weak self] url in
            guard let self, let url else { return }
            SettingsConfirm.ask(self.window, title: L("Importare queste impostazioni?"),
                                text: L("Le scelte del file prendono il posto di quelle attuali. Chiavi e password non sono nel file e restano come sono."),
                                action: L("Importa e sostituisci")) {
                guard let data = try? Data(contentsOf: url, options: .mappedIfSafe), data.count < 1_048_576 else {
                    return self.say(L("Il file non si apre."), problem: true)
                }
                switch SettingsArchive.apply(data, to: self.defaults, engine: self.engine, host: self.arc.hostURL) {
                case .applied(let count):
                    self.say(count == 1 ? L("1 impostazione importata.") : L("\(count) impostazioni importate. Pannelli e filtri valgono dalla prossima apertura."))
                    self.changedEverywhere()
                case .refused(let reason):
                    self.say(reason, problem: true)
                }
            }
        }
    }

    @objc func resetPressed(_ sender: Any?) {
        // «Comandi sempre permessi» are the person's own answers: they go only when chosen apart.
        let allowed = ArcHostSettings(url: arc.hostURL).allowCommands.count
        SettingsConfirm.choose(window, title: L("Ripristinare i predefiniti?"),
                               text: L("Lingua, avvisi, avatar, aspetto, vista, pannelli, filtri, scorciatoie, voce, scelte di Arc e motore dei progetti tornano alle scelte iniziali. Chat, progetti, memoria e chiavi restano.")
                                   + (allowed > 0 ? L(" I comandi sempre permessi (\(allowed)) restano, a meno che tu scelga di toglierli.") : ""),
                               actions: allowed > 0 ? [L("Ripristina", context: "reset"), L("Ripristina e togli i comandi permessi")] : [L("Ripristina", context: "reset")]) { [weak self] index in
            guard let self else { return }
            SettingsArchive.reset(self.defaults, engine: self.engine, host: self.arc.hostURL, keepAllowedCommands: index == 0)
            self.say(index == 0 && allowed > 0 ? L("Impostazioni riportate ai predefiniti. I comandi sempre permessi restano.") : L("Impostazioni riportate ai predefiniti."))
            self.changedEverywhere()
        }
    }

    /// After an import or a reset: this window, the avatars, the chat's language and Arc's work.
    private func changedEverywhere() {
        announce()
        applyAppearance(AppearanceSettings(defaults), true)
        onLanguage?(SettingsWindowController.chatLocale(defaults))
        onWorkSettingsChanged?()
    }

    /// A choice changed: the previews, the sidebar and the chat redraw.
    private func announce() {
        load()
        NotificationCenter.default.post(name: AvatarPrefs.changed, object: nil)
    }

    @objc func personKindChanged(_ sender: Any?) {
        let picked = PersonAvatar.allCases[max(0, personKind.selectedSegment)]
        if picked == .image, prefs.personImage == nil {
            choose(nil)
            return
        }
        prefs.person = picked
        announce()
    }

    @objc func arcKindChanged(_ sender: Any?) {
        prefs.arc = ArcAvatar.allCases[max(0, arcKind.selectedSegment)]
        announce()
    }

    @objc func choose(_ sender: Any?) {
        pickImage { [weak self] url in
            guard let self else { return }
            var problem = false
            if let url { problem = !self.prefs.savePersonImage(from: url) }
            self.announce()
            self.imageRow.say(problem ? L("Questa immagine non si apre. Scegline un’altra.") : "", problem: problem)
        }
    }

    @objc func remove(_ sender: Any?) {
        SettingsConfirm.ask(window, title: L("Rimuovere l’immagine?"), text: L("Il tuo avatar torna alle iniziali. L’immagine non resta sul Mac."),
                            action: L("Rimuovi")) { [weak self] in
            guard let self else { return }
            self.prefs.removePersonImage()
            self.announce()
            self.imageRow.say("")
        }
    }

    func controlTextDidChange(_ notification: Notification) {
        if (notification.object as? NSTextField) === nameField {
            prefs.name = nameField.stringValue
        } else {
            prefs.initials = initialsField.stringValue
        }
        initialsField.placeholderString = avatarInitials(from: prefs.name).isEmpty ? L("Iniziali") : avatarInitials(from: prefs.name)
        personPreview.needsDisplay = true
        NotificationCenter.default.post(name: AvatarPrefs.changed, object: nil)
    }
}

private final class SettingsNavDocument: NSView {
    override var isFlipped: Bool { true }
}

/// The hooks of the added pages, set by the work window like the others.
extension SettingsWindowController {
    var onTestNotification: ((@escaping (TestNoticeResult) -> Void) -> Void)? {
        get { arc.onTestNotification }
        set { arc.onTestNotification = newValue }
    }
    var onShortcutsChanged: (() -> Void)? {
        get { arc.onShortcutsChanged }
        set { arc.onShortcutsChanged = newValue }
    }
    var onVoicePicked: (() -> Void)? {
        get { arc.onVoicePicked }
        set { arc.onVoicePicked = newValue }
    }
    var onVoiceChanged: (() -> Void)? {
        get { arc.onVoiceChanged }
        set { arc.onVoiceChanged = newValue }
    }
    var onImportRepository: ((URL) -> Void)? {
        get { arc.onImportRepository }
        set { arc.onImportRepository = newValue }
    }
}
