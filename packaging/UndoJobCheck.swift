import Cocoa

/// Checks of Annulla questo lavoro (UndoJob.swift), run by tests/test_undo_job.py: the host's review
/// parsed, what the person reads for each case (a job to undo, nothing to undo, a job that cannot be
/// undone), every refusal of the restore, the result, and the sheet's file list with its diff.
@main
enum UndoJobCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    /// The live case (final17): a routine rewrote main.py of progetto-10387a89a3cc.
    static let overwritten: [String: Any] = [
        "project_id": "progetto-10387a89a3cc", "job_id": "j-20261031-2304-ab12", "started": 1_793_574_240.0, "ended": 1_793_574_400.0,
        "outcome": "delivered", "request": "Ogni sera controlla le spese del giorno e aggiorna il riepilogo",
        "files": [
            ["path": "main.py", "op": "modified", "plus": 3, "minus": 41, "changed_outside": false, "diff_truncated": false,
             "diff": "--- a/main.py\n+++ b/main.py\n@@ -1,3 +1,2 @@\n-import csv\n-def riepilogo(righe):\n+print('ok')\n"],
            ["path": "note.txt", "op": "added", "plus": 1, "minus": 0, "changed_outside": false, "diff_truncated": false,
             "diff": "--- a/note.txt\n+++ b/note.txt\n@@ -0,0 +1 @@\n+fatto\n"],
            ["path": "vecchio.py", "op": "deleted", "plus": NSNull(), "minus": NSNull(), "changed_outside": false, "diff": NSNull()],
        ],
        "changed_outside": [String](), "open_intents": [String](), "restorable": true,
    ]

    static func main() {
        // The review the host gives, for the project asked about only.
        guard let review = UndoReview(overwritten, projectID: "progetto-10387a89a3cc") else { expect(false, "review parsed"); return }
        expect(UndoReview(overwritten, projectID: "progetto-altro") == nil, "a reply for another project is refused")
        expect(review.jobID == "j-20261031-2304-ab12" && review.files.count == 3 && review.restorable, "fields")

        guard case let .confirm(title, body, skip) = undoPlan(review), !skip else { expect(false, "a restorable job asks to confirm"); return }
        expect(title == "Annullare questo lavoro?", title)
        expect(body.contains("«Ogni sera controlla le spese del giorno e aggiorna il riepilogo»"), body)
        expect(body.contains("3 file torneranno come erano prima del lavoro"), body)
        expect(body.contains("Gli altri file del progetto restano come sono."), body)
        expect(undoFileLine(review.files[0]) == "main.py · modificato da Arc, torna com’era (+3 −41)", undoFileLine(review.files[0]))
        expect(undoFileLine(review.files[1]) == "note.txt · creato da Arc, verrà tolto", undoFileLine(review.files[1]))
        expect(undoFileLine(review.files[2]) == "vecchio.py · cancellato da Arc, verrà ricreato", undoFileLine(review.files[2]))

        // Nothing to undo.
        let none: [String: Any] = ["project_id": "progetto-10387a89a3cc", "job_id": NSNull(), "files": [[String: Any]](), "restorable": false,
                                   "changed_outside": [String](), "open_intents": [String]()]
        guard let empty = UndoReview(none, projectID: "progetto-10387a89a3cc"), case let .nothing(text) = undoPlan(empty) else {
            expect(false, "no job: nothing to undo"); return
        }
        expect(text.hasPrefix("Nessun lavoro da annullare"), text)

        // Files changed outside Arc after the job: nothing is touched, and the person reads which.
        var outside = overwritten
        outside["restorable"] = false
        outside["changed_outside"] = ["main.py"]
        guard let blocked = UndoReview(outside, projectID: "progetto-10387a89a3cc"), case let .blocked(btitle, bbody) = undoPlan(blocked) else {
            expect(false, "changed outside: blocked"); return
        }
        expect(btitle == "Questo lavoro non si può annullare da qui", btitle)
        expect(bbody.contains("main.py") && bbody.contains("fuori da Arc") && bbody.contains("non tocco niente"), bbody)
        var open = overwritten
        open["restorable"] = false
        open["open_intents"] = ["4.1"]
        if let review = UndoReview(open, projectID: "progetto-10387a89a3cc"), case let .blocked(_, text) = undoPlan(review) {
            expect(text.contains("si è interrotto mentre scriveva"), text)
        } else { expect(false, "open intent: blocked") }
        var missing = overwritten
        missing["restorable"] = false
        if let review = UndoReview(missing, projectID: "progetto-10387a89a3cc"), case let .blocked(_, text) = undoPlan(review) {
            expect(text.contains("copia di prima"), text)
        } else { expect(false, "missing copy: blocked") }

        // The restore's refusals (409 from the host, or no host), each in plain Italian.
        let refusals: [(Int, [String: Any], String)] = [
            (409, ["reason": "not_last_job", "paths": [String]()], "un altro lavoro"),
            (409, ["reason": "changed_outside_arc", "paths": ["main.py"]], "main.py"),
            (409, ["reason": "job_interrupted_during_write", "paths": ["main.py"]], "interrotto"),
            (409, ["reason": "snapshot_missing", "paths": ["main.py"]], "copia di prima"),
            (409, ["reason": "project_busy"], "sta lavorando"),
            (0, [:], "non raggiungibile"),
            (403, [:], "Accesso"),
            (500, [:], "HTTP 500"),
        ]
        for (code, value, needle) in refusals {
            let text = undoRefusal(code: code, value: value)
            expect(text.contains(needle), "\(value): \(text)")
            expect(code == 0 || code == 403 || code == 500 || text.hasSuffix("Nessun file è stato toccato.") || value["reason"] as? String == "project_busy", text)
        }

        // The result.
        let restored: [String: Any] = ["project_id": "progetto-10387a89a3cc", "job_id": "j-20261031-2304-ab12",
                                       "restored": [["path": "main.py", "op": "reverted"], ["path": "note.txt", "op": "removed"],
                                                    ["path": "vecchio.py", "op": "recreated"]]]
        expect(undoDone(restored, jobID: "j-20261031-2304-ab12", projectID: "progetto-10387a89a3cc")
               == "Lavoro annullato: 3 file sono di nuovo come prima (main.py, note.txt, vecchio.py).",
               undoDone(restored, jobID: "j-20261031-2304-ab12", projectID: "progetto-10387a89a3cc") ?? "nil")
        expect(undoDone(restored, jobID: "altro", projectID: "progetto-10387a89a3cc") == nil, "another job's result is not taken as done")

        // Hermes study, point 6: a file changed outside Arc can be left as it is, the others put back.
        var skipping = outside
        skipping["restorable_skipping"] = true
        if let review = UndoReview(skipping, projectID: "progetto-10387a89a3cc"), case let .confirm(_, text, skip) = undoPlan(review) {
            expect(skip, "skip the changed file")
            expect(text.contains("Dopo il lavoro di Arc hai cambiato main.py: resta come è. Gli altri 2 file torneranno"), text)
            // The sheet's list says the same: the file changed outside stays (it said it would go back).
            let kept = undoDetails(review, skip: skip).string
            expect(kept.contains("main.py · cambiato dopo il lavoro di Arc, resta com’è")
                   && !kept.contains("main.py · modificato da Arc") && kept.contains("note.txt · creato da Arc, verrà tolto"), kept)
        } else { expect(false, "skipping: confirm") }
        let skipped: [String: Any] = ["project_id": "progetto-10387a89a3cc", "job_id": "j-1", "skipped": ["main.py"],
                                      "restored": [["path": "note.txt", "op": "removed"]]]
        expect(undoDone(skipped, jobID: "j-1", projectID: "progetto-10387a89a3cc")
               == "Lavoro annullato: 1 file è di nuovo come prima (note.txt). Lasciati come li hai cambiati tu: main.py.",
               undoDone(skipped, jobID: "j-1", projectID: "progetto-10387a89a3cc") ?? "nil")

        // Redo: nothing left to undo, but the last undo can be redone.
        var redoable = none
        redoable["redo"] = ["job_id": "j-1", "request": "Aggiungi le spese", "files": ["main.py", "note.txt"]]
        if let review = UndoReview(redoable, projectID: "progetto-10387a89a3cc"), case let .redo(title, text) = undoPlan(review) {
            expect(title == "Rifare l’ultimo lavoro annullato?", title)
            expect(text == "Hai annullato «Aggiungi le spese» · 2 file. Rifai rimette main.py, note.txt come li aveva lasciati Arc.", text)
        } else { expect(false, "redo offered") }
        let redone: [String: Any] = ["project_id": "progetto-10387a89a3cc", "job_id": "j-1", "redone": ["main.py"]]
        expect(undoRedone(redone, jobID: "j-1", projectID: "progetto-10387a89a3cc")
               == "Lavoro rifatto: 1 file è di nuovo come lo aveva lasciato Arc (main.py).", "redone text")
        expect(undoRedone(redone, jobID: "j-2", projectID: "progetto-10387a89a3cc") == nil, "another job's redo")
        expect(undoRefusal(code: 409, value: ["reason": "newer_job"]).contains("un altro lavoro"), "newer job")
        expect(undoRefusal(code: 409, value: ["reason": "nothing_to_redo"]).hasSuffix("Nessun file è stato toccato."), "nothing to redo")

        L10n.language = "en"
        expect(undoDone(restored, jobID: "j-20261031-2304-ab12", projectID: "progetto-10387a89a3cc")
               == "Job undone: 3 files are back as they were (main.py, note.txt, vecchio.py).", "plural undo")
        expect(undoRedone(redone, jobID: "j-1", projectID: "progetto-10387a89a3cc")
               == "Job redone: 1 file is back as Arc left it (main.py).", "singular redo")
        expect(undoRefusal(code: 409, value: ["reason": "snapshot_missing"]).contains("a file"), "missing path")
        if let review = UndoReview(skipping, projectID: "progetto-10387a89a3cc"), case let .confirm(_, text, _) = undoPlan(review) {
            expect(text.contains("You changed main.py after Arc’s job. It will stay as it is. The other 2 files"), text)
        } else { expect(false, "English skipping confirmation") }
        L10n.language = "it"

        // Earlier jobs: undone newest first, the list says which.
        var three = overwritten
        three["history"] = [["job_id": "j-3", "request": "Ultimo", "files": ["a.py"]], ["job_id": "j-2", "request": "Medio", "files": ["b.py", "c.py"]],
                            ["job_id": "j-1", "request": "Primo", "files": ["a.py"]]]
        guard let older = UndoReview(three, projectID: "progetto-10387a89a3cc") else { expect(false, "history parsed"); return }
        expect(older.history.map(\.jobID) == ["j-3", "j-2", "j-1"], "\(older.history)")
        expect(undoThroughText(older.history, through: "j-2")
               == "Annullo questi 2 lavori, dal più recente al più vecchio:\n1. «Ultimo» · 1 file\n2. «Medio» · 2 file\n\nSe uno non si può annullare mi fermo lì: quelli già annullati restano annullati.",
               undoThroughText(older.history, through: "j-2"))
        let through: [String: Any] = ["project_id": "progetto-10387a89a3cc", "job_id": "j-1", "undone": [["job_id": "j-3"], ["job_id": "j-2"]],
                                      "stopped": ["job_id": "j-1", "reason": "changed_outside_arc", "paths": ["a.py"]]]
        let throughText = undoDone(through, jobID: "j-1", projectID: "progetto-10387a89a3cc") ?? "nil"
        expect(throughText.hasPrefix("2 lavori annullati, dal più recente. Poi mi sono fermato:") && throughText.contains("a.py"), throughText)

        // The sheet's list: every file, then its diff with added and removed lines coloured.
        let details = undoDetails(review)
        let shown = details.string
        expect(shown.contains("main.py · modificato da Arc") && shown.contains("-import csv") && shown.contains("+print('ok')"), shown)
        var red = false, green = false
        details.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: details.length)) { value, range, _ in
            let line = (shown as NSString).substring(with: range)
            if line.hasPrefix("-import"), (value as? NSColor) == undoRemovedColor { red = true }
            if line.hasPrefix("+print"), (value as? NSColor) == undoAddedColor { green = true }
        }
        expect(red && green, "diff lines coloured")
        let view = undoDetailsView(review)
        expect(view.frame.width >= 520 && view.frame.height >= 200, "\(view.frame)")
        changes(review)
        print("PASS")
    }

    /// The side panel's Changes (founder, 2026-11-30): before the last job → now; one row per file
    /// with its icon, name, dimmer folder, +N −M and «open»; a click opens its diff in place with
    /// numbers and green and red bands, several at once; «Comprimi tutto»; the search narrows.
    static func changes(_ review: UndoReview) {
        let lines = diffLines("--- a/x\n+++ b/x\n@@ -3,3 +3,3 @@\n uno\n-due\n+DUE\n tre\n\\ No newline at end of file\n@@ bad @@\n+z\n")
        expect(lines.map(\.kind) == [.hunk, .context, .removed, .added, .context, .hunk, .added], "kinds: \(lines.map(\.kind))")
        expect(lines[1].old == 3 && lines[1].new == 3 && lines[2].old == 4 && lines[2].new == nil && lines[3].new == 4 && lines[4].old == 5 && lines[4].new == 5,
               "numbers: \(lines)")
        expect(lines[6].old == nil && lines[6].new == nil && lines[3].text == "DUE", "an unreadable hunk header numbers nothing, no crash")
        let deep = UndoReview(["project_id": "p", "job_id": "j", "request": "Fai il gioco", "files": [
            ["path": "src/gioco/main.py", "op": "modified", "plus": 4, "minus": 2, "diff": "--- a/m\n+++ b/m\n@@ -1 +1 @@\n-a\n+b\n"],
            ["path": "logo.png", "op": "added", "plus": 0, "minus": 0, "diff": ""],
            ["path": "vecchio.py", "op": "deleted", "plus": NSNull(), "minus": NSNull(), "diff": NSNull()],
        ]], projectID: "p")!
        let view = ChangesPanelView(frame: NSRect(x: 0, y: 0, width: 360, height: 600))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 360, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = view
        view.show(deep)
        view.layoutSubtreeIfNeeded()
        expect(view.compared.stringValue == "Prima dell’ultimo lavoro di Arc → ora" && view.request.stringValue == "«Fai il gioco»", "what is compared")
        expect(view.rows.map(\.name.stringValue) == ["main.py", "logo.png", "vecchio.py"] && view.rows[0].folder.stringValue == "src/gioco"
               && view.rows[1].folder.isHidden, "name and folder: \(view.rows.map(\.folder.stringValue))")
        expect(view.rows[0].counts.stringValue == "+4 −2" && view.rows[1].counts.stringValue.isEmpty && view.rows[2].counts.stringValue.isEmpty,
               "counts only where there are lines: \(view.rows.map(\.counts.stringValue))")
        expect(view.totals == (4, 2), "the menu's total")
        expect(!view.rows[0].open.isHidden && view.rows[2].open.isHidden, "a deleted file has nothing to open")
        var opened: [String] = []
        view.onOpen = { opened.append($0) }
        view.rows[0].open.performClick(nil)
        expect(opened == ["src/gioco/main.py"], "open goes to Files")
        // Click a row: its diff opens in place; another, both open; collapse all closes them.
        _ = view.rows[0].accessibilityPerformPress()
        expect(view.expanded == ["src/gioco/main.py"] && view.rows[0].expanded, "first open")
        let bands = view.subviews.flatMap(allViews).compactMap { $0 as? DiffLineView }
        expect(bands.map(\.line.kind) == [.hunk, .removed, .added], "the diff lines: \(bands.map(\.line.kind))")
        for band in bands { band.updateLayer() }
        expect(bands[1...].allSatisfy { abs(($0.layer?.backgroundColor?.alpha ?? 0) - 0.16) < 0.01 }, "a band behind each changed line")
        _ = view.rows[1].accessibilityPerformPress()
        expect(view.expanded.count == 2 && view.collapse.isEnabled, "several at once")
        view.show(deep)
        expect(view.expanded.count == 2, "kept when the review is read again")
        view.collapseAll(nil)
        expect(view.expanded.isEmpty && !view.collapse.isEnabled && view.rows.allSatisfy { !$0.expanded }, "collapse all")
        view.search.stringValue = "GIOCO"
        view.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
        expect(view.rows.map(\.path) == ["src/gioco/main.py"], "search narrows by path, any case")
        view.search.stringValue = ""
        view.showMessage("Nessun progetto")
        expect(view.rows.isEmpty && !view.message.isHidden && view.totals == (0, 0), "a message in place of the list")
        withExtendedLifetime(window) {}
    }

    static func allViews(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(allViews) }
}
