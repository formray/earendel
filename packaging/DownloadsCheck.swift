import Foundation

/// Checks of Downloads.swift (tests/test_downloads_chip.py compiles and runs it). The input is the
/// fixture of host test task_loop::workspace::tests::the_bar_carries_the_engines_downloads_and_says_who_answers_meanwhile.
@main
enum DownloadsCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func status(_ json: String) -> [String: Any] {
        ["line": "Arc pronto", "downloads": try! JSONSerialization.jsonObject(with: Data(json.utf8))]
    }

    static let engine = #"""
    {"downloads_on": true, "active": "qwen3.6:35b-coding", "models": [
     {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true, "done_bytes": 6550000000, "total_bytes": 6550000000, "percent": 100.0, "speed_bps": 0, "eta_s": null, "error": null},
     {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "downloading", "usable": false, "done_bytes": 10180000000, "total_bytes": 22620000000, "percent": 45.0, "speed_bps": 41000000, "eta_s": 303, "error": null},
     {"name": "qwen3-vl:8b", "label": "Immagini", "role": "vision", "state": "queued", "usable": false, "done_bytes": 0, "total_bytes": null, "percent": null, "speed_bps": 0, "eta_s": null, "error": null}]}
    """#

    static func main() {
        let badProgress = ModelDownload(["name": "model", "state": "downloading", "done_bytes": Int64.min, "total_bytes": 1, "eta_s": 1e100])!
        expect(badProgress.percent == nil && badProgress.line.contains("—"), "invalid download readings are unavailable")
        expect(DownloadsStatus(status: nil) == nil && DownloadsStatus(status: ["line": "Arc pronto"]) == nil,
               "no downloads key (Ollama, engine down): no chip")
        guard let d = DownloadsStatus(status: status(engine)) else { return expect(false, "parsed") }
        // The toolchains the engine downloads for a Mac without them (role «packages», rows as
        // facade.rs writes them for a piece): in the chip and its list with their per cent, like a
        // level, and one notice when each is ready.
        let tools = #"""
        {"downloads_on": true, "active": "tools-node", "models": [
         {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true, "done_bytes": 1, "total_bytes": 1},
         {"name": "tools-node", "label": "Node.js (24.19.0)", "role": "packages", "state": "downloading", "usable": false, "done_bytes": 10865023, "total_bytes": 27162556, "percent": 40.0, "speed_bps": 0, "eta_s": null, "error": null, "title": "24.19.0"},
         {"name": "tools-rust", "label": "Rust (1.97.1)", "role": "packages", "state": "queued", "usable": false, "done_bytes": 0, "total_bytes": 204675456, "percent": null, "speed_bps": 0, "eta_s": null, "error": null, "title": "1.97.1"}]}
        """#
        let t = DownloadsStatus(status: status(tools))!
        expect(t.visible && t.current?.name == "tools-node", "a toolchain download shows the chip")
        let more = 1
        expect(t.chipText == "Node.js (24.19.0) · 40%" + L(" · altri \(more)"), "chip: \(t.chipText)")
        expect(t.details.contains("Rust (1.97.1) · " + L("in coda")), "list: \(t.details)")
        let nodeReady = DownloadsStatus(status: status(tools.replacingOccurrences(of: #""state": "downloading", "usable": false, "done_bytes": 10865023"#, with: #""state": "downloaded", "usable": true, "done_bytes": 27162556"#)))!
        expect(nodeReady.newlyUsable(since: t).map(\.name) == ["tools-node"], "Node.js just became usable")
        let node = "Node.js (24.19.0)"
        expect(readyNotice(nodeReady.models[1]) == (L("\(node) è pronto"), L("\(node) è pronto all’uso.")), "notice: \(readyNotice(nodeReady.models[1]))")

        // A selection on an already configured Mac, with its working Heavy available.
        let chosen = DownloadsStatus(status: status(#"{"downloads_on":true,"active":"qwen3.8:27b","models":[{"name":"qwen3.6:35b-coding","role":"heavy","state":"loaded","usable":true},{"name":"qwen3.8:27b","role":"medium","label":"Arc Medium","state":"downloading","usable":false,"done_bytes":125,"total_bytes":1000,"speed_bps":2000000,"eta_s":120}]}"#))!
        expect(chosen.visible && chosen.canPause, "a chosen transfer has the bar and its pause control")
        expect(chosen.chipText == (L10n.isEnglish ? "Arc Medium · 12% · 2.0 MB/s · about 2 min" : "Arc Medium · 12% · 2,0 MB/s · circa 2 min"), chosen.chipText)
        expect(chosen.menuProgress == ["qwen3.8:27b": L10n.isEnglish ? "downloading 12%" : "in download al 12%"],
               "only the downloading chat model gets a menu label")

        if L10n.isEnglish {
            // The English app (wiped install, 2026-11-26: «Immagini · 39% · 43,3 MB/s»): the engine's
            // level names and the numbers follow the app's language, not the Mac's region.
            expect(d.models.map(\.label) == ["Arc Light", "Arc Heavy", "Images"], "level names: \(d.models.map(\.label))")
            expect(d.chipText == "Arc Heavy · 45% · 41.0 MB/s · about 5 min · 1 more", "chip: \(d.chipText)")
            expect(L10n.number(1.26, digits: 1) == "1.3" && L10n.number(36, digits: 1) == "36.0", "a decimal point")
            print("PASS")
            return
        }
        expect(L10n.number(36, digits: 1) == "36,0", "a decimal comma in Italian")
        expect(d.models.map(\.label) == ["Arc Light", "Arc Heavy", "Immagini"], "the engine's order")
        expect(d.visible && d.pending.map(\.label) == ["Arc Heavy", "Immagini"], "visible while models are on their way")
        expect(d.chipText == "Arc Heavy · 45% · 41,0 MB/s · circa 5 min · altri 1", "chip: \(d.chipText)")
        expect(d.models[2].percent == nil && d.models[2].line == "Immagini · in coda", "no total yet, no percent")
        expect(d.models[0].line == "Arc Light · in memoria, pronto", "loaded")
        expect(d.canPause && !d.canResume, "pause offered while downloading")

        // Paused: the engine's state and flag.
        let pausedJSON = engine.replacingOccurrences(of: #""downloads_on": true"#, with: #""downloads_on": true, "paused": true"#)
            .replacingOccurrences(of: #""state": "downloading", "usable": false, "done_bytes": 10180000000, "total_bytes": 22620000000, "percent": 45.0, "speed_bps": 41000000, "eta_s": 303"#,
                                  with: #""state": "paused", "usable": false, "done_bytes": 10180000000, "total_bytes": 22620000000, "percent": 45.0, "speed_bps": 0, "eta_s": null"#)
        let paused = DownloadsStatus(status: status(pausedJSON))!
        expect(paused.paused && paused.canResume && !paused.canPause, "paused: resume offered")
        expect(paused.chipText == "Arc Heavy · in pausa al 45% · altri 1", "paused chip: \(paused.chipText)")

        // Failed: the engine's Italian reason, retried every minute.
        let failedJSON = engine.replacingOccurrences(of: #""state": "downloading", "usable": false, "done_bytes": 10180000000, "total_bytes": 22620000000, "percent": 45.0, "speed_bps": 41000000, "eta_s": 303, "error": null"#,
                                                     with: #""state": "failed", "usable": false, "done_bytes": 10180000000, "total_bytes": 22620000000, "percent": 45.0, "speed_bps": 0, "eta_s": null, "error": "nessuna rete""#)
        let failed = DownloadsStatus(status: status(failedJSON))!
        expect(failed.models[1].line == "Arc Heavy · riprovo tra un minuto: nessuna rete", "failed: \(failed.models[1].line)")

        let gemma = DownloadsStatus(status: status(#"{"models":[{"name":"qwen3.6:35b-coding","label":"Arc Heavy","role":"heavy","title":"Gemma 4 E4B","quant":"Q8_0","state":"downloaded"},{"name":"qwen3-embedding:4b","label":"Documents","role":"embedding","title":"Qwen3 embedding"}]}"#))!
        expect(gemma.pickerRoles == [["name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "title": "Gemma 4 E4B", "quant": "Q8_0"]], "chat receives the role's assigned model and its stable caller id")

        // Heavy lands on disk: one notification, then the chip follows Immagini.
        let readyJSON = engine.replacingOccurrences(of: #""active": "qwen3.6:35b-coding""#, with: #""active": "qwen3-vl:8b""#)
            .replacingOccurrences(of: #""state": "downloading", "usable": false, "done_bytes": 10180000000"#,
                                  with: #""state": "loaded", "usable": true, "done_bytes": 22620000000"#)
        let ready = DownloadsStatus(status: status(readyJSON))!
        expect(ready.newlyUsable(since: d).map(\.label) == ["Arc Heavy"], "Heavy just became usable")
        expect(ready.newlyUsable(since: ready).isEmpty && ready.newlyUsable(since: nil).isEmpty, "no repeat, no notice on first sight")
        expect(readyNotice(ready.models[1]).title == "Arc Heavy è pronto", "notice title")
        expect(ready.chipText == "Immagini · in coda", "chip moves on: \(ready.chipText)")

        // Everything usable: the chip goes away.
        let doneJSON = readyJSON.replacingOccurrences(of: #""state": "queued", "usable": false"#, with: #""state": "downloaded", "usable": true"#)
        expect(!DownloadsStatus(status: status(doneJSON))!.visible, "all usable: no chip")
        // A level too large for this Mac (32 GB: Heavy) is not on its way: no chip for it, said in its row.
        let skipped = DownloadsStatus(status: status(#"{"downloads_on": true, "models": [{"name": "qwen3.5:9b", "label": "Arc Light", "state": "loaded", "usable": true}, {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "state": "skipped", "usable": false}]}"#))!
        expect(!skipped.visible && skipped.details.contains(L("troppo grande per la memoria di questo Mac: non lo scarico")), "skipped: \(skipped.details)")
        // 64 GB, working on Medium: Heavy fits but downloads when the person chooses it (2026-11-28): no
        // chip waiting for it, and its row says how to get it.
        let onRequest = DownloadsStatus(status: status(#"{"downloads_on": true, "models": [{"name": "qwen3.5:9b", "label": "Arc Light", "state": "loaded", "usable": true}, {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "state": "on_request", "usable": false}]}"#))!
        expect(!onRequest.visible && onRequest.details.contains(L("si scarica quando lo scegli")), "on request: \(onRequest.details)")
        // An install from before 2026-12-11: Light usable, its picture projector arriving. The chip shows that
        // download.
        let projector = DownloadsStatus(status: status(#"{"downloads_on": true, "active": "qwen3.5:9b", "models": [{"name": "qwen3.5:9b", "label": "Arc Light", "state": "downloading", "usable": true, "done_bytes": 250000000, "total_bytes": 1000000000}, {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "state": "loaded", "usable": true}]}"#))!
        expect(projector.visible && projector.pending.map { $0.label } == ["Arc Light"], "projector arriving: \(projector.pending.map { $0.label })")
        print("PASS")
    }
}
