import Cocoa

/// Earendel's colours, from the final identity (assets/brand/final/brand.json, final-1): Night
/// #081321, Ice #C7E6F3, Paper #F2F5F7. Copper is not part of it. The accent is Ice in the dark
/// appearance; in the light one it is Ice's hue (198°) at 30 % lightness, #1f5f7a, because Ice on
/// a light surface is too pale to read and Night is too close to black to read as an accent.
/// Filled controls are Night in light and Ice in dark, as the logo's two versions. Every value
/// passes WCAG AA (at least 4.5:1) on the app's light (#ffffff, #f5f5f7, #ececee) and dark
/// (#171717, #1c1c1e, #262626) backgrounds. The same values are in loader.js and chat.css.
enum EarendelPalette {
    static let night = rgb(0x081321)
    static let ice = rgb(0xc7e6f3)
    static let paper = rgb(0xf2f5f7)
    /// Text, icons, section labels and the focus ring: the accent chosen in Impostazioni › Aspetto
    /// (EarendelLook.accent), resolved at draw time so a change shows at the next redraw.
    static let accent = NSColor(name: nil) { rgb(EarendelLook.resolved(dark: $0.isDarkLook).accent) }
    /// Filled buttons, as the logo: Night on light surfaces, Ice on dark ones (the chosen accent's own
    /// colour for the other accents).
    static let fill = NSColor(name: nil) { rgb(EarendelLook.resolved(dark: $0.isDarkLook).fill) }
    /// The text on a fill.
    static let onFill = NSColor(name: nil) { rgb(EarendelLook.resolved(dark: $0.isDarkLook).onFill) }
    /// The chat page's background (chat.css --earendel-page), for what the window draws around it:
    /// the strip under the title bar and the web view's own background.
    static let page = NSColor(name: nil) { rgb(EarendelLook.colors(dark: $0.isDarkLook).page) }

    static func rgb(_ value: Int) -> NSColor {
        NSColor(srgbRed: CGFloat((value >> 16) & 0xff) / 255, green: CGFloat((value >> 8) & 0xff) / 255,
                blue: CGFloat(value & 0xff) / 255, alpha: 1)
    }

    static func dynamic(light: Int, dark: Int) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? rgb(dark) : rgb(light)
        }
    }
}

extension NSAppearance {
    fileprivate var isDarkLook: Bool { bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }
}

/// The accents of Impostazioni › Aspetto. Earendel's is the default; the others share its
/// lightness steps (a dark tone at about 30 % for light surfaces, a pale wash for dark ones), so
/// each passes AA (≥ 4.5:1) on every light and dark surface of the app, and its fill carries Paper
/// or Night text at AA too (AppearanceCheck.swift measures all of them). Copper stays out.
enum AccentChoice: String, CaseIterable {
    case earendel, indigo, sage, plum, graphite

    var title: String {
        switch self {
        case .earendel: return "Earendel"
        case .indigo: return L("Indaco")
        case .sage: return L("Salvia")
        case .plum: return L("Prugna")
        case .graphite: return L("Grafite")
        }
    }

    var light: Int {
        switch self {
        case .earendel: return 0x1f5f7a
        case .indigo: return 0x3d4f9f
        case .sage: return 0x2e6650
        case .plum: return 0x6e3f7f
        case .graphite: return 0x3f4f5c
        }
    }

    var dark: Int {
        switch self {
        case .earendel: return 0xc7e6f3
        case .indigo: return 0xc9d1f6
        case .sage: return 0xbfe3cf
        case .plum: return 0xe3cdee
        case .graphite: return 0xd3dde4
        }
    }

    /// Filled buttons: Night and Ice for Earendel, as the logo; the accent itself for the others.
    var fillLight: Int { self == .earendel ? 0x081321 : light }
    var fillDark: Int { dark }
    /// The text on a fill: Paper on the light fill, Night on the dark one.
    static let onFillLight = 0xf2f5f7
    static let onFillDark = 0x081321
}

/// The native side of Impostazioni › Aspetto, read while drawing: the accent, the interface font
/// and size, the density and reduced motion. AppearanceSettings.activate() sets it; the defaults
/// are the look Earendel had before the section existed.
enum EarendelLook {
    /// Posted after a change in Aspetto, once EarendelLook holds the new choices.
    static let changed = Notification.Name("EarendelAppearanceChanged")
    static var accent: AccentChoice = .earendel
    static var theme: ThemeChoice = .earendel

    /// The accent, the fill and the text on it for a theme and a chosen accent. "Earendel" as accent
    /// means the theme's own (the logo's petrol and Ice, with Night and Ice fills, on Earendel's
    /// theme). Another accent is used when it is AA on every surface of the theme; if it is not, the
    /// theme's own accent stays, so no combination is ever unreadable.
    static func resolve(theme: ThemeChoice, accent: AccentChoice, dark: Bool) -> (accent: Int, fill: Int, onFill: Int) {
        let colors = theme.colors(dark: dark)
        let onFill = dark ? AccentChoice.onFillDark : AccentChoice.onFillLight
        if theme == .earendel {
            return (dark ? accent.dark : accent.light, dark ? accent.fillDark : accent.fillLight, onFill)
        }
        let chosen = dark ? accent.dark : accent.light
        let surfaces = [colors.page, colors.side, colors.panel, colors.card]
        if accent != .earendel, surfaces.allSatisfy({ contrastRatio(chosen, $0) >= 4.5 }) {
            return (chosen, chosen, contrastRatio(chosen, onFill) >= 4.5 ? onFill : colors.onFill)
        }
        return (colors.accent, colors.accent, colors.onFill)
    }

    static func resolved(dark: Bool) -> (accent: Int, fill: Int, onFill: Int) { resolve(theme: theme, accent: accent, dark: dark) }
    /// The theme's colours for an appearance.
    static func colors(dark: Bool) -> ThemeColors { theme.colors(dark: dark) }
    /// The interface font at a base size (scaled by the chosen text size) and weight.
    static var font: (CGFloat, NSFont.Weight) -> NSFont = { NSFont.systemFont(ofSize: $0, weight: $1) }
    /// Vertical padding of a sidebar row: 8 comfortable, 4 compact.
    static var rowPadding: CGFloat = 8
    /// The choice in Aspetto or the Mac's own Reduce motion.
    static var reducesMotion: Bool { reduceMotion || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    static var reduceMotion = false
}

/// One variant of a theme: the chat's page and side (Open WebUI's background and sidebar), the
/// native pages' panel and card, text, quiet text, accent, and the text on an accent fill. Every
/// value is AA (≥ 4.5:1) where it is used: AppearanceCheck measures each theme and variant.
struct ThemeColors: Equatable {
    var page: Int, side: Int, panel: Int, card: Int, text: Int, muted: Int, accent: Int, onFill: Int
}

/// The gallery of Impostazioni › Aspetto › Tema e colore: Earendel's own themes and free palettes
/// with a licence file in their repository (`license`). Upstream colours are kept; a text, quiet or
/// accent colour that was under AA on its theme's surfaces is moved toward the text colour just
/// enough to pass (docs/ui-settings.md). Earendel is the default and the look Earendel had.
enum ThemeChoice: String, CaseIterable {
    case earendel, notte, carta, ardesia, catppuccin, solarized, everforest, nord, rosepine, tokyonight, one

    var title: String {
        switch self {
        case .earendel: return "Earendel"
        case .notte: return L("Notte")
        case .carta: return L("Carta")
        case .ardesia: return L("Ardesia")
        case .catppuccin: return "Catppuccin"
        case .solarized: return "Solarized"
        case .everforest: return "Everforest"
        case .nord: return "Nord"
        case .rosepine: return "Rosé Pine"
        case .tokyonight: return "Tokyo Night"
        case .one: return "One"
        }
    }

    /// One line under the name.
    var line: String {
        switch self {
        case .earendel: return L("Night, Paper e Ice: i colori del logo.")
        case .notte: return L("Il blu Night di Earendel come sfondo.")
        case .carta: return L("Carta calda e inchiostro, per leggere a lungo.")
        case .ardesia: return L("Grigi neutri, nessun colore in più.")
        case .catppuccin: return L("Latte e Mocha: pastelli morbidi.")
        case .solarized: return L("La palette di Ethan Schoonover.")
        case .everforest: return L("Verdi e beige caldi, poco contrasto per gli occhi.")
        case .nord: return L("Blu artici freddi, da Nord.")
        case .rosepine: return L("Dawn e Pine: rosa, viola e pino.")
        case .tokyonight: return L("Day e Night: blu elettrici sulla sera.")
        case .one: return L("One Light e One Dark, i temi di Atom.")
        }
    }

    /// Where the palette comes from and under which licence.
    var license: String {
        switch self {
        case .earendel: return "Earendel"
        case .notte: return "Earendel"
        case .carta: return "Earendel"
        case .ardesia: return "Earendel"
        case .catppuccin: return "MIT, github.com/catppuccin/catppuccin"
        case .solarized: return "MIT, github.com/altercation/solarized"
        case .everforest: return "MIT, github.com/sainnhe/everforest"
        case .nord: return "MIT, github.com/nordtheme/nord"
        case .rosepine: return "MIT, github.com/rose-pine/rose-pine-theme"
        case .tokyonight: return "Apache-2.0, github.com/folke/tokyonight.nvim"
        case .one: return "MIT, github.com/atom/one-dark-syntax"
        }
    }

    func colors(dark: Bool) -> ThemeColors {
        switch (self, dark) {
        case (.earendel, false): return ThemeColors(page: 0xffffff, side: 0xf5f5f7, panel: 0xf2f5f7, card: 0xffffff, text: 0x081321, muted: 0x3f4f5c, accent: 0x1f5f7a, onFill: 0xffffff)
        case (.earendel, true): return ThemeColors(page: 0x171717, side: 0x1c1c1e, panel: 0x081321, card: 0x0f2236, text: 0xf2f5f7, muted: 0xb7cbd6, accent: 0xc7e6f3, onFill: 0x171717)
        case (.notte, false): return ThemeColors(page: 0xf2f5f7, side: 0xe6edf2, panel: 0xe6edf2, card: 0xf9fbfc, text: 0x081321, muted: 0x3f4f5c, accent: 0x1f5f7a, onFill: 0xf2f5f7)
        case (.notte, true): return ThemeColors(page: 0x081321, side: 0x0b1a2b, panel: 0x0b1a2b, card: 0x0f2236, text: 0xf2f5f7, muted: 0xb7cbd6, accent: 0xc7e6f3, onFill: 0x081321)
        case (.carta, false): return ThemeColors(page: 0xfbf8f2, side: 0xf1ece2, panel: 0xf1ece2, card: 0xfffdf8, text: 0x2a2620, muted: 0x5b5348, accent: 0x55652a, onFill: 0xfbf8f2)
        case (.carta, true): return ThemeColors(page: 0x1d1b18, side: 0x26231f, panel: 0x26231f, card: 0x2c2924, text: 0xece6da, muted: 0xb9b0a2, accent: 0xd6cfa0, onFill: 0x1d1b18)
        case (.ardesia, false): return ThemeColors(page: 0xf7f7f8, side: 0xececee, panel: 0xececee, card: 0xffffff, text: 0x1c1c1e, muted: 0x4a4a4f, accent: 0x3f4f5c, onFill: 0xf7f7f8)
        case (.ardesia, true): return ThemeColors(page: 0x121214, side: 0x1c1c1f, panel: 0x1c1c1f, card: 0x232327, text: 0xececf0, muted: 0xa8a8b0, accent: 0xd3dde4, onFill: 0x121214)
        case (.catppuccin, false): return ThemeColors(page: 0xeff1f5, side: 0xe6e9ef, panel: 0xe6e9ef, card: 0xeff1f5, text: 0x4c4f69, muted: 0x63667a, accent: 0x8337e5, onFill: 0xeff1f5)
        case (.catppuccin, true): return ThemeColors(page: 0x1e1e2e, side: 0x181825, panel: 0x181825, card: 0x313244, text: 0xcdd6f4, muted: 0xa6adc8, accent: 0xcba6f7, onFill: 0x1e1e2e)
        case (.solarized, false): return ThemeColors(page: 0xfdf6e3, side: 0xeee8d5, panel: 0xeee8d5, card: 0xfdf6e3, text: 0x546a70, muted: 0x55676e, accent: 0x1d6aa0, onFill: 0xfdf6e3)
        case (.solarized, true): return ThemeColors(page: 0x002b36, side: 0x073642, panel: 0x073642, card: 0x073642, text: 0x93a1a1, muted: 0x8d9d9e, accent: 0x51a2db, onFill: 0x002b36)
        case (.everforest, false): return ThemeColors(page: 0xfdf6e3, side: 0xf4f0d9, panel: 0xf4f0d9, card: 0xfdf6e3, text: 0x5c6a72, muted: 0x636e62, accent: 0x2c7096, onFill: 0xfdf6e3)
        case (.everforest, true): return ThemeColors(page: 0x2d353b, side: 0x343f44, panel: 0x343f44, card: 0x3d484d, text: 0xd3c6aa, muted: 0xadb7af, accent: 0xa7c080, onFill: 0x2d353b)
        case (.nord, false): return ThemeColors(page: 0xeceff4, side: 0xe5e9f0, panel: 0xe5e9f0, card: 0xeceff4, text: 0x2e3440, muted: 0x4c566a, accent: 0x4b678a, onFill: 0xeceff4)
        case (.nord, true): return ThemeColors(page: 0x2e3440, side: 0x3b4252, panel: 0x3b4252, card: 0x434c5e, text: 0xeceff4, muted: 0xd8dee9, accent: 0x92c5d4, onFill: 0x2e3440)
        case (.rosepine, false): return ThemeColors(page: 0xfaf4ed, side: 0xfffaf3, panel: 0xf2e9e1, card: 0xfffaf3, text: 0x575279, muted: 0x6a6781, accent: 0x736287, onFill: 0xfaf4ed)
        case (.rosepine, true): return ThemeColors(page: 0x191724, side: 0x1f1d2e, panel: 0x1f1d2e, card: 0x26233a, text: 0xe0def4, muted: 0x908caa, accent: 0xc4a7e7, onFill: 0x191724)
        case (.tokyonight, false): return ThemeColors(page: 0xe1e2e7, side: 0xd0d5e3, panel: 0xd0d5e3, card: 0xe9e9ed, text: 0x3358b0, muted: 0x4a5786, accent: 0x215aa8, onFill: 0xe1e2e7)
        case (.tokyonight, true): return ThemeColors(page: 0x1a1b26, side: 0x16161e, panel: 0x16161e, card: 0x24283b, text: 0xc0caf5, muted: 0xa9b1d6, accent: 0x7aa2f7, onFill: 0x1a1b26)
        case (.one, false): return ThemeColors(page: 0xfafafa, side: 0xf0f0f0, panel: 0xf0f0f0, card: 0xffffff, text: 0x383a42, muted: 0x696c77, accent: 0x3665cb, onFill: 0xfafafa)
        case (.one, true): return ThemeColors(page: 0x282c34, side: 0x21252b, panel: 0x21252b, card: 0x2c313a, text: 0xabb2bf, muted: 0x9da5b4, accent: 0x61afef, onFill: 0x282c34)
        }
    }
}

/// WCAG 2 contrast ratio of two sRGB colours (0xRRGGBB).
func contrastRatio(_ a: Int, _ b: Int) -> Double {
    func luminance(_ value: Int) -> Double {
        let channels = [16, 8, 0].map { Double((value >> $0) & 0xff) / 255 }
            .map { $0 <= 0.03928 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
        return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]
    }
    let (x, y) = (luminance(a), luminance(b))
    return (max(x, y) + 0.05) / (min(x, y) + 0.05)
}
