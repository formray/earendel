import Cocoa

/// The "Connettori" page: the services Arc can read from (and, with the person's confirmation, write
/// to): GitHub, Linear, Jira e Confluence, Sentry, Notion; and, under «App sul Mac», the apps installed
/// on this Mac that Arc can reach on loopback (Blender; Unity and Unreal Engine named, not yet offered). Everything comes from the host
/// (`GET /earendel/connectors`, host/crates/host/src/connectors); the page decides nothing and never
/// holds a credential: a pasted token goes straight to the host, which keeps it in the Keychain, and
/// an OAuth service opens in the person's browser.

/// One tool of a connected service and its tick: a read starts on, a write starts off.
struct ConnectorTool: Equatable {
    let name: String
    let detail: String
    let write: Bool
    var on: Bool

    init?(_ value: [String: Any]) {
        guard let name = value["name"] as? String else { return nil }
        self.name = name
        detail = value["description"] as? String ?? ""
        write = value["write"] as? Bool ?? true
        on = value["on"] as? Bool ?? false
    }

    var title: String { write ? L("\(name) · modifica dati") : name }
}

struct ConnectorRow: Equatable {
    let id: String
    let title: String
    let detail: String
    /// "oauth" or "token".
    let auth: String
    let tokenHelp: String?
    var enabled: Bool
    /// "off", "needs_auth", "unavailable" or "connected".
    var state: String
    var reason: String?
    var writesConfirmed: Bool
    var toolsRead: Int
    var toolsWrite: Int
    var tools: [ConnectorTool]
    /// The local program can be installed from its pinned official release (GitHub's server).
    var installable: Bool
    let installVersion: String?
    /// "service" or "desktop" (an app on this Mac).
    let kind: String
    /// The app's version on this Mac (desktop).
    let appVersion: String?
    /// What installing does, shown before the person says yes; its token goes back with the yes.
    let plan: ConnectorPlan?
    /// Unity: the plan is for one project, chosen first (the host's `POST …/plan`).
    let needsProject: Bool
    /// The projects Unity Hub knows, offered in the choice.
    let projects: [UnityProject]
    /// The projects the connector was added to.
    var installedProjects: [String]

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? String, let title = value["title"] as? String,
              let detail = value["description"] as? String, let state = value["state"] as? String else { return nil }
        self.id = id
        self.title = title
        self.detail = detail
        auth = value["auth"] as? String ?? "oauth"
        tokenHelp = value["token_help"] as? String
        enabled = value["enabled"] as? Bool ?? false
        self.state = state
        reason = value["reason"] as? String
        writesConfirmed = value["writes_confirmed"] as? Bool ?? false
        toolsRead = value["tools_read"] as? Int ?? 0
        toolsWrite = value["tools_write"] as? Int ?? 0
        tools = (value["tools"] as? [[String: Any]] ?? []).compactMap(ConnectorTool.init)
        installable = value["installable"] as? Bool ?? false
        installVersion = value["install_version"] as? String
        kind = value["kind"] as? String ?? "service"
        appVersion = (value["app"] as? [String: Any])?["version"] as? String
        plan = (value["install_plan"] as? [String: Any]).flatMap(ConnectorPlan.init)
        needsProject = value["needs_project"] as? Bool ?? false
        projects = (value["projects"] as? [[String: Any]] ?? []).compactMap(UnityProject.init)
        installedProjects = value["installed_projects"] as? [String] ?? []
    }

    var isDesktop: Bool { kind == "desktop" }

    var stateText: String {
        switch state {
        case "connected": return L("Collegato")
        case "needs_auth": return L("Da collegare")
        case "off": return L("Spento")
        default: return L("Non disponibile")
        }
    }

    var toolsText: String? {
        guard state == "connected", toolsRead + toolsWrite > 0 else { return nil }
        let reads = toolsRead == 1 ? L("1 strumento di lettura") : L("\(toolsRead) strumenti di lettura")
        let writes = toolsWrite == 1 ? L("1 di modifica") : L("\(toolsWrite) di modifica")
        return "\(reads), \(writes)"
    }

    /// The disclosure over the ticks: how many tools Arc may use.
    var choiceText: String {
        let on = tools.filter(\.on).count
        return L("Strumenti che Arc può usare: \(on) di \(tools.count)")
    }
}

/// A Unity project the host found through Unity Hub.
struct UnityProject: Equatable {
    let path: String
    let name: String
    let editor: String

    init?(_ value: [String: Any]) {
        guard let path = value["path"] as? String, let name = value["name"] as? String else { return nil }
        self.path = path
        self.name = name
        editor = value["editor"] as? String ?? ""
    }

    var title: String { editor.isEmpty ? name : "\(name) · Unity \(editor)" }
}

/// What installing a desktop connector does: the host's words, and the token that proves the person read them.
struct ConnectorPlan: Equatable {
    let steps: [String]
    let then: [String]
    let token: String

    init?(_ value: [String: Any]) {
        guard let steps = value["steps"] as? [String], let token = value["token"] as? String, !steps.isEmpty else { return nil }
        self.steps = steps
        then = value["then"] as? [String] ?? []
        self.token = token
    }

    /// The confirmation's text: each step, then what the person does in the app afterwards.
    var text: String {
        let done = steps.map { "• \($0)" }.joined(separator: "\n")
        return then.isEmpty ? done : done + "\n\nDopo:\n" + then.map { "• \($0)" }.joined(separator: "\n")
    }
}

/// A known app on this Mac (`apps` of `GET /earendel/connectors`).
struct DesktopApp: Equatable {
    let id: String
    let title: String
    let installed: Bool
    let version: String?
    let ready: Bool
    let later: String?

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? String, let title = value["title"] as? String else { return nil }
        self.id = id
        self.title = title
        installed = value["installed"] as? Bool ?? false
        version = value["version"] as? String
        ready = value["ready"] as? Bool ?? false
        later = value["later"] as? String
    }

    /// The line for an installed app that has no connector yet.
    var text: String { L("\(title)\(version.map { " \($0)" } ?? "") è installato. \(later ?? "")") }
}

/// A write Arc asked for and the person has not answered yet.
struct ConnectorPending: Equatable {
    let id: String
    let connectorTitle: String
    let tool: String

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? String, let tool = value["tool"] as? String else { return nil }
        self.id = id
        self.tool = tool
        connectorTitle = value["connector_title"] as? String ?? value["connector"] as? String ?? ""
        arguments = value["arguments"] as? String ?? ""
    }

    /// What would be sent, as the host shows it (cut).
    let arguments: String

    var text: String { L("Arc vuole usare «\(tool)» su \(connectorTitle). Modifica dati sul servizio.") }
}

struct ConnectorsListing: Equatable {
    var connectors: [ConnectorRow]
    var pending: [ConnectorPending]
    var apps: [DesktopApp]

    init?(_ value: [String: Any]) {
        guard let rows = value["connectors"] as? [[String: Any]] else { return nil }
        connectors = rows.compactMap(ConnectorRow.init)
        pending = (value["pending"] as? [[String: Any]] ?? []).compactMap(ConnectorPending.init)
        apps = (value["apps"] as? [[String: Any]] ?? []).compactMap(DesktopApp.init)
    }

    var services: [ConnectorRow] { connectors.filter { !$0.isDesktop } }
    var desktop: [ConnectorRow] { connectors.filter(\.isDesktop) }
    /// Installed apps Earendel has no connector for yet.
    var waiting: [DesktopApp] { apps.filter { $0.installed && !$0.ready } }
}

private final class ConnectorsDocument: NSView {
    override var isFlipped: Bool { true }
}

private final class ConnectorCard: NSView {
    /// The service the page was opened for (a tile of la presentazione): edged in the accent.
    var marked = false { didSet { needsDisplay = true } }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        wantsLayer = true
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.cornerRadius = 10
            layer?.borderWidth = marked ? 2 : 1
            layer?.backgroundColor = CapabilitiesPalette.card.cgColor
            layer?.borderColor = (marked ? EarendelPalette.accent : CapabilitiesPalette.cardEdge).cgColor
        }
    }
}

/// What a row asks the presenter to do.
enum ConnectorAction: Equatable {
    case enable(Bool)
    case authorize
    case token(String)
    case disconnect
    case writes(Bool)
    case openHelp
    case install
    case uninstall
    case tool(String, Bool)
}

/// One service: title, description, state, the switch and what its state needs.
final class ConnectorRowView: NSView {
    private(set) var row: ConnectorRow
    let title = NSTextField(labelWithString: "")
    let detail = NSTextField(wrappingLabelWithString: "")
    let state = NSTextField(labelWithString: "")
    let reason = NSTextField(wrappingLabelWithString: "")
    let tools = NSTextField(labelWithString: "")
    let toggle = SettingsSwitch()
    let connect = SettingsButton(title: L("Collega"), target: nil, action: nil)
    let disconnect = SettingsButton(title: L("Scollega"), target: nil, action: nil)
    let tokenField = SettingsSecureField()
    let saveToken = SettingsButton(title: L("Salva token"), target: nil, action: nil)
    let help = SettingsButton(title: L("Crea un token"), target: nil, action: nil)
    let writes = SettingsSwitch()
    let install = SettingsButton(title: L("Installa"), target: nil, action: nil)
    let uninstall = SettingsButton(title: L("Disinstalla"), target: nil, action: nil)
    /// What the person does in the app after installing (desktop).
    let after = NSTextField(wrappingLabelWithString: "")
    /// Opens and closes the ticks, one per tool (closed at first: GitHub alone has dozens).
    let choose = SettingsButton(title: "", target: nil, action: nil)
    let toolList = NSStackView()
    private(set) var toolBoxes: [NSButton] = []
    private(set) var choosing = false
    var onAction: ((ConnectorRow, ConnectorAction) -> Void)?
    private var permissionRow: NSView?
    private var permissionRule: NSView?
    private let card = ConnectorCard()
    /// Whether the page was opened for this service.
    var marked: Bool {
        get { card.marked }
        set { card.marked = newValue }
    }

    init(row: ConnectorRow) {
        self.row = row
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        title.font = .systemFont(ofSize: 13, weight: .semibold)
        title.textColor = CapabilitiesPalette.text
        for label in [detail, reason, tools, after] {
            label.font = .systemFont(ofSize: 12)
            label.textColor = CapabilitiesPalette.quiet
        }
        state.font = .systemFont(ofSize: 12, weight: .medium)
        state.alignment = .right
        toggle.target = self
        toggle.action = #selector(flip(_:))
        tokenField.placeholderString = L("Incolla qui il token")
        tokenField.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        tokenField.setAccessibilityLabel(L("Token di \(row.title)"))
        for (button, selector) in [(connect, #selector(authorize(_:))), (disconnect, #selector(forget(_:))), (saveToken, #selector(store(_:))),
                                   (help, #selector(openHelp(_:))), (install, #selector(installProgram(_:))),
                                   (uninstall, #selector(removeProgram(_:)))] {
            button.target = self
            button.action = selector
        }
        // Impostazioni's own controls (SettingsControls.swift): pills, the two links in the accent.
        help.role = .link
        choose.role = .link
        choose.target = self
        choose.action = #selector(toggleChoice(_:))
        toolList.orientation = .vertical
        toolList.alignment = .leading
        toolList.spacing = 2
        let tokenRow = NSStackView(views: [tokenField, saveToken, help])
        tokenRow.orientation = .horizontal
        tokenRow.spacing = 6
        tokenField.widthAnchor.constraint(equalToConstant: 260).isActive = true
        let actions = NSStackView(views: [install, connect, disconnect, uninstall])
        actions.orientation = .horizontal
        actions.spacing = 10
        let heading = NSStackView(views: [title, state])
        heading.spacing = 8
        let header = NSStackView(views: [heading, NSView(), toggle])
        let permission = NSStackView(views: [NSTextField(labelWithString: L("Modifiche permesse senza chiedere")), NSView(), writes])
        let separator = NSBox()
        separator.boxType = .separator
        let text = NSStackView(views: [header, detail, tools, after, tokenRow, separator, permission, actions, choose, toolList, reason])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 4
        text.distribution = .fill
        text.setCustomSpacing(8, after: tools)
        writes.target = self
        writes.action = #selector(allowWrites(_:))
        writes.setAccessibilityLabel(L("Modifiche permesse senza chiedere"))
        self.permissionRow = permission
        self.permissionRule = separator
        text.setCustomSpacing(10, after: detail)
        text.setCustomSpacing(8, after: separator)
        text.setCustomSpacing(8, after: permission)
        text.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(text)
        card.translatesAutoresizingMaskIntoConstraints = false
        addSubview(card)
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: leadingAnchor), card.trailingAnchor.constraint(equalTo: trailingAnchor),
            card.topAnchor.constraint(equalTo: topAnchor), card.bottomAnchor.constraint(equalTo: bottomAnchor),
            text.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 16),
            // 14 pt above and below: a switched-off service (two lines) still has the switch's room.
            text.topAnchor.constraint(equalTo: card.topAnchor, constant: 14),
            text.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -14),
            text.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -16),
            header.widthAnchor.constraint(equalTo: text.widthAnchor),
            permission.widthAnchor.constraint(equalTo: text.widthAnchor),
            separator.widthAnchor.constraint(equalTo: text.widthAnchor),
            // Every line of the text column spans it: a wrapping label has no width of its own.
            detail.widthAnchor.constraint(equalTo: text.widthAnchor),
            reason.widthAnchor.constraint(equalTo: text.widthAnchor),
            tools.widthAnchor.constraint(equalTo: text.widthAnchor),
            after.widthAnchor.constraint(equalTo: text.widthAnchor),
            tokenRow.widthAnchor.constraint(equalTo: text.widthAnchor),
            actions.widthAnchor.constraint(equalTo: text.widthAnchor),
            toolList.widthAnchor.constraint(equalTo: text.widthAnchor),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        show(row)
    }

    required init?(coder: NSCoder) { nil }

    func show(_ row: ConnectorRow) {
        self.row = row
        title.stringValue = row.title
        detail.stringValue = row.detail
        state.stringValue = row.stateText
        state.textColor = row.state == "connected" ? EarendelPalette.accent : CapabilitiesPalette.quiet
        reason.stringValue = row.reason ?? ""
        reason.isHidden = row.reason == nil
        tools.stringValue = row.toolsText ?? ""
        tools.isHidden = row.toolsText == nil
        toggle.isEnabled = true
        toggle.state = row.enabled ? .on : .off
        toggle.setAccessibilityLabel(row.title)
        let needsToken = row.enabled && row.auth == "token" && row.state == "needs_auth"
        tokenField.superview?.isHidden = !needsToken
        help.isHidden = row.tokenHelp == nil
        if !needsToken { tokenField.stringValue = "" }
        connect.isHidden = !(row.enabled && row.auth == "oauth" && row.state != "connected")
        connect.title = row.state == "unavailable" ? L("Collega di nuovo") : L("Collega")
        disconnect.isHidden = row.isDesktop || !(row.enabled && (row.state == "connected" || row.state == "unavailable") && !row.installable)
        // In an app every change is asked for: there is no switch to skip it.
        permissionRow?.isHidden = row.isDesktop || row.state != "connected"
        permissionRule?.isHidden = permissionRow?.isHidden == true
        writes.state = row.writesConfirmed ? .on : .off
        [connect, disconnect, saveToken, uninstall].forEach { $0.isEnabled = true }
        // An app's connector installs from its row (after the plan is shown); a service's once switched on.
        // Unity's connector goes into one project at a time: there is always another to add it to.
        install.isHidden = !(row.needsProject || (row.installable && (row.enabled || (row.isDesktop && row.plan != nil))))
        if row.needsProject {
            install.title = row.installable ? L("Installa in un progetto Unity\(row.installVersion.map { " (v\($0))" } ?? "")…") : L("Aggiungi a un altro progetto…")
        } else {
            install.title = row.installVersion.map { row.isDesktop ? L("Installa il connettore (v\($0))") : L("Installa il server ufficiale (v\($0))") } ?? L("Installa")
        }
        install.isEnabled = true
        uninstall.isHidden = !(row.isDesktop && !row.installable)
        var then = row.isDesktop && !row.installable && row.state != "off" ? row.plan?.then ?? [] : []
        if row.needsProject && !row.installable {
            let names = row.installedProjects.map { URL(fileURLWithPath: $0).lastPathComponent }
            then = (names.isEmpty ? [] : [L("Nei progetti: \(names.joined(separator: ", ")).")]) + [L("In Unity: Window › MCP for Unity, trasporto «Stdio», poi avvia il bridge.")]
        }
        after.stringValue = then.joined(separator: "\n")
        after.isHidden = then.isEmpty
        connect.superview?.isHidden = connect.isHidden && disconnect.isHidden && install.isHidden && uninstall.isHidden
        showTools(row)
        setAccessibilityLabel("\(row.title). \(row.detail) \(row.stateText)\(row.reason.map { ": \($0)" } ?? "")")
    }

    /// The ticks, rebuilt from the host's answer; open or closed as the person left them.
    private func showTools(_ row: ConnectorRow) {
        let offered = row.state == "connected" && !row.tools.isEmpty
        choose.isHidden = !offered
        choose.title = (choosing ? "▾ " : "▸ ") + row.choiceText
        choose.setAccessibilityLabel(row.choiceText)
        toolList.arrangedSubviews.forEach { $0.removeFromSuperview() }
        toolBoxes = row.tools.map { tool in
            let box = SettingsLabeledSwitch(title: tool.title, target: self, action: #selector(tick(_:)))
            box.state = tool.on ? .on : .off
            box.toolTip = tool.detail.isEmpty ? nil : tool.detail
            box.identifier = NSUserInterfaceItemIdentifier(tool.name)
            box.setAccessibilityLabel(tool.write ? L("\(tool.name), modifica dati") : tool.name)
            toolList.addArrangedSubview(box)
            return box
        }
        toolList.isHidden = !(offered && choosing)
    }

    @objc private func toggleChoice(_ sender: NSButton) {
        choosing.toggle()
        showTools(row)
    }

    @objc private func tick(_ sender: NSButton) {
        guard let name = sender.identifier?.rawValue else { return }
        sender.isEnabled = false
        onAction?(row, .tool(name, sender.state == .on))
    }

    @objc private func flip(_ sender: SettingsSwitch) {
        sender.isEnabled = false
        onAction?(row, .enable(sender.state == .on))
    }

    @objc private func authorize(_ sender: NSButton) {
        sender.isEnabled = false
        onAction?(row, .authorize)
    }

    @objc private func forget(_ sender: NSButton) {
        sender.isEnabled = false
        onAction?(row, .disconnect)
    }

    @objc private func store(_ sender: NSButton) {
        let token = tokenField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else { return }
        sender.isEnabled = false
        tokenField.stringValue = ""
        onAction?(row, .token(token))
    }

    @objc private func openHelp(_ sender: NSButton) {
        onAction?(row, .openHelp)
    }

    @objc private func allowWrites(_ sender: SettingsSwitch) {
        onAction?(row, .writes(sender.state == .on))
    }

    @objc private func installProgram(_ sender: NSButton) {
        sender.isEnabled = false
        sender.title = L("Installazione…")
        onAction?(row, .install)
    }

    @objc private func removeProgram(_ sender: NSButton) {
        sender.isEnabled = false
        onAction?(row, .uninstall)
    }
}

/// A write waiting for the person: what Arc wants and the two answers.
final class ConnectorPendingView: NSView {
    let pending: ConnectorPending
    let text = NSTextField(wrappingLabelWithString: "")
    let allow = SettingsButton(title: L("Consenti"), target: nil, action: nil)
    let refuse = SettingsButton(title: L("Rifiuta"), target: nil, action: nil)
    var onAnswer: ((ConnectorPending, Bool) -> Void)?

    init(pending: ConnectorPending) {
        self.pending = pending
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        text.stringValue = pending.arguments.isEmpty ? pending.text : L("\(pending.text)\nDati: \(pending.arguments)")
        text.font = .systemFont(ofSize: 13)
        text.textColor = CapabilitiesPalette.text
        allow.role = .primary
        allow.keyEquivalent = ""
        allow.target = self
        allow.action = #selector(answer(_:))
        refuse.target = self
        refuse.action = #selector(answer(_:))
        // The buttons keep their own width; the text takes the rest of the card.
        for button in [allow, refuse] {
            button.setContentHuggingPriority(.required, for: .horizontal)
            button.setContentCompressionResistancePriority(.required, for: .horizontal)
        }
        let card = ConnectorCard()
        [text, allow, refuse].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; card.addSubview($0) }
        card.translatesAutoresizingMaskIntoConstraints = false
        addSubview(card)
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: leadingAnchor), card.trailingAnchor.constraint(equalTo: trailingAnchor),
            card.topAnchor.constraint(equalTo: topAnchor), card.bottomAnchor.constraint(equalTo: bottomAnchor),
            text.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 16),
            text.topAnchor.constraint(equalTo: card.topAnchor, constant: 12),
            text.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -12),
            refuse.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -16),
            refuse.centerYAnchor.constraint(equalTo: card.centerYAnchor),
            allow.trailingAnchor.constraint(equalTo: refuse.leadingAnchor, constant: -8),
            allow.centerYAnchor.constraint(equalTo: card.centerYAnchor),
            allow.leadingAnchor.constraint(equalTo: text.trailingAnchor, constant: 16),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(pending.text)
    }

    required init?(coder: NSCoder) { nil }

    @objc private func answer(_ sender: NSButton) {
        allow.isEnabled = false
        refuse.isEnabled = false
        onAnswer?(pending, sender === allow)
    }
}

/// The page itself, drawn over the chat. `close` goes back to the conversation.
final class ConnectorsView: NSView {
    private let list = NSStackView()
    let heading = NSTextField(labelWithString: L("Connettori"))
    /// The page's column: 720 pt over the chat, Settings' own column when Settings embeds it.
    var columnWidth: CGFloat {
        get { listWidth.constant }
        set { listWidth.constant = newValue }
    }
    private lazy var listWidth = list.widthAnchor.constraint(equalToConstant: 720)
    let summary = NSTextField(wrappingLabelWithString:
        L("I servizi da cui Arc può leggere, in chat e nei progetti. Ognuno è spento finché non lo colleghi; le credenziali restano nel Portachiavi del Mac e ogni modifica a un servizio chiede prima la tua conferma. Per ogni servizio scegli gli strumenti che Arc può usare: quelli che modificano dati partono spenti."))
    let close = NSButton(title: L("Torna alla conversazione"), target: nil, action: nil)
    var onClose: (() -> Void)?
    var onAction: ((ConnectorRow, ConnectorAction) -> Void)?
    var onAnswer: ((ConnectorPending, Bool) -> Void)?
    private(set) var rows: [ConnectorRowView] = []
    private(set) var pendingViews: [ConnectorPendingView] = []
    private(set) var shown: ConnectorsListing?
    /// The service to open on (a tile of la presentazione): its card is marked and scrolled to.
    var focusID: String?

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        heading.font = .systemFont(ofSize: 24, weight: .semibold)
        heading.textColor = CapabilitiesPalette.text
        heading.setAccessibilityRole(.staticText)
        summary.font = .systemFont(ofSize: 13)
        summary.textColor = CapabilitiesPalette.quiet
        close.bezelStyle = .rounded
        close.image = NSImage(systemSymbolName: "arrow.uturn.backward", accessibilityDescription: nil)
        close.imagePosition = .imageLeading
        close.contentTintColor = EarendelPalette.accent
        close.target = self
        close.action = #selector(goBack(_:))
        close.keyEquivalent = "\u{1b}"
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 8
        list.distribution = .fill
        list.translatesAutoresizingMaskIntoConstraints = false
        let document = ConnectorsDocument()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(list)
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = document
        let top = NSView()
        [heading, close].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; top.addSubview($0) }
        NSLayoutConstraint.activate([
            heading.leadingAnchor.constraint(equalTo: top.leadingAnchor),
            heading.topAnchor.constraint(equalTo: top.topAnchor),
            heading.bottomAnchor.constraint(equalTo: top.bottomAnchor),
            close.trailingAnchor.constraint(equalTo: top.trailingAnchor),
            close.leadingAnchor.constraint(greaterThanOrEqualTo: heading.trailingAnchor, constant: 16),
            close.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
        ])
        [top, summary, scroll].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        let width = listWidth
        width.priority = .wish
        NSLayoutConstraint.activate([
            top.topAnchor.constraint(equalTo: topAnchor, constant: 24),
            top.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            top.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            summary.topAnchor.constraint(equalTo: top.bottomAnchor, constant: 6),
            summary.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            summary.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: summary.bottomAnchor, constant: 12),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            list.topAnchor.constraint(equalTo: document.topAnchor, constant: 8),
            list.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -32),
            list.centerXAnchor.constraint(equalTo: document.centerXAnchor),
            list.leadingAnchor.constraint(greaterThanOrEqualTo: document.leadingAnchor, constant: 32),
            width,
        ])
        showMessage(L("Caricamento…"))
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance { layer?.backgroundColor = CapabilitiesPalette.page.cgColor }
    }

    @objc private func goBack(_ sender: Any?) { onClose?() }

    func showMessage(_ text: String) {
        shown = nil
        rows = []
        pendingViews = []
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = .systemFont(ofSize: 13)
        label.textColor = CapabilitiesPalette.quiet
        add(label)
    }

    func show(_ listing: ConnectorsListing) {
        shown = listing
        rows = []
        pendingViews = []
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if !listing.pending.isEmpty {
            add(header(L("In attesa della tua conferma"), first: true))
            for pending in listing.pending {
                let view = ConnectorPendingView(pending: pending)
                view.onAnswer = { [weak self] pending, allow in self?.onAnswer?(pending, allow) }
                pendingViews.append(view)
                add(view)
            }
        }
        add(header(L("Servizi"), first: listing.pending.isEmpty))
        listing.services.forEach(addRow)
        add(header(L("App sul Mac"), first: false))
        listing.desktop.forEach(addRow)
        revealFocus()
        let notes = listing.waiting.map(\.text)
        let empty = listing.desktop.isEmpty && notes.isEmpty
        for text in empty ? [L("Nessuna app da collegare su questo Mac. Arc sa collegarsi a Blender; Unity e Unreal Engine arriveranno.")] : notes {
            let label = NSTextField(wrappingLabelWithString: text)
            label.font = .systemFont(ofSize: 12)
            label.textColor = CapabilitiesPalette.quiet
            add(label)
        }
    }

    /// Marks the service asked for and brings it into view, its first button holding the keyboard.
    private func revealFocus() {
        rows.forEach { $0.marked = $0.row.id == focusID }
        guard let row = rows.first(where: \.marked) else { return }
        DispatchQueue.main.async { [weak row] in
            guard let row else { return }
            row.superview?.layoutSubtreeIfNeeded()
            row.scrollToVisible(row.bounds)
            if let first = [row.connect, row.install, row.disconnect].first(where: { !$0.isHidden }) { row.window?.makeFirstResponder(first) }
        }
    }

    private func addRow(_ connector: ConnectorRow) {
        let row = ConnectorRowView(row: connector)
        row.onAction = { [weak self] row, action in self?.onAction?(row, action) }
        rows.append(row)
        add(row)
    }

    func update(_ row: ConnectorRow) {
        guard var listing = shown, let index = listing.connectors.firstIndex(where: { $0.id == row.id }) else { return }
        listing.connectors[index] = row
        shown = listing
        rows.first(where: { $0.row.id == row.id })?.show(row)
    }

    private func add(_ view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        list.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: list.widthAnchor).isActive = true
    }

    private func header(_ title: String, first: Bool) -> NSView {
        let label = NSTextField(labelWithString: title.uppercased())
        label.font = .systemFont(ofSize: 11, weight: .semibold)
        label.textColor = EarendelPalette.accent
        label.setAccessibilityRole(.staticText)
        let rule = SectionRule()
        let box = NSView()
        [label, rule].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; box.addSubview($0) }
        label.setContentHuggingPriority(.required, for: .horizontal)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 2),
            label.topAnchor.constraint(equalTo: box.topAnchor, constant: first ? 4 : 18),
            label.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -2),
            rule.leadingAnchor.constraint(equalTo: label.trailingAnchor, constant: 8),
            rule.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            rule.centerYAnchor.constraint(equalTo: label.centerYAnchor),
        ])
        return box
    }
}

/// Shows the page over the chat and talks to the host for it.
final class ConnectorsPresenter {
    let view = ConnectorsView()
    var token: () -> String = { "" }
    /// Opens a link in the person's browser (tests replace it).
    var openLink: (URL) -> Void = { NSWorkspace.shared.open($0) }
    /// Asks the person (title, text, the yes button's title); tests replace it.
    var confirm: (String, String, String) -> Bool = { title, text, yes in
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        alert.addButton(withTitle: yes)
        alert.addButton(withTitle: L("Annulla"))
        return alert.runModal() == .alertFirstButtonReturn
    }
    /// The Unity project to add the connector to (its folder), or nil when the person cancels; tests replace it.
    var pickProject: (ConnectorRow) -> String? = { row in
        let alert = NSAlert()
        alert.messageText = L("In quale progetto Unity?")
        alert.informativeText = L("Il connettore si aggiunge a un progetto alla volta: Earendel mette una riga nel suo Packages/manifest.json, dopo averne fatto una copia.")
        let other = L("Altra cartella…")
        let menu = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 320, height: 26), pullsDown: false)
        menu.addItems(withTitles: row.projects.map(\.title) + [other])
        alert.accessoryView = menu
        alert.addButton(withTitle: L("Continua"))
        alert.addButton(withTitle: L("Annulla"))
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        let index = menu.indexOfSelectedItem
        if index >= 0 && index < row.projects.count { return row.projects[index].path }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = L("Scegli il progetto")
        return panel.runModal() == .OK ? panel.url?.path : nil
    }
    /// Requests sent (method, path, body), for the checks.
    var sent: ((String, String, [String: Any]?) -> Void)?
    private(set) var isShown = false
    private let session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 300
        return URLSession(configuration: configuration)
    }()
    private let host = URL(string: "http://127.0.0.1:47321")!
    private var poll: Timer?

    init() {
        view.onClose = { [weak self] in self?.hide() }
        view.onAction = { [weak self] row, action in self?.act(row, action) }
        view.onAnswer = { [weak self] pending, allow in self?.answer(pending, allow) }
    }

    /// Puts the page over `chat` (same edges) and loads it; while it is up, it refreshes every few
    /// seconds, so a write Arc asks for in the chat appears without reopening the page.
    func show(over chat: NSView, focus: String? = nil) {
        view.focusID = focus
        if view.superview == nil, let parent = chat.superview {
            parent.addSubview(view, positioned: .above, relativeTo: chat)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: chat.leadingAnchor), pageTrailing(view, on: chat),
                view.topAnchor.constraint(equalTo: chat.topAnchor), view.bottomAnchor.constraint(equalTo: chat.bottomAnchor),
            ])
        }
        view.isHidden = false
        isShown = true
        view.window?.makeFirstResponder(view.close)
        load()
        poll?.invalidate()
        poll = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in
            guard let self, self.isShown, !self.view.isHidden else { return }
            self.refreshPending()
        }
    }

    func hide() {
        view.isHidden = true
        isShown = false
        poll?.invalidate()
        poll = nil
    }

    func load() {
        send("GET", "/earendel/connectors", body: nil) { [weak self] code, value in
            guard let self else { return }
            if code == 200, let value, let listing = ConnectorsListing(value) {
                self.view.show(listing)
            } else {
                self.view.showMessage(code == 403 ? L("Accedi alla chat per vedere i connettori.") : L("Il modulo locale non risponde. Riprova tra qualche secondo."))
            }
        }
    }

    /// Redraws only when the waiting writes changed (a token being typed is not lost).
    private func refreshPending() {
        send("GET", "/earendel/connectors", body: nil) { [weak self] code, value in
            guard let self, code == 200, let value, let listing = ConnectorsListing(value) else { return }
            if listing.pending != self.view.shown?.pending { self.view.show(listing) }
        }
    }

    private func act(_ row: ConnectorRow, _ action: ConnectorAction) {
        let path = "/earendel/connectors/\(row.id)"
        switch action {
        case .enable(let on): post(path, ["on": on], row)
        case .writes(let on): post(path + "/writes", ["on": on], row)
        case .tool(let name, let on):
            // A tool name is the service's: never a path of its own.
            guard let segment = name.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_."))) else { return }
            post(path + "/tools/" + segment, ["on": on], row)
        case .token(let token): post(path + "/token", ["token": token], row)
        case .disconnect:
            // final26 point 45: Scollega asks first; Arc stops reading the service until it is connected again.
            guard confirm(L("Scollegare \(row.title)?"), L("Earendel dimentica l’accesso a \(row.title): Arc non potrà più leggerlo né modificarlo finché non lo colleghi di nuovo."), L("Scollega"))
            else { return view.update(row) }
            post(path + "/disconnect", [:], row)
        // The download and the checks take a while: the host answers when the program is in place.
        case .install where row.needsProject:
            installInProject(row, path)
        case .install:
            guard let body = installBody(row) else { return view.update(row) }
            post(path + "/install", body, row, timeout: 300)
        case .uninstall:
            let text = row.needsProject
                ? L("Earendel toglie la riga di MCP for Unity dal manifest di ogni progetto in cui l'ha messa e cancella la cartella del connettore. Arc non potrà più usare Unity.")
                : L("Earendel chiede a \(row.title) di togliere l'add-on e cancella la cartella del connettore. Arc non potrà più usare \(row.title).")
            guard confirm(L("Disinstallare il connettore di \(row.title)?"), text, L("Disinstalla")) else { return view.update(row) }
            post(path + "/uninstall", [:], row, timeout: 300)
        case .openHelp: if let help = row.tokenHelp, let url = URL(string: help), url.scheme == "https" { openLink(url) }
        case .authorize:
            send("POST", path + "/authorize", body: [:]) { [weak self] code, value in
                guard let self else { return }
                // Only an https consent page, whatever the host answered.
                if code == 200, let link = value?["url"] as? String, let url = URL(string: link), url.scheme == "https", url.host != nil {
                    self.openLink(url)
                    self.view.update(row)
                } else {
                    var failed = row
                    failed.reason = value?["detail"] as? String ?? L("Il servizio non risponde. Riprova tra qualche secondo.")
                    self.view.update(failed)
                }
            }
        }
    }

    /// Unity: the project first, then the host's plan for it, then the person's yes; the install
    /// carries the plan's token and the same project, so the host adds it only where the person said.
    private func installInProject(_ row: ConnectorRow, _ path: String) {
        guard let project = pickProject(row) else { return view.update(row) }
        send("POST", path + "/plan", body: ["project": project]) { [weak self] code, value in
            guard let self else { return }
            guard code == 200, let value, let plan = ConnectorPlan(value) else {
                var failed = row
                failed.reason = value?["detail"] as? String ?? L("Il modulo locale non risponde.")
                return self.view.update(failed)
            }
            let name = (value["project"] as? [String: Any])?["name"] as? String ?? URL(fileURLWithPath: project).lastPathComponent
            guard self.confirm(L("Aggiungere il connettore di Unity a «\(name)»?"), plan.text, L("Installa")) else { return self.view.update(row) }
            // Seventy-three pinned files to download and check: give it time.
            self.post(path + "/install", ["confirm": plan.token, "project": project], row, timeout: 900)
        }
    }

    /// The body of an install: for an app, only after the person read the plan and said yes (its
    /// token goes back, so the host installs exactly what was shown); nil when they did not.
    func installBody(_ row: ConnectorRow) -> [String: Any]? {
        guard row.isDesktop else { return [:] }
        guard let plan = row.plan, confirm(L("Installare il connettore di \(row.title)?"), plan.text, L("Installa")) else { return nil }
        return ["confirm": plan.token]
    }

    private func post(_ path: String, _ body: [String: Any], _ row: ConnectorRow, timeout: TimeInterval = 30) {
        send("POST", path, body: body, timeout: timeout) { [weak self] code, value in
            guard let self else { return }
            if code == 200, let value, let updated = ConnectorRow(value) {
                self.view.update(updated)
            } else {
                var failed = row
                failed.reason = value?["detail"] as? String ?? L("Il modulo locale non risponde.")
                self.view.update(failed)
            }
        }
    }

    private func answer(_ pending: ConnectorPending, _ allow: Bool) {
        send("POST", "/earendel/connectors/pending/\(pending.id)", body: ["allow": allow]) { [weak self] _, _ in self?.load() }
    }

    private func send(_ method: String, _ path: String, body: [String: Any]?, timeout: TimeInterval = 30, completion: @escaping (Int, [String: Any]?) -> Void) {
        sent?(method, path, body)
        guard let url = URL(string: path, relativeTo: host) else { return completion(0, nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.timeoutInterval = timeout
        request.setValue("Bearer \(token())", forHTTPHeaderField: "Authorization")
        if let body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        session.dataTask(with: request) { data, response, _ in
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            let value = data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }
}
