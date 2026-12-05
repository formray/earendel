import Cocoa
import WebKit

/// Impostazioni › Aspetto without the app (tests/test_appearance.py compiles and runs it): every
/// accent is AA in both themes, the choices are saved and travel with Esporta/Importa, the native
/// look follows them, the page's controls save and apply at once, and the chat's CSS does what it
/// says in a real WKWebView on a page with Open WebUI's classes and chat.css (EARENDEL_CHAT_CSS).
/// Set EARENDEL_APPEARANCE_RENDER to a directory to also get PNGs of the page, light and dark.
@main
enum AppearanceCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    static func wait(_ seconds: Double = 10, until done: () -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while !done() && Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
    }

    static func main() {
        _ = NSApplication.shared
        let defaults = UserDefaults(suiteName: "earendel-appearance-\(UUID().uuidString)")!

        // Contrast: every accent on every surface of its theme, and the text on its fill.
        for accent in AccentChoice.allCases {
            for surface in lightSurfaces { expect(contrastRatio(accent.light, surface) >= 4.5, "\(accent) light on \(String(surface, radix: 16)): \(contrastRatio(accent.light, surface))") }
            for surface in darkSurfaces { expect(contrastRatio(accent.dark, surface) >= 4.5, "\(accent) dark on \(String(surface, radix: 16)): \(contrastRatio(accent.dark, surface))") }
            expect(contrastRatio(accent.fillLight, AccentChoice.onFillLight) >= 4.5, "\(accent) light fill text")
            expect(contrastRatio(accent.fillDark, AccentChoice.onFillDark) >= 4.5, "\(accent) dark fill text")
        }
        // Every theme, light and dark: text, quiet text and accent AA on every surface; the fill's text
        // AA; every chosen accent, resolved on every theme, AA too (or the theme's own takes its place).
        for theme in ThemeChoice.allCases {
            expect(!theme.license.isEmpty && !theme.line.isEmpty, "\(theme): a line and its licence")
            for dark in [false, true] {
                let c = theme.colors(dark: dark)
                for (name, fore) in [("text", c.text), ("muted", c.muted), ("accent", c.accent)] {
                    for surface in [c.page, c.side, c.panel, c.card] {
                        expect(contrastRatio(fore, surface) >= 4.5, "\(theme) \(dark ? "dark" : "light") \(name) on \(String(surface, radix: 16)): \(contrastRatio(fore, surface))")
                    }
                }
                for accent in AccentChoice.allCases {
                    let r = EarendelLook.resolve(theme: theme, accent: accent, dark: dark)
                    for surface in [c.page, c.side, c.panel, c.card] where theme != .earendel {
                        expect(contrastRatio(r.accent, surface) >= 4.5, "\(theme) + \(accent) \(dark): accent on \(String(surface, radix: 16))")
                    }
                    expect(contrastRatio(r.fill, r.onFill) >= 4.5, "\(theme) + \(accent) \(dark): text on the fill \(contrastRatio(r.fill, r.onFill))")
                }
                // Open WebUI's grey scale for the theme runs from the page to the text, in order.
                if theme != .earendel {
                    let ramp = AppearanceSettings.ramp(c, dark: dark)
                    expect(ramp.count == 13 && Set(ramp.map(\.0)).count == 13, "\(theme): the whole grey scale")
                }
            }
        }
        expect(EarendelLook.resolve(theme: .earendel, accent: .earendel, dark: false) == (0x1f5f7a, 0x081321, 0xf2f5f7), "Earendel's look as before")
        expect(abs(contrastRatio(0x000000, 0xffffff) - 21) < 0.01 && abs(contrastRatio(0x777777, 0x777777) - 1) < 0.01, "the contrast formula")
        expect(AccentChoice.earendel.light == 0x1f5f7a && AccentChoice.earendel.dark == 0xc7e6f3 && AccentChoice.earendel.fillLight == 0x081321,
               "Earendel's accent is the logo's")

        // Fonts: every choice is on this Mac (no silent fallback to the system font).
        for font in InterfaceFont.allCases {
            let made = font.font(13, .regular)
            switch font {
            case .system: expect(made == NSFont.systemFont(ofSize: 13), "system font")
            case .rounded, .serif: expect(made.fontName != NSFont.systemFont(ofSize: 13).fontName, "\(font): \(made.fontName)")
            case .avenir: expect(made.familyName == "Avenir Next", "Avenir Next: \(made.familyName ?? "")")
            case .charter: expect(made.familyName == "Charter", "Charter: \(made.familyName ?? "")")
            }
            expect(font.font(13, .semibold).pointSize == 13, "\(font) keeps its size")
        }
        for code in CodeFont.allCases {
            let made = code.font(13)
            expect(made.isFixedPitch || made.fontDescriptor.symbolicTraits.contains(.monoSpace), "\(code) is monospaced: \(made.fontName)")
            if code != .sfMono { expect(made.fontName != NSFont.monospacedSystemFont(ofSize: 13, weight: .regular).fontName, "\(code) is installed") }
        }

        // Saved: the defaults are the look Earendel had; every choice round-trips; junk falls back.
        let first = AppearanceSettings(defaults)
        expect(first == AppearanceSettings() && first.theme == .dark && first.interfaceScale == 100 && first.chatText == 100 && first.chatWidth == .medium && first.composerStyle == .claude, "first look")
        var chosen = AppearanceSettings()
        chosen.theme = .light; chosen.accent = .sage; chosen.font = .serif; chosen.interfaceScale = 125; chosen.chatText = 150; chosen.codeFont = .menlo
        chosen.codeSize = 16; chosen.lineSpacing = .airy; chosen.density = .compact; chosen.chatWidth = .narrow
        chosen.composerStyle = .codex
        chosen.reasoningOpen = true; chosen.reduceMotion = true; chosen.transcriptView = .detailed
        chosen.save(defaults)
        expect(AppearanceSettings(defaults) == chosen, "round trip")
        expect(AppearanceSettings().transcriptView == .normal, "the transcript view starts Normale, as Claude's app")
        expect(defaults.string(forKey: WorkspacePrefs.appearanceKey) == "light" && WorkspacePrefs(defaults: defaults).appearance == .light,
               "the theme shares the View › Aspetto menu's key")
        defaults.set("violet", forKey: AppearanceSettings.accentKey)
        defaults.set(99, forKey: AppearanceSettings.codeSizeKey)
        expect(AppearanceSettings(defaults).accent == .earendel && AppearanceSettings(defaults).codeSize == 14, "unknown values fall back")
        chosen.save(defaults)

        // Esporta / Importa / Ripristina carry the section's keys.
        for (key, kind) in AppearanceSettings.archiveKeys {
            expect(SettingsArchive.keys[key].map { "\($0)" } == "\(kind)", "archive lists \(key)")
        }
        expect(SettingsArchive.keys[WorkspacePrefs.appearanceKey] != nil, "archive lists the theme")
        let archiveDirectory = FileManager.default.temporaryDirectory.appendingPathComponent("appearance-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: archiveDirectory) }
        let engine = DeveloperEngineSetting(url: archiveDirectory.appendingPathComponent("engine.json"))
        let sourceHost = archiveDirectory.appendingPathComponent("source/arc-settings.json")
        let importedHost = archiveDirectory.appendingPathComponent("imported/arc-settings.json")
        var source = ArcHostSettings()
        source.approvalMinutes = 7
        expect(source.save(to: sourceHost), "seed isolated host preferences")
        let file = SettingsArchive.export(defaults, engine: engine, host: sourceHost)
        let other = UserDefaults(suiteName: "earendel-appearance-\(UUID().uuidString)")!
        if case .refused(let reason) = SettingsArchive.apply(file, to: other, engine: engine, host: importedHost) {
            expect(false, "import refused: \(reason)")
        }
        expect(ArcHostSettings(url: importedHost).approvalMinutes == 7, "import writes the fixture's host preferences")
        expect(AppearanceSettings(other) == chosen, "import brings every choice: \(AppearanceSettings(other))")
        SettingsArchive.reset(other, engine: engine, host: importedHost)
        expect(ArcHostSettings(url: importedHost).approvalMinutes == 30, "reset restores the fixture's host preferences")
        expect(AppearanceSettings(other) == AppearanceSettings(), "reset brings the first look back")

        // The native look: accent resolved per appearance, font scaled, density, reduced motion.
        chosen.activate()
        func resolved(_ color: NSColor, _ name: NSAppearance.Name) -> Int {
            var value = 0
            NSAppearance(named: name)!.performAsCurrentDrawingAppearance {
                let c = color.usingColorSpace(.sRGB)!
                value = (Int((c.redComponent * 255).rounded()) << 16) | (Int((c.greenComponent * 255).rounded()) << 8) | Int((c.blueComponent * 255).rounded())
            }
            return value
        }
        expect(resolved(EarendelPalette.accent, .aqua) == AccentChoice.sage.light && resolved(EarendelPalette.accent, .darkAqua) == AccentChoice.sage.dark,
               "native accent follows the choice")
        expect(resolved(EarendelPalette.fill, .aqua) == AccentChoice.sage.light, "native fill follows the choice")
        expect(EarendelLook.font(14, .regular).pointSize == 18 && EarendelLook.rowPadding == 4 && EarendelLook.reducesMotion,
               "native type, density, motion")
        // The sessions sidebar and the native pages follow a theme; Earendel's keeps the system's text.
        var nordLook = AppearanceSettings()
        nordLook.palette = .nord
        nordLook.activate()
        let nordDark = ThemeChoice.nord.colors(dark: true)
        expect(resolved(SidebarPalette.text, .darkAqua) == nordDark.text && resolved(SidebarPalette.background, .darkAqua) == nordDark.side
               && resolved(SidebarPalette.secondary, .darkAqua) == nordDark.muted && resolved(CapabilitiesPalette.page, .darkAqua) == nordDark.panel
               && resolved(EarendelPalette.page, .darkAqua) == nordDark.page, "sidebar and pages in Nord")
        AppearanceSettings().activate()
        expect(resolved(SidebarPalette.text, .aqua) == resolved(NSColor.labelColor, .aqua), "Earendel's sidebar keeps the system's text")
        AppearanceSettings().activate()
        expect(resolved(EarendelPalette.accent, .aqua) == 0x1f5f7a && EarendelLook.font(14, .regular) == NSFont.systemFont(ofSize: 14) && EarendelLook.rowPadding == 8,
               "the first look again")

        // The CSS: only what was chosen; motion follows the Mac too.
        let plain = AppearanceSettings().chatCSS(systemReduceMotion: false)
        expect(!plain.contains("animation-duration") && !plain.contains(".message-listitem"), "no motion or density rules by default")
        expect(AppearanceSettings().chatCSS(systemReduceMotion: true).contains("animation-duration"), "the Mac's Reduce motion reaches the chat")
        expect(!plain.contains("#messages-container") && plain.contains("--earendel-chat-width:58rem"), "chat text and width untouched by default")
        expect(AppearanceSettings.steppedScale(100, up: true) == 110 && AppearanceSettings.steppedScale(100, up: false) == 90
               && AppearanceSettings.steppedScale(175, up: true) == nil && AppearanceSettings.steppedScale(90, up: false) == nil
               && AppearanceSettings.steppedScale(130, up: false) == 125, "⌘+ / ⌘− steps")

        checkInWebView(chosen)
        checkSettingsPage()
        print("PASS")
    }

    /// The style in a real web view: a page with Open WebUI's classes and chat.css, then the script.
    static func checkInWebView(_ chosen: AppearanceSettings) {
        let chatCSS = ProcessInfo.processInfo.environment["EARENDEL_CHAT_CSS"].flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
        expect(chatCSS.contains("--earendel-accent"), "chat.css given (EARENDEL_CHAT_CSS)")
        let html = """
        <html><head><style>\(chatCSS)</style></head><body>
        <p id="outside">Fuori</p><div id="messages-container">
        <div id="col" class="max-w-[58rem] mx-auto"><div class="markdown-prose"><p id="p">Testo</p>
        <a id="a" href="#">link</a><pre id="pre"><code id="code">x = 1</code></pre></div>
        <button id="btn" class="bg-blue-500">Invia</button><div id="anim" style="transition: opacity 2s">.</div><div id="earendel-stack"><span id="stackAccent" style="color:var(--accent)">a</span></div></div></div>
        </body></html>
        """
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800), styleMask: [.borderless], backing: .buffered, defer: false)
        let web = WKWebView(frame: window.contentView!.bounds)
        window.contentView!.addSubview(web)
        window.appearance = NSAppearance(named: .aqua)
        var loaded = false
        final class Done: NSObject, WKNavigationDelegate { var on: () -> Void = {}; func webView(_ w: WKWebView, didFinish n: WKNavigation!) { on() } }
        let done = Done()
        done.on = { loaded = true }
        web.navigationDelegate = done
        web.loadHTMLString(html, baseURL: nil)
        wait { loaded }
        expect(loaded, "test page loads")

        func run(_ script: String) -> String {
            var answer: String?
            web.evaluateJavaScript(script) { value, error in answer = value.map { "\($0)" } ?? "error: \(String(describing: error))" }
            wait { answer != nil }
            return answer ?? "timeout"
        }
        func style(_ id: String, _ property: String) -> String { run("getComputedStyle(document.getElementById('\(id)')).getPropertyValue('\(property)')") }

        // Before: chat.css alone (17 px, petrol accent).
        expect(style("p", "font-size") == "17px", "chat.css's size before: \(style("p", "font-size"))")
        let first = run(chosen.pageScript(systemReduceMotion: false, syncReasoning: false) + ";'ok'")
        expect(first == "ok", "the script runs: \(first)")
        expect(style("p", "font-size") == "25.5px", "chat text 150 %: \(style("p", "font-size"))")
        expect(style("outside", "font-size") == "17px", "the chat text leaves the rest of the page: \(style("outside", "font-size"))")
        expect(style("p", "font-family").contains("ui-serif"), "interface font: \(style("p", "font-family"))")
        expect(style("p", "line-height") == "51px", "line height: \(style("p", "line-height"))")
        expect(style("code", "font-family").hasPrefix("Menlo"), "code font: \(style("code", "font-family"))")
        expect(style("code", "font-size") == "\(chosen.codeSize)px", "code size: \(style("code", "font-size"))")
        expect(style("col", "max-width") == "\(44 * 17)px", "message width: \(style("col", "max-width"))")
        expect(style("a", "color") == "rgb(46, 102, 80)", "accent in light: \(style("a", "color"))")
        expect(style("btn", "background-color") == "rgb(46, 102, 80)", "fill in light: \(style("btn", "background-color"))")
        expect(style("stackAccent", "color") == "rgb(46, 102, 80)", "loader.js's step stack takes the accent: \(style("stackAccent", "color"))")
        expect(style("anim", "transition-duration") == "0s", "reduced motion: \(style("anim", "transition-duration"))")
        expect(run("document.querySelectorAll('#earendel-appearance').length") == "1", "one style element")

        // The window turns dark: the page follows without a reload, with the dark accent.
        _ = run("window.__marker = 1; 'ok'")
        window.appearance = NSAppearance(named: .darkAqua)
        wait(5) { run("document.documentElement.classList.contains('dark')") == "1" }
        expect(run("document.documentElement.classList.contains('dark')") == "1", "dark class follows the window")
        expect(style("a", "color") == "rgb(191, 227, 207)", "accent in dark: \(style("a", "color"))")
        expect(style("btn", "color") == "rgb(8, 19, 33)", "text on the dark fill: \(style("btn", "color"))")
        expect(run("window.__marker") == "1", "no reload")

        // A theme from the gallery: the page and Open WebUI's grey scale take its colours, in dark too.
        var nord = AppearanceSettings()
        nord.palette = .nord
        _ = run(nord.pageScript(systemReduceMotion: false, syncReasoning: false) + ";'ok'")
        expect(run("getComputedStyle(document.body).backgroundColor") == "rgb(46, 52, 64)", "Nord's dark page: \(run("getComputedStyle(document.body).backgroundColor"))")
        expect(run("getComputedStyle(document.documentElement).getPropertyValue('--color-gray-900').trim()") == "#2e3440", "Open WebUI's dark page step")
        expect(style("a", "color") == "rgb(146, 197, 212)", "Nord's accent, made AA: \(style("a", "color"))")

        // A second change replaces the style; the default look gives chat.css's values back.
        _ = run(AppearanceSettings().pageScript(systemReduceMotion: false, syncReasoning: false) + ";'ok'")
        expect(run("document.querySelectorAll('#earendel-appearance').length") == "1", "still one style element")
        expect(style("a", "color") == "rgb(199, 230, 243)" && style("p", "font-size") == "17px" && style("col", "max-width") == "\(58 * 17)px",
               "default look: \(style("a", "color")) \(style("p", "font-size")) \(style("col", "max-width"))")
        expect(style("anim", "transition-duration") == "2s", "motion back")
        window.appearance = NSAppearance(named: .aqua)
        wait(5) { run("document.documentElement.classList.contains('dark')") == "0" }
        expect(style("a", "color") == "rgb(31, 95, 122)", "Earendel's light accent: \(style("a", "color"))")

        checkToolsAndDiffs(web, run: run, style: style)
        checkTranscript(web, run: run, style: style)

        // Reasoning: the script asks Open WebUI's own settings route only when told to.
        let sync = chosen.pageScript(systemReduceMotion: false, syncReasoning: true)
        expect(sync.contains("/api/v1/users/user/settings/update") && sync.contains("expandDetails") && sync.contains("})(true)"), "reasoning sync")
        expect(!chosen.pageScript(systemReduceMotion: false, syncReasoning: false).contains("expandDetails"), "no sync on a plain change")
        // The transcript level: Dettagliata starts Open WebUI's blocks open; the others closed unless
        // «Mostra il ragionamento aperto» asks for it.
        var detailed = AppearanceSettings()
        detailed.transcriptView = .detailed
        expect(detailed.pageScript(systemReduceMotion: false, syncReasoning: true).contains("})(true)"), "Dettagliata starts blocks open")
        var normal = AppearanceSettings()
        normal.transcriptView = .normal
        expect(normal.pageScript(systemReduceMotion: false, syncReasoning: true).contains("})(false)"), "Normale starts them closed")
        expect(detailed.pageScript(systemReduceMotion: false, syncReasoning: false).contains("'data-earendel-transcript-default', 'detailed'"),
               "the default level reaches the page")
        _ = done
    }

    /// loader.js's "Diff cards" and "Tool calls" (EARENDEL_LOADER_JS) on a page made of Open WebUI
    /// 0.11.4's own templates for a tool call (its bordered box with input rows and .tool-call-body)
    /// and a ```diff code block: the app's attributes decide what shows, live, without a reload.
    static func checkToolsAndDiffs(_ web: WKWebView, run: (String) -> String, style: (String, String) -> String) {
        let loader = ProcessInfo.processInfo.environment["EARENDEL_LOADER_JS"].flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
        guard let start = loader.range(of: "// Diff cards") else { return expect(false, "loader.js given (EARENDEL_LOADER_JS)") }
        let fixture = """
        <div class="w-full min-w-0" id="toolLine"><div role="button" tabindex="0"><span>Ha usato cerca_sessioni</span></div></div>
        <div><div id="toolBox" class="border border-gray-50 dark:border-gray-850/30 rounded-2xl my-1.5 p-2.5 space-y-2">
        <div><div class="text-[0.625rem] uppercase tracking-wider">Input</div> <div class="px-1 space-y-0.5"><div class="flex gap-2 text-xs py-0.5"><span class="font-normal shrink-0">query</span> <span class="break-all">uart</span></div></div></div>
        <div><div class="text-[0.625rem] uppercase tracking-wider">Output</div> <div class="tool-call-body w-full max-w-none!"><pre class="text-xs">{"sessions": 2}</pre></div></div>
        </div></div>
        <div class="language-diff" id="diffWrap"><div id="diffBlock"><button class="copy-code-button">Copia</button><pre><code class="language-diff">--- a/src/uart.rs
        +++ b/src/uart.rs
        @@ -1,2 +1,2 @@
         fn main() {
        -    old();
        +    new();
        </code></pre></div></div>
        """
        let json = (try? JSONSerialization.data(withJSONObject: [fixture, String(loader[start.lowerBound...])])).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
        let put = run("""
        (function(){ var parts = \(json); var box = document.createElement('div'); box.id = 'fixture';
          box.innerHTML = parts[0].replace(/\\n {8}/g, '\\n'); document.body.appendChild(box);
          (0, eval)(parts[1]); window.__earendelDiff.scan(); window.__earendelTools.mark(); return 'ok'; })()
        """)
        expect(put == "ok", "fixture and loader.js: \(put)")
        func page(_ tools: ToolView, _ diffs: DiffView) {
            var look = AppearanceSettings()
            look.toolView = tools
            look.diffView = diffs
            _ = run(look.pageScript(systemReduceMotion: false, syncReasoning: false) + ";'ok'")
        }
        let card = "document.querySelector('.earendel-diff')"
        page(.technical, .open)
        expect(run("document.getElementById('toolBox').classList.contains('earendel-tool-detail')") == "1", "the tool box is found in Open WebUI's template")
        expect(style("toolBox", "display") == "block", "Tecnica shows input and output")
        expect(run("\(card).dataset.open + ' ' + !!\(card).querySelector('.lines') + ' ' + getComputedStyle(\(card)).display") == "true true block",
               "diff card open: \(run("\(card).dataset.open"))")
        expect(style("diffBlock", "display") == "none", "Open WebUI's diff block stays hidden under the card")

        page(.product, .closed)
        expect(style("toolBox", "display") == "none" && style("toolLine", "display") == "block", "Prodotto hides the box and keeps the line")
        expect(run("\(card).dataset.open + ' ' + !!\(card).querySelector('.lines') + ' ' + \(card).querySelector('.name').textContent") == "false false uart.rs",
               "Chiusi: the card shows only its name: \(run("\(card).dataset.open"))")
        // The person opens it; the setting does not close it again.
        _ = run("\(card).querySelector('.head').click(); 'ok'")
        page(.product, .closed)
        expect(run("\(card).dataset.open") == "true", "a card the person opened stays open")
        page(.technical, .hidden)
        expect(style("toolBox", "display") == "block" && run("getComputedStyle(\(card)).display") == "none", "Nascosti hides the cards, Tecnica shows the box again")
        page(.technical, .open)
        expect(run("getComputedStyle(\(card)).display") == "block", "cards back")
    }

    /// loader.js's "Transcript view" on Open WebUI 0.11.4's templates (MarkdownTokens.svelte): a group
    /// of steps ([id$=-detail-group], header with aria-label), steps ([id$=-tc], header div[role=button],
    /// the bordered box only while open) and a reasoning Collapsible (button[aria-expanded], content only
    /// while open). The small script below opens and closes them as Svelte does on a click.
    static func checkTranscript(_ web: WKWebView, run: (String) -> String, style: (String, String) -> String) {
        let loader = ProcessInfo.processInfo.environment["EARENDEL_LOADER_JS"].flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
        guard let start = loader.range(of: "// Transcript view") else { return expect(false, "loader.js has the Transcript view section") }
        let section = loader[start.lowerBound...]
        let end = section.range(of: "\n})();\n", options: .regularExpression).map { section[..<$0.upperBound] } ?? section
        let fixture = """
        <div id="message-m1" class="flex w-full"><div class="chat-assistant">
        <div class="w-full space-y-2"><button type="button" aria-expanded="false" id="thinkHead"><div>Thought for 3 seconds</div></button></div>
        <div class="w-full space-y-2"><button type="button" aria-expanded="false" id="liveHead"><div class="w-full flex shimmer">Thinking...</div></button></div>
        <div id="j-0-detail-group" class="w-full min-w-0"><div class="flex w-full min-w-0 items-center gap-2"><button aria-label="Toggle details" aria-expanded="false" id="groupHead">3 steps</button></div></div>
        <p id="answer">Done.</p>
        </div></div>
        """
        let toggles = """
        (function(){
          var box = function(empty){ return '<div><div class="border border-gray-50 rounded-2xl my-1.5 p-2.5 space-y-2">' + (empty ? '' : '<div><div>Input</div><div class="px-1 space-y-0.5"><div class="flex gap-2 text-xs py-0.5"><span>command</span> <span>cargo test</span></div></div></div><div><div>Output</div><div class="tool-call-body"><pre>ok</pre></div></div>') + '</div></div>'; };
          var step = function(id, empty){ return '<div id="' + id + '" class="w-full"><div role="button" tabindex="0"><div class="flex"><div>v</div><div>✓ ' + id + '</div><div class="chev">⌄</div></div></div></div>'; };
          document.addEventListener('click', function(e){
            var head = e.target.closest('#thinkHead, #liveHead, #innerThink, #groupHead, [id$="-tc"] > [role=button]');
            if (!head) return;
            if (head.id !== 'groupHead' && head.tagName === 'BUTTON') {
              var open = head.getAttribute('aria-expanded') !== 'true';
              head.setAttribute('aria-expanded', open ? 'true' : 'false');
              var c = document.getElementById(head.id + 'Body');
              if (open && !c) head.insertAdjacentHTML('afterend', '<div id="' + head.id + 'Body"><blockquote>I read the folder first.</blockquote></div>');
              if (!open && c) c.remove();
            } else if (head.id === 'groupHead') {
              var open = head.getAttribute('aria-expanded') !== 'true';
              head.setAttribute('aria-expanded', open ? 'true' : 'false');
              var g = document.getElementById('groupBody');
              if (open && !g) head.parentNode.insertAdjacentHTML('afterend', '<div id="groupBody">' + step('j-0-0-tc') + '<div class="w-full"><button type="button" aria-expanded="false" id="innerThink"><div>Thought for 2 seconds</div></button></div>' + step('j-0-1-tc', true) + '</div>');
              if (!open && g) g.remove();
            } else {
              var root = head.parentNode;
              var shown = root.querySelector('.rounded-2xl');
              if (shown) shown.parentNode.remove(); else head.insertAdjacentHTML('afterend', box(root.id === 'j-0-1-tc'));
            }
          });
          return 'ok';
        })()
        """
        let json = (try? JSONSerialization.data(withJSONObject: [fixture, String(end)])).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
        let put = run("""
        (function(){ var parts = \(json); var box = document.createElement('div'); box.id = 'transcriptFixture';
          box.innerHTML = parts[0]; document.getElementById('messages-container').appendChild(box);
          (0, eval)(parts[1]); return 'ok'; })()
        """)
        expect(put == "ok" && run(toggles) == "ok", "transcript fixture and loader.js: \(put)")
        _ = run("window.__earendelTranscript.chat = function () { return 'chat-one'; }; 'ok'")
        func level(_ view: TranscriptView) {
            var look = AppearanceSettings()
            look.transcriptView = view
            _ = run(look.pageScript(systemReduceMotion: false, syncReasoning: false) + ";window.__earendelTranscript.apply('chat-one');'ok'")
            _ = run("window.__earendelTranscript.apply('chat-one'); window.__earendelTranscript.apply('chat-one'); 'ok'")
        }
        func shown(_ id: String) -> Bool { run("(function(){var e=document.getElementById('\(id)'); return !!e && e.getClientRects().length > 0;})()") == "1" }
        func boxes() -> String { run("Array.prototype.map.call(document.querySelectorAll('[id$=\"-tc\"]'), function(s){var b=s.querySelector('.rounded-2xl'); return s.id + (b ? (b.getClientRects().length ? ':open' : ':hidden') : ':closed');}).join(' ')") }

        // Open WebUI 0.11.4 groups consecutive reasoning and steps (MarkdownTokens getDisplayTokens). The
        // blocks of a tool call, the group and its steps, start closed at every level and open only on
        // the person's click (founder, 2026-11-29: drawn open they filled the chat; until then the group
        // was opened at every level and Dettagliata opened every step).
        level(.normal)
        expect(!shown("thinkHead") && !shown("groupBody") && shown("groupHead") && shown("answer") && boxes() == "",
               "Normale: no reasoning, the tool call folded on its line: think \(shown("thinkHead")) group \(shown("groupBody")) \(boxes())")
        expect(shown("liveHead"), "Normale still shows that Arc is thinking (its line, not the thoughts)")
        level(.reasoning)
        expect(shown("thinkHead") && !shown("thinkHeadBody") && !shown("groupBody"),
               "Ragionamento: the reasoning in place, folded; the tool call folded")
        level(.detailed)
        expect(shown("thinkHeadBody") && !shown("groupBody"), "Dettagliata: the reasoning open, the tool call folded")
        // The person opens the group: its steps show, each folded on its line; the reasoning in it opens
        // at this level.
        _ = run("document.getElementById('groupHead').click(); 'ok'")
        _ = run("window.__earendelTranscript.apply('chat-one'); window.__earendelTranscript.apply('chat-one'); 'ok'")
        expect(shown("groupBody") && shown("innerThinkBody") && boxes() == "j-0-0-tc:closed j-0-1-tc:closed", "the group the person opened stays open, its steps folded: \(boxes())")
        // A step with nothing inside, once opened, is marked and has nothing to open.
        _ = run("document.querySelector('#j-0-1-tc > [role=button]').click(); window.__earendelTranscript.apply('chat-one'); 'ok'")
        expect(run("document.getElementById('j-0-1-tc').getAttribute('data-earendel-empty')") == "true", "the empty step is marked")
        expect(run("getComputedStyle(document.querySelector('#j-0-1-tc .chev')).display") == "none", "a step with nothing has nothing to open")
        // The person opens a step: it stays open; then folds it: it stays closed.
        _ = run("document.querySelector('#j-0-0-tc > [role=button]').click(); 'ok'")
        _ = run("window.__earendelTranscript.apply('chat-one'); window.__earendelTranscript.apply('chat-one'); 'ok'")
        expect(boxes() == "j-0-0-tc:open j-0-1-tc:closed", "a step the person opened stays open on input and output: \(boxes())")
        _ = run("document.querySelector('#j-0-0-tc > [role=button]').click(); 'ok'")
        _ = run("window.__earendelTranscript.apply('chat-one'); 'ok'")
        expect(boxes() == "j-0-0-tc:closed j-0-1-tc:closed", "a block the person closed stays closed: \(boxes())")
        // Prodotto hides the tool box; Dettagliata shows input and output all the same.
        var product = AppearanceSettings()
        product.toolView = .product
        product.transcriptView = .detailed
        _ = run(product.pageScript(systemReduceMotion: false, syncReasoning: false) + ";'ok'")
        _ = run("document.querySelector('#j-0-0-tc > [role=button]').click(); window.__earendelTools.mark(); 'ok'")
        expect(boxes() == "j-0-0-tc:open j-0-1-tc:closed", "Dettagliata shows the box under Prodotto too: \(boxes())")

        // A chat of its own: the «…» menu's choice wins over the default, for that chat only.
        level(.normal)
        _ = run("window.__earendelTranscript.choose('chat-one', 'detailed'); 'ok'")
        expect(run("window.__earendelTranscript.level('chat-one') + ' ' + window.__earendelTranscript.level('chat-two')") == "detailed normal",
               "per chat: \(run("window.__earendelTranscript.level('chat-one')"))")
        _ = run("window.__earendelTranscript.apply('chat-one'); 'ok'")
        expect(run("document.documentElement.getAttribute('data-earendel-transcript')") == "detailed" && shown("thinkHeadBody"), "the chat's level is drawn")
        // A new default in Impostazioni: other chats follow it, this one keeps its own.
        level(.reasoning)
        expect(run("window.__earendelTranscript.level('chat-one') + ' ' + window.__earendelTranscript.level('chat-two')") == "detailed reasoning",
               "the default moves the others only")

        // The «…» menu of the chat's header (Navbar/Menu.svelte's DropdownMenu): the three levels on
        // top, in the look of its own items, the chat's level ticked; a choice sets it and closes it.
        _ = run("""
        (function(){ var m = document.createElement('div'); m.id = 'chatMenu';
          m.className = 'app-dropdown-menu rounded-xl! p-0.5! select-none min-w-[12.5rem] max-w-[12.5rem] transition';
          m.innerHTML = '<button id="settingsItem" class="flex h-[1.6875rem] w-full items-center gap-2 rounded-xl px-2"><div class="flex items-center">Settings</div></button><hr id="rule" class="border-gray-50/30 mx-1 my-0.5">';
          document.body.appendChild(m); window.__escapes = 0; window.__closes = 0;
          var trigger = document.createElement('button'); trigger.id = 'chat-context-menu-button'; document.body.appendChild(trigger);
          trigger.addEventListener('click', function () { window.__closes++; });
          document.addEventListener('keydown', function (e) { if (e.key === 'Escape') window.__escapes++; });
          window.__earendelTranscript.fill(m); window.__earendelTranscript.fill(m); return 'ok'; })()
        """)
        let items = "Array.prototype.map.call(document.querySelectorAll('#chatMenu .earendel-transcript-item'), function(b){return b.querySelector('.tick').textContent + b.lastChild.textContent;}).join('|')"
        expect(run(items) == "Normale|Ragionamento|✓Dettagliata", "three levels, the chat's ticked, once: \(run(items))")
        expect(run("document.querySelector('#chatMenu .earendel-transcript-item').className.indexOf('h-[1.6875rem]') >= 0 && document.querySelector('#chatMenu').firstElementChild.className === 'earendel-transcript-label' && document.querySelector('#chatMenu').lastElementChild.id === 'rule'") == "1",
               "in the menu's own look, above its items")
        _ = run("document.querySelector('#chatMenu [data-level=reasoning]').click(); 'ok'")
        expect(run("window.__earendelTranscript.level('chat-one') + ' ' + window.__closes + ' ' + window.__escapes") == "reasoning 1 0",
               "the choice is the chat's and closes the menu with its own trigger, no Escape (it stops a recording): \(run("window.__closes + ' ' + window.__escapes"))")
        expect(run(items) == "Normale|✓Ragionamento|Dettagliata", "the tick follows: \(run(items))")

        guard let native = loader.range(of: "// Native right panels: Open WebUI"),
              let nativeEnd = loader.range(of: "// End native right panels.") else {
            return expect(false, "native panel transcript is bundled")
        }
        _ = run(String(loader[native.lowerBound..<nativeEnd.lowerBound]) + """
        ;document.documentElement.setAttribute('data-earendel-panels', 'right');
        window.__earendelTranscript.apply('chat-one'); 'ok'
        """)
        let nativeMessage = "document.getElementById('message-m1')"
        // Each reasoning block is one closed grey line of its own (6a228cbb, founder 2026-11-30: one line
        // per thought, «Thought for N seconds» once done), no longer one switch for the whole answer.
        let thoughts = nativeMessage + ".querySelectorAll('.earendel-thought')"
        let blocks = run(nativeMessage + ".querySelectorAll('.earendel-reasoning').length")
        expect((Int(blocks) ?? 0) > 0 && run(thoughts + ".length") == blocks, "one reasoning line per reasoning block: \(run(thoughts + ".length")) of \(blocks)")
        let done = "document.getElementById('thinkHead').parentElement.previousElementSibling"
        expect(run(done + ".classList.contains('earendel-thought') + ' ' + " + done + ".getAttribute('aria-expanded') + ' ' + " + done + ".textContent") == "true false Thought for 3 seconds\u{203a}",
               "a finished thought is a closed line «Thought for 3 seconds»: \(run(done + ".className + ' ' + " + done + ".getAttribute('aria-expanded') + ' ' + " + done + ".textContent"))")
        expect(run(nativeMessage + ".querySelectorAll('.earendel-history-link').length") == "1", "one activity link per completed answer")
        expect(!shown("thinkHead") && !shown("groupHead") && !shown("j-0-0-tc") && !shown("thinkHeadBody") && shown("answer"), "native chat shows the answer and keeps the steps in the panel")
        _ = run(done + ".click(); 'ok'")
        expect(shown("thinkHeadBody") && !shown("j-0-0-tc"), "the thought's line opens that thought in place")
        // Open WebUI's streaming caret (ResponseMessage.svelte: a pulsing <span> alone in a row of the
        // content) stood on its own line above the live line (live 2026-11-30): hidden while that line shows.
        _ = run("""
        (function(){ var m = document.createElement('div'); m.id = 'caretFixture';  // not a message: the page's scan would take its live line away
          m.innerHTML = '<div class="chat-assistant"><div id="response-content-container"><p id="caretText">Hi</p><div id="caretRow" class="text-[0.9375rem] leading-relaxed"><span class="inline-block w-[0.125rem] h-3.5 bg-gray-400 ml-0.5 animate-pulse align-text-bottom"></span></div></div><a id="caretLive" class="earendel-live-line"><span class="words">Thinking…</span></a></div>';
          document.getElementById('messages-container').appendChild(m); return 'ok'; })()
        """)
        expect(!shown("caretRow") && shown("caretText") && shown("caretLive"), "no stray caret above the live line")
        _ = run("document.getElementById('caretLive').remove(); 'ok'")
        expect(shown("caretRow"), "Open WebUI's caret as it is when no live line shows")
        // An opened grey step group (a plain Collapsible the host writes) shows its command and output as
        // plain text: no code box toolbar (Collapse, Save, Copy), no line numbers, no frame.
        _ = run("""
        (function(){ var m = document.createElement('div'); m.id = 'message-m10';
          m.innerHTML = '<div class="chat-assistant"><div class="w-full space-y-2"><button type="button" aria-expanded="true">Ran 1 command</button><div><p>✓ runs: ls · 0 s</p><div id="cbBox" class="relative flex flex-col rounded-2xl border border-gray-100/30 my-0.5 overflow-clip"><div id="cbBar" class="sticky top-0 left-0 right-0 py-1.5 px-3.5 flex"><button class="copy-code-button">Copy</button></div><div class="language- rounded-t-2xl -mt-8"><div class="pt-6.5 bg-white"></div><div class="cm-editor"><div id="cbGutter" class="cm-gutters">1</div><div id="cbCode" class="cm-content">$ ls</div></div></div></div></div></div></div>';
          document.getElementById('messages-container').appendChild(m);
          window.__earendelTranscript.apply('chat-one'); return 'ok'; })()
        """)
        expect(!shown("cbBar") && !shown("cbGutter") && shown("cbCode") && run("getComputedStyle(document.getElementById('cbBox')).borderTopWidth") == "0px",
               "an opened step shows its command and output as plain text: bar \(shown("cbBar")) gutter \(shown("cbGutter")) border \(run("getComputedStyle(document.getElementById('cbBox')).borderTopWidth"))")
    }

    /// The page in Impostazioni: every indexed row is on it, the controls save and apply at once.
    static func checkSettingsPage() {
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent("appearance-check-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: temp) }
        let defaults = UserDefaults(suiteName: "earendel-appearance-page-\(UUID().uuidString)")!
        let settings = SettingsWindowController(prefs: AvatarPrefs(defaults: defaults, folder: temp), defaults: defaults)
        settings.arc.hostURL = temp.appendingPathComponent("arc-settings.json")
        settings.engine = DeveloperEngineSetting(url: temp.appendingPathComponent("engine.json"))
        settings.anchorFrame = { nil }
        settings.screenFrame = { nil }
        var applied: [(AppearanceSettings, Bool)] = []
        settings.applyAppearance = { applied.append(($0, $1)) }
        settings.show(.appearance)
        expect(settings.current == .appearance && SettingsSection.allCases[1] == .appearance, "Aspetto after Generale")
        expect(NSImage(systemSymbolName: SettingsSection.appearance.symbol, accessibilityDescription: nil) != nil, "Aspetto's symbol")
        let ids = settingsIndex.filter { $0.section == .appearance }.map(\.id)
        expect(ids.count == 19, "indexed rows: \(ids)")
        for id in ids where !["appearancePreview", "palette", "layoutPreset"].contains(id) { expect(settings.row(id)?.control != nil, "row \(id) with its control") }
        expect(settings.layoutPicker.superview === settings.row("layoutPreset"), "the layout cards inside their row")
        expect(settings.row("palette")?.subviews.contains(settings.gallery) == true, "the theme gallery in its row")
        expect(settings.row("appearancePreview")?.subviews.contains(settings.appearancePreview) == true, "the preview on top")
        for (query, id) in [("interlinea", "lineSpacing"), ("chiaro scuro", "theme"), ("solarized", "palette"), ("monospaziato", "codeFont"), ("animazioni", "reduceMotion"),
                            ("ragionamento", "reasoningOpen"), ("zoom", "interfaceScale"), ("strumenti", "toolView"), ("trascrizione", "transcriptView"), ("diff", "diffView"), ("testo messaggi", "chatText"), ("larghezza", "chatWidth"), ("posizione progetto", "composerStyle"), ("densità", "density"), ("colore", "accent")] {
            expect(searchSettings(query).first?.id == id, "search \(query): \(searchSettings(query).map(\.id))")
        }
        expect(settings.composerStyle.selectedSegment == 0 && settings.theme.selectedSegment == 2 && settings.gallery.selected == .earendel && settings.interfaceScale.indexOfSelectedItem == 1 && settings.chatText.indexOfSelectedItem == 1, "the page shows the first look")

        // A subsection shorter than the window starts at the top even on a large display.
        settings.window?.orderOut(nil)
        settings.anchorFrame = { NSRect(x: 0, y: 0, width: 1748, height: 926) }
        settings.show(.appearance, pane: 5)
        if let page = settings.pages[.appearance]?[5] as? SettingsPageView,
           let heading = page.stack.arrangedSubviews.first,
           let row = page.row("composerStyle") {
            settings.window?.contentView?.layoutSubtreeIfNeeded()
            let clip = page.contentView
            let headingFrame = heading.convert(heading.bounds, to: clip)
            let rowFrame = row.convert(row.bounds, to: clip)
            let headingInset = headingFrame.minY - clip.bounds.minY
            let rowInset = rowFrame.minY - clip.bounds.minY
            expect(settings.breadcrumb.frame.height <= 28 && abs(headingInset - 12) < 2 && rowInset < 120,
                   "chat settings breadcrumb \(settings.breadcrumb.frame.height), top inset: heading \(headingInset), first control \(rowInset), viewport \(clip.bounds)")
        } else { expect(false, "chat appearance subsection") }
        settings.window?.orderOut(nil)
        settings.arc.hostURL = temp.appendingPathComponent("arc-settings.json")
        settings.engine = DeveloperEngineSetting(url: temp.appendingPathComponent("engine.json"))
        settings.anchorFrame = { nil }
        settings.show(.appearance, pane: 0)

        // The number field: bounds kept, − and + step, the action once per change.
        final class Sink: NSObject { var count = 0; @objc func changed(_ sender: Any?) { count += 1 } }
        let sink = Sink()
        let number = SettingsControl.number(3, min: 1, max: 4, unit: "sotto-agenti", sink, #selector(Sink.changed(_:)))
        number.plus.performClick(nil)
        number.plus.performClick(nil)
        expect(number.intValue == 4 && sink.count == 1 && !number.plus.isEnabled && number.field.stringValue == "4", "+ stops at the maximum")
        number.field.stringValue = "0"
        number.controlTextDidEndEditing(Notification(name: NSControl.textDidEndEditingNotification, object: number.field))
        expect(number.intValue == 1 && sink.count == 2 && number.field.stringValue == "1" && !number.minus.isEnabled, "a typed 0 becomes the minimum")

        // Chiaro above the gallery, then a card: each saved and applied.
        settings.window?.layoutIfNeeded()
        settings.theme.pick(1)
        expect(AppearanceSettings(defaults).theme == .light && applied.last?.0.theme == .light, "Chiaro picked")
        expect(ThemeChoice.allCases.count >= 10 && settings.gallery.card(0).width > 100 && settings.gallery.bounds.height == ThemeGallery.height,
               "the gallery: \(ThemeChoice.allCases.count) cards in \(settings.gallery.bounds)")
        // Founder decision 2026-11-02: each card is a button of its own for VoiceOver (name, line,
        // chosen or not), and pressing it picks that theme.
        let cards = (settings.gallery.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
        expect(cards.count == ThemeChoice.allCases.count && cards.allSatisfy { $0.accessibilityRole() == .radioButton }
               && cards.map { $0.accessibilityLabel() ?? "" } == ThemeChoice.allCases.map(\.title), "one button per theme card: \(cards.count)")
        let nordCard = cards[ThemeChoice.allCases.firstIndex(of: .nord)!]
        expect(nordCard.accessibilityPerformPress() && settings.gallery.selected == .nord && (nordCard.accessibilityValue() as? Int) == 1,
               "pressing a card picks its theme")
        settings.gallery.pick(0)
        settings.gallery.pick(ThemeChoice.allCases.firstIndex(of: .nord)!)
        expect(AppearanceSettings(defaults).palette == .nord && applied.last?.0.palette == .nord && settings.accent.item(at: 0)?.title == "Del tema",
               "a card picks Nord; the first accent reads Del tema")
        settings.gallery.pick(0)
        applied.removeAll()
        settings.accent.selectItem(at: AccentChoice.allCases.firstIndex(of: .plum)!)
        settings.accent.sendAction(settings.accent.action, to: settings.accent.target)
        expect(AppearanceSettings(defaults).accent == .plum && applied.last?.0.accent == .plum && applied.last?.1 == false, "accent saved and applied")
        expect(settings.appearancePreview.settings.accent == .plum, "preview follows")
        settings.interfaceScale.selectItem(at: 3)
        settings.interfaceScale.sendAction(settings.interfaceScale.action, to: settings.interfaceScale.target)
        expect(AppearanceSettings(defaults).interfaceScale == 125 && applied.count == 2, "interface scale")
        settings.chatText.selectItem(at: 4)
        settings.chatText.sendAction(settings.chatText.action, to: settings.chatText.target)
        expect(AppearanceSettings(defaults).chatText == 150 && applied.count == 3, "chat text")
        // ⌘+ from the View menu elsewhere: the page shows the new scale.
        var stepped = AppearanceSettings(defaults)
        stepped.interfaceScale = 150
        stepped.save(defaults)
        NotificationCenter.default.post(name: EarendelLook.changed, object: nil)
        expect(settings.interfaceScale.titleOfSelectedItem == "150 %", "page follows ⌘+: \(settings.interfaceScale.titleOfSelectedItem ?? "")")
        settings.reasoningOpen.state = .on
        settings.reasoningOpen.sendAction(settings.reasoningOpen.action, to: settings.reasoningOpen.target)
        expect(AppearanceSettings(defaults).reasoningOpen && applied.last?.1 == true, "reasoning asks for the Open WebUI sync")
        settings.transcriptView.selectedSegment = 2
        settings.transcriptView.sendAction(settings.transcriptView.action, to: settings.transcriptView.target)
        expect(AppearanceSettings(defaults).transcriptView == .detailed && applied.last?.1 == true, "the transcript level saves and asks for the sync")

        settings.systemReduceMotion = { true }
        settings.load()
        expect(settings.reduceMotionRow.detailLabel.stringValue.contains("Riduci movimento"), "says the Mac already reduces motion")

        if let directory = ProcessInfo.processInfo.environment["EARENDEL_APPEARANCE_RENDER"], let window = settings.window {
            try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
            let page = settings.pages[.appearance]?.first as? SettingsPageView
            for (name, look, row) in [("light", NSAppearance.Name.aqua, "theme"), ("dark", .darkAqua, "theme"), ("light-theme", .aqua, "theme2"), ("dark-theme", .darkAqua, "theme2"), ("dark-text", .darkAqua, "interfaceFont")] {
                window.appearance = NSAppearance(named: look)
                if let page, let target = settings.row(row == "theme2" ? "theme" : row) { page.reveal(row == "theme" ? page.stack : target) }
                window.contentView?.layoutSubtreeIfNeeded()
                if let view = window.contentView, let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                    view.cacheDisplay(in: view.bounds, to: bitmap)
                    try? bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: directory).appendingPathComponent("aspetto-\(name).png"))
                }
            }
        }
    }
}
