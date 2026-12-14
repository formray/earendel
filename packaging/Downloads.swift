import Foundation

/// The models that download in the background after setup (progressive start, EAR-132): Light is
/// ready when the work window opens; Heavy, embedding, vision and Medium follow. The data is the
/// host's `GET /earendel/status` → `downloads` (embedded engine, ai/progressive-startup 9a364c4d);
/// it is absent with Ollama, and then nothing is shown. Pure logic: the chip's text, the list in
/// its popover, the models that just became usable (for the notification).
struct ModelDownload: Equatable {
    var name: String
    var label: String
    var role: String
    /// queued, downloading, paused, failed, downloaded, loaded, missing
    var state: String
    var usable: Bool
    var done: Int64
    var total: Int64?
    var speed: Double
    var eta: Double?
    var error: String?
    /// Why it downloads again (`note`): a model whose file failed its checksum, in the app's language.
    var note: String?
    /// The model itself (the engine's `/earendel/downloads`, final26): quantization, context, slots,
    /// file and size on disk; nil from an older engine or before the download.
    var quant: String?
    var context: Int?
    var slots: Int?
    var path: String?
    var size: Int64?
    /// The model the level uses now (`model`): Arc's own name, or the one chosen with «Usa per».
    var model: String?
    /// The name a person reads on the level's card (`title`, «Qwen3.6 35B-A3B coding»); nil from an
    /// older engine.
    var title: String?

    init?(_ value: [String: Any]) {
        guard let name = value["name"] as? String, !name.isEmpty else { return nil }
        self.name = name
        label = engineLabel((value["label"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? name)
        role = value["role"] as? String ?? ""
        state = value["state"] as? String ?? "queued"
        usable = value["usable"] as? Bool ?? false
        done = (value["done_bytes"] as? NSNumber)?.int64Value ?? 0
        total = (value["total_bytes"] as? NSNumber)?.int64Value
        speed = (value["speed_bps"] as? NSNumber)?.doubleValue ?? 0
        eta = (value["eta_s"] as? NSNumber)?.doubleValue
        error = (value["error"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        note = (value["note"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        quant = (value["quant"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        context = (value["ctx"] as? NSNumber)?.intValue
        slots = (value["slots"] as? NSNumber)?.intValue
        path = (value["path"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        size = (value["size_bytes"] as? NSNumber)?.int64Value
        model = (value["model"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        title = (value["title"] as? String).flatMap { $0.isEmpty ? nil : $0 }
    }

    /// From bytes only, rounded down: 100 only when every byte is there.
    var percent: Int? {
        guard let total else { return nil }
        return L10n.downloadPercent(done: done, total: total)
    }

    /// "Arc Heavy · 45% · 41,0 MB/s · circa 6 min", or the state in words.
    var line: String {
        var parts = [label]
        switch state {
        case "downloading":
            if let percent { parts.append("\(percent)%") }
            if speed > 0 { parts.append(L10n.number(speed / 1_000_000, digits: 1) + " MB/s") }
            if let eta { parts.append(downloadRemaining(eta)) }
            if let note { parts.append(note) }
        case "paused": parts.append(percent.map { L("in pausa al \($0)%") } ?? L("in pausa"))
        case "queued": parts.append(L("in coda"))
        case "failed": parts.append(L("riprovo tra un minuto") + (error.map { ": \($0)" } ?? ""))
        case "loaded": parts.append(L("in memoria, pronto"))
        case "downloaded": parts.append(L("scaricato, pronto all’uso"))
        case "missing": parts.append(L("download disattivati"))
        case "skipped": parts.append(L("troppo grande per la memoria di questo Mac: non lo scarico"))
        // Fits, but this Mac works on a smaller level (64 GB: Medium): downloaded when chosen.
        case "on_request": parts.append(L("si scarica quando lo scegli"))
        default: parts.append(state)
        }
        return parts.joined(separator: " · ")
    }
}

struct DownloadsStatus: Equatable {
    var models: [ModelDownload]
    var active: String?
    var paused: Bool
    var on: Bool
    /// The model the engine works on (`working`, a level's caller name): the level Arc works at on this Mac.
    var working: String?

    /// nil when the host has no `downloads` (Ollama, engine not answering): the chip hides.
    init?(status: [String: Any]?) {
        guard let value = status?["downloads"] as? [String: Any] else { return nil }
        models = (value["models"] as? [[String: Any]] ?? []).compactMap(ModelDownload.init)
        active = (value["active"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        paused = value["paused"] as? Bool ?? false
        on = value["downloads_on"] as? Bool ?? true
        working = (value["working"] as? String).flatMap { $0.isEmpty ? nil : $0 }
    }

    /// Only changes to an active role's identity refresh the chat's model selector.
    var pickerRoles: [[String: String]] {
        models.compactMap { model in
            guard ["light", "medium", "heavy"].contains(model.role), let title = model.title else { return nil }
            return ["name": model.name, "label": model.label, "role": model.role, "title": title, "quant": model.quant ?? ""]
        }
    }

    /// The models still on their way (not usable yet), or a usable level whose picture projector is arriving (an
    /// install from before 2026-12-11: the engine shows that download).
    /// A model too large for this Mac («skipped») is not on its way, nor one downloaded only when the
    /// person chooses it («on_request»).
    var pending: [ModelDownload] {
        models.filter { (!$0.usable || ["downloading", "queued", "paused", "failed"].contains($0.state)) && $0.state != "skipped" && $0.state != "on_request" }
    }

    /// The chip shows only while something is still on its way.
    var visible: Bool { on && !pending.isEmpty }

    /// The model the chip is about: the one downloading (or paused), else the first pending.
    var current: ModelDownload? {
        models.first { $0.name == active } ?? pending.first { $0.state == "downloading" || $0.state == "paused" } ?? pending.first
    }

    var chipText: String {
        guard let current else { return "" }
        let more = pending.count - 1
        return current.line + (more > 0 ? L(" · altri \(more)") : "")
    }

    /// Short progress for the chat selector's rows, keyed by Open WebUI's model ID.
    var menuProgress: [String: String] {
        var labels: [String: String] = [:]
        for model in models where ["light", "medium", "heavy"].contains(model.role) && model.state == "downloading" {
            labels[model.name] = model.percent.map { L("in download al \($0)%") } ?? L("in download")
        }
        return labels
    }

    /// Pause is offered while a download runs; resume while paused.
    var canPause: Bool { !paused && pending.contains { $0.state == "downloading" || $0.state == "queued" } }
    var canResume: Bool { paused }

    /// Every model, for the popover.
    var details: String {
        models.map { $0.line }.joined(separator: "\n")
    }

    /// Models that went from not usable to usable since `previous`: one notification each.
    func newlyUsable(since previous: DownloadsStatus?) -> [ModelDownload] {
        guard let previous else { return [] }
        let before = Dictionary(previous.models.map { ($0.name, $0.usable) }, uniquingKeysWith: { a, _ in a })
        return models.filter { $0.usable && before[$0.name] == false }
    }
}

/// The notification's text when a model becomes usable.
func readyNotice(_ model: ModelDownload) -> (title: String, body: String) {
    let body: String
    switch model.role {
    case "heavy": body = L("Da ora risponde \(model.label) nelle chat e nei progetti che lo chiedono.")
    case "medium": body = L("\(model.label) è pronto all’uso.")
    case "embedding": body = L("La ricerca nei documenti è pronta.")
    default: body = L("\(model.label) è pronto all’uso.")
    }
    return (L("\(model.label) è pronto"), body)
}

/// "circa 6 min", the same words as the setup screen (SetupModel.swift has the twin for setup).
private func downloadRemaining(_ seconds: Double) -> String {
    if seconds < 60 { return L("meno di un minuto") }
    guard let minutes = L10n.measuredInteger((seconds / 60).rounded(), field: "download time remaining") else { return "—" }
    if minutes < 60 { return L("circa \(minutes) min") }
    let hours = minutes / 60, rest = minutes % 60
    return rest == 0 ? L("circa \(hours) h") : L("circa \(hours) h \(rest) min")
}
