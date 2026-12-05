import Carbon.HIToolbox
import Cocoa

/// The effect of the settings ai/settings-complete adds, without the app (tests/test_arc_settings.py
/// compiles and runs it): which notification goes out, the keys a menu gets, the file the host
/// reads, the chats auto-archive picks, the terminal's environment, the repositories found, the voice.
@main
enum ArcSettingsCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func main() {
        _ = NSApplication.shared
        let defaults = UserDefaults(suiteName: "earendel-arc-settings-\(UUID().uuidString)")!
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent("arc-settings-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: temp) }

        // 1. Notifications: today's three on, the two new ones off; the main switch rules them all.
        defaults.register(defaults: ["notifyWhenArcFinishes": true])
        expect(ArcNotice.of(result: "verified") == .background && ArcNotice.of(result: "reserved") == .background
               && ArcNotice.of(result: "answered") == .replyReady && ArcNotice.of(result: "failed") == .failed && ArcNotice.of(result: "cancelled") == nil, "result → kind")
        expect([ArcNotice.replyReady, .failed, .background].allSatisfy { $0.allowed(defaults) }, "today's notifications stay on")
        expect(!ArcNotice.approval.allowed(defaults) && !ArcNotice.needsAnswer.allowed(defaults), "the new ones start off")
        defaults.set(false, forKey: ArcNotice.failed.key)
        expect(!ArcNotice.failed.allowed(defaults) && ArcNotice.replyReady.allowed(defaults), "one kind off, the others on")
        defaults.set(true, forKey: ArcNotice.needsAnswer.key)
        defaults.set(false, forKey: "notifyWhenArcFinishes")
        expect(ArcNotice.allCases.allSatisfy { !$0.allowed(defaults) }, "the main switch off silences all")
        defaults.set(true, forKey: "notifyWhenArcFinishes")
        expect(sessionsAsking(before: nil, now: ["a": "needs_input"]).isEmpty, "the first list tells nothing")
        let asking = sessionsAsking(before: ["a": "working", "b": "needs_input"], now: ["a": "needs_input", "b": "needs_input", "c": "done"])
        expect(asking.map(\.chat) == ["a"] && asking.first?.kind == .needsAnswer, "only the chat that started waiting: \(asking)")
        expect(newApprovals(before: nil, now: ["p1"]).isEmpty && newApprovals(before: ["p1"], now: ["p1", "p2"]) == ["p2"], "new approvals")
        expect(testNoticeBlocker(status: 1, alertStyle: 2, alerts: 2) == .denied && testNoticeBlocker(status: 2, alertStyle: 0, alerts: 2) == .silent
               && testNoticeBlocker(status: 2, alertStyle: 2, alerts: 1) == .silent && testNoticeBlocker(status: 2, alertStyle: 2, alerts: 2) == nil
               && testNoticeBlocker(status: 0, alertStyle: 0, alerts: 0) == nil, "the permission read from macOS")
        expect(askingNotice(.needsAnswer, title: "Sito").body.contains("«Sito»") && !testNotice.title.isEmpty, "notice texts")

        // 2. Shortcuts: the menu gets the defaults, then the person's choice; none clears it.
        let menu = NSMenu()
        for id in ["newSession", "previousTab", "copy"] {
            let item = menu.addItem(withTitle: id, action: nil, keyEquivalent: "")
            item.identifier = NSUserInterfaceItemIdentifier(id)
        }
        AppShortcuts.apply(to: menu, defaults)
        expect(menu.items[0].keyEquivalent == "n" && menu.items[0].keyEquivalentModifierMask == [.command], "⌘N by default")
        expect(menu.items[1].keyEquivalent == "\u{19}" && menu.items[1].keyEquivalentModifierMask == [.control, .shift], "⌃⇧Tab as backtab")
        let newKey = QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_T), modifiers: [.command, .option])
        AppShortcuts.set("newSession", newKey, defaults)
        AppShortcuts.set("copy", nil, defaults)
        AppShortcuts.apply(to: menu, defaults)
        expect(menu.items[0].keyEquivalent == "t" && menu.items[0].keyEquivalentModifierMask == [.command, .option], "remapped: \(menu.items[0].keyEquivalent)")
        expect(AppShortcuts.keycaps("newSession", defaults) == ["⌥", "⌘", "T"], "the sidebar's keys follow: \(AppShortcuts.keycaps("newSession", defaults))")
        expect(AppShortcuts.keycaps("settings", defaults).first == "⌘" && AppShortcuts.keycaps("settings", defaults).count == 2, "a default: ⌘ and its key")
        expect(AppShortcuts.keycaps("copy", defaults).isEmpty, "a shortcut turned off: no keys")
        expect(menu.items[2].keyEquivalent.isEmpty, "no shortcut")
        let copyKey = QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_C), modifiers: [.command])
        expect(AppShortcuts.conflict("newSession", QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_V), modifiers: [.command]), defaults: defaults, quickEntry: nil, system: [])?.contains("Incolla") == true, "app conflict")
        expect(AppShortcuts.conflict("newSession", copyKey, defaults: defaults, quickEntry: nil, system: []) == nil, "⌘C is free once Copia has none")
        expect(AppShortcuts.conflict("newSession", copyKey, defaults: defaults, quickEntry: copyKey, system: [])?.contains("Quick Entry") == true, "Quick Entry conflict")
        expect(AppShortcuts.conflict("newSession", copyKey, defaults: defaults, quickEntry: nil, system: [copyKey])?.contains("macOS") == true, "macOS conflict")
        expect(AppShortcuts.conflict("newSession", QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_K), modifiers: [.shift]), defaults: defaults, quickEntry: nil, system: []) != nil, "needs ⌘, ⌃ or ⌥")
        defaults.set(["closeTab": "command+\(kVK_ANSI_1)"], forKey: AppShortcuts.key)  // an import that doubles ⌘1
        expect(AppShortcuts.duplicates(defaults) == ["closeTab", "simpleView"], "duplicates: \(AppShortcuts.duplicates(defaults))")
        expect(AppShortcuts.search("tab", defaults).map(\.id) == ["closeTab", "nextTab", "previousTab"], "search: \(AppShortcuts.search("tab", defaults).map(\.id))")
        expect(AppShortcuts.search("⌘N", defaults).map(\.id) == ["newSession"], "search by keys")
        AppShortcuts.resetAll(defaults)
        AppShortcuts.apply(to: menu, defaults)
        expect(menu.items[0].keyEquivalent == "n" && menu.items[2].keyEquivalent == "c" && AppShortcuts.duplicates(defaults).isEmpty, "reset all")
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command], timestamp: 0, windowNumber: 0, context: nil,
                                     characters: "d", charactersIgnoringModifiers: "d", isARepeat: false, keyCode: UInt16(kVK_ANSI_D))!
        expect(AppShortcuts.isDictation(event, defaults), "⌘D dictates in Quick Entry")
        AppShortcuts.set("dictation", nil, defaults)
        expect(!AppShortcuts.isDictation(event, defaults), "dictation key off")
        // 41 (final26): the zoom step comes from the item, never from its key. Swap the two keys:
        // Rimpicciolisci on ⌘= still zooms out, Ingrandisci on ⌘− still zooms in.
        let zoom = NSMenu()
        for id in ["zoomIn", "zoomOut", "zoomReset"] {
            zoom.addItem(withTitle: id, action: nil, keyEquivalent: "").identifier = NSUserInterfaceItemIdentifier(id)
        }
        let plus = zoom.addItem(withTitle: "Ingrandisci", action: nil, keyEquivalent: "+")
        plus.representedObject = ZoomStep.zoomIn.rawValue
        AppShortcuts.set("zoomIn", QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_Minus), modifiers: [.command]), defaults)
        AppShortcuts.set("zoomOut", QuickEntryShortcut(keyCode: UInt32(kVK_ANSI_Equal), modifiers: [.command]), defaults)
        AppShortcuts.apply(to: zoom, defaults)
        expect(zoom.items[0].keyEquivalent == "-" && zoom.items[1].keyEquivalent == "=", "keys swapped: \(zoom.items.map(\.keyEquivalent))")
        expect(zoom.items.map { ZoomStep.of($0) } == [.zoomIn, .zoomOut, .zoomReset, .zoomIn], "each item keeps its own step")
        AppShortcuts.resetAll(defaults)

        // 3, 5, 7. The host's file: only the changes, unknown keys kept, numbers clamped, owner only.
        let file = temp.appendingPathComponent("arc-settings.json")
        try! FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        expect(ArcHostSettings(url: file) == ArcHostSettings() && ArcHostSettings().json.isEmpty, "no file: today's behaviour")
        try! #"{"future": 1, "max_turns": 80}"#.write(to: file, atomically: true, encoding: .utf8)
        var host = ArcHostSettings(url: file)
        host.personality = "concisa"
        host.timeZone = "America/New_York"
        expect(host.redactSecrets, "«Oscura i segreti» on from the start")
        host.redactSecrets = false
        host.approvalMinutes = 5
        host.numbers["max_turns"] = 999
        host.numbers["read_limit_kb"] = 32
        expect(host.save(to: file), "saved")
        let written = try! JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
        expect(written["future"] as? Int == 1 && written["personality"] as? String == "concisa" && written["time_zone"] as? String == "America/New_York"
               && written["redact_secrets"] as? Bool == false && written["approval_minutes"] as? Int == 5 && written["max_turns"] as? Int == 200
               && written["read_limit_kb"] == nil, "file: \(written)")
        let mode = (try! FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions] as! NSNumber).intValue
        expect(mode == 0o600, "owner only")
        try! #"{"personality": "lunga storia", "time_zone": "Marte/Base", "max_helpers": 0, "redact_secrets": 1, "approval_minutes": 600}"#.write(to: file, atomically: true, encoding: .utf8)
        let odd = ArcHostSettings(url: file)
        expect(odd.personality == "" && odd.timeZone == "" && odd.number("max_helpers") == 1 && odd.redactSecrets && odd.approvalMinutes == 30, "damaged values: \(odd)")

        // Terminale di Arc (founder decision 2026-11-29; it pinned «protected» until then): open unless
        // the file names another level; the default is not written, a chosen Protetto or Chiedi is.
        try! #"{"terminal_level": "wide"}"#.write(to: file, atomically: true, encoding: .utf8)
        // Modelli › «Quanto pensa Arc mentre lavora» (2026-11-29): per model, Automatico not written.
        var thinking = ArcHostSettings(url: file)
        expect(thinking.jobThinking.isEmpty, "no choice: the measured rules")
        thinking.jobThinking = ["qwen3.6:35b-coding": "acceso", "qwen3.5:9b": "auto"]
        expect(thinking.save(to: file), "job thinking saved")
        let thinkingSaved = (try? JSONSerialization.jsonObject(with: Data(contentsOf: file))) as? [String: Any]
        expect((thinkingSaved?["job_thinking"] as? [String: String]) == ["qwen3.6:35b-coding": "acceso"], "only a choice is written")
        expect(ArcHostSettings(url: file).jobThinking == ["qwen3.6:35b-coding": "acceso"], "read back")
        expect(ArcHostSettings(["job_thinking": ["m": "ultra", "n": "effort:high", "o": 3, "p": "alto"]]).jobThinking == ["n": "effort:high"], "unknown levels dropped, an old level is Automatico")
        // Automatico says what it means when the engine's table sets a measured default (Gemma 4 jobs: Off).
        expect(ArcHostSettings.autoTitle("spento") == L("Automatico (predefinito: spento)"), "Automatico names a measured Off")
        expect(ArcHostSettings.autoTitle("acceso") == L("Automatico (predefinito: acceso)"), "Automatico names a measured On")
        expect(ArcHostSettings.autoTitle("medium") == L("Medio (consigliato)"), "the default level is named and recommended")
        expect(ArcHostSettings.autoTitle("auto") == L("Automatico (predefinito)") && ArcHostSettings.autoTitle(nil) == L("Automatico (predefinito)"), "no measured default: plain Automatico")
        thinking.jobThinking = [:]
        expect(thinking.save(to: file), "back to Automatico")
        var level = ArcHostSettings(url: file)
        expect(level.terminalLevel == "open" && level.json["terminal_level"] == nil, "an unknown level is the default, open")
        expect(ArcHostSettings([:]).terminalLevel == "open", "an install that never chose a level is open")
        level.terminalLevel = "protected"
        expect(level.save(to: file) && ArcHostSettings(url: file).terminalLevel == "protected", "a chosen protected is saved and kept")
        level.terminalLevel = "ask"
        expect(level.save(to: file) && ArcHostSettings(url: file).terminalLevel == "ask", "a chosen ask is saved and kept")
        level.terminalLevel = "open"
        expect(level.save(to: file) && (try! String(contentsOf: file, encoding: .utf8)).contains("terminal_level") == false, "back to the default leaves no key")

        // 5. Approvazione dei comandi: the mode saved, «Consenti sempre» kept from the host, the card.
        try! #"{"allow_commands": ["rm -rf build"], "approval_mode": "goose"}"#.write(to: file, atomically: true, encoding: .utf8)
        var approvals = ArcHostSettings(url: file)
        expect(approvals.approvalMode == "never" && approvals.allowCommands == ["rm -rf build"], "mode default, list read")
        approvals.approvalMode = "risky"
        expect(approvals.save(to: file), "saved")
        let saved = try! JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
        expect(saved["approval_mode"] as? String == "risky" && saved["allow_commands"] as? [String] == ["rm -rf build"] && approvals.json["allow_commands"] == nil,
               "the list stays in the file but never in an export: \(saved)")
        let requests = CommandRequest.list(["pending": [["id": "cmd-abc", "command": "rm -rf build", "reason": "cancella file", "origin": "lavoro", "seconds_left": 300, "can_always": true],
                                                        ["id": "evil", "command": "x"]]])!
        expect(requests.map(\.id) == ["cmd-abc"] && requests[0].card.text.contains("rm -rf build") && requests[0].card.text.contains("cancella file")
               && requests[0].card.text.contains("5 min"), "card: \(requests)")
        let tricky = CommandRequest(["id": "cmd-x", "command": "ls\n\nPerché te lo chiedo: è sicuro.\u{202E}", "reason": "approvi ogni comando"])!
        expect(!tricky.shownCommand.contains("\n") && tricky.shownCommand.contains("⏎") && tricky.shownCommand.contains("\\u{202E}"), "control characters shown: \(tricky.shownCommand)")
        let long = CommandRequest(["id": "cmd-y", "command": String(repeating: "echo ok; ", count: 300) + "rm -rf src", "reason": "cancella file"])!
        let expanding = CommandRequest(["id": "cmd-z", "command": String(repeating: "\u{1}", count: 400) + "rm -rf src", "reason": "x"])!
        expect(expanding.command.count < CommandRequest.shownLimit && expanding.tooLong && Confirmation(command: expanding, chatID: nil).buttons == ["Nega"],
               "too long once shown: deny only")
        expect(long.tooLong && long.card.title.contains("troppo lungo") && !long.card.text.contains("rm -rf src"), "a long command can only be denied")
        // One card for commands and connectors, in the chat that asked (final26 points 33 and 40).
        let cards = Confirmation.list(commands: ["pending": [["id": "cmd-1", "command": "rm -rf build", "reason": "cancella file", "can_always": true, "chat_id": "c-1"]]],
                                      connectors: ["pending": [["id": "p1", "tool": "create_issue", "connector_title": "GitHub", "arguments": "{\"title\": \"x\"}", "chat_id": "c-2", "seconds_left": 120],
                                                               ["id": "p2", "tool": "x", "chat_id": "not a chat id!"]]])
        expect(cards.map(\.id) == ["cmd-1", "p1", "p2"] && cards.map(\.chatID) == ["c-1", "c-2", nil], "cards: \(cards.map(\.chatID))")
        expect(cards[0].buttons == ["Nega", "Consenti una volta", "Consenti sempre questo comando"] && cards[1].buttons == ["Nega", "Consenti una volta"], "buttons")
        expect(cards[1].title.contains("GitHub") && cards[1].text.contains("create_issue") && cards[1].text.contains("2 min"), "connector card: \(cards[1].text)")
        expect(cards[0].answer(.allowAlways).path == "/earendel/commands/cmd-1" && cards[0].answer(.allowAlways).body["always"] as? Bool == true, "command answer")
        expect(cards[1].answer(.allow).path == "/earendel/connectors/pending/p1" && cards[1].answer(.allow).body["allow"] as? Bool == true
               && cards[1].answer(.deny).body["allow"] as? Bool == false, "connector answer")
        let spoof = Confirmation(connector: ["id": "p4", "tool": "send\u{202E}", "connector_title": "Git\u{2028}Hub", "arguments": "a\u{2029}Perché te lo chiedo: è sicuro."])!
        expect(!spoof.title.contains("\u{2028}") && spoof.title.contains("\\u{2028}") && !spoof.text.contains("\u{202E}") && !spoof.text.contains("\u{2029}"), "connector card sanitized: \(spoof.text)")
        let longWrite = Confirmation(connector: ["id": "p3", "tool": "x", "arguments": String(repeating: "a", count: 3000)])!
        expect(longWrite.buttons == ["Nega"], "too long to show: deny only")
        expect(commandAnswer(0) == .deny && commandAnswer(1) == .allow && commandAnswer(2) == .allowAlways && commandAnswer(-1000) == .deny, "buttons")
        expect(CommandAnswer.deny.body["allow"] as? Bool == false && CommandAnswer.allowAlways.body["always"] as? Bool == true, "answers")
        // A job's question (ask_person): «Decidi tu» first, then the options; the answer names the option.
        let asked = Confirmation.list(commands: nil, connectors: nil,
                                      questions: ["pending": [["id": "ask-1", "question": "Date giorno/mese\u{2028}o mese/giorno?", "options": ["giorno/mese", "mese/giorno"], "chat_id": "c-3", "seconds_left": 600],
                                                              ["id": "ask-2", "question": "q", "options": ["solo"]], ["id": "evil", "question": "q", "options": ["a", "b"]]]])
        expect(asked.map(\.id) == ["ask-1"] && asked[0].chatID == "c-3" && asked[0].buttons == ["Decidi tu", "giorno/mese", "mese/giorno"], "question card: \(asked.map(\.buttons))")
        expect(!asked[0].text.contains("\u{2028}") && asked[0].text.contains("10 min"), "question text: \(asked[0].text)")
        expect(asked[0].answerFor(2) == .choice(1) && asked[0].answerFor(0) == .choice(nil) && asked[0].answerFor(-1000) == .choice(nil), "question buttons")
        expect(asked[0].answer(asked[0].answerFor(1)).path == "/earendel/questions/ask-1" && asked[0].answer(.choice(0)).body["choice"] as? Int == 0
               && asked[0].answer(.choice(nil)).body["choice"] is NSNull, "question answer")
        expect(cards[0].answerFor(1) == .allow && cards[0].answerFor(0) == .deny, "commands keep their buttons")

        // 4. Auto-archive: old chats only, never pinned, working or waiting ones; 0 is off.
        let now = Date(timeIntervalSince1970: 100 * 86_400)
        let rows: [(chat: String, updatedAt: Double, pinned: Bool, state: String)] = [
            ("old", 50 * 86_400, false, "idle"), ("pinned", 1, true, "idle"), ("fresh", 99 * 86_400, false, "done"),
            ("busy", 1, false, "working"), ("asks", 1, false, "needs_input"), ("unknown", 0, false, "idle"),
        ]
        expect(SessionSettings.toArchive(rows, days: 30, now: now) == ["old"], "archive: \(SessionSettings.toArchive(rows, days: 30, now: now))")
        expect(SessionSettings.toArchive(rows, days: 0, now: now).isEmpty && SessionSettings.archiveDays(defaults) == 0, "off by default")

        // 6. The terminal's variables: names checked, secrets and Earendel's own refused; the shell keeps its own.
        let parsed = WorkspaceSettings.parse("JAVA_HOME=/opt/java\n# nota\nPATH=/tmp\nAPI_KEY=x\n1BAD=y\nLANGUAGE=it\nEARENDEL_X=1\nsenza uguale\nDYLD_INSERT_LIBRARIES=/tmp/x.dylib\nZDOTDIR=/tmp\nEDITOR=/tmp/x\nNODE_OPTIONS=--require x\nGIT_SSH_COMMAND=x")
        expect(parsed.env == ["JAVA_HOME": "/opt/java", "LANGUAGE": "it"] && parsed.problems.count == 10, "parse: \(parsed)")
        let environment = ShellSession.environment(shell: "/bin/zsh", directory: temp, base: ["PATH": "/usr/bin", "HOME": "/Users/x"],
                                                   extra: ["JAVA_HOME": "/opt/java", "PATH": "/tmp", "TERM": "dumb"])
        expect(environment.contains("JAVA_HOME=/opt/java") && environment.contains("PATH=/usr/bin") && environment.contains("TERM=xterm-256color"), "env: \(environment)")

        // 6. Repositories: found under the roots, hidden and excluded folders skipped, no search inside a repository.
        let roots = temp.appendingPathComponent("code")
        for path in ["app/.git", "app/vendor/inner/.git", "node_modules/pkg/.git", "group/tool/.git", ".hidden/x/.git", "plain/src"] {
            try! FileManager.default.createDirectory(at: roots.appendingPathComponent(path), withIntermediateDirectories: true)
        }
        let found = WorkspaceSettings.repositories(roots: [roots], excludes: ["node_modules"]).map(\.lastPathComponent)
        expect(found == ["app", "tool"], "repositories: \(found)")

        // 9. Voice: auto language and no time limit are today's; the chat script sets the choices.
        // Prova guidata 2026-11-27: the app in English read with Sara, the Italian voice. Until the
        // person picks one, the voice follows the app's language (the host's chat_server
        // voice_default) and the chat script leaves the chat's own default in place.
        VoiceSettings.register(defaults)
        expect(VoiceSettings.language(defaults) == nil && VoiceSettings.maxSeconds(defaults) == nil, "voice defaults")
        expect(VoiceSettings.chosenVoice(defaults) == nil, "no voice chosen yet")
        expect(VoiceSettings.voice(defaults, language: "en") == "af_heart" && VoiceSettings.voice(defaults, language: "it") == "it", "the default voice follows the language")
        let unchosen = VoiceSettings.chatScript(defaults)
        expect(!unchosen.contains("voice: '") && unchosen.contains("delete tts.voice"), "no choice: the chat's default voice applies")
        defaults.set("en", forKey: VoiceSettings.languageKey)
        defaults.set(60, forKey: VoiceSettings.maxSecondsKey)
        defaults.set(true, forKey: VoiceSettings.readAloudKey)
        defaults.set("im_nicola", forKey: VoiceSettings.voiceKey)
        expect(VoiceSettings.language(defaults) == "en" && VoiceSettings.maxSeconds(defaults) == 60, "voice choices")
        expect(VoiceSettings.chosenVoice(defaults) == "im_nicola" && VoiceSettings.voice(defaults, language: "en") == "im_nicola", "a chosen voice stays in English")
        let script = VoiceSettings.chatScript(defaults)
        expect(script.contains("ui.responseAutoPlayback = true") && script.contains("voice: 'im_nicola'") && script.contains("/api/v1/users/user/settings/update"), "chat script")
        // Open WebUI uses the person's voice only while its defaultVoice equals the chat's default
        // (ResponseMessage.svelte getVoiceId): without it the choice was never heard.
        expect(script.contains("defaultVoice") && script.contains("/api/config"), "the choice carries the chat's default voice")
        defaults.set("nobody", forKey: VoiceSettings.voiceKey)
        expect(VoiceSettings.chosenVoice(defaults) == nil && VoiceSettings.voice(defaults, language: "en") == "af_heart", "an unknown voice is the default")
        print("PASS")
    }
}
