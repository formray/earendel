import Cocoa

/// The native panels around the chat (design docs/design/journal-and-workspace-ui.md §3):
/// the sessions sidebar, the status bar and the right column. They draw what the host says
/// (`/earendel/status`, `/earendel/sessions`); none of them decides a state.

private let hostURL = URL(string: "http://127.0.0.1:47321")!

/// Authenticated JSON requests to the local host.
final class WorkspaceClient {
    var token = ""
    private let session = WorkspaceClient.session(timeout: 8)
    /// «Usa per» and reading a GGUF: the engine measures the file with its own llama-server first
    /// (up to 120 s, role_files.rs), so these wait for it; everything else stays at 8 s.
    private let measuringSession = WorkspaceClient.session(timeout: WorkspaceClient.timeout(for: "/earendel/models/use"))
    private static let measuring: Set<String> = ["/earendel/models/use", "/earendel/models/inspect"]

    /// How long a request to `path` waits for the host (audit 2026-11-29: «Non scelto: errore 0»
    /// after 8 s while the engine was still measuring, then saved the choice anyway).
    static func timeout(for path: String) -> TimeInterval {
        measuring.contains(path) ? 160 : 8
    }

    private static func session(timeout: TimeInterval) -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = timeout
        return URLSession(configuration: configuration)
    }

    private func session(for path: String) -> URLSession {
        Self.measuring.contains(path) ? measuringSession : session
    }

    func request(_ method: String, _ path: String, completion: @escaping (Int, [String: Any]?) -> Void) {
        guard let url = URL(string: path, relativeTo: hostURL) else { return completion(0, nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.timeoutInterval = Self.timeout(for: path)
        session(for: path).dataTask(with: request) { data, response, _ in
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            let value = data.flatMap { bytes -> [String: Any]? in
                guard bytes.count <= 4_194_304 else { return nil }
                return try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
            }
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }
    /// The same for a route that answers with a JSON list (Open WebUI's archived chats).
    func requestList(_ method: String, _ path: String, completion: @escaping (Int, [[String: Any]]?) -> Void) {
        guard let url = URL(string: path, relativeTo: hostURL) else { return completion(0, nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.timeoutInterval = Self.timeout(for: path)
        session(for: path).dataTask(with: request) { data, response, _ in
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            let value = data.flatMap { bytes -> [[String: Any]]? in
                guard bytes.count <= 4_194_304 else { return nil }
                return try? JSONSerialization.jsonObject(with: bytes) as? [[String: Any]]
            }
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }

    /// The same with a JSON body (`POST`).
    func send(_ method: String, _ path: String, body: [String: Any], completion: @escaping (Int, [String: Any]?) -> Void) {
        guard let url = URL(string: path, relativeTo: hostURL), let data = try? JSONSerialization.data(withJSONObject: body) else { return completion(0, nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.httpBody = data
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.timeoutInterval = Self.timeout(for: path)
        session(for: path).dataTask(with: request) { data, response, _ in
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            let value = data.flatMap { bytes -> [String: Any]? in
                guard bytes.count <= 4_194_304 else { return nil }
                return try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
            }
            DispatchQueue.main.async { completion(code, value) }
        }.resume()
    }
}

// MARK: - Shared drawing

private func smallCaps(_ text: String, color: NSColor = SidebarPalette.quiet) -> NSTextField {
    let label = NSTextField(labelWithString: "")
    label.attributedStringValue = NSAttributedString(string: text, attributes: [
        .font: NSFont.systemFont(ofSize: 11, weight: .semibold),
        .kern: 1.2,
        .foregroundColor: color,
    ])
    return label
}

/// A round state mark; `hollow` draws a ring.
final class DotView: NSView {
    var color: NSColor = .systemGray { didSet { needsDisplay = true } }
    var hollow = false { didSet { needsDisplay = true } }
    var pulsing = false {
        didSet {
            guard pulsing != oldValue else { return }
            wantsLayer = true
            if pulsing, !EarendelLook.reducesMotion {
                let pulse = CABasicAnimation(keyPath: "opacity")
                pulse.fromValue = 1
                pulse.toValue = 0.35
                pulse.duration = 0.9
                pulse.autoreverses = true
                pulse.repeatCount = .infinity
                layer?.add(pulse, forKey: "pulse")
            } else {
                layer?.removeAnimation(forKey: "pulse")
            }
        }
    }

    convenience init(size: CGFloat) {
        self.init(frame: NSRect(x: 0, y: 0, width: size, height: size))
        translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([widthAnchor.constraint(equalToConstant: size), heightAnchor.constraint(equalToConstant: size)])
    }

    override func draw(_ dirtyRect: NSRect) {
        let inset: CGFloat = hollow ? 1 : 0
        let path = NSBezierPath(ovalIn: bounds.insetBy(dx: inset, dy: inset))
        if hollow {
            color.setStroke()
            path.lineWidth = 1.2
            path.stroke()
        } else {
            color.setFill()
            path.fill()
        }
    }
}

/// The sidebar dot for a host state.
func dotStyle(for state: String) -> (color: NSColor, hollow: Bool, pulsing: Bool) {
    switch state {
    case "working": return (.systemGreen, false, true)
    case "needs_input": return (.systemOrange, false, false)
    case "failed": return (.systemRed, false, false)
    case "unread": return (EarendelPalette.accent, false, false)
    case "done": return (.tertiaryLabelColor, false, false)
    default: return (.tertiaryLabelColor, true, false)
    }
}

// MARK: - Status bar

/// "Arc pronto · Heavy" on the left with the resident model's dot; load or download text and,
/// in Advanced, the shown chat's elapsed time on the right (design §3.6). While models still
/// download in the background (EAR-132), a chip on the right names the current one with its
/// percentage, speed and time left, opens the full list, and offers Pausa/Riprendi.
final class StatusBarView: NSView {
    var turn = WindowTurn()
    var onDetails: (() -> Void)?
    /// The chat's project was clicked: its menu (Annulla questo lavoro…), shown at that view.
    var onProject: ((NSView) -> Void)?
    var onDownloads: (() -> Void)?
    /// true pauses, false resumes.
    var onPauseDownloads: ((Bool) -> Void)?
    /// False once the host answers 404 to pause (Ollama, no engine): the button stays hidden.
    var pauseAvailable = true { didSet { renderDownloads() } }
    /// The person chose this chat's model: a cloud name, or nil for the Mac (design
    /// docs/design/cloud-models.md: per chat, local unless chosen).
    var onChooseCloud: ((String?) -> Void)?
    /// Where data goes: "Sul Mac", the chat's cloud model with today's spending, or, while a request
    /// is out, "Dati in uscita dal Mac". Hidden while the cloud is off and nothing leaves.
    let cloudChip = NSButton(title: "", target: nil, action: nil)
    private(set) var cloud: CloudState?
    private var cloudChat: String?
    let downloadsChip = NSButton(title: "", target: nil, action: nil)
    let downloadsPause = NSButton(title: "", target: nil, action: nil)
    private(set) var downloads: DownloadsStatus?
    private let dot = DotView(size: 8)
    private let line = NSTextField(labelWithString: "")
    private let folder = NSImageView()
    let project = NSTextField(labelWithString: "")
    /// Over the folder and the project's name, like the health button over the dot and the line.
    let projectButton = NSButton(title: "", target: nil, action: nil)
    private let right = NSTextField(labelWithString: "")
    private(set) var status: [String: Any]?

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        for label in [line, project, right] {
            label.font = .systemFont(ofSize: 12)
            label.textColor = .secondaryLabelColor
            label.lineBreakMode = .byTruncatingTail
            label.translatesAutoresizingMaskIntoConstraints = false
            label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        right.alignment = .right
        folder.image = NSImage(systemSymbolName: "folder", accessibilityDescription: L("Progetto"))
        folder.contentTintColor = .secondaryLabelColor
        folder.symbolConfiguration = .init(pointSize: 10, weight: .regular)
        folder.translatesAutoresizingMaskIntoConstraints = false
        let health = NSButton(title: "", target: self, action: #selector(details(_:)))
        health.isBordered = false
        health.translatesAutoresizingMaskIntoConstraints = false
        health.setAccessibilityLabel(L("Stato del motore"))
        projectButton.isBordered = false
        projectButton.target = self
        projectButton.action = #selector(projectMenu(_:))
        projectButton.translatesAutoresizingMaskIntoConstraints = false
        // The button only covers the folder and the name: it must never pull the name to its own
        // empty size (final22: hugging at 250 tied with the label's resistance, the name was 4 pt).
        projectButton.setContentHuggingPriority(NSLayoutConstraint.Priority(1), for: .horizontal)
        projectButton.setContentCompressionResistancePriority(NSLayoutConstraint.Priority(1), for: .horizontal)
        projectButton.toolTip = L("Progetto della chat: annulla l’ultimo lavoro di Arc")
        projectButton.setAccessibilityLabel(L("Progetto della chat: annulla l’ultimo lavoro di Arc"))
        let separator = NSBox()
        separator.boxType = .separator
        separator.translatesAutoresizingMaskIntoConstraints = false
        downloadsChip.isBordered = false
        downloadsChip.image = NSImage(systemSymbolName: "arrow.down.circle", accessibilityDescription: nil)
        downloadsChip.imagePosition = .imageLeading
        downloadsChip.symbolConfiguration = .init(pointSize: 11, weight: .regular)
        downloadsChip.contentTintColor = EarendelPalette.accent
        downloadsChip.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        downloadsChip.lineBreakMode = .byTruncatingTail
        downloadsChip.target = self
        downloadsChip.action = #selector(showDownloads(_:))
        downloadsChip.toolTip = L("Modelli in download: mostra l’elenco")
        downloadsChip.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        downloadsPause.isBordered = false
        downloadsPause.imagePosition = .imageOnly
        downloadsPause.symbolConfiguration = .init(pointSize: 11, weight: .regular)
        downloadsPause.contentTintColor = .secondaryLabelColor
        downloadsPause.target = self
        downloadsPause.action = #selector(pauseDownloads(_:))
        cloudChip.isBordered = false
        cloudChip.imagePosition = .imageLeading
        cloudChip.symbolConfiguration = .init(pointSize: 11, weight: .regular)
        cloudChip.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        cloudChip.lineBreakMode = .byTruncatingTail
        cloudChip.target = self
        cloudChip.action = #selector(showCloudMenu(_:))
        cloudChip.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        cloudChip.isHidden = true
        let trailing = NSStackView(views: [cloudChip, downloadsChip, downloadsPause, right])
        trailing.orientation = .horizontal
        trailing.spacing = 8
        trailing.setCustomSpacing(14, after: downloadsPause)
        trailing.detachesHiddenViews = true
        trailing.translatesAutoresizingMaskIntoConstraints = false
        [separator, dot, line, health, folder, project, projectButton, trailing].forEach(addSubview)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 24),
            separator.topAnchor.constraint(equalTo: topAnchor),
            separator.leadingAnchor.constraint(equalTo: leadingAnchor),
            separator.trailingAnchor.constraint(equalTo: trailingAnchor),
            dot.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            dot.centerYAnchor.constraint(equalTo: centerYAnchor),
            line.leadingAnchor.constraint(equalTo: dot.trailingAnchor, constant: 7),
            line.centerYAnchor.constraint(equalTo: centerYAnchor),
            health.leadingAnchor.constraint(equalTo: dot.leadingAnchor, constant: -4),
            health.trailingAnchor.constraint(equalTo: line.trailingAnchor, constant: 4),
            health.topAnchor.constraint(equalTo: topAnchor),
            health.bottomAnchor.constraint(equalTo: bottomAnchor),
            folder.leadingAnchor.constraint(equalTo: line.trailingAnchor, constant: 16),
            folder.centerYAnchor.constraint(equalTo: centerYAnchor),
            project.leadingAnchor.constraint(equalTo: folder.trailingAnchor, constant: 4),
            project.centerYAnchor.constraint(equalTo: centerYAnchor),
            projectButton.leadingAnchor.constraint(equalTo: folder.leadingAnchor, constant: -4),
            projectButton.trailingAnchor.constraint(equalTo: project.trailingAnchor, constant: 4),
            projectButton.topAnchor.constraint(equalTo: topAnchor),
            projectButton.bottomAnchor.constraint(equalTo: bottomAnchor),
            trailing.leadingAnchor.constraint(greaterThanOrEqualTo: project.trailingAnchor, constant: 16),
            trailing.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            trailing.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        update(status: nil, mode: .simple, chat: nil, project: nil)
    }

    required init?(coder: NSCoder) { nil }

    func update(status: [String: Any]?, mode: ViewMode, chat: String?, project name: String?) {
        self.status = status
        downloads = DownloadsStatus(status: status)
        renderDownloads()
        cloud = CloudState(status?["cloud"])
        cloudChat = chat
        renderCloud()
        let working = turn.line(in: chat)
        if status == nil && working == nil {
            dot.pulsing = false
            dot.color = .tertiaryLabelColor
            dot.hollow = true
            line.stringValue = L("Stato di Arc non disponibile")
            right.stringValue = ""
            showProject(name)
            return
        }
        var status = status ?? [:]
        let tone = working == nil ? status["tone"] as? String ?? "" : "loading"
        dot.hollow = tone == "idle"
        dot.color = ["ready": .systemGreen, "loading": EarendelPalette.accent, "down": .systemRed][tone] ?? .tertiaryLabelColor
        dot.pulsing = tone == "loading"
        line.stringValue = working ?? status["line"] as? String ?? ""
        line.textColor = tone == "down" ? .systemRed : .secondaryLabelColor
        // The chip already says what downloads; the host's activity text would repeat it.
        if downloads?.visible == true, let activity = status["activity"] as? String,
           activity.hasPrefix("Scarico ") || activity.hasPrefix("Downloading ") {  // i18n: keep
            status["activity"] = nil
        }
        right.stringValue = statusRightText(status: status, mode: mode, chat: chat)
        showProject(name)
    }

    private func renderDownloads() {
        guard let downloads, downloads.visible else {
            downloadsChip.isHidden = true
            downloadsPause.isHidden = true
            return
        }
        downloadsChip.isHidden = false
        downloadsChip.title = downloads.chipText
        downloadsChip.setAccessibilityLabel(L("Download dei modelli: ") + downloads.chipText)
        let failed = downloads.current?.state == "failed"
        downloadsChip.contentTintColor = failed ? .systemOrange : downloads.paused ? .secondaryLabelColor : EarendelPalette.accent
        downloadsChip.image = NSImage(systemSymbolName: failed ? "exclamationmark.arrow.circlepath"
                                      : downloads.paused ? "pause.circle" : "arrow.down.circle", accessibilityDescription: nil)
        downloadsPause.isHidden = !pauseAvailable || !(downloads.canPause || downloads.canResume)
        let title = downloads.canResume ? L("Riprendi i download") : L("Metti in pausa i download")
        downloadsPause.image = NSImage(systemSymbolName: downloads.canResume ? "play.fill" : "pause.fill", accessibilityDescription: title)
        downloadsPause.toolTip = title
        downloadsPause.setAccessibilityLabel(title)
    }

    @objc private func showDownloads(_ sender: Any?) {
        onDownloads?()
    }

    private func renderCloud() {
        guard let text = cloudChipText(cloud, chat: cloudChat) else {
            cloudChip.isHidden = true
            return
        }
        cloudChip.isHidden = false
        cloudChip.title = text
        cloudChip.toolTip = cloudChipHelp(cloud, chat: cloudChat)
        cloudChip.setAccessibilityLabel(text + ". " + cloudChipHelp(cloud, chat: cloudChat))
        let leaving = (cloud?.active ?? 0) > 0
        let chosen = cloud?.choice(for: cloudChat) != nil
        cloudChip.image = NSImage(systemSymbolName: leaving ? "arrow.up.forward.circle.fill" : chosen ? "cloud" : "desktopcomputer", accessibilityDescription: nil)
        cloudChip.contentTintColor = leaving ? .systemOrange : chosen ? EarendelPalette.accent : .secondaryLabelColor
    }

    @objc private func showCloudMenu(_ sender: NSButton) {
        guard let cloud, cloud.choosable else { return }
        let menu = NSMenu()
        let current = cloud.choice(for: cloudChat)?.name
        for item in cloudMenuItems(cloud) {
            if item.header {
                menu.addItem(.separator())
                // A section's title (macOS 13 has no NSMenuItem.sectionHeader): shown, not chosen.
                let header = NSMenuItem(title: item.title, action: nil, keyEquivalent: "")
                header.isEnabled = false
                menu.addItem(header)
                continue
            }
            let entry = NSMenuItem(title: item.title, action: #selector(chooseCloud(_:)), keyEquivalent: "")
            entry.target = self
            entry.representedObject = item.name
            entry.state = item.name == current ? .on : .off
            menu.addItem(entry)
        }
        // A chat on the ChatGPT plan: where to see and change the plan's limit (OpenAI's guidelines).
        if let usage = cloud.chatgpt?.usageURL, cloud.choice(for: cloudChat)?.plan == true {
            menu.addItem(.separator())
            let manage = NSMenuItem(title: L("Gestisci l’utilizzo di ChatGPT…"), action: #selector(openCloudUsage(_:)), keyEquivalent: "")
            manage.target = self
            manage.representedObject = usage
            menu.addItem(manage)
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.height + 4), in: sender)
    }

    @objc private func openCloudUsage(_ sender: NSMenuItem) {
        if let url = sender.representedObject as? URL {
            NSWorkspace.shared.open(url)
        }
    }

    @objc private func chooseCloud(_ sender: NSMenuItem) {
        onChooseCloud?(sender.representedObject as? String)
    }

    @objc private func pauseDownloads(_ sender: Any?) {
        guard let downloads else { return }
        onPauseDownloads?(!downloads.canResume)
    }

    private func showProject(_ name: String?) {
        project.stringValue = name ?? ""
        folder.isHidden = name == nil
        project.isHidden = name == nil
        projectButton.isHidden = name == nil
    }

    @objc private func projectMenu(_ sender: NSButton) {
        onProject?(sender)
    }

    @objc private func details(_ sender: Any?) {
        onDetails?()
    }
}

/// The text of the status popover: engine, resident models, what is happening.
func statusDetails(_ status: [String: Any]?) -> String {
    guard let status else { return L("Il motore di Arc non risponde a questa richiesta di stato.") }
    var lines: [String] = []
    let reachable = (status["ollama"] as? [String: Any])?["reachable"] as? Bool ?? false
    lines.append(reachable ? L("Motore dei modelli: raggiungibile") : L("Motore dei modelli: non raggiungibile"))
    let resident = status["resident"] as? [[String: Any]] ?? []
    if resident.isEmpty {
        lines.append(L("In memoria: nessun modello"))
    } else {
        lines.append(L("In memoria:"))
        let catalog = DownloadsStatus(status: status)?.models ?? []
        for model in resident {
            let role = model["role"] as? String ?? ""
            let id = model["model"] as? String ?? ""
            let row = catalog.first { $0.name == id }
            let title = row?.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            // A caller id can refer to several models. Without a title, keep only the role.
            lines.append(title.isEmpty || title == id || title == role ? "  \(role)" : "  \(role) (\(title))")
        }
    }
    if let activity = status["activity"] as? String, !activity.isEmpty { lines.append(activity) }
    return lines.joined(separator: "\n")
}

// MARK: - Sessions sidebar

private final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

final class SessionRowView: NSView {
    let row: SessionRow
    var onClick: ((SessionRow, Bool) -> Void)?
    /// Right click: Fissa, Archivia… (SessionsSidebarView.rowMenu).
    var onMenu: ((SessionRow) -> NSMenu?)?
    var selected = false { didSet { needsDisplay = true } }
    private(set) var hovered = false { didSet { needsDisplay = true } }

    init(row: SessionRow, mode: ViewMode, now: Date) {
        self.row = row
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let style = dotStyle(for: row.state)
        let dot = DotView(size: 7)
        dot.color = style.color
        dot.hollow = style.hollow
        dot.pulsing = style.pulsing
        let title = NSTextField(labelWithString: oneLine(row.title))
        title.font = EarendelLook.font(14, row.state == "unread" ? .semibold : .regular)
        title.textColor = SidebarPalette.text
        title.lineBreakMode = .byTruncatingTail
        title.maximumNumberOfLines = 1
        title.usesSingleLineMode = true
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let age = NSTextField(labelWithString: relativeAge(row.updatedAt, now: now))
        age.font = EarendelLook.font(12, .regular)
        age.textColor = SidebarPalette.secondary
        age.setContentCompressionResistancePriority(.required, for: .horizontal)
        [dot, title, age].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        var constraints = [
            dot.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            dot.centerYAnchor.constraint(equalTo: title.centerYAnchor),
            title.leadingAnchor.constraint(equalTo: dot.trailingAnchor, constant: 10),
            title.topAnchor.constraint(equalTo: topAnchor, constant: EarendelLook.rowPadding),
            age.leadingAnchor.constraint(greaterThanOrEqualTo: title.trailingAnchor, constant: 8),
            age.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -20),
            age.firstBaselineAnchor.constraint(equalTo: title.firstBaselineAnchor),
        ]
        if mode == .advanced, let project = row.project {
            let label = NSTextField(labelWithString: project)
            label.font = .systemFont(ofSize: 12)
            label.textColor = SidebarPalette.secondary
            label.lineBreakMode = .byTruncatingTail
            label.translatesAutoresizingMaskIntoConstraints = false
            addSubview(label)
            constraints += [
                label.leadingAnchor.constraint(equalTo: title.leadingAnchor),
                label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -20),
                label.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 1),
                label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -EarendelLook.rowPadding),
            ]
        } else {
            constraints.append(title.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -EarendelLook.rowPadding))
        }
        NSLayoutConstraint.activate(constraints)
        toolTip = [row.title, row.stateText].filter { !$0.isEmpty }.joined(separator: "\n")
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel([row.title, row.stateText].filter { !$0.isEmpty }.joined(separator: ", "))
    }

    required init?(coder: NSCoder) { nil }

    /// The fill's rectangle: the same 8 pt inset and radius as the sidebar's action row.
    var fillRect: NSRect { bounds.insetBy(dx: 8, dy: 1) }

    override func draw(_ dirtyRect: NSRect) {
        guard selected || hovered else { return }
        (selected ? SidebarPalette.selection : SidebarPalette.hover).setFill()
        NSBezierPath(roundedRect: fillRect, xRadius: 8, yRadius: 8).fill()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
    }

    /// The one row showing hover. Scrolling under a still pointer can bring a row its enter and never
    /// its exit (final28n: five rows lit at once); a new hover clears the old one, and a scroll checks
    /// where the pointer really is.
    private static weak var hoveredRow: SessionRowView?
    private var scrollObserver: NSObjectProtocol?

    override func mouseEntered(with event: NSEvent) {
        if let other = Self.hoveredRow, other !== self { other.hovered = false }
        Self.hoveredRow = self
        hovered = true
    }

    override func mouseExited(with event: NSEvent) { clearHover() }

    private func clearHover() {
        if Self.hoveredRow === self { Self.hoveredRow = nil }
        hovered = false
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        scrollObserver = nil
        if window == nil { clearHover() }
        guard let clip = enclosingScrollView?.contentView else { return }
        clip.postsBoundsChangedNotifications = true
        scrollObserver = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: .main) { [weak self] _ in
            guard let self, self.hovered, let window = self.window else { return }
            let pointer = self.convert(window.mouseLocationOutsideOfEventStream, from: nil)
            if !self.bounds.contains(pointer) { self.clearHover() }
        }
    }

    deinit {
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
    }

    override func mouseDown(with event: NSEvent) {
        onClick?(row, event.modifierFlags.contains(.shift))
    }

    override func accessibilityPerformPress() -> Bool {
        onClick?(row, false)
        return true
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        onMenu?(row)
    }
}

/// A section's label row: a click folds or unfolds its sessions.
private final class SectionHeaderView: NSStackView {
    var onToggle: (() -> Void)?

    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { onToggle?() }
    }

    override func accessibilityPerformPress() -> Bool {
        onToggle?()
        return onToggle != nil
    }
}

/// The hairline after a sidebar section label.
final class SectionRule: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 1).isActive = true
        setContentHuggingPriority(.defaultLow, for: .horizontal)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        SidebarPalette.rule.setFill()
        bounds.fill()
    }
}

/// A menu item that runs a closure (the filter menu and the rows' right-click menu).
final class FilterMenuItem: NSMenuItem {
    private let run: () -> Void

    init(title: String, run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(fire(_:)), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("not used") }

    @objc private func fire(_ sender: Any?) { run() }
}

/// Conversations with the host's state dot, pinned first, then by recency (design §3.2).
final class SessionsSidebarView: NSView {
    var onOpen: ((String) -> Void)?
    var onPin: ((String) -> Void)?
    var onNew: (() -> Void)?
    var onAgents: (() -> Void)?
    var onArtifacts: (() -> Void)?
    var onCapabilities: (() -> Void)?
    var onRoutines: (() -> Void)?
    var onMemory: (() -> Void)?
    var onTerminal: (() -> Void)?
    var onSettings: (() -> Void)?
    var onConnectors: (() -> Void)?
    /// Archivia or Ripristina (Open WebUI's archive toggles).
    var onArchive: ((String) -> Void)?
    /// Rinomina… and Elimina… (the window asks for the title, and asks before deleting).
    var onRename: ((SessionRow) -> Void)?
    var onDelete: ((SessionRow) -> Void)?
    /// Segna tutte come lette: the chats to mark.
    var onMarkRead: (([String]) -> Void)?
    /// The filter changed; the window fetches the archived sessions when they are to show.
    var onFilterChange: ((SessionFilter) -> Void)?
    /// The person stopped typing in the search field: the window asks the host to search the
    /// sessions' content and answers with `showContent`.
    var onSearch: ((String) -> Void)?
    /// Chats whose content has the search text (chat id → snippet), for `contentQuery`.
    private(set) var contentMatches: [String: String] = [:]
    private var contentQuery = ""
    private var searchPending: DispatchWorkItem?
    var mode: ViewMode = .simple { didSet { if mode != oldValue { rebuild() } } }
    /// The projects' readable names by folder (`/earendel/projects`), for the sections by project.
    var projectNames: [String: String] = [:] { didSet { if projectNames != oldValue { rebuild() } } }
    private(set) var rows: [SessionRow] = []
    /// Open WebUI's archived chats, shown last while the filter asks for them.
    private(set) var archived: [SessionRow] = []
    private(set) var filter = SessionFilter.load()
    /// The menu beside the search field: grouping, order, state, archived, fold, read.
    let filterButton = NSButton()
    private var defaults: UserDefaults = .standard
    private var available = true
    private var selectedChat: String?
    private let list = NSStackView()
    let newRow = SidebarActionRow(symbol: "square.and.pencil", title: L("Nuova sessione"), keys: ["⌘", "N"], prominent: true)
    /// Arc's job and its subagents (AgentsPanel.swift).
    let agentsRow = SidebarActionRow(symbol: "point.3.connected.trianglepath.dotted", title: L("Agenti"), keys: [])
    let artifactsRow = SidebarActionRow(symbol: "square.stack.3d.up", title: L("Artefatti"), keys: [])
    let capabilitiesRow = SidebarActionRow(symbol: "square.grid.2x2", title: L("Capacità"), keys: [])
    let routinesRow = SidebarActionRow(symbol: "clock.arrow.circlepath", title: L("Routine"), keys: [])
    /// The personal profile Arc keeps (MemoryPage.swift).
    let memoryRow = SidebarActionRow(symbol: "brain.head.profile", title: L("Memoria"), keys: [])
    /// What Arc did in every session, with its work in progress (TerminalPage.swift).
    let terminalRow = SidebarActionRow(symbol: "list.bullet.clipboard", title: L("Attività di Arc"), keys: [])
    /// At the bottom: the person's avatar and Impostazioni (SettingsWindow.swift).
    let settingsRow = SidebarActionRow(symbol: "gearshape", title: L("Impostazioni"), keys: ["⌘", ","])
    var avatars = AvatarPrefs() { didSet { showAvatars() } }
    private var avatarObserver: NSObjectProtocol?
    private var appearanceObserver: NSObjectProtocol?
    /// The theme's sidebar colour (SidebarPalette.background), hidden on Earendel's theme.
    let themeFill = SidebarFill()
    /// The services Arc reads from (ConnectorsPage.swift).
    let connectorsRow = SidebarActionRow(symbol: "link", title: L("Connettori"), keys: [])
    let search = SidebarSearchField(placeholder: L("Cerca…"))

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        let background = NSVisualEffectView()
        background.material = .sidebar
        background.blendingMode = .behindWindow
        background.translatesAutoresizingMaskIntoConstraints = false
        addSubview(background)
        // A theme other than Earendel's paints the sidebar its own colour over the material.
        themeFill.translatesAutoresizingMaskIntoConstraints = false
        themeFill.isHidden = EarendelLook.theme == .earendel
        addSubview(themeFill)

        newRow.target = self
        newRow.action = #selector(newChat(_:))
        agentsRow.target = self
        agentsRow.action = #selector(showAgents(_:))
        artifactsRow.target = self
        artifactsRow.action = #selector(showArtifacts(_:))
        capabilitiesRow.target = self
        capabilitiesRow.action = #selector(openCapabilities(_:))
        routinesRow.target = self
        routinesRow.action = #selector(openRoutines(_:))
        memoryRow.target = self
        memoryRow.action = #selector(openMemory(_:))
        terminalRow.target = self
        terminalRow.action = #selector(openTerminal(_:))
        settingsRow.target = self
        settingsRow.action = #selector(openSettings(_:))
        connectorsRow.target = self
        connectorsRow.action = #selector(openConnectors(_:))
        search.onChange = { [weak self] text in self?.searchChanged(text) }
        filterButton.image = NSImage(systemSymbolName: "line.3.horizontal.decrease", accessibilityDescription: nil)
        filterButton.symbolConfiguration = .init(pointSize: 13, weight: .medium)
        filterButton.isBordered = false
        filterButton.imagePosition = .imageOnly
        filterButton.target = self
        filterButton.action = #selector(showFilterMenu(_:))
        filterButton.setAccessibilityLabel(L("Raggruppa e filtra le sessioni"))
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 0
        list.distribution = .fill
        list.translatesAutoresizingMaskIntoConstraints = false
        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(list)
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = document
        let separator = NSBox()
        separator.boxType = .separator
        // The action rows in one column, 2 pt apart: the primary action first, then the places. A new
        // place is one more arranged view here.
        let actions = NSStackView(views: [newRow, agentsRow, artifactsRow, capabilitiesRow, routinesRow, memoryRow, terminalRow, connectorsRow])
        actions.orientation = .vertical
        actions.alignment = .width
        actions.distribution = .fill
        actions.spacing = 2
        actions.setHuggingPriority(.defaultHigh - 1, for: .vertical)
        let footerRule = NSBox()
        footerRule.boxType = .separator
        [actions, search, filterButton, scroll, footerRule, settingsRow, separator].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        NSLayoutConstraint.activate([
            background.topAnchor.constraint(equalTo: topAnchor),
            background.bottomAnchor.constraint(equalTo: bottomAnchor),
            background.leadingAnchor.constraint(equalTo: leadingAnchor),
            background.trailingAnchor.constraint(equalTo: trailingAnchor),
            themeFill.topAnchor.constraint(equalTo: topAnchor),
            themeFill.bottomAnchor.constraint(equalTo: bottomAnchor),
            themeFill.leadingAnchor.constraint(equalTo: leadingAnchor),
            themeFill.trailingAnchor.constraint(equalTo: trailingAnchor),
            actions.topAnchor.constraint(equalTo: safeAreaLayoutGuide.topAnchor, constant: 8),
            actions.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            actions.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            search.topAnchor.constraint(equalTo: actions.bottomAnchor, constant: 8),
            search.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            search.trailingAnchor.constraint(equalTo: filterButton.leadingAnchor, constant: -4),
            filterButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            filterButton.centerYAnchor.constraint(equalTo: search.centerYAnchor),
            filterButton.widthAnchor.constraint(equalToConstant: 28),
            filterButton.heightAnchor.constraint(equalToConstant: 28),
            scroll.topAnchor.constraint(equalTo: search.bottomAnchor, constant: 8),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: footerRule.topAnchor),
            footerRule.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            footerRule.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            settingsRow.topAnchor.constraint(equalTo: footerRule.bottomAnchor, constant: 6),
            settingsRow.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            settingsRow.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            settingsRow.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -8),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            list.topAnchor.constraint(equalTo: document.topAnchor),
            list.leadingAnchor.constraint(equalTo: document.leadingAnchor),
            list.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            list.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -8),
            separator.topAnchor.constraint(equalTo: topAnchor),
            separator.bottomAnchor.constraint(equalTo: bottomAnchor),
            separator.trailingAnchor.constraint(equalTo: trailingAnchor),
            separator.widthAnchor.constraint(equalToConstant: 1),
        ])
        showAvatars()
        avatarObserver = NotificationCenter.default.addObserver(forName: AvatarPrefs.changed, object: nil, queue: .main) { [weak self] _ in
            self?.showAvatars()
        }
        // Impostazioni › Aspetto: the rows again, in the new type and density.
        appearanceObserver = NotificationCenter.default.addObserver(forName: EarendelLook.changed, object: nil, queue: .main) { [weak self] _ in
            self?.themeFill.isHidden = EarendelLook.theme == .earendel
            self?.themeFill.needsDisplay = true
            self?.rebuild()
        }
        describeFilter()
        rebuild()
    }

    /// For checks: the filter read from and saved to `defaults`.
    func useDefaults(_ defaults: UserDefaults) {
        self.defaults = defaults
        filter = SessionFilter.load(defaults)
        describeFilter()
        rebuild()
    }

    required init?(coder: NSCoder) { nil }

    deinit {
        if let avatarObserver { NotificationCenter.default.removeObserver(avatarObserver) }
    }

    /// Arc's avatar on Agenti (its job and helpers), the person's on Impostazioni. Only the image
    /// changes: the row keeps its 20 pt icon box and symbol configuration (SidebarCheck), which an
    /// avatar, not a template image, ignores.
    func showAvatars() {
        for (row, image) in [(agentsRow, AvatarArt.arc(avatars.arc, side: 20)), (settingsRow, AvatarArt.person(avatars, side: 20))] {
            image.isTemplate = false
            row.icon.image = image
        }
        agentsRow.icon.setAccessibilityLabel(L("Avatar di Arc"))
        settingsRow.icon.setAccessibilityLabel(L("Il tuo avatar"))
        settingsRow.owner = avatars.name
    }

    func show(rows: [SessionRow]?) {
        let next = rows ?? []
        let nowAvailable = rows != nil
        guard next != self.rows || nowAvailable != available else { return }
        self.rows = next
        available = nowAvailable
        rebuild()
    }

    /// The host's content matches for `query`; an answer for text no longer in the field is dropped.
    func showContent(_ matches: [String: String], for query: String) {
        guard query == search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines), matches != contentMatches || query != contentQuery else { return }
        contentMatches = matches
        contentQuery = query
        rebuild()
    }

    private func searchChanged(_ text: String) {
        let query = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if query != contentQuery {
            contentMatches = [:]
            contentQuery = ""
        }
        rebuild()
        searchPending?.cancel()
        guard !query.isEmpty else { return }
        let ask = DispatchWorkItem { [weak self] in self?.onSearch?(query) }
        searchPending = ask
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: ask)
    }

    func show(archived rows: [SessionRow]) {
        guard rows != archived else { return }
        archived = rows
        if filter.showArchived { rebuild() }
    }

    /// Changes the filter, saves it and redraws the list.
    func apply(_ next: SessionFilter) {
        let changed = next != filter
        filter = next
        filter.save(defaults)
        describeFilter()
        if changed { rebuild() }
        onFilterChange?(filter)
    }

    /// The section titles the list shows now, for Comprimi tutto.
    var sectionTitles: [String] {
        sessionSections(rows, now: Date(), filter: search.stringValue, options: filter, archived: archived, projectNames: projectNames).map(\.title)
    }

    private func describeFilter() {
        filterButton.contentTintColor = filter.isCustom ? EarendelPalette.accent : SidebarPalette.quiet
        filterButton.toolTip = filter.isCustom ? L("Raggruppa e filtra le sessioni (filtro attivo)") : L("Raggruppa e filtra le sessioni")
    }

    /// The menu, built each time from the current filter.
    func filterMenu() -> NSMenu {
        let menu = NSMenu()
        func submenu(_ title: String, current: String, _ items: [(title: String, apply: (inout SessionFilter) -> Void, on: Bool)]) {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let sub = NSMenu()
            for entry in items {
                let choice = FilterMenuItem(title: entry.title) { [weak self] in
                    guard let self else { return }
                    var next = self.filter
                    entry.apply(&next)
                    self.apply(next)
                }
                choice.state = entry.on ? .on : .off
                sub.addItem(choice)
            }
            item.submenu = sub
            let detail = NSMutableAttributedString(string: title)
            detail.append(NSAttributedString(string: "  " + current, attributes: [.foregroundColor: NSColor.secondaryLabelColor]))
            item.attributedTitle = detail
            menu.addItem(item)
        }
        submenu(L("Raggruppa"), current: filter.grouping.title, SessionGrouping.allCases.map { value in
            (value.title, { $0.grouping = value }, filter.grouping == value) })
        submenu(L("Ordina"), current: filter.order.title, SessionOrder.allCases.map { value in
            (value.title, { $0.order = value }, filter.order == value) })
        submenu(L("Stato"), current: filter.state.title, SessionStateFilter.allCases.map { value in
            (value.title, { $0.state = value }, filter.state == value) })
        let archivedItem = FilterMenuItem(title: L("Mostra le archiviate")) { [weak self] in
            guard let self else { return }
            var next = self.filter
            next.showArchived.toggle()
            self.apply(next)
        }
        archivedItem.state = filter.showArchived ? .on : .off
        menu.addItem(archivedItem)
        menu.addItem(.separator())
        let titles = sectionTitles
        let allFolded = !titles.isEmpty && titles.allSatisfy(filter.collapsed.contains)
        menu.addItem(FilterMenuItem(title: allFolded ? L("Espandi tutto") : L("Comprimi tutto")) { [weak self] in
            guard let self else { return }
            var next = self.filter
            next.collapsed = allFolded ? [] : Set(self.sectionTitles)
            self.apply(next)
        })
        let unread = unreadSessions(rows)
        let read = FilterMenuItem(title: L("Segna tutte come lette")) { [weak self] in self?.onMarkRead?(unread) }
        read.isEnabled = !unread.isEmpty
        menu.addItem(read)
        if filter.isCustom {
            menu.addItem(.separator())
            menu.addItem(FilterMenuItem(title: L("Ripristina i filtri")) { [weak self] in
                guard let self else { return }
                var next = SessionFilter()
                next.collapsed = self.filter.collapsed
                self.apply(next)
            })
        }
        menu.autoenablesItems = false
        return menu
    }

    @objc private func showFilterMenu(_ sender: NSButton) {
        filterMenu().popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.height + 4), in: sender)
    }

    /// A row's right-click menu.
    private func rowMenu(_ row: SessionRow, archived: Bool) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        menu.addItem(FilterMenuItem(title: L("Apri")) { [weak self] in self?.onOpen?(row.chatID) })
        if !archived {
            menu.addItem(FilterMenuItem(title: row.pinned ? L("Togli dalle fissate") : L("Fissa in alto")) { [weak self] in self?.onPin?(row.chatID) })
        }
        menu.addItem(FilterMenuItem(title: archived ? L("Ripristina dall’archivio") : L("Archivia")) { [weak self] in self?.onArchive?(row.chatID) })
        menu.addItem(FilterMenuItem(title: L("Rinomina…")) { [weak self] in self?.onRename?(row) })
        menu.addItem(.separator())
        let delete = FilterMenuItem(title: L("Elimina…")) { [weak self] in self?.onDelete?(row) }
        delete.attributedTitle = NSAttributedString(string: L("Elimina…"), attributes: [.foregroundColor: NSColor.systemRed])
        menu.addItem(delete)
        return menu
    }

    private func toggleSection(_ title: String) {
        var next = filter
        if next.collapsed.contains(title) { next.collapsed.remove(title) } else { next.collapsed.insert(title) }
        apply(next)
    }

    func select(_ chat: String?) {
        selectedChat = chat
        for case let view as SessionRowView in list.arrangedSubviews {
            view.selected = view.row.chatID == chat
        }
    }

    @objc private func newChat(_ sender: Any?) {
        onNew?()
    }

    @objc private func showAgents(_ sender: Any?) {
        onAgents?()
    }

    @objc private func showArtifacts(_ sender: Any?) {
        onArtifacts?()
    }

    @objc private func openCapabilities(_ sender: Any?) {
        onCapabilities?()
    }

    @objc private func openRoutines(_ sender: Any?) {
        onRoutines?()
    }

    @objc private func openMemory(_ sender: Any?) {
        onMemory?()
    }

    @objc private func openTerminal(_ sender: Any?) {
        onTerminal?()
    }

    @objc private func openSettings(_ sender: Any?) {
        onSettings?()
    }

    @objc private func openConnectors(_ sender: Any?) {
        onConnectors?()
    }

    /// A section's title for VoiceOver: a project's readable name as it is, the others in sentence
    /// case («Ultimi 7 giorni»). `capitalized` turned «main.py e altri 4» into «Main.Py E Altri 4».
    private func spokenSection(_ title: String) -> String {
        if let name = projectNames.values.first(where: { $0.uppercased() == title }) { return name }
        return title.prefix(1) + title.dropFirst().lowercased()
    }

    private func rebuild() {
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        guard available else {
            add(hint(L("Elenco non disponibile con questo motore.")))
            return
        }
        let now = Date()
        let sections = sessionSections(rows, now: now, filter: search.stringValue, options: filter, archived: archived, content: contentMatches,
                                       projectNames: projectNames)
        for (index, section) in sections.enumerated() {
            let header = SectionHeaderView()
            let folded = filter.collapsed.contains(section.title)
            header.orientation = .horizontal
            header.spacing = 6
            header.edgeInsets = NSEdgeInsets(top: index == 0 ? 10 : 18, left: 18, bottom: 6, right: 18)
            let ring = ParticleRing()
            header.addArrangedSubview(ring)
            let label = smallCaps(section.title, color: EarendelPalette.accent)
            label.setContentHuggingPriority(.required, for: .horizontal)
            header.addArrangedSubview(label)
            // A faint rule runs from the label to the edge.
            header.distribution = .fill
            header.alignment = .centerY
            header.setHuggingPriority(.defaultHigh - 1, for: .vertical)
            header.setCustomSpacing(8, after: label)
            let rule = SectionRule()
            header.addArrangedSubview(rule)
            rule.centerYAnchor.constraint(equalTo: label.centerYAnchor).isActive = true
            ring.centerYAnchor.constraint(equalTo: label.centerYAnchor).isActive = true
            // Folded: a chevron and how many sessions it holds.
            let fold = NSImageView(image: NSImage(systemSymbolName: folded ? "chevron.right" : "chevron.down", accessibilityDescription: nil) ?? NSImage())
            fold.symbolConfiguration = .init(pointSize: 9, weight: .semibold)
            fold.contentTintColor = SidebarPalette.quiet
            if folded, !section.rows.isEmpty {
                let count = smallCaps("\(section.rows.count)", color: SidebarPalette.quiet)
                header.addArrangedSubview(count)
            }
            header.addArrangedSubview(fold)
            header.onToggle = { [weak self] in self?.toggleSection(section.title) }
            header.setAccessibilityElement(true)
            header.setAccessibilityRole(.button)
            header.setAccessibilityLabel(spokenSection(section.title) + (folded ? L(", compressa") : L(", espansa")))
            add(header)
            if folded { continue }
            let isArchive = section.title == L("ARCHIVIATE") && index == sections.count - 1 && filter.showArchived
            if section.rows.isEmpty, section.title == L("FISSATE") {
                add(hint(search.stringValue.isEmpty && filter.state == .all
                         ? L("Tieni premuto ⇧ e fai clic su una sessione per fissarla, o usa il menu del clic destro.")
                         : L("Nessuna sessione fissata trovata.")))
            } else if section.rows.isEmpty, isArchive {
                add(hint(L("Nessuna sessione archiviata.")))
            }
            for row in section.rows {
                let view = SessionRowView(row: row, mode: mode, now: now)
                view.selected = row.chatID == selectedChat
                if let snippet = contentMatches[row.chatID], !snippet.isEmpty {
                    // Found in what was said: the passage shows on hover and is read aloud.
                    view.toolTip = [row.title, snippet].joined(separator: "\n")
                    view.setAccessibilityHelp(snippet)
                }
                view.onClick = { [weak self] row, shift in
                    if shift, !isArchive { self?.onPin?(row.chatID) } else { self?.onOpen?(row.chatID) }
                }
                view.onMenu = { [weak self] row in self?.rowMenu(row, archived: isArchive) }
                add(view)
            }
        }
        if rows.isEmpty {
            add(hint(L("Nessuna sessione. Scrivi un messaggio per iniziare.")))
        } else if sections.allSatisfy({ $0.rows.isEmpty }) {
            add(hint(filter.state == .all ? L("Nessuna sessione trovata.") : L("Nessuna sessione con questo stato.")))
        }
    }

    private func add(_ view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        list.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: list.widthAnchor).isActive = true
    }

    private func hint(_ text: String) -> NSView {
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = .systemFont(ofSize: 12)
        label.textColor = .tertiaryLabelColor
        let box = NSStackView(views: [label])
        box.edgeInsets = NSEdgeInsets(top: 2, left: 33, bottom: 6, right: 18)
        return box
    }
}

// MARK: - Title bar: session tabs and the panel toggle

/// One session's tab: its state dot, its title, a close button while hovered or shown. A click
/// shows it; the shown tab is underlined in the accent.
final class SessionTabView: NSView {
    let title = NSTextField(labelWithString: "")
    let close = NSButton()
    private let dot = DotView(size: 6)
    var onSelect: (() -> Void)?
    var onClose: (() -> Void)?
    var active = false { didSet { restyle() } }
    /// False for a tab that cannot close (the panel's Arc tab).
    var closable = true { didSet { restyle() } }
    private var hovered = false { didSet { restyle() } }

    /// The dot's or the icon's width, for the bar's title-fitted widths.
    let markWidth: CGFloat
    private(set) lazy var fullTitleWidth = ceil(title.intrinsicContentSize.width)

    init(title text: String, state: String, symbol: String? = nil) {
        markWidth = symbol == nil ? 6 : 14
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let style = dotStyle(for: state)
        dot.color = style.color
        dot.hollow = style.hollow
        dot.pulsing = style.pulsing
        title.stringValue = oneLine(text)
        title.font = .systemFont(ofSize: 12, weight: .medium)
        title.lineBreakMode = .byTruncatingTail
        title.maximumNumberOfLines = 1
        title.usesSingleLineMode = true
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: L("Chiudi la tab"))
        close.symbolConfiguration = .init(pointSize: 9, weight: .semibold)
        close.isBordered = false
        close.imagePosition = .imageOnly
        close.contentTintColor = SidebarPalette.quiet
        close.toolTip = L("Chiudi la tab")
        close.target = self
        close.action = #selector(closePressed(_:))
        // A section's icon stands where a session's state dot does.
        let mark: NSView
        if let symbol {
            let icon = NSImageView(image: NSImage(systemSymbolName: symbol, accessibilityDescription: nil) ?? NSImage())
            icon.symbolConfiguration = .init(pointSize: 11, weight: .regular)
            icon.contentTintColor = SidebarPalette.quiet
            icon.widthAnchor.constraint(equalToConstant: markWidth).isActive = true
            mark = icon
        } else {
            mark = dot
        }
        [mark, title, close].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        NSLayoutConstraint.activate([
            mark.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            mark.centerYAnchor.constraint(equalTo: centerYAnchor),
            title.leadingAnchor.constraint(equalTo: mark.trailingAnchor, constant: 7),
            title.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.leadingAnchor.constraint(equalTo: title.trailingAnchor, constant: 4),
            close.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            close.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.widthAnchor.constraint(equalToConstant: 16),
            close.heightAnchor.constraint(equalToConstant: 16),
        ])
        toolTip = text
        setAccessibilityElement(true)
        setAccessibilityRole(.radioButton)
        setAccessibilityLabel(text)
        restyle()
    }

    required init?(coder: NSCoder) { nil }

    private func restyle() {
        title.textColor = active ? .labelColor : .secondaryLabelColor
        close.isHidden = !closable || !(active || hovered)
        setAccessibilityValue(active ? 1 : 0)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        if hovered && !active {
            SidebarPalette.hover.setFill()
            NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 3), xRadius: 6, yRadius: 6).fill()
        }
        if active {
            EarendelPalette.accent.setFill()
            NSRect(x: 8, y: 0, width: bounds.width - 16, height: 2).fill()
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { hovered = true }
    override func mouseExited(with event: NSEvent) { hovered = false }

    /// The whole tab answers a click, except its close button.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        return hit === close || hit.isDescendant(of: close) ? hit : self
    }

    override func mouseDown(with event: NSEvent) {
        // The middle of a tab moves nothing: a click shows it.
    }

    override func mouseUp(with event: NSEvent) {
        guard bounds.contains(convert(event.locationInWindow, from: nil)) else { return }
        onSelect?()
    }

    override func otherMouseUp(with event: NSEvent) {
        // The middle button closes a tab, as in a browser.
        if event.buttonNumber == 2 { onClose?() }
    }

    /// Right click: the session's menu (Rinomina, Elimina, Chiudi), from the bar.
    var onMenu: (() -> NSMenu?)?
    override func menu(for event: NSEvent) -> NSMenu? { onMenu?() }

    override func accessibilityPerformPress() -> Bool {
        onSelect?()
        return true
    }

    @objc private func closePressed(_ sender: Any?) { onClose?() }
}

/// The open sessions as tabs in the title bar above the chat, then "+" for a new one (⌘N). The
/// sidebar keeps the full list; the tabs are the few the person is working in. Empty parts of the
/// bar still move the window (hit testing passes through to the drag strip).
final class SessionTabsBar: NSView, TitlebarControl {
    struct Tab: Equatable {
        var title: String
        var state: String
        /// False for a tab that cannot close (the terminal's Comandi di Arc).
        var closable = true
        /// An SF Symbol in place of the state dot (the side panel's sections).
        var symbol: String? = nil
        var compactTitle: String? = nil
    }

    var onSelect: ((Int) -> Void)?
    var onClose: ((Int) -> Void)?
    var onNew: (() -> Void)?
    /// A tab's right-click menu, by index (the session tabs: Rinomina, Elimina, Chiudi).
    var onMenu: ((Int) -> NSMenu?)?
    let newTab = NSButton()
    private(set) var tabViews: [SessionTabView] = []
    private(set) var shown: (tabs: [Tab], active: Int) = ([], -1)
    static let maxTab: CGFloat = 200
    static let minTab: CGFloat = 84
    var maxTab = SessionTabsBar.maxTab
    var minTab = SessionTabsBar.minTab
    var closeShortcut = "" {
        didSet { tabViews.forEach { $0.close.toolTip = shortcutHelp(L("Chiudi la tab"), closeShortcut) } }
    }
    /// Each tab as wide as its title (within min and max) instead of an equal share: the terminal's
    /// tabs, whose titles differ ("Comandi di Arc", "zsh 1").
    var fitsTitles = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.masksToBounds = true
        newTab.image = NSImage(systemSymbolName: "plus", accessibilityDescription: L("Nuova sessione"))
        newTab.symbolConfiguration = .init(pointSize: 12, weight: .regular)
        newTab.isBordered = false
        newTab.imagePosition = .imageOnly
        newTab.contentTintColor = SidebarPalette.quiet
        newTab.toolTip = L("Nuova sessione")
        newTab.target = self
        newTab.action = #selector(newPressed(_:))
        addSubview(newTab)
        setAccessibilityElement(true)
        setAccessibilityRole(.tabGroup)
        setAccessibilityLabel(L("Sessioni aperte"))
    }

    required init?(coder: NSCoder) { nil }

    func show(_ tabs: [Tab], active: Int) {
        guard tabs != shown.tabs || active != shown.active else { return }
        if tabs != shown.tabs {
            tabViews.forEach { $0.removeFromSuperview() }
            tabViews = tabs.enumerated().map { index, tab in
                let view = SessionTabView(title: tab.title, state: tab.state, symbol: tab.symbol)
                view.closable = tab.closable
                view.close.toolTip = shortcutHelp(L("Chiudi la tab"), closeShortcut)
                view.translatesAutoresizingMaskIntoConstraints = true
                view.onSelect = { [weak self] in self?.onSelect?(index) }
                view.onClose = { [weak self] in self?.onClose?(index) }
                view.onMenu = { [weak self] in self?.onMenu?(index) }
                view.setAccessibilityHelp(L("Tab \(index + 1) di \(tabs.count)"))
                addSubview(view)
                return view
            }
        }
        shown = (tabs, active)
        for (index, view) in tabViews.enumerated() { view.active = index == active }
        needsLayout = true
    }

    /// Tabs share the width between their minimum and maximum; when even the minimum is too wide
    /// the row slides so the shown tab stays in sight.
    override func layout() {
        super.layout()
        let plus: CGFloat = 28
        let widths = tabWidths(room: bounds.width - plus)
        let total = widths.reduce(0, +)
        var offset: CGFloat = 0
        if total + plus > bounds.width, shown.active >= 0, shown.active < widths.count {
            let right = widths[...shown.active].reduce(0, +) + plus
            offset = min(0, bounds.width - right)
        }
        var x = offset
        for (index, view) in tabViews.enumerated() {
            view.frame = NSRect(x: x, y: 0, width: widths[index], height: bounds.height)
            x += widths[index]
            // A tab slid out of sight is hidden, not just clipped: nothing of it reaches the lights.
            view.isHidden = view.frame.minX < -0.5 || view.frame.maxX > bounds.width - plus + 0.5
        }
        newTab.frame = NSRect(x: min(offset + total, bounds.width - plus), y: 0, width: plus, height: bounds.height)
    }

    /// Each tab's width: an equal share, or (fitsTitles) its title's, both within min and max;
    /// when they do not fit `room` they shrink together, never below the minimum.
    func tabWidths(room: CGFloat) -> [CGFloat] {
        guard !tabViews.isEmpty else { return [] }
        guard fitsTitles else {
            let width = min(maxTab, max(minTab, room / CGFloat(tabViews.count)))
            return Array(repeating: width, count: tabViews.count)
        }
        // Panel section names are fixed UI labels. Slide whole tabs instead of squeezing
        // every label to an ellipsis. Use the shorter activity label only in a narrow strip.
        if shown.tabs.allSatisfy({ $0.symbol != nil }) {
            return zip(shown.tabs, tabViews).map { tab, view in
                let padding = 10 + view.markWidth + 7 + 4 + 16 + 6
                let text = view.fullTitleWidth + padding > room ? tab.compactTitle ?? tab.title : tab.title
                if view.title.stringValue != text { view.title.stringValue = text }
                return min(max(0, room), max(minTab, ceil(view.title.intrinsicContentSize.width) + padding))
            }
        }
        // Dot, gaps and the close button around the title (SessionTabView's layout).
        let wanted = tabViews.map { min(maxTab, max(minTab, ceil($0.title.intrinsicContentSize.width) + 10 + $0.markWidth + 7 + 4 + 16 + 6)) }
        let total = wanted.reduce(0, +)
        guard total > room, total > 0 else { return wanted }
        return wanted.map { max(minTab, floor($0 * room / total)) }
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }

    @objc private func newPressed(_ sender: Any?) { onNew?() }
}

/// The three buttons at the title bar's right end: the sessions column (⌃⌘S), the bottom section
/// with the terminals (⌃⌘T) and the side panel (⌥⌘B). Each is tinted with the accent while what it
/// toggles is shown; the tooltip names the action and its keys. c685963c had replaced them with a
/// single «+» menu, and the founder could no longer show or hide the three parts (2026-11-30).
final class PanelToggleButton: NSButton, TitlebarControl {
    enum Kind { case sessions, bottom, panel }

    let kind: Kind
    var shortcut: String { didSet { describe() } }
    var shown = false { didSet { describe() } }

    static func symbol(_ kind: Kind) -> String {
        switch kind {
        case .sessions: return "sidebar.left"
        case .bottom: return "rectangle.bottomhalf.inset.filled"
        case .panel: return "sidebar.right"
        }
    }

    init(_ kind: Kind) {
        self.kind = kind
        switch kind {
        case .sessions: shortcut = "⌃⌘S"
        case .bottom: shortcut = "⌃⌘T"
        case .panel: shortcut = "⌥⌘B"
        }
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        image = NSImage(systemSymbolName: Self.symbol(kind), accessibilityDescription: nil)
        symbolConfiguration = .init(pointSize: 14, weight: .regular)
        imagePosition = .imageOnly
        isBordered = false
        setButtonType(.momentaryChange)
        describe()
    }

    required init?(coder: NSCoder) { nil }

    static func title(shown: Bool) -> String { shown ? L("Nascondi il pannello laterale") : L("Mostra il pannello laterale") }

    static func bottomTitle(shown: Bool) -> String { shown ? L("Nascondi il terminale") : L("Mostra il terminale") }

    private func describe() {
        let title: String
        switch kind {
        case .sessions: title = SidebarToggleButton.title(shown: shown)
        case .bottom: title = Self.bottomTitle(shown: shown)
        case .panel: title = Self.title(shown: shown)
        }
        toolTip = shortcutHelp(title, shortcut)
        setAccessibilityLabel(title)
        contentTintColor = shown ? EarendelPalette.accent : SidebarPalette.quiet
    }
}

/// The edge between two columns: drag it to resize them (the cursor says so), double-click it to
/// go back to the default width. Draws nothing: the columns draw their own separators.
final class PaneDivider: NSView {
    /// The pointer's x (or, for a horizontal edge, y) in the superview's coordinates, while dragging.
    var onDrag: ((CGFloat) -> Void)?
    /// A horizontal edge, dragged up and down (the bottom terminal's top).
    var horizontal = false
    var onEnd: (() -> Void)?
    var onReset: (() -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.splitter)
    }

    required init?(coder: NSCoder) { nil }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: horizontal ? .resizeUpDown : .resizeLeftRight)
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 {
            onReset?()
            return
        }
        while let next = window?.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]) {
            if let parent = superview {
                let point = parent.convert(next.locationInWindow, from: nil)
                onDrag?(horizontal ? point.y : point.x)
            }
            if next.type == .leftMouseUp { break }
        }
        onEnd?()
    }
}

/// The work window's columns: sessions | chat | project panel, over the status bar (design §3.1).
/// The window has no visible title bar (WindowChrome): the sidebar and the panel run to the top
/// edge and keep their controls below the title bar; the chat page starts below it, so the web
/// content never sits under the traffic lights. In the bar: the sidebar toggle, the session tabs
/// above the chat and the panel toggle at the right end. The two inner edges drag; the widths are
/// saved (PaneWidths) and refitted when the window changes size.
final class WorkspaceLayout {
    let chatAtEdge: NSLayoutConstraint
    /// The clipping strip's width: the sidebar's width while shown, 0 while hidden.
    let sidebarWidth: NSLayoutConstraint
    /// The sidebar's own width (it slides out of the strip instead of squeezing).
    let sidebarInner: NSLayoutConstraint
    let rightWidth: NSLayoutConstraint
    /// The open panel is never narrower than its minimum, whatever its content hugs or the chat's
    /// content asks (above every content priority, below required): live 2026-12-01 a separator's
    /// hug held it at 67 pt. When the window cannot fit it, it covers the chat (chatAtEdge's constant).
    let panelFloor: NSLayoutConstraint
    /// sidebar.left in the title bar, beside the traffic lights (alignToggle places it).
    let toggle: SidebarToggleButton
    let toggleLeading: NSLayoutConstraint
    let panelToggle = PanelToggleButton(.panel)
    /// Left of the panel toggle: the bottom section (⌃⌘T) and the sessions column (⌃⌘S).
    let bottomToggle = PanelToggleButton(.bottom)
    let sessionsToggle = PanelToggleButton(.sessions)
    /// The side panel over the whole width beside the sessions (the panel's expand button); the
    /// chat steps aside until it is pressed again or the panel closes.
    var panelExpanded = false { didSet { if panelExpanded != oldValue { refit(); onPanelExpanded?(panelExpanded) } } }
    /// The panel's expand button follows (a drag of the edge ends the expanded panel).
    var onPanelExpanded: ((Bool) -> Void)?
    weak var chatView: NSView?
    private var hidingChat = false
    /// The chat's trailing edge at the window's edge, active while the panel is closed: a hidden
    /// panel keeps its content's minimum width (89 pt on d3769b0d), so the chat must not end at it.
    var chatToEnd: NSLayoutConstraint!
    private var chatToPreview: NSLayoutConstraint?

    /// A preview temporarily owns the chat's trailing edge, including during window resizes.
    func showFilePreview(beside edge: NSLayoutConstraint?) {
        chatToPreview?.isActive = false
        chatToPreview = edge
        refit()
    }
    let tabs = SessionTabsBar(frame: .zero)
    let sidebarEdge = PaneDivider(frame: .zero)
    let panelEdge = PaneDivider(frame: .zero)
    /// The bottom terminal's strip, across the window above the status bar (layout Sviluppo): the
    /// window puts the terminals in it (TerminalDockView), and its top edge drags its height.
    let deck = TerminalDeck(frame: .zero)
    let deckEdge = PaneDivider(frame: .zero)
    var deckHeight: NSLayoutConstraint!
    private(set) var deckShown = false
    /// The default sidebar width (PaneWidths.sidebarDefault).
    static let sidebarWidth: CGFloat = 260
    let widths: PaneWidths
    private(set) var sidebarShown = false
    private(set) var panelShown = false
    private weak var root: NSView?
    private weak var sidebar: NSView?
    private weak var panel: NSView?

    init(chatAtEdge: NSLayoutConstraint, sidebarWidth: NSLayoutConstraint, sidebarInner: NSLayoutConstraint, rightWidth: NSLayoutConstraint,
         toggle: SidebarToggleButton, toggleLeading: NSLayoutConstraint, widths: PaneWidths, root: NSView, sidebar: NSView, panel: NSView) {
        self.chatAtEdge = chatAtEdge
        self.sidebarWidth = sidebarWidth
        self.sidebarInner = sidebarInner
        self.rightWidth = rightWidth
        panelFloor = panel.widthAnchor.constraint(greaterThanOrEqualToConstant: CGFloat(PaneWidths.panelRange.lowerBound))
        panelFloor.priority = .init(999)
        self.toggle = toggle
        self.toggleLeading = toggleLeading
        self.widths = widths
        self.root = root
        self.sidebar = sidebar
        self.panel = panel
        sidebarEdge.onDrag = { [weak self] x in
            guard let self, let root = self.root else { return }
            self.widths.sidebar = PaneWidths.dragSidebar(to: Double(x), panel: self.panelShown ? Double(self.rightWidth.constant) : 0,
                                                          window: Double(root.bounds.width))
            self.refit()
        }
        sidebarEdge.onReset = { [weak self] in self?.widths.sidebar = PaneWidths.sidebarDefault; self?.refit() }
        panelEdge.onDrag = { [weak self] x in
            guard let self, let root = self.root else { return }
            self.panelExpanded = false
            self.widths.panel = PaneWidths.dragPanel(to: Double(root.bounds.width - x), sidebar: self.sidebarShown ? Double(self.sidebarWidth.constant) : 0,
                                                      window: Double(root.bounds.width))
            self.refit()
        }
        panelEdge.onReset = { [weak self] in self?.widths.panel = PaneWidths.panelDefault; self?.refit() }
        deckEdge.horizontal = true
        deckEdge.setAccessibilityLabel(L("Bordo del terminale"))
        deckEdge.onDrag = { [weak self] y in
            guard let self else { return }
            // y from the window's bottom: the terminal's top minus the status bar under it.
            self.widths.terminal = PaneWidths.dragTerminal(to: Double(y - 24), room: self.contentHeight)
            self.refit()
        }
        deckEdge.onReset = { [weak self] in self?.widths.terminal = PaneWidths.terminalDefault; self?.refit() }
        sidebarEdge.setAccessibilityLabel(L("Bordo della barra laterale"))
        panelEdge.setAccessibilityLabel(L("Bordo del pannello file e terminale"))
    }

    /// Puts the toggle 8 pt after the zoom button, once the window holds the root view.
    func alignToggle(in window: NSWindow) {
        guard let zoom = window.standardWindowButton(.zoomButton), let root = toggle.superview else { return }
        toggleLeading.constant = zoom.convert(zoom.bounds, to: root).maxX + 8
    }

    /// The widths that fit now: the saved ones, or less in a narrow window. Before the first
    /// layout (no width yet) the saved ones.
    private func fitted() -> (sidebar: CGFloat, panel: CGFloat) {
        let window = Double(root?.bounds.width ?? 0)
        let wanted = (sidebar: sidebarShown ? widths.sidebar : nil, panel: panelShown ? widths.panel : nil)
        guard window > 0 else { return (CGFloat(wanted.sidebar ?? 0), CGFloat(wanted.panel ?? 0)) }
        let fit = PaneWidths.fit(sidebar: wanted.sidebar, panel: wanted.panel, window: window)
        return (CGFloat(fit.sidebar), CGFloat(fit.panel))
    }

    /// How far the chat runs under the open panel in this window (PaneWidths.covered).
    private func covered() -> Double {
        let window = Double(root?.bounds.width ?? 0)
        guard window > 0, panelShown else { return 0 }
        return PaneWidths.covered(sidebar: sidebarShown ? widths.sidebar : nil, panel: widths.panel, window: window)
    }

    /// The height between the title bar and the status bar, where chat and terminal share.
    private var contentHeight: Double {
        guard let root else { return 0 }
        return Double(root.bounds.height - root.safeAreaInsets.top - 24)
    }

    /// Opens or closes the bottom terminal at its saved height (less in a short window).
    func showTerminal(_ shown: Bool) {
        deckShown = shown
        bottomToggle.shown = shown
        refit()
    }

    private func refitDeck() {
        let room = contentHeight
        let height = deckShown ? (room > 0 ? PaneWidths.fitTerminal(widths.terminal, room: room) : widths.terminal) : 0
        deckHeight.constant = CGFloat(height)
        deck.isHidden = height == 0
        deckEdge.isHidden = height == 0
    }

    /// Applies the fitted widths without animation (a drag, a window resize, a panel toggle).
    func refit() {
        refitDeck()
        let fit = fitted()
        if sidebarShown {
            sidebarInner.constant = fit.sidebar
            sidebarWidth.constant = fit.sidebar
        }
        // Expanded: everything beside the sessions; the chat (0 wide) and its tabs hide meanwhile.
        let expanded = panelShown && panelExpanded && (root?.bounds.width ?? 0) > 0
        let whole = max(fit.panel, (root?.bounds.width ?? 0) - (sidebarShown ? fit.sidebar : 0))
        rightWidth.constant = panelShown ? (expanded ? whole : fit.panel) : 0
        panelFloor.isActive = panelShown
        // Too narrow for the chat's minimum beside the panel: the chat runs under the panel.
        chatAtEdge.constant = panelShown && !expanded ? CGFloat(covered()) : 0
        // Only on a change: the presentation hides the chat too, and a resize must not show it.
        if expanded != hidingChat {
            hidingChat = expanded
            chatView?.isHidden = expanded
            tabs.isHidden = expanded
        }
        // Deactivate before activating, so the two edges never hold the chat at once.
        let edge: NSLayoutConstraint? = chatToPreview ?? (panelShown ? chatAtEdge : chatToEnd)
        for other in [chatAtEdge, chatToEnd, chatToPreview].compactMap({ $0 }) where other !== edge {
            other.isActive = false
        }
        edge?.isActive = true
        sidebarEdge.isHidden = !sidebarShown
        panelEdge.isHidden = !panelShown
    }

    /// Shows or hides the sessions column; the chat takes the freed width. Animated (0.22 s)
    /// unless asked not to, for example with reduced motion.
    func showSidebar(_ shown: Bool, _ sidebar: NSView, animated: Bool) {
        toggle.shown = shown
        sessionsToggle.shown = shown
        sidebarShown = shown
        let fit = fitted()
        let width = shown ? fit.sidebar : 0
        if shown { sidebarInner.constant = width }
        sidebarEdge.isHidden = !shown
        // The panel shares the window with the sidebar: it gives back what the sidebar takes, so
        // reopening the sidebar never asks the window for more (final22).
        if panelShown { rightWidth.constant = fit.panel; chatAtEdge.constant = panelExpanded ? 0 : CGFloat(covered()) }
        guard animated, sidebar.window != nil, sidebarWidth.constant != width else {
            sidebarWidth.constant = width
            sidebar.isHidden = !shown
            return
        }
        sidebar.isHidden = false
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = 0.22
            context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            context.allowsImplicitAnimation = true
            sidebarWidth.animator().constant = width
            sidebar.superview?.superview?.layoutSubtreeIfNeeded()
        }, completionHandler: {
            if self.sidebarWidth.constant == 0 { sidebar.isHidden = true }
        })
    }

    /// Opens or closes the project panel at its saved width.
    func showPanel(_ shown: Bool) {
        panelShown = shown
        if !shown { panelExpanded = false }
        panelToggle.shown = shown
        panel?.isHidden = !shown
        refit()
    }
}

/// The bottom terminal's strip: the terminal's own dark surface with a hairline on top. The window
/// moves the terminals (TerminalDockView) into it with `hold`.
final class TerminalDeck: NSView {
    private(set) weak var held: NSView?

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.masksToBounds = true
        isHidden = true
        let rule = NSBox()
        rule.boxType = .separator
        rule.translatesAutoresizingMaskIntoConstraints = false
        addSubview(rule)
        NSLayoutConstraint.activate([
            rule.topAnchor.constraint(equalTo: topAnchor), rule.leadingAnchor.constraint(equalTo: leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(L("Terminale"))
    }

    required init?(coder: NSCoder) { nil }

    /// Puts `view` in the strip, filling it.
    func hold(_ view: NSView) {
        view.removeFromSuperview()
        view.translatesAutoresizingMaskIntoConstraints = false
        addSubview(view)
        // The bottom gives way: closed, the strip is 0 high whatever the terminals hold (clipped).
        let bottom = view.bottomAnchor.constraint(equalTo: bottomAnchor)
        bottom.priority = .giveWay
        NSLayoutConstraint.activate([
            view.topAnchor.constraint(equalTo: topAnchor, constant: 1), bottom,
            view.leadingAnchor.constraint(equalTo: leadingAnchor), view.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
        held = view
    }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = EarendelPalette.page.cgColor
        }
    }
}

/// The chat page's colour across the title bar, above the chat column.
final class ChatTitleStrip: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        EarendelPalette.page.setFill()
        bounds.fill()
    }
}

func layoutWorkspace(root: NSView, sidebar: NSView, chat: NSView, right: NSView, status: NSView,
                     widths: PaneWidths = PaneWidths()) -> WorkspaceLayout {
    // The column keeps its width inside a clipping strip whose width animates: it slides out to
    // the left instead of squeezing its rows.
    let clip = NSView()
    clip.translatesAutoresizingMaskIntoConstraints = false
    clip.wantsLayer = true
    clip.layer?.masksToBounds = true
    clip.addSubview(sidebar)
    [clip, chat, right, status].forEach(root.addSubview)
    let toggle = SidebarToggleButton()
    // The columns' widths yield to the window (`.column`): it can always be made narrower, and
    // refit then shares the new width (final22: required widths held the window at 1459 pt).
    let columnWidth = { (constraint: NSLayoutConstraint) -> NSLayoutConstraint in constraint.priority = .column; return constraint }
    let layout = WorkspaceLayout(chatAtEdge: chat.trailingAnchor.constraint(equalTo: right.leadingAnchor),
                                 sidebarWidth: columnWidth(clip.widthAnchor.constraint(equalToConstant: 0)),
                                 sidebarInner: columnWidth(sidebar.widthAnchor.constraint(equalToConstant: CGFloat(widths.sidebar))),
                                 rightWidth: columnWidth(right.widthAnchor.constraint(equalToConstant: 0)),
                                 toggle: toggle, toggleLeading: toggle.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 78),
                                 widths: widths, root: root, sidebar: sidebar, panel: right)
    // The bottom terminal's strip: closed (0) until the layout asks for it; its height yields to the
    // window like the columns' widths.
    root.addSubview(layout.deck)
    layout.deckHeight = columnWidth(layout.deck.heightAnchor.constraint(equalToConstant: 0))
    NSLayoutConstraint.activate([
        layout.deck.leadingAnchor.constraint(equalTo: root.leadingAnchor),
        layout.deck.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        layout.deck.bottomAnchor.constraint(equalTo: status.topAnchor),
        layout.deckHeight,
    ])
    NSLayoutConstraint.activate([
        clip.leadingAnchor.constraint(equalTo: root.leadingAnchor),
        clip.topAnchor.constraint(equalTo: root.topAnchor),
        clip.bottomAnchor.constraint(equalTo: layout.deck.topAnchor),
        layout.sidebarWidth,
        sidebar.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
        sidebar.topAnchor.constraint(equalTo: clip.topAnchor),
        sidebar.bottomAnchor.constraint(equalTo: clip.bottomAnchor),
        layout.sidebarInner,
        chat.leadingAnchor.constraint(equalTo: clip.trailingAnchor),
        chat.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        chat.bottomAnchor.constraint(equalTo: layout.deck.topAnchor),
        layout.chatAtEdge,
        right.topAnchor.constraint(equalTo: root.topAnchor),
        right.bottomAnchor.constraint(equalTo: layout.deck.topAnchor),
        right.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        layout.rightWidth,
        status.leadingAnchor.constraint(equalTo: root.leadingAnchor),
        status.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        status.bottomAnchor.constraint(equalTo: root.bottomAnchor),
    ])
    // Under the title bar the chat's own colour continues, so the top of the window shows no band
    // of window background (live test on final5); the drag strip lies above it.
    let strip = ChatTitleStrip()
    root.addSubview(strip)
    NSLayoutConstraint.activate([
        strip.topAnchor.constraint(equalTo: root.topAnchor),
        strip.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        strip.leadingAnchor.constraint(equalTo: chat.leadingAnchor),
        strip.trailingAnchor.constraint(equalTo: chat.trailingAnchor),
    ])
    // The edges, over the columns' separators, below the title bar: 8 pt to grab.
    for (edge, line) in [(layout.sidebarEdge, clip.trailingAnchor), (layout.panelEdge, right.leadingAnchor)] {
        root.addSubview(edge)
        NSLayoutConstraint.activate([
            edge.centerXAnchor.constraint(equalTo: line),
            edge.widthAnchor.constraint(equalToConstant: 8),
            edge.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            edge.bottomAnchor.constraint(equalTo: layout.deck.topAnchor),
        ])
    }
    root.addSubview(layout.deckEdge)
    NSLayoutConstraint.activate([
        layout.deckEdge.centerYAnchor.constraint(equalTo: layout.deck.topAnchor),
        layout.deckEdge.heightAnchor.constraint(equalToConstant: 8),
        layout.deckEdge.leadingAnchor.constraint(equalTo: root.leadingAnchor),
        layout.deckEdge.trailingAnchor.constraint(equalTo: root.trailingAnchor),
    ])
    WindowChrome.addDragArea(to: root)
    // Above the drag strip, so a click on them reaches them; the bar's height.
    let tabs = layout.tabs, panelToggle = layout.panelToggle, bottomToggle = layout.bottomToggle, sessionsToggle = layout.sessionsToggle
    [toggle, sessionsToggle, bottomToggle, panelToggle, tabs].forEach { root.addSubview($0) }
    layout.chatView = chat
    layout.chatToEnd = chat.trailingAnchor.constraint(equalTo: root.trailingAnchor)
    let tabsAtChat = tabs.leadingAnchor.constraint(equalTo: chat.leadingAnchor, constant: 8)
    // Wishes: the tabs follow the chat, never move it (the columns are `.column`).
    tabsAtChat.priority = .wish
    let tabsToEnd = tabs.trailingAnchor.constraint(equalTo: chat.trailingAnchor, constant: -8)
    tabsToEnd.priority = .wish
    // Within the chat, except while the expanded panel leaves it no width (the tabs hide then).
    let tabsInChat = [tabs.leadingAnchor.constraint(greaterThanOrEqualTo: chat.leadingAnchor, constant: 8),
                      tabs.trailingAnchor.constraint(lessThanOrEqualTo: chat.trailingAnchor, constant: -8)]
    // Below the columns' widths (`.column`), so they never squeeze a column; above the tabs' wishes.
    tabsInChat.forEach { $0.priority = .giveWay }
    NSLayoutConstraint.activate([
        layout.toggleLeading,
        toggle.topAnchor.constraint(equalTo: root.topAnchor),
        toggle.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        toggle.widthAnchor.constraint(equalToConstant: 28),
        panelToggle.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -8),
        panelToggle.topAnchor.constraint(equalTo: root.topAnchor),
        panelToggle.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        panelToggle.widthAnchor.constraint(equalToConstant: 28),
        bottomToggle.trailingAnchor.constraint(equalTo: panelToggle.leadingAnchor, constant: -4),
        sessionsToggle.trailingAnchor.constraint(equalTo: bottomToggle.leadingAnchor, constant: -4),
        tabs.topAnchor.constraint(equalTo: root.topAnchor),
        tabs.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
        tabsAtChat,
        tabs.leadingAnchor.constraint(greaterThanOrEqualTo: toggle.trailingAnchor, constant: 8),
        tabsToEnd,
        tabs.trailingAnchor.constraint(lessThanOrEqualTo: sessionsToggle.leadingAnchor, constant: -8),
    ] + tabsInChat)
    for button in [bottomToggle, sessionsToggle] {
        NSLayoutConstraint.activate([
            button.topAnchor.constraint(equalTo: root.topAnchor),
            button.bottomAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            button.widthAnchor.constraint(equalToConstant: 28),
        ])
    }
    layout.refit()
    return layout
}
