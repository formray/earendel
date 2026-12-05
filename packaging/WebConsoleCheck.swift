import Cocoa
import WebKit

/// Checks of the previews' console (WebConsoleView in DeveloperWindow.swift; tests/test_web_console.py
/// compiles and runs it): a page in a WKWebView that is never shown logs at every level, throws and
/// rejects a promise, and the console lists each line with its level. No network: the page is a string,
/// given an http origin as the previews have (with none, WebKit reports an uncaught error only as
/// "Script error.").
@main
enum WebConsoleCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func main() {
        _ = NSApplication.shared
        let console = WebConsoleView(frame: NSRect(x: 0, y: 0, width: 600, height: 160))
        expect(console.counts.stringValue == "nessun messaggio", "empty: \(console.counts.stringValue)")
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController = WKUserContentController()
        console.attach(to: configuration.userContentController)
        let page = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300), configuration: configuration)
        page.loadHTMLString("""
        <!doctype html><title>t</title><script>
        console.log('uno', {n: 1});
        console.info('due');
        console.warn('tre');
        console.error(new TypeError('quattro'));
        Promise.reject('cinque');
        setTimeout(() => { throw new Error('sei'); }, 0);
        setTimeout(() => console.debug('fine'), 50);
        </script>
        """, baseURL: URL(string: "http://127.0.0.1:9/"))
        let deadline = Date().addingTimeInterval(20)
        while Date() < deadline && !console.entries.contains(where: { $0.text == "fine" }) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        let lines = console.entries.map { "\($0.prefix) \($0.text)" }
        for expected in ["log uno {\"n\":1}", "info due", "avviso tre", "errore TypeError: quattro", "errore promessa rifiutata: cinque", "debug fine"] {
            expect(lines.contains(expected), "\(expected) in \(lines)")
        }
        expect(lines.contains { $0.hasPrefix("errore") && $0.contains("sei") }, "an uncaught error: \(lines)")
        expect(console.counts.stringValue.hasPrefix("3 errori · 1 avviso"), console.counts.stringValue)
        expect(console.text.string.contains("[avviso] tre"), console.text.string)

        // Bounded: the newest lines stay.
        for i in 0..<(WebConsoleView.limit + 20) { console.append(WebConsoleEntry(level: "log", text: "riga \(i)")) }
        expect(console.entries.count == WebConsoleView.limit && console.entries.last?.text == "riga \(WebConsoleView.limit + 19)", "bounded")
        expect(WebConsoleEntry(level: "<script>", text: "x").level == "log", "unknown levels are plain log lines")
        console.clear.performClick(nil)
        expect(console.entries.isEmpty && console.counts.stringValue == "nessun messaggio", "Pulisci")
        // Verifica Earendel refreshes once a second only while its window is open (final26).
        let verification = VerificationWindow()
        verification.send = { _, _, done in
            done(200, ["run_id": "check", "state": "finished", "elapsed_ms": 1e100])
        }
        expect(!verification.ticking, "no refresh before the window opens")
        verification.show(token: "", windowID: "check")
        expect(verification.ticking && verification.statusText.contains("— s"), "the open window marks unavailable duration")
        verification.close()
        expect(!verification.ticking, "closing the window stops the refresh")
        verification.show(token: "", windowID: "check")
        expect(verification.ticking, "reopening starts it again")
        verification.close()
        // final26: «Verifica non avviata: memoria insufficiente o pressione di memoria elevata» while
        // «Questo Mac» said 44 GB free. The engine's reason is shown, and «Libera memoria» unloads the
        // idle models.
        var unloads = 0
        let refusing = VerificationWindow()
        refusing.send = { method, suffix, done in
            if method == "POST" && suffix == "/start" { done(409, ["reason": "memory_unavailable", "detail": "libera adesso 1,2 GB, ne servono 2,1"]) } else { done(0, [:]) }
        }
        refusing.unloadIdle = { done in unloads += 1; done(200, ["unloaded": ["Arc Light", "Arc Heavy"], "freed_gb": 31.4]) }
        expect(refusing.freeMemory.isHidden, "Libera memoria only after a memory refusal")
        refusing.start.performClick(nil)
        expect(refusing.statusText == "Verifica non avviata: libera adesso 1,2 GB, ne servono 2,1." && !refusing.freeMemory.isHidden,
               "the reason and the way out: \(refusing.statusText)")
        refusing.freeMemory.performClick(nil)
        expect(unloads == 1 && refusing.freeMemory.isHidden && refusing.statusText == "Liberati 31,4 GB: Arc Light, Arc Heavy. Puoi avviare la verifica.",
               "after Libera memoria: \(refusing.statusText)")
        // Audit 2026-11-29 (#12): the engine lists the levels whose unload it refused; they are named,
        // with what to do, and the button stays for another try (before: «no idle model», close apps).
        refusing.unloadIdle = { done in done(200, ["unloaded": [], "not_unloaded": ["Arc Light"], "freed_gb": 0.0]) }
        refusing.freeMemory.performClick(nil)
        expect(refusing.statusText == "Memoria non liberata: il motore non ha tolto dalla memoria Arc Light. Riprova; se succede ancora, riavvia Earendel." && !refusing.freeMemory.isHidden,
               "every unload refused: \(refusing.statusText)")
        refusing.unloadIdle = { done in done(200, ["unloaded": ["Arc Heavy"], "not_unloaded": ["Arc Light"], "freed_gb": 25.4]) }
        refusing.freeMemory.performClick(nil)
        expect(refusing.statusText == "Liberati 25,4 GB: Arc Heavy. Il motore non ha tolto dalla memoria Arc Light: riprova; se succede ancora, riavvia Earendel." && !refusing.freeMemory.isHidden,
               "one unload refused: \(refusing.statusText)")
        refusing.send = { _, _, done in done(409, ["reason": "memory_unavailable"]) }
        refusing.start.performClick(nil)
        expect(refusing.statusText == "Verifica non avviata: memoria insufficiente." && !refusing.freeMemory.isHidden, "an engine that gives no reason: \(refusing.statusText)")
        // Analizza staticamente: off on a project Arc made, with the reason beside it (0.4.0).
        let made = DeveloperWindow.analysis(imported: false), imported = DeveloperWindow.analysis(imported: true)
        expect(!made.enabled && made.help.contains("progetti importati"), "a project Arc made: \(made)")
        expect(imported.enabled && imported.help == "Prepara una domanda sui sorgenti, senza avviare il progetto.", "imported: \(imported)")
        print("PASS")
    }
}
