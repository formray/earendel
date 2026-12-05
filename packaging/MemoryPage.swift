import Cocoa

/// Memoria: what Arc knows about the person, shown and edited in place of the chat. The host owns
/// it (host/crates/host/src/personal_memory.rs, branch ai/personal-memory); this page only draws
/// its view and sends the person's changes. Every change answers the new view, drawn as it comes.
///
/// `GET /earendel/memory` → `{entries, pending, used, limit, entry_limit, cloud}`; entries are
/// confirmed and used by every chat and job, pending ones only once confirmed.
/// `POST /earendel/memory/entries {text}` adds, `POST …/entries/{id} {text}` edits,
/// `DELETE …/entries/{id}` removes, `POST …/entries/{id}/confirm` confirms a proposal,
/// `POST /earendel/memory/cloud {on}` allows a model outside this Mac. Errors: `{reason}`.
struct MemoryEntry: Equatable {
    var id: String
    var text: String
    var source: String
    var addedAt: Date?

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? String, !id.isEmpty, let text = value["text"] as? String else { return nil }
        self.id = id
        self.text = text
        source = value["source"] as? String ?? ""
        addedAt = (value["added_at"] as? NSNumber).map { Date(timeIntervalSince1970: $0.doubleValue) }
    }

    /// "Dalla chat · 30 ott", "Scritta qui", "Proposta da Arc".
    var originText: String {
        let origin: String
        switch source {
        case "chat": origin = L("Dalla chat")
        case "page": origin = L("Scritta qui")
        case "proposal": origin = L("Proposta da Arc")
        default: origin = ""
        }
        guard let addedAt else { return origin }
        let format = DateFormatter()
        format.locale = L10n.locale
        format.dateFormat = "d MMM"
        return [origin, format.string(from: addedAt)].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

struct MemoryState: Equatable {
    static let base = "/earendel/memory"

    var entries: [MemoryEntry]
    var pending: [MemoryEntry]
    var used: Int
    var limit: Int
    var entryLimit: Int
    var cloud: Bool

    init?(_ value: [String: Any]) {
        guard let entries = value["entries"] as? [[String: Any]] else { return nil }
        self.entries = entries.compactMap(MemoryEntry.init)
        pending = (value["pending"] as? [[String: Any]] ?? []).compactMap(MemoryEntry.init)
        used = (value["used"] as? NSNumber)?.intValue ?? 0
        limit = (value["limit"] as? NSNumber)?.intValue ?? 1500
        entryLimit = (value["entry_limit"] as? NSNumber)?.intValue ?? 300
        cloud = value["cloud"] as? Bool ?? false
    }

    /// "312 di 1500 caratteri usati".
    var usageText: String { L("\(used) di \(limit) caratteri usati") }
}

/// One thing earlier jobs taught (host/crates/host/src/lessons.rs): a lesson from a correction the
/// person made in the chat, or a recipe from a delivery they confirmed. Jobs of the same type read
/// at most three of them.
/// `GET /earendel/memory/learned` → `{items: [{id, type, text, kind, source_job}], jobs}`;
/// `DELETE /earendel/memory/learned/{id}` removes one and answers the new list.
struct LearnedItem: Equatable {
    static let base = "/earendel/memory/learned"

    var id: String
    var type: String
    var text: String
    var kind: String
    var sourceJob: String

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? String, !id.isEmpty, let text = value["text"] as? String else { return nil }
        self.id = id
        self.text = text
        type = value["type"] as? String ?? ""
        kind = value["kind"] as? String ?? ""
        sourceJob = value["source_job"] as? String ?? ""
    }

    static func list(_ value: [String: Any]) -> [LearnedItem]? {
        (value["items"] as? [[String: Any]]).map { $0.compactMap(LearnedItem.init) }
    }

    /// "Lezione · html · game, audio · lavoro 1764…".
    var originText: String {
        let what = type == "lesson" ? L("Lezione da una correzione") : L("Ricetta da una consegna confermata")
        return [what, kind, sourceJob.isEmpty ? "" : L("lavoro \(sourceJob)")].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// A learned item: its text, where it came from, and Elimina.
final class LearnedRowView: NSView {
    let item: LearnedItem
    let remove = SettingsButton(title: L("Elimina"), target: nil, action: nil)
    var onDelete: ((LearnedRowView) -> Void)?

    init(item: LearnedItem) {
        self.item = item
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 8
        layer?.borderWidth = 1
        let field = NSTextField(wrappingLabelWithString: item.text)
        field.font = .systemFont(ofSize: 13)
        field.textColor = CapabilitiesPalette.text
        let origin = NSTextField(labelWithString: item.originText)
        origin.font = .systemFont(ofSize: 11)
        origin.textColor = CapabilitiesPalette.quiet
        remove.role = .danger
        remove.target = self
        remove.action = #selector(deletePressed(_:))
        remove.setContentHuggingPriority(.required, for: .horizontal)
        remove.setAccessibilityLabel(L("Elimina: \(item.text)"))
        let text = NSStackView(views: [field, origin])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 3
        text.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let row = NSStackView(views: [text, remove])
        row.alignment = .top
        row.spacing = 8
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: topAnchor, constant: 9),
            row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -9),
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
        ])
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = CapabilitiesPalette.card.cgColor
            layer?.borderColor = CapabilitiesPalette.cardEdge.cgColor
        }
    }

    @objc func deletePressed(_ sender: Any?) { onDelete?(self) }
}

/// The host's reason, in Italian.
func memoryErrorText(_ code: Int, reason: String?) -> String {
    switch (code, reason ?? "") {
    case (403, _): return L("Accedi alla chat per vedere la memoria.")
    case (_, "empty"), (_, "text_required"): return L("Scrivi qualcosa prima di salvare.")
    case (_, "too_long"): return L("Una voce può avere al massimo 300 caratteri.")
    case (_, "full"): return L("La memoria è piena: togli o accorcia una voce prima di aggiungerne altre.")
    case (_, "too_many_pending"): return L("Ci sono già 10 proposte: conferma o elimina quelle che hai.")
    case (_, "not_found"): return L("Questa voce non c’è più.")
    case (_, "unreadable"): return L("Il file della memoria è danneggiato e non viene toccato. Esporta la diagnostica dal menu Earendel.")
    case (404, _): return L("Questa versione del modulo locale non ha ancora la memoria.")
    case (500, _): return L("La memoria non si è potuta salvare. Riprova.")
    default: return L("Il modulo locale non risponde. Riprova tra qualche secondo.")
    }
}

/// One entry: its text, where it came from, and its actions. A confirmed entry edits in place
/// (Modifica → Salva/Annulla); a proposal has Conferma and Elimina.
final class MemoryRowView: NSView, NSTextFieldDelegate {
    let entry: MemoryEntry
    let proposal: Bool
    let field: NSTextField
    let origin: NSTextField
    let primary: NSButton
    let secondary: NSButton
    private(set) var editing = false
    var onAction: ((MemoryRowView, String) -> Void)?

    init(entry: MemoryEntry, proposal: Bool) {
        self.entry = entry
        self.proposal = proposal
        field = NSTextField(wrappingLabelWithString: entry.text)
        origin = NSTextField(labelWithString: entry.originText)
        primary = SettingsButton(title: proposal ? L("Conferma") : L("Modifica"), target: nil, action: nil)
        secondary = SettingsButton(title: L("Elimina"), target: nil, action: nil)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 8
        layer?.borderWidth = 1
        field.font = .systemFont(ofSize: 13)
        field.textColor = CapabilitiesPalette.text
        field.delegate = self
        field.setAccessibilityLabel(proposal ? L("Proposta") : L("Voce della memoria"))
        origin.font = .systemFont(ofSize: 11)
        origin.textColor = CapabilitiesPalette.quiet
        // Impostazioni's own pills (SettingsControls.swift); Elimina in red.
        (secondary as? SettingsButton)?.role = .danger
        for button in [primary, secondary] {
            button.target = self
            button.setContentHuggingPriority(.required, for: .horizontal)
        }
        primary.action = #selector(primaryPressed(_:))
        secondary.action = #selector(secondaryPressed(_:))
        primary.setAccessibilityLabel("\(primary.title): \(entry.text)")
        secondary.setAccessibilityLabel(L("Elimina: \(entry.text)"))
        let text = NSStackView(views: [field, origin])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 3
        text.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let row = NSStackView(views: [text, primary, secondary])
        row.alignment = .top
        row.spacing = 8
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: topAnchor, constant: 9),
            row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -9),
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
        ])
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = (proposal ? CapabilitiesPalette.chip : CapabilitiesPalette.card).cgColor
            layer?.borderColor = CapabilitiesPalette.cardEdge.cgColor
        }
    }

    /// Modifica: the text becomes a field; Salva and Annulla take the buttons' place.
    func beginEditing() {
        editing = true
        field.isEditable = true
        field.isSelectable = true
        field.isBordered = true
        field.drawsBackground = true
        primary.title = L("Salva")
        secondary.title = L("Annulla")
        window?.makeFirstResponder(field)
    }

    func endEditing() {
        editing = false
        field.stringValue = entry.text
        field.isEditable = false
        field.isBordered = false
        field.drawsBackground = false
        primary.title = proposal ? L("Conferma") : L("Modifica")
        secondary.title = L("Elimina")
    }

    @objc func primaryPressed(_ sender: Any?) {
        if proposal {
            onAction?(self, "confirm")
            return
        }
        if !editing {
            beginEditing()
            return
        }
        let text = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if text == entry.text {
            endEditing()
            return
        }
        onAction?(self, "edit")
    }

    @objc func secondaryPressed(_ sender: Any?) {
        if editing {
            endEditing()
            return
        }
        onAction?(self, "delete")
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)) { primaryPressed(nil); return true }
        if selector == #selector(NSResponder.cancelOperation(_:)) { endEditing(); return true }
        return false
    }
}

final class MemoryPageView: NSView, NSTextFieldDelegate {
    let heading = NSTextField(wrappingLabelWithString: L("Memoria: cosa Arc sa di te"))
    /// The page's column: 720 pt over the chat, Settings' own column when Settings embeds it.
    var columnWidth: CGFloat {
        get { listWidth.constant }
        set { listWidth.constant = newValue }
    }
    private lazy var listWidth = list.widthAnchor.constraint(equalToConstant: 720)
    let summary = NSTextField(wrappingLabelWithString: L("La usano tutte le chat e i progetti. In una chat, «Salva in memoria che …» aggiunge subito una voce; «ricorda che …» la propone qui, da confermare."))
    let close = NSButton(title: L("Torna alla conversazione"), target: nil, action: nil)
    let newEntry: NSTextField = SettingsField(string: "")
    let addButton = SettingsButton(title: L("Aggiungi"), target: nil, action: nil)
    let usage = NSTextField(labelWithString: "")
    /// A dangerous action asks first (title, text, the button's name); tests replace it.
    var confirm: (String, String, String) -> Bool = { title, text, yes in
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        alert.alertStyle = .warning
        alert.addButton(withTitle: yes).hasDestructiveAction = true
        alert.addButton(withTitle: L("Annulla")).keyEquivalent = "\u{1b}"
        return alert.runModal() == .alertFirstButtonReturn
    }
    let status = NSTextField(wrappingLabelWithString: "")
    let cloud = SettingsSwitch()
    let cloudLabel = NSTextField(wrappingLabelWithString: L("Usa la memoria anche con modelli fuori da questo Mac (oggi tutti i modelli sono locali)"))
    var onClose: (() -> Void)?
    /// (method, path, body): the presenter sends it and draws the answer.
    var onSend: ((String, String, [String: Any]?) -> Void)?
    private let list = NSStackView()
    private(set) var shown: MemoryState?
    private(set) var rows: [MemoryRowView] = []
    /// What earlier jobs taught (nil until the host answered).
    private(set) var learned: [LearnedItem]?
    private(set) var learnedRows: [LearnedRowView] = []

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        heading.font = .systemFont(ofSize: 24, weight: .semibold)
        heading.textColor = CapabilitiesPalette.text
        for label in [summary, usage, status, cloudLabel] {
            label.font = .systemFont(ofSize: label === summary ? 13 : 12)
            label.textColor = CapabilitiesPalette.quiet
        }
        close.bezelStyle = .rounded
        close.image = NSImage(systemSymbolName: "arrow.uturn.backward", accessibilityDescription: nil)
        close.imagePosition = .imageLeading
        close.contentTintColor = EarendelPalette.accent
        close.keyEquivalent = "\u{1b}"
        close.target = self
        close.action = #selector(goBack(_:))
        newEntry.placeholderString = L("Aggiungi qualcosa che Arc deve sapere di te")
        newEntry.delegate = self
        newEntry.setAccessibilityLabel(L("Nuova voce della memoria"))
        addButton.target = self
        addButton.action = #selector(addPressed(_:))
        addButton.isEnabled = false
        cloud.target = self
        cloud.action = #selector(cloudChanged(_:))
        cloud.setAccessibilityLabel(L("Memoria con modelli fuori da questo Mac"))
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 6
        list.translatesAutoresizingMaskIntoConstraints = false
        let document = MemoryFlipped()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(list)
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = document
        let adding = NSStackView(views: [newEntry, addButton])
        adding.spacing = 8
        // In a narrow chat column the title and the switch's label wrap, never widen the window (live on
        // final20) and never lose words (final27 cut them at «Memoria: cosa Ar…» and «… (og…»).
        for label in [heading, cloudLabel] {
            label.setContentCompressionResistancePriority(.wish, for: .horizontal)
        }
        close.setContentCompressionResistancePriority(.required, for: .horizontal)
        [heading, close, summary, adding, status, scroll, cloud, cloudLabel, usage].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        // The usage line sits right under the switch's label, or under the switch when that is taller.
        let snug = usage.topAnchor.constraint(equalTo: cloudLabel.bottomAnchor, constant: 6)
        snug.priority = .defaultLow
        let width = listWidth
        width.priority = .wish
        NSLayoutConstraint.activate([
            heading.topAnchor.constraint(equalTo: topAnchor, constant: 24),
            heading.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            heading.trailingAnchor.constraint(equalTo: close.leadingAnchor, constant: -12),
            close.firstBaselineAnchor.constraint(equalTo: heading.firstBaselineAnchor),
            close.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            summary.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 6),
            summary.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            summary.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            adding.topAnchor.constraint(equalTo: summary.bottomAnchor, constant: 14),
            adding.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            adding.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            status.topAnchor.constraint(equalTo: adding.bottomAnchor, constant: 6),
            status.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            status.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: status.bottomAnchor, constant: 6),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            cloud.topAnchor.constraint(equalTo: scroll.bottomAnchor, constant: 8),
            cloud.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            cloudLabel.topAnchor.constraint(equalTo: cloud.topAnchor, constant: 1),
            cloudLabel.leadingAnchor.constraint(equalTo: cloud.trailingAnchor, constant: 8),
            cloudLabel.trailingAnchor.constraint(equalTo: list.trailingAnchor),
            usage.topAnchor.constraint(greaterThanOrEqualTo: cloudLabel.bottomAnchor, constant: 6),
            usage.topAnchor.constraint(greaterThanOrEqualTo: cloud.bottomAnchor, constant: 6),
            snug,
            usage.leadingAnchor.constraint(equalTo: list.leadingAnchor),
            usage.trailingAnchor.constraint(lessThanOrEqualTo: list.trailingAnchor),
            usage.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -20),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            list.topAnchor.constraint(equalTo: document.topAnchor, constant: 4),
            list.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -24),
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

    /// Loading or an error before any view: nothing can change.
    func showMessage(_ text: String) {
        status.stringValue = text
        let ready = shown != nil
        newEntry.isEnabled = ready
        cloud.isEnabled = ready
        if !ready { addButton.isEnabled = false }
    }

    func show(_ state: MemoryState) {
        shown = state
        status.stringValue = ""
        newEntry.isEnabled = true
        cloud.isEnabled = true
        cloud.state = state.cloud ? .on : .off
        usage.stringValue = state.usageText
        rows = []
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if !state.pending.isEmpty {
            add(section(L("DA CONFERMARE")))
            for entry in state.pending { add(row(entry, proposal: true)) }
        }
        add(section(L("IN MEMORIA")))
        if state.entries.isEmpty {
            add(quiet(L("Arc non sa ancora niente di te. Aggiungi una voce qui sopra o chiedilo in una chat.")))
        }
        for entry in state.entries { add(row(entry, proposal: false)) }
        addLearned()
        updateAdd()
    }

    /// Cosa ho imparato: the host's list, drawn under the memory.
    func showLearned(_ items: [LearnedItem]) {
        learned = items
        if let shown { show(shown) }
    }

    private func addLearned() {
        guard let learned else { return }
        learnedRows = []
        add(section(L("COSA HO IMPARATO")))
        if learned.isEmpty {
            add(quiet(L("Ancora niente. Quando dici in una chat che una consegna funziona, o cosa non va, Arc ne tiene una nota per i lavori simili.")))
        }
        for item in learned {
            let row = LearnedRowView(item: item)
            row.onDelete = { [weak self] row in self?.deleteLearned(row) }
            learnedRows.append(row)
            add(row)
        }
    }

    private func deleteLearned(_ row: LearnedRowView) {
        guard confirm(L("Eliminare questa nota?"), L("«\(String(row.item.text.prefix(160)))» non verrà più data ai lavori simili. Non si può annullare."), L("Elimina")) else { return }
        let id = row.item.id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? row.item.id
        send("DELETE", LearnedItem.base + "/" + id, nil)
    }

    private func row(_ entry: MemoryEntry, proposal: Bool) -> MemoryRowView {
        let row = MemoryRowView(entry: entry, proposal: proposal)
        row.onAction = { [weak self] row, action in self?.act(row, action) }
        rows.append(row)
        return row
    }

    private func act(_ row: MemoryRowView, _ action: String) {
        let id = row.entry.id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? row.entry.id
        let path = MemoryState.base + "/entries/" + id
        switch action {
        case "confirm": send("POST", path + "/confirm", nil)
        case "delete":
            // final26 point 45: Elimina asks first; a deleted memory does not come back.
            guard confirm(L("Eliminare questo ricordo?"), L("«\(String(row.entry.text.prefix(160)))» non resta più nella memoria di Arc. Non si può annullare."), L("Elimina")) else { return }
            send("DELETE", path, nil)
        case "edit": send("POST", path, ["text": row.field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)])
        default: break
        }
    }

    private func send(_ method: String, _ path: String, _ body: [String: Any]?) {
        status.stringValue = L("Salvataggio…")
        onSend?(method, path, body)
    }

    func controlTextDidChange(_ notification: Notification) { updateAdd() }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard control === newEntry, selector == #selector(NSResponder.insertNewline(_:)) else { return false }
        addPressed(nil)
        return true
    }

    private func updateAdd() {
        let text = newEntry.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let limit = shown?.entryLimit ?? 300
        addButton.isEnabled = shown != nil && !text.isEmpty && text.count <= limit
        if text.count > limit { status.stringValue = L("Una voce può avere al massimo \(limit) caratteri.") }
    }

    @objc func addPressed(_ sender: Any?) {
        guard addButton.isEnabled else { return }
        send("POST", MemoryState.base + "/entries", ["text": newEntry.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)])
    }

    @objc func cloudChanged(_ sender: Any?) {
        send("POST", MemoryState.base + "/cloud", ["on": cloud.state == .on])
    }

    /// A change was saved: the new view, and the field empty after an addition.
    func saved(_ state: MemoryState, added: Bool) {
        if added { newEntry.stringValue = "" }
        show(state)
    }

    /// A change was refused: the view stays, an edit stays open, the reason shows.
    func refused(_ text: String) {
        status.stringValue = text
        if let shown { cloud.state = shown.cloud ? .on : .off }
    }

    private func add(_ view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        list.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: list.widthAnchor).isActive = true
    }

    private func section(_ text: String) -> NSView {
        let label = NSTextField(labelWithString: "")
        label.attributedStringValue = NSAttributedString(string: text, attributes: [
            .font: NSFont.systemFont(ofSize: 11, weight: .semibold), .kern: 1.2, .foregroundColor: EarendelPalette.accent,
        ])
        return label
    }

    private func quiet(_ text: String) -> NSTextField {
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = .systemFont(ofSize: 13)
        label.textColor = CapabilitiesPalette.quiet
        return label
    }
}

private final class MemoryFlipped: NSView {
    override var isFlipped: Bool { true }
}

/// Puts the page over the chat, loads the view and sends the changes.
final class MemoryPresenter {
    let view = MemoryPageView()
    var token: () -> String = { "" }
    private let session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 8
        return URLSession(configuration: configuration)
    }()
    private let host = URL(string: "http://127.0.0.1:47321")!

    init() {
        view.onClose = { [weak self] in self?.hide() }
        view.onSend = { [weak self] method, path, body in self?.change(method, path, body) }
    }

    func show(over chat: NSView) {
        if view.superview == nil, let parent = chat.superview {
            parent.addSubview(view, positioned: .above, relativeTo: chat)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: chat.leadingAnchor), pageTrailing(view, on: chat),
                view.topAnchor.constraint(equalTo: chat.topAnchor), view.bottomAnchor.constraint(equalTo: chat.bottomAnchor),
            ])
        }
        view.isHidden = false
        view.window?.makeFirstResponder(view.newEntry)
        load()
    }

    func hide() {
        view.isHidden = true
    }

    func load() {
        send("GET", MemoryState.base, nil) { [weak self] code, value in
            guard let self else { return }
            if code == 200, let value, let state = MemoryState(value) {
                self.view.show(state)
                self.loadLearned()
            } else {
                self.view.showMessage(memoryErrorText(code, reason: value?["reason"] as? String))
            }
        }
    }

    /// Cosa ho imparato; an older host without it leaves the section out.
    func loadLearned() {
        send("GET", LearnedItem.base, nil) { [weak self] code, value in
            if code == 200, let value, let items = LearnedItem.list(value) { self?.view.showLearned(items) }
        }
    }

    private func change(_ method: String, _ path: String, _ body: [String: Any]?) {
        send(method, path, body) { [weak self] code, value in
            guard let self else { return }
            if path.hasPrefix(LearnedItem.base) {
                if code == 200, let value, let items = LearnedItem.list(value) {
                    self.view.status.stringValue = ""
                    self.view.showLearned(items)
                } else {
                    self.view.refused(memoryErrorText(code, reason: value?["reason"] as? String))
                }
                return
            }
            if code == 200, let value, let state = MemoryState(value) {
                self.view.saved(state, added: path == MemoryState.base + "/entries")
            } else {
                self.view.refused(memoryErrorText(code, reason: value?["reason"] as? String))
            }
        }
    }

    private func send(_ method: String, _ path: String, _ body: [String: Any]?, completion: @escaping (Int, [String: Any]?) -> Void) {
        guard let url = URL(string: path, relativeTo: host) else { return completion(0, nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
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
