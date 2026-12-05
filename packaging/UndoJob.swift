import Cocoa
import UniformTypeIdentifiers

/// Annulla questo lavoro: the files Arc's last job in a project changed, shown with their
/// differences before anything changes, then put back as they were (live test on final17: a
/// routine rewrote a project's main.py and nothing in the app could undo it). The host decides
/// everything: `POST /earendel/projects/review` says which job and whether it can be undone,
/// `/review/restore` does it or refuses, touching nothing (docs/architecture.md, journal endpoints).
/// Used by the chat (the status bar's project) and by Progetti.

/// One file of the job, as `review` lists it.
struct UndoFile {
    let path: String
    let op: String
    let plus: Int?
    let minus: Int?
    let diff: String?
    /// The host cut the diff at its limit (64 KB).
    let diffTruncated: Bool

    init?(_ value: [String: Any]) {
        guard let path = value["path"] as? String, !path.isEmpty, let op = value["op"] as? String else { return nil }
        self.path = path; self.op = op
        plus = (value["plus"] as? NSNumber)?.intValue
        minus = (value["minus"] as? NSNumber)?.intValue
        diff = value["diff"] as? String
        diffTruncated = value["diff_truncated"] as? Bool ?? false
    }
}

/// A job in the review's history (newest first) or the undo that can be redone.
struct UndoJobSummary: Equatable {
    let jobID: String
    let request: String
    let files: [String]

    init?(_ value: Any?) {
        guard let row = value as? [String: Any], let id = row["job_id"] as? String, !id.isEmpty else { return nil }
        jobID = id
        request = (row["request"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        files = row["files"] as? [String] ?? []
    }

    /// «request» · N file, for lists.
    var title: String {
        let text = request.isEmpty ? L("Lavoro senza richiesta") : "«\(request.count > 70 ? String(request.prefix(70)) + "…" : request)»"
        return files.count == 1 ? L("\(text) · 1 file") : L("\(text) · \(files.count) file")
    }
}

/// The host's `review` of a project's last job.
struct UndoReview {
    let jobID: String?
    let request: String
    let files: [UndoFile]
    let changedOutside: [String]
    let openIntents: [String]
    let restorable: Bool
    /// The files changed outside Arc can be left as they are and the others put back.
    let restorableSkipping: Bool
    /// The jobs that can be undone, newest first (the first is `jobID`).
    let history: [UndoJobSummary]
    /// The last undo, when it can be redone.
    let redo: UndoJobSummary?

    /// Nil for a reply about another project or without a file list.
    init?(_ value: [String: Any], projectID: String) {
        guard value["project_id"] as? String == projectID, let files = value["files"] as? [[String: Any]] else { return nil }
        jobID = (value["job_id"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        request = (value["request"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        self.files = files.compactMap(UndoFile.init)
        changedOutside = value["changed_outside"] as? [String] ?? []
        openIntents = (value["open_intents"] as? [Any] ?? []).map { "\($0)" }
        restorable = value["restorable"] as? Bool ?? false
        restorableSkipping = value["restorable_skipping"] as? Bool ?? false
        history = (value["history"] as? [Any] ?? []).compactMap(UndoJobSummary.init)
        redo = UndoJobSummary(value["redo"])
    }
}

enum UndoPlan {
    case nothing(String)
    case blocked(String, String)
    /// Ask before undoing; `skip`: the files changed outside Arc stay as they are.
    case confirm(String, String, skip: Bool)
    /// Nothing to undo, but the last undo can be redone.
    case redo(String, String)
}

private func listed(_ paths: [String]) -> String {
    let shown = paths.prefix(6).joined(separator: ", ")
    if paths.count == 7 { return L("\(shown) e un altro") }
    return paths.count > 6 ? L("\(shown) e altri \(paths.count - 6)") : shown
}

/// What the person reads before anything changes.
func undoPlan(_ review: UndoReview) -> UndoPlan {
    guard review.jobID != nil, !review.files.isEmpty else {
        if let redo = review.redo {
            return .redo(L("Rifare l’ultimo lavoro annullato?"),
                         L("Hai annullato \(redo.title). Rifai rimette \(listed(redo.files)) come li aveva lasciati Arc."))
        }
        return .nothing(L("Nessun lavoro da annullare in questo progetto: Arc non ha ancora cambiato i suoi file, o li hai già riportati indietro."))
    }
    let title = L("Questo lavoro non si può annullare da qui")
    let request = review.request.count > 160 ? String(review.request.prefix(160)) + "…" : review.request
    let named = request.isEmpty ? "" : L("Lavoro: «\(request)»\n\n")
    if !review.changedOutside.isEmpty, review.openIntents.isEmpty, review.restorableSkipping {
        let back = review.files.count - review.changedOutside.count
        let paths = listed(review.changedOutside)
        let kept = review.changedOutside.count == 1
            ? L("Dopo il lavoro di Arc hai cambiato \(paths): resta come è.")
            : L("Dopo il lavoro di Arc hai cambiato \(paths): restano come sono.")
        let others = back == 1
            ? L("L’altro file tornerà come era prima del lavoro; qui sotto vedi cosa cambia.")
            : L("Gli altri \(back) file torneranno come erano prima del lavoro; qui sotto vedi cosa cambia.")
        return .confirm(L("Annullare questo lavoro?"), named + kept + " " + others, skip: true)
    }
    if !review.changedOutside.isEmpty {
        return .blocked(title, L("Dopo il lavoro di Arc questi file sono stati cambiati fuori da Arc: \(listed(review.changedOutside)). Annullare cancellerebbe quelle modifiche, quindi non tocco niente."))
    }
    if !review.openIntents.isEmpty {
        return .blocked(title, L("Il lavoro si è interrotto mentre scriveva un file e non so in che stato l’ha lasciato, quindi non tocco niente."))
    }
    if !review.restorable {
        return .blocked(title, L("Manca la copia di prima di uno dei file: non posso riportarlo indietro con certezza, quindi non tocco niente."))
    }
    return .confirm(L("Annullare questo lavoro?"),
                    review.files.count == 1
                        ? L("\(named)1 file tornerà come era prima del lavoro; qui sotto vedi cosa cambia. Gli altri file del progetto restano come sono.")
                        : L("\(named)\(review.files.count) file torneranno come erano prima del lavoro; qui sotto vedi cosa cambia. Gli altri file del progetto restano come sono."),
                    skip: false)
}

/// Undoing an earlier job undoes every newer one first: the list, newest first, up to `jobID`.
func undoThroughText(_ history: [UndoJobSummary], through jobID: String) -> String {
    guard let end = history.firstIndex(where: { $0.jobID == jobID }) else { return "" }
    let lines = history[...end].enumerated().map { "\($0.offset + 1). \($0.element.title)" }
    return L("Annullo questi \(lines.count) lavori, dal più recente al più vecchio:\n") + lines.joined(separator: "\n")
        + L("\n\nSe uno non si può annullare mi fermo lì: quelli già annullati restano annullati.")
}

/// One file in the list: what Arc did and what undoing does; `kept`: «Annulla gli altri file» leaves
/// this file, changed outside Arc, as it is.
func undoFileLine(_ file: UndoFile, kept: Bool = false) -> String {
    if kept { return L("\(file.path) · cambiato dopo il lavoro di Arc, resta com’è") }
    switch file.op {
    case "added": return L("\(file.path) · creato da Arc, verrà tolto")
    case "deleted": return L("\(file.path) · cancellato da Arc, verrà ricreato")
    default:
        let counts = file.plus.flatMap { plus in file.minus.map { "(+\(plus) −\($0))" } }
        return L("\(file.path) · modificato da Arc, torna com’era") + (counts.map { " " + $0 } ?? "")
    }
}

/// The restore's refusal, or a failed request, in plain words.
func undoRefusal(code: Int, value: [String: Any]) -> String {
    if code == 0 { return L("Runtime locale non raggiungibile. Riprova quando Earendel è disponibile.") }
    if code == 401 || code == 403 { return L("Accesso nativo ai progetti non disponibile. Riapri Earendel e riprova.") }
    let paths = listed(value["paths"] as? [String] ?? [])
    let pathOrFile = paths.isEmpty ? L("un file") : paths
    let untouched = L(" Nessun file è stato toccato.")
    switch value["reason"] as? String ?? "" {
    case "not_last_job":
        return L("Nel frattempo il progetto è cambiato con un altro lavoro: riapri Annulla per vedere quello giusto.") + untouched
    case "changed_outside_arc":
        return L("Dopo il lavoro di Arc alcuni file sono stati cambiati fuori da Arc: \(paths).") + untouched
    case "job_interrupted_during_write":
        return L("Il lavoro si è interrotto mentre scriveva \(pathOrFile).") + untouched
    case "snapshot_missing":
        return L("Manca la copia di prima di \(pathOrFile).") + untouched
    case "project_busy":
        return L("Arc sta lavorando su questo progetto: aspetta che finisca, poi riprova.")
    case "nothing_to_redo":
        return L("Non c’è un annullamento da rifare: riapri Annulla per vedere lo stato.") + untouched
    case "newer_job":
        return L("Dopo l’annullamento Arc ha fatto un altro lavoro: rifare cancellerebbe quel lavoro.") + untouched
    case "workspace_refused", "journal_unreadable":
        return L("Il progetto non ha accettato il ripristino.") + untouched
    default:
        return L("Annullamento non riuscito (HTTP \(code)). Il runtime non ha confermato il risultato.")
    }
}

/// The restore's result for exactly this job, or nil: one job (`restored`, `skipped`) or an earlier
/// job with the newer ones (`undone`, `stopped`).
func undoDone(_ value: [String: Any], jobID: String, projectID: String) -> String? {
    guard value["project_id"] as? String == projectID, value["job_id"] as? String == jobID else { return nil }
    if let undone = value["undone"] as? [[String: Any]] {
        let count = undone.count
        var text = count == 1 ? L("1 lavoro annullato.") : L("\(count) lavori annullati, dal più recente.")
        if let stopped = value["stopped"] as? [String: Any] {
            text += L(" Poi mi sono fermato: ") + undoRefusal(code: 409, value: stopped)
        }
        return text
    }
    guard let rows = value["restored"] as? [[String: Any]] else { return nil }
    let paths = rows.compactMap { $0["path"] as? String }
    var text = paths.count == 1
        ? L("Lavoro annullato: 1 file è di nuovo come prima (\(listed(paths))).")
        : L("Lavoro annullato: \(paths.count) file sono di nuovo come prima (\(listed(paths))).")
    if let skipped = value["skipped"] as? [String], !skipped.isEmpty {
        text += L(" Lasciati come li hai cambiati tu: \(listed(skipped)).")
    }
    return text
}

/// The redo's result for exactly this job, or nil.
func undoRedone(_ value: [String: Any], jobID: String, projectID: String) -> String? {
    guard value["project_id"] as? String == projectID, value["job_id"] as? String == jobID,
          let paths = value["redone"] as? [String] else { return nil }
    return paths.count == 1
        ? L("Lavoro rifatto: 1 file è di nuovo come lo aveva lasciato Arc (\(listed(paths))).")
        : L("Lavoro rifatto: \(paths.count) file sono di nuovo come li aveva lasciati Arc (\(listed(paths))).")
}

let undoAddedColor = NSColor.systemGreen
let undoRemovedColor = NSColor.systemRed

/// The files and their differences, as the sheet shows them; with `skip` the files changed outside
/// Arc are listed as staying.
func undoDetails(_ review: UndoReview, skip: Bool = false) -> NSAttributedString {
    let mono = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
    let out = NSMutableAttributedString()
    func add(_ text: String, _ color: NSColor, bold: Bool = false) {
        let font = bold ? NSFont.systemFont(ofSize: 12.5, weight: .semibold) : mono
        out.append(NSAttributedString(string: text + "\n", attributes: [.font: font, .foregroundColor: color]))
    }
    for file in review.files {
        add(undoFileLine(file, kept: skip && review.changedOutside.contains(file.path)), EarendelPalette.accent, bold: true)
    }
    for file in review.files {
        guard let diff = file.diff, !diff.isEmpty else { continue }
        add("", .labelColor)
        add(file.path, EarendelPalette.accent, bold: true)
        for line in diff.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
            if line.hasPrefix("+++") || line.hasPrefix("---") || line.hasPrefix("@@") {
                add(line, .secondaryLabelColor)
            } else if line.hasPrefix("+") {
                add(line, undoAddedColor)
            } else if line.hasPrefix("-") {
                add(line, undoRemovedColor)
            } else if !line.isEmpty {
                add(line, .labelColor)
            }
        }
    }
    return out
}

func undoDetailsView(_ review: UndoReview, skip: Bool = false) -> NSView {
    let frame = NSRect(x: 0, y: 0, width: 560, height: 300)
    let text = NSTextView(frame: frame)
    text.isEditable = false
    text.textStorage?.setAttributedString(undoDetails(review, skip: skip))
    text.backgroundColor = EarendelPalette.page
    text.textContainerInset = NSSize(width: 8, height: 8)
    text.setAccessibilityLabel(L("File che cambieranno e differenze"))
    let scroll = NSScrollView(frame: frame)
    scroll.documentView = text
    scroll.hasVerticalScroller = true
    scroll.borderType = .bezelBorder
    return scroll
}

/// A request to `/earendel/projects<suffix>` from the app's own windows (bearer, window, native key).
func projectsRequest(_ suffix: String, body: [String: Any], token: String, windowID: String,
                     completion: @escaping (Int, [String: Any]) -> Void) {
    guard !token.isEmpty, let key = earendelNativeAccessKey() else {
        DispatchQueue.main.async { completion(403, [:]) }; return
    }
    var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/projects" + suffix)!)
    request.httpMethod = "POST"; request.timeoutInterval = 60
    request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
    request.setValue(windowID, forHTTPHeaderField: "X-Earendel-Window")
    request.setValue(key, forHTTPHeaderField: "X-Earendel-Native")
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try? JSONSerialization.data(withJSONObject: body)
    URLSession.shared.dataTask(with: request) { data, response, _ in
        let value = data.flatMap { bytes -> [String: Any]? in
            guard bytes.count <= 1_048_576 else { return nil }
            return try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
        } ?? [:]
        let code = (response as? HTTPURLResponse)?.statusCode ?? 0
        DispatchQueue.main.async { completion(code, value) }
    }.resume()
}

/// The flow: review, then a sheet with the files and the diff, then the restore on confirmation;
/// after an undo, «Rifai»; from the sheet, «Lavori precedenti…» to undo an earlier job.
/// `send` makes the request (each window has its own credentials); `report` gets the last word.
final class UndoJobFlow {
    typealias Send = (_ suffix: String, _ body: [String: Any], _ completion: @escaping (Int, [String: Any]) -> Void) -> Void
    private(set) var running = false

    func start(projectID: String, over window: NSWindow, send: @escaping Send, report: @escaping (String) -> Void) {
        guard !running else { return }
        running = true
        send("/review", ["project_id": projectID]) { [weak self] code, value in
            guard let self else { return }
            guard code == 200, let review = UndoReview(value, projectID: projectID) else {
                self.finish(code == 200 ? L("Il runtime non ha restituito un elenco valido dei file.") : undoRefusal(code: code, value: value),
                            over: window, report: report)
                return
            }
            switch undoPlan(review) {
            case .nothing(let text):
                self.finish(text, over: window, report: report)
            case .blocked(let title, let text):
                self.finish(text, title: title, details: review, over: window, report: report)
            case .confirm(let title, let text, let skip):
                self.confirm(review, projectID: projectID, title: title, text: text, skip: skip, over: window, send: send, report: report)
            case .redo(let title, let text):
                guard let redo = review.redo else { return }
                self.ask(title, text, button: L("Rifai il lavoro"), over: window, report: report) {
                    self.redo(redo.jobID, projectID: projectID, over: window, send: send, report: report)
                }
            }
        }
    }

    private func ask(_ title: String, _ text: String, button: String, accessory: NSView? = nil, over window: NSWindow,
                     report: @escaping (String) -> Void, action: @escaping () -> Void) {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title
        alert.informativeText = text
        alert.accessoryView = accessory
        alert.addButton(withTitle: button)
        alert.addButton(withTitle: L("Lascia così"))
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else {
                self?.running = false
                report(L("Nessun file cambiato."))
                return
            }
            action()
        }
    }

    private func confirm(_ review: UndoReview, projectID: String, title: String, text: String, skip: Bool, over window: NSWindow,
                         send: @escaping Send, report: @escaping (String) -> Void) {
        guard let jobID = review.jobID else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title
        alert.informativeText = text
        alert.accessoryView = undoDetailsView(review, skip: skip)
        let undo = alert.addButton(withTitle: skip ? L("Annulla gli altri file") : L("Annulla questo lavoro"))
        undo.hasDestructiveAction = true
        alert.addButton(withTitle: L("Lascia così"))
        let earlier = review.history.count > 1
        if earlier { alert.addButton(withTitle: L("Lavori precedenti…")) }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self else { return }
            switch response {
            case .alertFirstButtonReturn:
                var body: [String: Any] = ["project_id": projectID, "job_id": jobID]
                if skip { body["skip_changed"] = true }
                send("/review/restore", body) { [weak self] code, value in
                    self?.undone(code, value, jobID: jobID, projectID: projectID, redoable: true, over: window, send: send, report: report)
                }
            case .alertThirdButtonReturn where earlier:
                // The sheet closes before the next one opens.
                DispatchQueue.main.async { self.chooseEarlier(review, projectID: projectID, over: window, send: send, report: report) }
            default:
                self.running = false
                report(L("Nessun file cambiato."))
            }
        }
    }

    /// Undo an earlier job: the person picks it; every newer job is undone first, in order.
    private func chooseEarlier(_ review: UndoReview, projectID: String, over window: NSWindow, send: @escaping Send, report: @escaping (String) -> Void) {
        guard let last = review.history.first?.jobID else { return }
        let menu = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 520, height: 26), pullsDown: false)
        for job in review.history.dropFirst() { menu.addItem(withTitle: job.title) }
        menu.setAccessibilityLabel(L("Lavoro fino al quale annullare"))
        let list = NSTextField(wrappingLabelWithString: undoThroughText(review.history, through: review.history[1].jobID))
        list.preferredMaxLayoutWidth = 520
        let stack = NSStackView(views: [menu, list])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 10
        stack.frame = NSRect(x: 0, y: 0, width: 540, height: 220)
        let update = UndoMenuTarget { [weak menu, weak list] in
            guard let menu, let list else { return }
            list.stringValue = undoThroughText(review.history, through: review.history[menu.indexOfSelectedItem + 1].jobID)
        }
        menu.target = update; menu.action = #selector(UndoMenuTarget.changed)
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = L("Fino a quale lavoro annullare?")
        alert.informativeText = L("I lavori di Arc si annullano dal più recente. Scegli il più vecchio da annullare.")
        alert.accessoryView = stack
        alert.addButton(withTitle: L("Annulla fino a qui")).hasDestructiveAction = true
        alert.addButton(withTitle: L("Lascia così"))
        alert.beginSheetModal(for: window) { [weak self] response in
            _ = update
            guard let self else { return }
            guard response == .alertFirstButtonReturn else {
                self.running = false
                report(L("Nessun file cambiato."))
                return
            }
            let target = review.history[menu.indexOfSelectedItem + 1].jobID
            send("/review/restore", ["project_id": projectID, "job_id": target, "last_job_id": last]) { [weak self] code, value in
                self?.undone(code, value, jobID: target, projectID: projectID, redoable: false, over: window, send: send, report: report)
            }
        }
    }

    private func undone(_ code: Int, _ value: [String: Any], jobID: String, projectID: String, redoable: Bool, over window: NSWindow,
                        send: @escaping Send, report: @escaping (String) -> Void) {
        let done = code == 200 ? undoDone(value, jobID: jobID, projectID: projectID) : nil
        guard let done else {
            finish(code == 200 ? L("Il runtime non ha confermato quali file ha ripristinato. Riapri Annulla per controllare.")
                               : undoRefusal(code: code, value: value), over: window, report: report)
            return
        }
        guard redoable else { finish(done, over: window, report: report); return }
        report(done)
        let alert = NSAlert()
        alert.messageText = L("Annulla questo lavoro")
        alert.informativeText = done + L(" Se hai cambiato idea, Rifai rimette il lavoro di Arc.")
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: L("Rifai"))
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self else { return }
            guard response == .alertSecondButtonReturn else { self.running = false; return }
            self.redo(jobID, projectID: projectID, over: window, send: send, report: report)
        }
    }

    private func redo(_ jobID: String, projectID: String, over window: NSWindow, send: @escaping Send, report: @escaping (String) -> Void) {
        send("/review/redo", ["project_id": projectID, "job_id": jobID]) { [weak self] code, value in
            let done = code == 200 ? undoRedone(value, jobID: jobID, projectID: projectID) : nil
            self?.finish(done ?? (code == 200 ? L("Il runtime non ha confermato quali file ha rimesso.") : undoRefusal(code: code, value: value)),
                         over: window, report: report)
        }
    }

    private func finish(_ text: String, title: String = L("Annulla questo lavoro"), details: UndoReview? = nil,
                        over window: NSWindow, report: @escaping (String) -> Void) {
        report(text)
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        if let details { alert.accessoryView = undoDetailsView(details) }
        alert.addButton(withTitle: "OK")
        alert.beginSheetModal(for: window) { [weak self] _ in self?.running = false }
    }
}

/// The action target of the earlier-jobs menu (an alert's accessory has no controller of its own).
final class UndoMenuTarget: NSObject {
    private let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func changed() { action() }
}

// MARK: - The side panel's Changes

/// One line of a unified diff as the Changes section shows it: its kind, its numbers before and after.
struct DiffLine: Equatable {
    enum Kind: Equatable { case context, added, removed, hunk }
    let kind: Kind
    let old: Int?
    let new: Int?
    let text: String
}

/// The diff's lines with their numbers; the `---`/`+++` header and «\ No newline» notes are left out.
/// A hunk header that does not parse keeps its line and numbers nothing after it, with one log line.
func diffLines(_ diff: String) -> [DiffLine] {
    var out: [DiffLine] = []
    var old: Int?, new: Int?
    var inHunk = false
    for line in diff.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
        if line.hasPrefix("@@") {
            inHunk = true
            let numbers = line.split(separator: " ").dropFirst().prefix(2).map { part in
                Int(part.dropFirst().split(separator: ",").first ?? "")
            }
            if numbers.count == 2, let a = numbers[0], let b = numbers[1] { (old, new) = (a, b) } else {
                NSLog("Earendel: unreadable diff hunk header %@", line)
                (old, new) = (nil, nil)
            }
            out.append(DiffLine(kind: .hunk, old: nil, new: nil, text: line))
            continue
        }
        guard inHunk, !line.hasPrefix("\\") else { continue }
        if line.hasPrefix("+") {
            out.append(DiffLine(kind: .added, old: nil, new: new, text: String(line.dropFirst())))
            new = new.map { $0 + 1 }
        } else if line.hasPrefix("-") {
            out.append(DiffLine(kind: .removed, old: old, new: nil, text: String(line.dropFirst())))
            old = old.map { $0 + 1 }
        } else if line.hasPrefix(" ") {
            out.append(DiffLine(kind: .context, old: old, new: new, text: String(line.dropFirst())))
            old = old.map { $0 + 1 }
            new = new.map { $0 + 1 }
        }
    }
    return out
}

/// «+N −M» in green and red; nothing for a file without line counts (a picture, a binary).
func changeCounts(_ file: UndoFile, size: CGFloat = 11.5) -> NSAttributedString {
    let out = NSMutableAttributedString()
    guard let plus = file.plus, let minus = file.minus, plus > 0 || minus > 0 else { return out }
    let font = NSFont.monospacedDigitSystemFont(ofSize: size, weight: .medium)
    out.append(NSAttributedString(string: "+\(plus)", attributes: [.font: font, .foregroundColor: undoAddedColor]))
    out.append(NSAttributedString(string: " −\(minus)", attributes: [.font: font, .foregroundColor: undoRemovedColor]))
    return out
}

/// A row of the Changes list: chevron, the file's icon, name, folder (dimmer), counts and «open».
final class ChangeFileRow: NSView {
    let path: String
    let chevron = NSImageView()
    let name = NSTextField(labelWithString: "")
    let folder = NSTextField(labelWithString: "")
    let counts = NSTextField(labelWithString: "")
    let open = NSButton()
    var onToggle: (() -> Void)?
    var onOpen: (() -> Void)?
    var expanded = false { didSet { describe() } }

    init(_ file: UndoFile) {
        path = file.path
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let icon = NSImageView(image: NSWorkspace.shared.icon(for: UTType(filenameExtension: (file.path as NSString).pathExtension) ?? .data))
        icon.widthAnchor.constraint(equalToConstant: 16).isActive = true
        icon.heightAnchor.constraint(equalToConstant: 16).isActive = true
        chevron.symbolConfiguration = .init(pointSize: 9, weight: .semibold)
        chevron.contentTintColor = .secondaryLabelColor
        chevron.widthAnchor.constraint(equalToConstant: 10).isActive = true
        name.stringValue = (file.path as NSString).lastPathComponent
        name.font = .systemFont(ofSize: 12.5, weight: file.op == "deleted" ? .regular : .medium)
        name.textColor = file.op == "deleted" ? .secondaryLabelColor : .labelColor
        name.lineBreakMode = .byTruncatingMiddle
        let parent = (file.path as NSString).deletingLastPathComponent
        folder.stringValue = parent
        folder.font = .systemFont(ofSize: 11.5)
        folder.textColor = .tertiaryLabelColor
        folder.lineBreakMode = .byTruncatingHead
        folder.isHidden = parent.isEmpty
        counts.attributedStringValue = changeCounts(file)
        for label in [name, folder] { label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal) }
        counts.setContentCompressionResistancePriority(.required, for: .horizontal)
        counts.setContentHuggingPriority(.required, for: .horizontal)
        open.image = NSImage(systemSymbolName: "arrow.up.forward", accessibilityDescription: nil)
        open.symbolConfiguration = .init(pointSize: 10, weight: .medium)
        open.isBordered = false
        open.imagePosition = .imageOnly
        open.contentTintColor = .secondaryLabelColor
        open.toolTip = L("Mostra il file in File")
        open.setAccessibilityLabel(L("Mostra \(name.stringValue) in File"))
        open.target = self
        open.action = #selector(openPressed(_:))
        open.isHidden = file.op == "deleted"
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let row = NSStackView(views: [chevron, icon, name, folder, spacer, counts, open])
        row.spacing = 6
        row.setCustomSpacing(8, after: icon)
        row.alignment = .centerY
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10), row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            row.topAnchor.constraint(equalTo: topAnchor, constant: 5), row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -5),
        ])
        toolTip = file.path
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        let said = [name.stringValue, parent, counts.stringValue].filter { !$0.isEmpty }.joined(separator: ", ")
        setAccessibilityLabel(said)
        describe()
    }

    required init?(coder: NSCoder) { nil }

    private func describe() {
        chevron.image = NSImage(systemSymbolName: expanded ? "chevron.down" : "chevron.right", accessibilityDescription: nil)
        setAccessibilityExpanded(expanded)
    }

    override func mouseUp(with event: NSEvent) {
        guard bounds.contains(convert(event.locationInWindow, from: nil)) else { return }
        onToggle?()
    }

    override func accessibilityPerformPress() -> Bool {
        onToggle?()
        return true
    }

    @objc private func openPressed(_ sender: Any?) { onOpen?() }
}

/// A diff line's row: the numbers before and after, then the text, on a green, red or grey band.
final class DiffLineView: NSView {
    let line: DiffLine

    init(_ line: DiffLine) {
        self.line = line
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        let mono = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)
        func number(_ value: Int?) -> String { value.map { String($0) } ?? "" }
        let numbers = line.kind == .hunk ? "" : number(line.old).leftPadded(5) + number(line.new).leftPadded(5) + "  "
        let mark = line.kind == .added ? "+" : line.kind == .removed ? "−" : " "
        let text = NSMutableAttributedString(string: numbers, attributes: [.font: mono, .foregroundColor: NSColor.tertiaryLabelColor])
        text.append(NSAttributedString(string: line.kind == .hunk ? line.text : mark + " " + line.text,
                                       attributes: [.font: mono, .foregroundColor: line.kind == .hunk ? NSColor.secondaryLabelColor : NSColor.labelColor]))
        let label = NSTextField(labelWithAttributedString: text)
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 1
        label.setContentCompressionResistancePriority(.init(1), for: .horizontal)
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4), label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -4),
            label.topAnchor.constraint(equalTo: topAnchor, constant: 1), label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -1),
        ])
        toolTip = line.kind == .hunk ? nil : line.text
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let color: NSColor
            switch line.kind {
            case .added: color = undoAddedColor.withAlphaComponent(0.16)
            case .removed: color = undoRemovedColor.withAlphaComponent(0.16)
            case .hunk: color = NSColor.secondaryLabelColor.withAlphaComponent(0.08)
            case .context: color = .clear
            }
            layer?.backgroundColor = color.cgColor
        }
    }
}

private extension String {
    func leftPadded(_ width: Int) -> String { count >= width ? self : String(repeating: " ", count: width - count) + self }
}

/// The side panel's Changes: what Arc's last job in the project changed, before that job → now,
/// one row per file with its +added −removed; a click on a row opens its diff in place (several
/// can be open), «Comprimi tutto» closes them, the search field narrows the files by path.
final class ChangesPanelView: NSView, NSSearchFieldDelegate {
    let compared = NSTextField(labelWithString: L("Prima dell’ultimo lavoro di Arc → ora"))
    let request = NSTextField(labelWithString: "")
    let search = NSSearchField()
    let collapse = NSButton()
    let message = NSTextField(wrappingLabelWithString: "")
    private let list = NSStackView()
    private(set) var review: UndoReview?
    /// The files whose diff is open; kept when the review is read again.
    private(set) var expanded: Set<String> = []
    private(set) var rows: [ChangeFileRow] = []
    /// At most this many lines of a file's diff are drawn; the rest is counted.
    static let shownLines = 400
    /// A row's «open»: the window shows the file in the Files section.
    var onOpen: ((String) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        compared.font = .systemFont(ofSize: 12, weight: .semibold)
        compared.textColor = .labelColor
        compared.lineBreakMode = .byTruncatingTail
        request.font = .systemFont(ofSize: 11.5)
        request.textColor = .secondaryLabelColor
        request.lineBreakMode = .byTruncatingTail
        for label in [compared, request] { label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal) }
        search.placeholderString = L("Cerca un file")
        search.controlSize = .small
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(searchChanged(_:))
        search.setAccessibilityLabel(L("Cerca tra i file cambiati"))
        search.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        collapse.title = L("Comprimi tutto")
        collapse.image = NSImage(systemSymbolName: "rectangle.compress.vertical", accessibilityDescription: nil)
        collapse.imagePosition = .imageLeading
        collapse.isBordered = false
        collapse.font = .systemFont(ofSize: 11.5)
        collapse.contentTintColor = EarendelPalette.accent
        collapse.target = self
        collapse.action = #selector(collapseAll(_:))
        collapse.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        message.font = .systemFont(ofSize: 12)
        message.textColor = .tertiaryLabelColor
        message.alignment = .center
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 0
        list.translatesAutoresizingMaskIntoConstraints = false
        let document = ChangesFlipped()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(list)
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = document
        let tools = NSStackView(views: [search, collapse])
        tools.spacing = 8
        [compared, request, tools, scroll, message].forEach { $0.translatesAutoresizingMaskIntoConstraints = false; addSubview($0) }
        NSLayoutConstraint.activate([
            compared.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            compared.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            compared.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -12),
            request.topAnchor.constraint(equalTo: compared.bottomAnchor, constant: 2),
            request.leadingAnchor.constraint(equalTo: compared.leadingAnchor),
            request.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -12),
            tools.topAnchor.constraint(equalTo: request.bottomAnchor, constant: 8),
            tools.leadingAnchor.constraint(equalTo: compared.leadingAnchor),
            tools.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            scroll.topAnchor.constraint(equalTo: tools.bottomAnchor, constant: 8),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor), scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            list.topAnchor.constraint(equalTo: document.topAnchor),
            list.leadingAnchor.constraint(equalTo: document.leadingAnchor),
            list.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            list.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -16),
            message.centerYAnchor.constraint(equalTo: scroll.centerYAnchor),
            message.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 20),
            message.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -20),
        ])
        showMessage(L("Caricamento…"))
    }

    required init?(coder: NSCoder) { nil }

    /// The total of added and removed lines, for the «+» menu.
    var totals: (added: Int, removed: Int) {
        (review?.files ?? []).reduce((0, 0)) { ($0.0 + ($1.plus ?? 0), $0.1 + ($1.minus ?? 0)) }
    }

    /// A word in place of the list: loading, no project, no changes, the host's refusal.
    func showMessage(_ text: String) {
        review = nil
        request.stringValue = ""
        render()
        message.stringValue = text
        message.isHidden = false
    }

    func show(_ review: UndoReview) {
        // A file no longer changed closes; the others stay as the person left them.
        expanded.formIntersection(review.files.map(\.path))
        self.review = review
        let text = review.request.count > 120 ? String(review.request.prefix(120)) + "…" : review.request
        request.stringValue = text.isEmpty ? "" : "«\(text)»"
        request.toolTip = review.request
        render()
        message.stringValue = review.files.isEmpty ? L("Nessuna modifica") : ""
        message.isHidden = !review.files.isEmpty
    }

    /// Opens or closes a file's diff.
    func toggle(_ path: String) {
        if expanded.contains(path) { expanded.remove(path) } else { expanded.insert(path) }
        render()
    }

    @objc func collapseAll(_ sender: Any?) {
        expanded = []
        render()
    }

    @objc private func searchChanged(_ sender: Any?) { render() }
    func controlTextDidChange(_ obj: Notification) { render() }

    /// The files shown: those whose path holds the search's words, without case or accents.
    var shownFiles: [UndoFile] {
        let query = search.stringValue.trimmingCharacters(in: .whitespaces).folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
        let files = review?.files ?? []
        guard !query.isEmpty else { return files }
        return files.filter { $0.path.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil).contains(query) }
    }

    private func render() {
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        rows = []
        collapse.isEnabled = !expanded.isEmpty
        let files = shownFiles
        if review != nil, files.isEmpty, !(review?.files.isEmpty ?? true) {
            add(quiet(L("Nessun file corrisponde alla ricerca.")))
        }
        for file in files {
            let row = ChangeFileRow(file)
            row.expanded = expanded.contains(file.path)
            row.onToggle = { [weak self] in self?.toggle(file.path) }
            row.onOpen = { [weak self] in self?.onOpen?(file.path) }
            rows.append(row)
            add(row)
            if row.expanded { diff(of: file).forEach(add) }
        }
    }

    /// The open file's diff lines, at most `shownLines`, then what is left out.
    private func diff(of file: UndoFile) -> [NSView] {
        guard let text = file.diff, !text.isEmpty else {
            return [quiet(file.op == "deleted" ? L("File cancellato.") : L("Nessuna differenza di testo da mostrare (file non di testo o troppo grande)."))]
        }
        let lines = diffLines(text)
        var views: [NSView] = lines.prefix(Self.shownLines).map(DiffLineView.init)
        let hidden = lines.count - Self.shownLines
        if hidden > 0 { views.append(quiet(hidden == 1 ? L("Un’altra riga non mostrata.") : L("Altre \(hidden) righe non mostrate."))) }
        if file.diffTruncated { views.append(quiet(L("La differenza è tagliata: il file è cambiato molto."))) }
        return views
    }

    private func quiet(_ text: String) -> NSView {
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = .systemFont(ofSize: 11.5)
        label.textColor = .secondaryLabelColor
        let box = NSView()
        label.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 30), label.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -12),
            label.topAnchor.constraint(equalTo: box.topAnchor, constant: 4), label.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -4),
        ])
        return box
    }

    private func add(_ view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        list.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: list.widthAnchor).isActive = true
    }
}

/// The Changes list's document: rows from the top.
private final class ChangesFlipped: NSView {
    override var isFlipped: Bool { true }
}
