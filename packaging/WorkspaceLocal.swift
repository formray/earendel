import CryptoKit
import Foundation

/// What the app reads straight from the account's folder, without a host route: the commands Arc
/// ran (the Terminale page). The host writes these files; the app only reads them, and never
/// follows a link out of the folder. The composer's @ references ask the host instead
/// (`/earendel/chat-files`), so the list and the turn agree on the project.
///
/// Layout (host/crates/host/src/task_loop/workspace.rs and host/crates/job/src/journal.rs):
/// `Projects/<sha256(user id)[:24]>/` holds one folder per project, whose
/// `.earendel/journal/<job_id>.jsonl` is the job's journal and `<job_id>/streams/<n>.log` the
/// output of its n-th command.
enum WorkspaceLocal {
    static var projectsRoot: URL {
        if let custom = ProcessInfo.processInfo.environment["EARENDEL_PROJECTS_DIR"], !custom.isEmpty {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Earendel/Projects", isDirectory: true)
    }

    /// The account's folder: the first 24 hex digits of the SHA-256 of the Open WebUI user id.
    static func accountFolder(userID: String, root: URL = projectsRoot) -> URL? {
        guard !userID.isEmpty else { return nil }
        let digest = SHA256.hash(data: Data(userID.utf8)).map { String(format: "%02x", $0) }.joined()
        return root.appendingPathComponent(String(digest.prefix(24)), isDirectory: true)
    }

    /// Which chat each job came from: the host's receipts (`.earendel-jobs/<id>.json`, `chat_id` and
    /// `identity.request_sha256`), by request. Attività's «Apri la chat» opens that session, not
    /// the project's newest (final26). Only regular files, at most 2,000, each under 1 MB.
    static func journals(account: URL, limit: Int = 5, project name: String? = nil) -> [URL] {
        var all: [(url: URL, modified: Date, size: Int)] = []
        for project in (try? FileManager.default.contentsOfDirectory(at: account, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        where isPlainDirectory(project) && (name == nil || project.lastPathComponent == name) {
            let folder = project.appendingPathComponent(".earendel/journal", isDirectory: true)
            all += regularFiles(in: folder).filter { $0.url.pathExtension == "jsonl" }
        }
        return all.sorted { $0.modified > $1.modified }.prefix(limit).map { $0.url }
    }

    private static func regularFiles(in folder: URL) -> [(url: URL, modified: Date, size: Int)] {
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey, .contentModificationDateKey, .fileSizeKey]
        let entries = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys, options: [.skipsHiddenFiles])) ?? []
        return entries.compactMap { url in
            guard let values = try? url.resourceValues(forKeys: Set(keys)),
                  values.isRegularFile == true, values.isSymbolicLink != true else { return nil }
            return (url, values.contentModificationDate ?? .distantPast, values.fileSize ?? 0)
        }
    }

    private static func isPlainDirectory(_ url: URL) -> Bool {
        let values = try? url.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        return values?.isDirectory == true && values?.isSymbolicLink != true
    }

}

/// One command of a job, from its journal: finished (`command` record) or still running (a process
/// tool's `intent` with no `result` yet, in a journal with no `end`).
struct TerminalCommand: Equatable {
    var jobID: String
    var callID: String
    var line: String
    var started: Date?
    var ended: Date?
    var exitCode: Int?
    var timedOut: Bool
    var cancelled: Bool
    var running: Bool
    /// `<project>/.earendel/journal/<job_id>/streams/<n>.log`, once the command has ended.
    var stream: URL?
    /// A host check's profile (`diagnose`, `python_test`…) and the path it looked at.
    var profile: String? = nil
    var path: String? = nil

    /// "In corso", "Uscita 0", "Scaduto", "Interrotto", "Uscita 2".
    var stateText: String {
        if running { return L("In corso") }
        if timedOut { return L("Tempo scaduto") }
        if cancelled { return L("Interrotto") }
        if let exitCode { return L("Uscita \(exitCode)") }
        return L("Non avviato")
    }
}

/// One job's commands, oldest first, with what the Attività page says about it.
struct TerminalJob: Equatable {
    var jobID: String
    var project: String
    var request: String
    var ended: Bool
    var commands: [TerminalCommand]
    var started: Date? = nil
    /// The job's request as `job_start` names it: the key of the host's receipt, which knows the chat.
    /// The chat the job ran for, from `job_start` (journals written before it have none).
    var chatID: String? = nil
    /// The `end` record's time and outcome (`delivered`, `cancelled`, `failed`…).
    var finished: Date? = nil
    var outcome: String? = nil
    /// The last record's time: how long an unfinished job has gone on.
    var lastSeen: Date? = nil
    /// Helpers Arc started (`delegate` calls).
    var helpers = 0
    /// Files written: created, changed, removed.
    var created = 0
    var modified = 0
    var deleted = 0
    /// Undone with "Annulla questo lavoro": the host left `<job>.restored.json` beside its journal.
    var undone = false
}

enum JournalReader {
    /// Journals larger than this are read from their last 4 MB.
    static let readLimit = 4 * 1_048_576

    static func job(at journal: URL) -> TerminalJob? {
        guard let handle = try? FileHandle(forReadingFrom: journal) else { return nil }
        defer { try? handle.close() }
        let size = (try? handle.seekToEnd()) ?? 0
        let start = size > UInt64(readLimit) ? size - UInt64(readLimit) : 0
        try? handle.seek(toOffset: start)
        guard let data = try? handle.readToEnd(), let text = String(data: data, encoding: .utf8) else { return nil }
        let jobID = journal.deletingPathExtension().lastPathComponent
        let folder = journal.deletingLastPathComponent()
        let project = folder.deletingLastPathComponent().deletingLastPathComponent().lastPathComponent
        var job = parse(text, jobID: jobID, project: project, streams: folder.appendingPathComponent(jobID).appendingPathComponent("streams"))
        job.undone = FileManager.default.fileExists(atPath: folder.appendingPathComponent("\(jobID).restored.json").path)
        return job
    }

    static func parse(_ text: String, jobID: String, project: String, streams: URL?) -> TerminalJob {
        var request = ""
        var ended = false
        var started: Date?, finished: Date?, lastSeen: Date?, outcome: String?, chatID: String?
        var helpers = 0, created = 0, modified = 0, deleted = 0
        var commands: [TerminalCommand] = []
        var open: [String: TerminalCommand] = [:]
        var order: [String] = []
        for raw in text.split(separator: "\n") {
            // A torn last line (a crash mid-write) is not JSON and is skipped, as the host does.
            guard let data = raw.data(using: .utf8),
                  let row = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let kind = row["kind"] as? String else { continue }
            let call = row["call_id"] as? String ?? ""
            if let t = date(row["t"]) { lastSeen = t }
            switch kind {
            case "job_start":
                started = date(row["t"])
                chatID = (row["chat_id"] as? String).flatMap(plainChatID)
            case "file":
                switch row["op"] as? String {
                case "create": created += 1
                case "delete": deleted += 1
                default: modified += 1
                }
            case "intent" where row["tool"] as? String == "delegate":
                helpers += 1
            case "request":
                request = row["text"] as? String ?? request
            case "intent" where row["effect"] as? String == "process":
                let args = row["args"] as? [String: Any] ?? [:]
                let tool = row["tool"] as? String ?? ""
                open[call] = TerminalCommand(jobID: jobID, callID: call, line: shownLine(tool: tool, args: args),
                                             started: date(row["t"]), ended: nil, exitCode: nil, timedOut: false,
                                             cancelled: false, running: true, stream: nil,
                                             profile: args["profile"] as? String, path: args["path"] as? String)
                order.append(call)
            case "command":
                var line = row["line"] as? String ?? ""
                if line.isEmpty, let argv = row["argv"] as? [Any] { line = argv.map { "\($0)" }.joined(separator: " ") }
                if line.isEmpty, let profile = row["profile"] as? String { line = L("verifica \(profile)") }
                let n = (row["stream"] as? NSNumber)?.intValue
                commands.append(TerminalCommand(
                    jobID: jobID, callID: call, line: line, started: date(row["started"]), ended: date(row["ended"]),
                    exitCode: (row["exit_code"] as? NSNumber)?.intValue, timedOut: row["timed_out"] as? Bool ?? false,
                    cancelled: row["cancelled"] as? Bool ?? false, running: false,
                    stream: (row["stream_saved"] as? Bool ?? false) ? n.flatMap { streams?.appendingPathComponent("\($0).log") } : nil,
                    profile: row["profile"] as? String, path: row["path"] as? String))
                open[call] = nil
            case "result":
                // A process tool that ran no command (refused, or a web tool) ends here.
                open[call] = nil
            case "end":
                ended = true
                finished = date(row["t"])
                outcome = row["outcome"] as? String
            default:
                break
            }
        }
        if !ended {
            commands += order.compactMap { open[$0] }
        }
        return TerminalJob(jobID: jobID, project: project, request: request, ended: ended, commands: commands,
                           started: started, chatID: chatID, finished: finished, outcome: outcome, lastSeen: lastSeen,
                           helpers: helpers, created: created, modified: modified, deleted: deleted)
    }

    /// The last `limit` bytes of a command's output.
    static func output(_ stream: URL, limit: Int = 16_384) -> String {
        guard let handle = try? FileHandle(forReadingFrom: stream) else { return "" }
        defer { try? handle.close() }
        let size = (try? handle.seekToEnd()) ?? 0
        try? handle.seek(toOffset: size > UInt64(limit) ? size - UInt64(limit) : 0)
        let data = (try? handle.readToEnd()) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    /// A chat id as Open WebUI makes them (loader.js's pattern); anything else is dropped, since
    /// the id becomes part of the address the window opens.
    static func plainChatID(_ id: String) -> String? {
        id.range(of: "^[A-Za-z0-9-]{1,64}$", options: .regularExpression) != nil ? id : nil
    }

    private static func shownLine(tool: String, args: [String: Any]) -> String {
        if let command = args["command"] as? String, !command.isEmpty { return command }
        if let argv = args["command"] as? [Any] { return argv.map { "\($0)" }.joined(separator: " ") }
        if let profile = args["profile"] as? String { return L("verifica \(profile)") }
        if let name = args["name"] as? String, tool == "install_package" { return L("installa \(name)") }
        return tool.replacingOccurrences(of: "_", with: " ")
    }

    private static func date(_ value: Any?) -> Date? {
        guard let text = value as? String else { return nil }
        let format = ISO8601DateFormatter()
        format.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return format.date(from: text)
    }
}

// MARK: - Attività di Arc: the history in plain words

/// Where a job stands, as the Attività page shows it.
enum ActivityState: String, CaseIterable {
    case running, done, stopped, failed, undone

    var title: String {
        switch self {
        case .running: return L("In corso")
        case .done: return L("Finito")
        case .stopped: return L("Fermato")
        case .failed: return L("Non riuscito")
        case .undone: return L("Annullato")
        }
    }

    /// The filter menu's plural.
    var filterTitle: String {
        switch self {
        case .running: return L("In corso")
        case .done: return L("Finiti")
        case .stopped: return L("Fermati")
        case .failed: return L("Non riusciti")
        case .undone: return L("Annullati")
        }
    }

    var symbol: String {
        switch self {
        case .running: return "circle.dotted"
        case .done: return "checkmark.circle.fill"
        case .stopped: return "stop.circle"
        case .failed: return "xmark.octagon.fill"
        case .undone: return "arrow.uturn.backward.circle"
        }
    }
}

/// A job's state: its `end` outcome; without one, running while a command runs, the host lists it
/// as working, or its journal moved in the last two minutes; otherwise it stopped.
func activityState(_ job: TerminalJob, working: Set<String>, now: Date) -> ActivityState {
    // Undone wins over how it ended (live test final20: an undone job still read "Finito").
    if job.undone { return .undone }
    if let outcome = job.outcome ?? (job.ended ? "" : nil) {
        if outcome == "delivered" || outcome == "done" || outcome == "ok" { return .done }
        if outcome.contains("cancel") || outcome.contains("stop") || outcome == "interrupted" { return .stopped }
        return .failed
    }
    if working.contains(job.jobID) || job.commands.contains(where: \.running) { return .running }
    if let seen = job.lastSeen, now.timeIntervalSince(seen) < 120 { return .running }
    return .stopped
}

/// How long the job took, or has been going.
func activityDuration(_ job: TerminalJob, state: ActivityState, now: Date) -> String {
    guard let started = job.started else { return "" }
    let end = state == .running ? now : (job.finished ?? job.lastSeen ?? started)
    return agentElapsedText(Int(max(0, end.timeIntervalSince(started)) * 1000))
}

/// Tests passed and failed in a test run's output: unittest, pytest, cargo, go, swift, node.
func testCounts(_ output: String) -> (passed: Int, failed: Int)? {
    var invalid = false
    func add(_ a: Int, _ b: Int) -> Int {
        let (total, overflow) = a.addingReportingOverflow(b)
        if overflow { invalid = true }
        return overflow ? 0 : total
    }
    func numbers(_ pattern: String) -> [Int] {
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return [] }
        return regex.matches(in: output, range: NSRange(output.startIndex..., in: output)).compactMap { match in
            guard let range = Range(match.range(at: 1), in: output), let n = Int(output[range]) else {
                invalid = true
                return nil
            }
            return n
        }
    }
    let sum = { (pattern: String) in numbers(pattern).reduce(0, add) }
    let passed: Int, failed: Int
    if output.contains("test result:") {
        passed = sum(#"test result: \w+\. (\d+) passed"#)
        failed = sum(#"(\d+) failed;"#)
    } else if let ran = numbers(#"Ran (\d+) tests?"#).last {
        failed = add(numbers(#"failures=(\d+)"#).last ?? 0, numbers(#"errors=(\d+)"#).last ?? 0)
        passed = max(0, ran - failed)
    } else {
        passed = add(sum(#"(\d+) passed"#), sum(#"# pass (\d+)"#))
        failed = add(add(sum(#"(\d+) failed"#), sum(#"(\d+) errors?\b"#)), sum(#"# fail (\d+)"#))
        if passed == 0 && failed == 0 && !invalid { return nil }
    }
    if invalid || passed.addingReportingOverflow(failed).overflow {
        NSLog("Earendel: test counts exceed the supported range")
        return nil
    }
    return (passed, failed)
}

/// One step of a job in plain words, its raw command kept for who asks.
struct ActivityStep: Equatable {
    var text: String
    /// nil while running or when nothing says.
    var ok: Bool?
    var command: TerminalCommand?
    /// Repeats folded into one line ("3 volte").
    var times = 1
}

/// "Ha eseguito i test: 22 passati", "Ha controllato main.py", "Ha compilato il progetto"…
/// `output` reads a finished command's saved output (for the test counts).
func activityText(_ command: TerminalCommand, output: (URL) -> String) -> (text: String, ok: Bool?) {
    let line = command.line.lowercased()
    let profile = (command.profile ?? "").lowercased()
    let has = { (words: [String]) in words.contains { line.contains($0) } }
    let verb: (done: String, doing: String)
    var counts: (passed: Int, failed: Int)?
    if profile == "diagnose" {
        let what = command.path.map { $0.isEmpty ? L("il codice") : $0 } ?? L("il codice")
        verb = (L("Ha controllato ") + what, L("Sta controllando ") + what)
    } else if profile.contains("test") || has(["unittest", "pytest", "cargo test", "npm test", "go test", "swift test", "ctest", "make test", "node --test"]) {
        verb = (L("Ha eseguito i test"), L("Sta eseguendo i test"))
        if !command.running, let stream = command.stream { counts = testCounts(output(stream)) }
    } else if !profile.isEmpty {
        verb = (L("Ha verificato il programma"), L("Sta verificando il programma"))
    } else if has(["pip install", "npm install", "npm ci", "cargo fetch", "cargo add", "brew install", "installa ", "uv add", "uv sync"]) {
        verb = (L("Ha installato le dipendenze"), L("Sta installando le dipendenze"))
    } else if has(["cargo build", "swift build", "swiftc", "go build", "npm run build", "make", "cmake", "clang", "gcc", "tsc", "xcodebuild"]) {
        verb = (L("Ha compilato il progetto"), L("Sta compilando il progetto"))
    } else if has(["python", "node ", "./", "cargo run", "go run", "swift run"]) {
        verb = (L("Ha avviato il programma"), L("Sta avviando il programma"))
    } else {
        verb = (L("Ha eseguito un comando"), L("Sta eseguendo un comando"))
    }
    if command.running { return (verb.doing, nil) }
    if command.timedOut { return (verb.done + L(": tempo scaduto"), false) }
    if command.cancelled { return (verb.done + L(": interrotto"), false) }
    if let counts {
        let total = counts.passed + counts.failed
        // In the app's language (live 2026-12-05: «Ran the tests: 7 passati» on the English app).
        if counts.failed == 0 { return (verb.done + (counts.passed == 1 ? L(": \(counts.passed) passato") : L(": \(counts.passed) passati")), true) }
        return (verb.done + (counts.failed == 1 ? L(": \(counts.failed) fallito su \(total)") : L(": \(counts.failed) falliti su \(total)")), false)
    }
    guard let code = command.exitCode else { return (verb.done, nil) }
    return code == 0 ? (verb.done, true) : (verb.done + L(": non riuscito"), false)
}

/// The job's steps: its commands in order, the same line in a row folded, then what it wrote.
func activitySteps(_ job: TerminalJob, output: (URL) -> String = { JournalReader.output($0) }) -> [ActivityStep] {
    var steps: [ActivityStep] = []
    for command in job.commands {
        let said = activityText(command, output: output)
        if let last = steps.last, last.text == said.text, last.ok == said.ok {
            steps[steps.count - 1].times += 1
            steps[steps.count - 1].command = command
        } else {
            steps.append(ActivityStep(text: said.text, ok: said.ok, command: command))
        }
    }
    var wrote: [String] = []
    if job.created > 0 { wrote.append(job.created == 1 ? L("ha scritto 1 file") : L("ha scritto \(job.created) file")) }
    if job.modified > 0 { wrote.append(job.modified == 1 ? L("ha modificato 1 file") : L("ha modificato \(job.modified) file")) }
    if job.deleted > 0 { wrote.append(job.deleted == 1 ? L("ha tolto 1 file") : L("ha tolto \(job.deleted) file")) }
    if !wrote.isEmpty {
        let text = wrote.joined(separator: ", ")
        steps.append(ActivityStep(text: text.prefix(1).uppercased() + text.dropFirst(), ok: true, command: nil))
    }
    return steps
}
