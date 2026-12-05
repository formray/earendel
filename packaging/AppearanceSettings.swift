import Cocoa

/// Impostazioni › Aspetto: the choices, where they are saved, the CSS the chat gets and what the
/// native views read (EarendelLook in Palette.swift). Pure logic; AppearanceCheck.swift measures
/// it (contrast of every theme and accent, the CSS in a real WKWebView). Rules: docs/ui-settings.md.

enum InterfaceFont: String, CaseIterable {
    case system, rounded, serif, avenir, charter

    var title: String {
        switch self {
        case .system: return L("Sistema (SF Pro)")
        case .rounded: return L("Arrotondato (SF Pro Rounded)")
        case .serif: return "Serif (New York)"
        case .avenir: return "Avenir Next"
        case .charter: return "Charter"
        }
    }

    /// The CSS stack; every family is installed with macOS, the generic name closes the stack.
    var css: String {
        switch self {
        case .system: return "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Helvetica Neue\", sans-serif"
        case .rounded: return "ui-rounded, \"SF Pro Rounded\", -apple-system, sans-serif"
        case .serif: return "ui-serif, \"New York\", Georgia, serif"
        case .avenir: return "\"Avenir Next\", Avenir, -apple-system, sans-serif"
        case .charter: return "Charter, \"Iowan Old Style\", Georgia, serif"
        }
    }

    func font(_ size: CGFloat, _ weight: NSFont.Weight) -> NSFont {
        let system = NSFont.systemFont(ofSize: size, weight: weight)
        let descriptor: NSFontDescriptor?
        switch self {
        case .system: return system
        case .rounded: descriptor = system.fontDescriptor.withDesign(.rounded)
        case .serif: descriptor = system.fontDescriptor.withDesign(.serif)
        case .avenir, .charter:
            descriptor = NSFontDescriptor(fontAttributes: [.family: self == .avenir ? "Avenir Next" : "Charter",
                                                           .traits: [NSFontDescriptor.TraitKey.weight: weight]])
        }
        return descriptor.flatMap { NSFont(descriptor: $0, size: size) } ?? system
    }
}

enum CodeFont: String, CaseIterable {
    case sfMono, menlo, monaco, courier

    var title: String {
        switch self {
        case .sfMono: return "SF Mono"
        case .menlo: return "Menlo"
        case .monaco: return "Monaco"
        case .courier: return "Courier New"
        }
    }

    var css: String {
        switch self {
        case .sfMono: return "ui-monospace, \"SF Mono\", Menlo, monospace"
        case .menlo: return "Menlo, monospace"
        case .monaco: return "Monaco, monospace"
        case .courier: return "\"Courier New\", Courier, monospace"
        }
    }

    func font(_ size: CGFloat) -> NSFont {
        switch self {
        case .sfMono: return NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
        case .menlo: return NSFont(name: "Menlo-Regular", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
        case .monaco: return NSFont(name: "Monaco", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
        case .courier: return NSFont(name: "CourierNewPSMT", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
        }
    }
}

enum LineSpacing: String, CaseIterable {
    case tight, normal, airy

    var title: String {
        switch self {
        case .tight: return L("Stretta")
        case .normal: return L("Normale")
        case .airy: return L("Ariosa")
        }
    }

    /// Normal is the chat's own (the prose style's 1.75).
    var value: Double {
        switch self {
        case .tight: return 1.5
        case .normal: return 1.75
        case .airy: return 2.0
        }
    }
}

enum Density: String, CaseIterable {
    case comfortable, compact

    var title: String { self == .compact ? L("Compatta") : L("Comoda") }
}

enum ChatWidth: String, CaseIterable {
    case narrow, medium, full

    var title: String {
        switch self {
        case .narrow: return L("Stretta", context: "width")
        case .medium: return L("Media")
        case .full: return L("Piena")
        }
    }

    /// Open WebUI's message column is `max-w-[58rem]`, or full width in its wide mode.
    var css: String {
        switch self {
        case .narrow: return "44rem"
        case .medium: return "58rem"
        case .full: return "100%"
        }
    }
}

/// How tool calls read in the chat (loader.js "Tool calls"): Tecnica is Open WebUI's own view with
/// input and output; Prodotto keeps the line of what Arc used and hides the box.
enum ToolView: String, CaseIterable {
    case technical, product

    var title: String { self == .product ? L("Prodotto") : L("Tecnica") }
}

/// How much of a job's story the chat shows (loader.js "Transcript view"), as in Claude's desktop
/// app: Normale hides the reasoning; Ragionamento also shows the reasoning, folded in place;
/// Dettagliata opens the reasoning. The blocks of a tool call start closed at every level and open
/// on the person's click (loader.js). The default for every chat; a chat can choose its own in the «…» menu of its header.
enum TranscriptView: String, CaseIterable {
    case normal, reasoning, detailed

    var title: String {
        switch self {
        case .normal: return L("Normale")
        case .reasoning: return L("Ragionamento")
        case .detailed: return L("Dettagliata")
        }
    }
}

/// The cards of the files Arc changed (loader.js "Diff cards"): open, closed on their name and
/// +N −M, or hidden (the "N file cambiati" card stays).
enum DiffView: String, CaseIterable {
    case open, closed, hidden

    var title: String {
        switch self {
        case .open: return L("Aperti")
        case .closed: return L("Chiusi")
        case .hidden: return L("Nascosti")
        }
    }
}

/// The saved choices. The theme keeps its key (EarendelAppearance, also the View › Aspetto menu);
/// every other key is new and listed in SettingsArchive for Esporta and Importa.
enum ComposerStyle: String {
    case claude, codex
    var layout: String { self == .claude ? "B" : "A" }
}

struct AppearanceSettings: Equatable {
    static let changed = EarendelLook.changed
    static let codeSizes = [12, 13, 14, 15, 16, 18]
    /// The interface scale in per cent: the whole chat page (WKWebView.pageZoom) and the native
    /// sidebar's type. ⌘+, ⌘− and ⌘0 step through it (View menu).
    static let interfaceScales = [90, 100, 110, 125, 150, 175]
    /// The chat's message text in per cent, on top of the interface scale.
    static let chatTextSizes = [85, 100, 115, 130, 150]

    static let accentKey = "EarendelAccent"
    static let paletteKey = "EarendelTheme"
    static let fontKey = "EarendelInterfaceFont"
    static let interfaceScaleKey = "EarendelInterfaceScale"
    static let chatTextKey = "EarendelChatTextSize"
    static let codeFontKey = "EarendelCodeFont"
    static let codeSizeKey = "EarendelCodeSize"
    static let lineSpacingKey = "EarendelLineSpacing"
    static let densityKey = "EarendelDensity"
    static let composerStyleKey = "EarendelComposerStyle"
    static let chatWidthKey = "EarendelChatWidth"
    static let reasoningKey = "EarendelReasoningOpen"
    static let reduceMotionKey = "EarendelReduceMotion"
    static let toolViewKey = "EarendelToolView"
    static let diffViewKey = "EarendelDiffView"
    static let transcriptKey = "EarendelTranscriptView"

    /// For SettingsArchive: every key of the section with its type.
    static let archiveKeys: [String: SettingsArchive.Kind] = [
        accentKey: .string, paletteKey: .string, fontKey: .string, interfaceScaleKey: .number, chatTextKey: .number, codeFontKey: .string, codeSizeKey: .number,
        lineSpacingKey: .string, densityKey: .string, chatWidthKey: .string, reasoningKey: .bool, reduceMotionKey: .bool,
        composerStyleKey: .string, toolViewKey: .string, diffViewKey: .string, transcriptKey: .string,
    ]

    var theme: Appearance = .dark
    /// The palette from the gallery; `theme` above is light, dark or the Mac's.
    var palette: ThemeChoice = .earendel
    var accent: AccentChoice = .earendel
    var font: InterfaceFont = .system
    var interfaceScale = 100
    var chatText = 100
    var codeFont: CodeFont = .sfMono
    var codeSize = 14
    var lineSpacing: LineSpacing = .normal
    var density: Density = .comfortable
    var composerStyle: ComposerStyle = .claude
    var chatWidth: ChatWidth = .medium
    var reasoningOpen = false
    var reduceMotion = false
    var toolView: ToolView = .technical
    var diffView: DiffView = .open
    var transcriptView: TranscriptView = .normal

    init() {}

    init(_ defaults: UserDefaults) {
        func pick<T: RawRepresentable>(_ key: String, _ fallback: T) -> T where T.RawValue == String {
            defaults.string(forKey: key).flatMap(T.init(rawValue:)) ?? fallback
        }
        theme = pick(WorkspacePrefs.appearanceKey, .dark)
        accent = pick(Self.accentKey, .earendel)
        palette = pick(Self.paletteKey, .earendel)
        font = pick(Self.fontKey, .system)
        let scale = defaults.integer(forKey: Self.interfaceScaleKey)
        interfaceScale = Self.interfaceScales.contains(scale) ? scale : 100
        let text = defaults.integer(forKey: Self.chatTextKey)
        chatText = Self.chatTextSizes.contains(text) ? text : 100
        codeFont = pick(Self.codeFontKey, .sfMono)
        let size = defaults.integer(forKey: Self.codeSizeKey)
        codeSize = Self.codeSizes.contains(size) ? size : 14
        lineSpacing = pick(Self.lineSpacingKey, .normal)
        density = pick(Self.densityKey, .comfortable)
        composerStyle = pick(Self.composerStyleKey, .claude)
        chatWidth = pick(Self.chatWidthKey, .medium)
        reasoningOpen = defaults.bool(forKey: Self.reasoningKey)
        reduceMotion = defaults.bool(forKey: Self.reduceMotionKey)
        toolView = pick(Self.toolViewKey, .technical)
        diffView = pick(Self.diffViewKey, .open)
        transcriptView = pick(Self.transcriptKey, .normal)
    }

    func save(_ defaults: UserDefaults) {
        defaults.set(theme.rawValue, forKey: WorkspacePrefs.appearanceKey)
        defaults.set(accent.rawValue, forKey: Self.accentKey)
        defaults.set(palette.rawValue, forKey: Self.paletteKey)
        defaults.set(font.rawValue, forKey: Self.fontKey)
        defaults.set(interfaceScale, forKey: Self.interfaceScaleKey)
        defaults.set(chatText, forKey: Self.chatTextKey)
        defaults.set(codeFont.rawValue, forKey: Self.codeFontKey)
        defaults.set(codeSize, forKey: Self.codeSizeKey)
        defaults.set(lineSpacing.rawValue, forKey: Self.lineSpacingKey)
        defaults.set(density.rawValue, forKey: Self.densityKey)
        defaults.set(composerStyle.rawValue, forKey: Self.composerStyleKey)
        defaults.set(chatWidth.rawValue, forKey: Self.chatWidthKey)
        defaults.set(reasoningOpen, forKey: Self.reasoningKey)
        defaults.set(reduceMotion, forKey: Self.reduceMotionKey)
        defaults.set(toolView.rawValue, forKey: Self.toolViewKey)
        defaults.set(diffView.rawValue, forKey: Self.diffViewKey)
        defaults.set(transcriptView.rawValue, forKey: Self.transcriptKey)
    }

    /// One step of ⌘+ (up), ⌘− (down) from `scale`; nil at either end.
    static func steppedScale(_ scale: Int, up: Bool) -> Int? {
        let list = interfaceScales
        if up { return list.first { $0 > scale } }
        return list.last { $0 < scale }
    }

    /// The window appearance for the theme: nil follows the Mac.
    var nsAppearance: NSAppearance? {
        switch theme {
        case .system: return nil
        case .light: return NSAppearance(named: .aqua)
        case .dark: return NSAppearance(named: .darkAqua)
        }
    }

    /// The native views' look (Palette.swift). The settings window itself keeps its fixed type.
    func activate() {
        EarendelLook.accent = accent
        EarendelLook.theme = palette
        let (font, scale) = (self.font, CGFloat(interfaceScale) / 100)
        EarendelLook.font = { size, weight in font.font((size * scale).rounded(), weight) }
        EarendelLook.rowPadding = density == .compact ? 4 : 8
        EarendelLook.reduceMotion = reduceMotion
    }

    /// Reduced motion: this choice or the Mac's.
    func reducesMotion(system: Bool) -> Bool { reduceMotion || system }

    // MARK: - The chat

    /// The chat's style, after chat.css: variables and a few rules on Open WebUI's own classes,
    /// never its bundle. `!important` on the variables wins over chat.css; the dark block is more
    /// specific than the light one, so each theme gets its own value.
    func chatCSS(systemReduceMotion: Bool) -> String {
        func hex(_ value: Int) -> String { String(format: "#%06x", value) }
        let (light, dark) = (EarendelLook.resolve(theme: palette, accent: accent, dark: false), EarendelLook.resolve(theme: palette, accent: accent, dark: true))
        var css = """
        :root{--earendel-accent:\(hex(light.accent))!important;--earendel-fill:\(hex(light.fill))!important;\
        --earendel-on-fill:\(hex(light.onFill))!important;--earendel-font:\(font.css);--earendel-mono:\(codeFont.css);\
        --earendel-code-size:\(codeSize)px;--earendel-line:\(lineSpacing.value);--earendel-chat-width:\(chatWidth.css)}
        html.dark:root{--earendel-accent:\(hex(dark.accent))!important;--earendel-fill:\(hex(dark.fill))!important;\
        --earendel-on-fill:\(hex(dark.onFill))!important}
        html,body,button,input,textarea,select{font-family:var(--earendel-font)!important}
        pre,code,kbd,samp,.font-mono,.cm-editor,.cm-scroller,.cm-content{font-family:var(--earendel-mono)!important}
        pre,pre code,.cm-editor,.cm-scroller,.cm-content{font-size:var(--earendel-code-size)!important}
        .markdown-prose,.markdown-prose p,.markdown-prose li{line-height:var(--earendel-line)!important}
        .max-w-\\[58rem\\]{max-width:var(--earendel-chat-width)!important}
        #earendel-thinking,#earendel-stack{--accent:var(--earendel-accent)!important}
        """
        // A theme other than Earendel's: Open WebUI's whole grey scale (its own variables) moves to the
        // theme, from its page to its text, and chat.css's page colour follows.
        if palette != .earendel {
            func ramp(_ colors: ThemeColors, dark: Bool) -> String {
                Self.ramp(colors, dark: dark).map { "--color-\($0.0):\(hex($0.1))!important" }.joined(separator: ";")
                    + ";--earendel-page:\(hex(colors.page))!important"
            }
            css += """

            :root{\(ramp(palette.colors(dark: false), dark: false))}
            html.dark:root{\(ramp(palette.colors(dark: true), dark: true))}
            """
        }
        // The chat's text, only when it is not 100 %: messages (Open WebUI's prose and the person's
        // own text); the rest of the page follows the interface scale (pageZoom).
        if chatText != 100 {
            css += """

            #messages-container .markdown-prose,#messages-container .whitespace-pre-wrap{font-size:\(Double(chatText) / 100)rem!important}
            """
        }
        if density == .compact {
            css += """

            .message-listitem{margin-bottom:.25rem!important}
            .markdown-prose p,.markdown-prose ul,.markdown-prose ol{margin-top:.3em!important;margin-bottom:.3em!important}
            #sidebar a,#sidebar button{padding-top:.25rem!important;padding-bottom:.25rem!important}
            .rounded-3xl{border-radius:1rem!important}
            """
        }
        // Animations end at once (their end events still fire); transitions are off, since a tiny
        // duration would turn every later style change, this sheet's own included, into one.
        if reducesMotion(system: systemReduceMotion) {
            css += """

            *,*::before,*::after{animation-duration:.01ms!important;animation-iteration-count:1!important;\
            transition-duration:0s!important;transition-delay:0s!important;scroll-behavior:auto!important}
            """
        }
        return css
    }

    /// Open WebUI's grey scale for a theme. In light, white is the page and the steps go toward the
    /// text; in dark, gray-900 (Open WebUI's dark page) is the page, the lighter steps go toward the
    /// text and white is the text. The fractions follow the lightness of Open WebUI's own steps.
    static func ramp(_ colors: ThemeColors, dark: Bool) -> [(String, Int)] {
        func mix(_ a: Int, _ b: Int, _ t: Double) -> Int {
            [16, 8, 0].reduce(0) { value, shift in
                let (x, y) = (Double((a >> shift) & 0xff), Double((b >> shift) & 0xff))
                return value | (Int((x + (y - x) * t).rounded()) << shift)
            }
        }
        if dark {
            let steps: [(String, Double)] = [("gray-50", 0.97), ("gray-100", 0.92), ("gray-200", 0.86), ("gray-300", 0.76), ("gray-400", 0.64),
                                              ("gray-500", 0.5), ("gray-600", 0.36), ("gray-700", 0.24), ("gray-800", 0.13), ("gray-850", 0.07)]
            return [("white", colors.text)] + steps.map { ($0.0, mix(colors.page, colors.text, $0.1)) }
                + [("gray-900", colors.page), ("gray-950", mix(colors.page, 0x000000, 0.25))]
        }
        let steps: [(String, Double)] = [("gray-100", 0.06), ("gray-200", 0.09), ("gray-300", 0.16), ("gray-400", 0.27), ("gray-500", 0.38),
                                          ("gray-600", 0.55), ("gray-700", 0.66), ("gray-800", 0.76), ("gray-850", 0.82), ("gray-900", 0.88), ("gray-950", 0.93)]
        return [("white", colors.page), ("gray-50", colors.side)] + steps.map { ($0.0, mix(colors.page, colors.text, $0.1)) }
    }

    /// Run in the chat page: puts the style (replacing an earlier one), keeps Open WebUI's dark class
    /// on the window's appearance, and, when asked, saves "expand details" in the person's Open WebUI
    /// settings (its own route) and reloads once so the open messages follow. Blocks start open with
    /// «Mostra il ragionamento aperto» or the Dettagliata transcript level; loader.js then sets each
    /// chat's level on every block (the level wins).
    func pageScript(systemReduceMotion: Bool, syncReasoning: Bool) -> String {
        let css = (try? JSONSerialization.data(withJSONObject: [chatCSS(systemReduceMotion: systemReduceMotion)]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "[\"\"]"
        return """
        (function() {
          var css = \(css)[0];
          var style = document.getElementById('earendel-appearance');
          if (!style) {
            style = document.createElement('style');
            style.id = 'earendel-appearance';
            (document.head || document.documentElement).appendChild(style);
          } else if (style.parentNode) {
            style.parentNode.appendChild(style);
          }
          style.textContent = css;
          window.earendelComposerLayout?.('\(composerStyle.layout)');
          var dark = window.matchMedia('(prefers-color-scheme: dark)');
          var follow = function() { document.documentElement.classList.toggle('dark', dark.matches); document.documentElement.classList.toggle('light', !dark.matches); };
          follow();
          if (!window.__earendelThemeFollow) { window.__earendelThemeFollow = true; dark.addEventListener('change', follow); }
          document.documentElement.setAttribute('data-earendel-tools', '\(toolView == .product ? "product" : "technical")');
          document.documentElement.setAttribute('data-earendel-diffs', '\(diffView.rawValue)');
          document.documentElement.setAttribute('data-earendel-transcript-default', '\(transcriptView.rawValue)');
          document.dispatchEvent(new Event('earendel-appearance'));
          \(syncReasoning ? reasoningScript : "")
        })();
        """
    }

    private var reasoningScript: String {
        """
        (function(want) {
          var token = '';
          try { token = localStorage.getItem('token') || ''; } catch (e) {}
          if (!token) return;
          var headers = { 'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json' };
          fetch('/api/v1/users/user/settings?raw=true', { headers: headers }).then(function(r) { return r.ok ? r.json() : null; }).then(function(saved) {
            var settings = saved || {};
            var ui = settings.ui || {};
            if ((ui.expandDetails === true) === want) return;
            ui.expandDetails = want;
            settings.ui = ui;
            return fetch('/api/v1/users/user/settings/update', { method: 'POST', headers: headers, body: JSON.stringify(settings) })
              .then(function(r) { if (r.ok) location.reload(); });
          }).catch(function() {});
        })(\(reasoningOpen || transcriptView == .detailed ? "true" : "false"));
        """
    }
}

// MARK: - Contrast

/// The surfaces an accent sits on: the chat's and the native views' (Palette.swift, SettingsKit).
let lightSurfaces = [0xffffff, 0xf5f5f7, 0xececee, 0xf2f5f7]
let darkSurfaces = [0x171717, 0x1c1c1e, 0x262626, 0x081321, 0x0f2236]

// MARK: - Applying

/// Applies the choices now: the native look (EarendelLook), the app's theme (windows without one
/// of their own follow it; the work window sets its own on `changed`), a redraw of
/// every view (the colours are resolved while drawing), then `changed` for the work window, which
/// sends the style to the chat and rebuilds the sidebar. `syncReasoning` also saves "expand
/// details" in Open WebUI, once, when that choice changed.
func applyEverywhere(_ settings: AppearanceSettings, syncReasoning: Bool) {
    settings.activate()
    NSApp.appearance = settings.nsAppearance
    for window in NSApp.windows {
        window.contentView.map(redrawAll)
        window.contentView?.superview.map(redrawAll)
    }
    // The settings themselves: a preview (la presentazione) is applied without being saved.
    NotificationCenter.default.post(name: AppearanceSettings.changed, object: nil, userInfo: ["syncReasoning": syncReasoning, "settings": settings])
}

/// Every view draws again, layer-backed ones through updateLayer.
func redrawAll(_ view: NSView) {
    view.needsDisplay = true
    view.needsLayout = true
    view.subviews.forEach(redrawAll)
}
