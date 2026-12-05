import Cocoa

/// The pages that take the chat's place (Artefatti, Capacità, Routine, Memoria, Attività di Arc, Connettori), one at a time. The sidebar's
/// rows go through [`connect`]; going back to a conversation goes through `reveal(nil)`.
///
/// Live on final6 (2026-10-30): each page showed itself and none hid the others. Capacità is placed
/// just above the chat, so after Artefatti it opened under that page, which stayed on screen while
/// the Capacità row lit up. Live on b17 (2026-12-04) Attività di Arc was not registered, so Memoria,
/// Connettori and Capacità opened under it.
final class WorkspacePages {
    enum Page: CaseIterable {
        case artifacts, capabilities, routines, memory, terminal, connectors
    }

    /// Each page's view, read when needed (Artefatti exists only once the chat does).
    private var views: [Page: () -> NSView?] = [:]
    private(set) var shown: Page?

    func register(_ page: Page, view: @escaping () -> NSView?) {
        views[page] = view
    }

    /// Hides every page except `page`; `nil` goes back to the chat.
    func reveal(_ page: Page?) {
        for (other, view) in views where other != page {
            view()?.isHidden = true
        }
        shown = page
    }

    /// The sidebar's rows: each page row hides the others, then `show` puts its page up.
    /// Agenti opens Attività di Arc, the same page as its own row.
    func connect(_ sidebar: SessionsSidebarView, show: [Page: () -> Void]) {
        let open = { [weak self] (page: Page) in
            self?.reveal(page)
            show[page]?()
        }
        sidebar.onArtifacts = { open(.artifacts) }
        sidebar.onCapabilities = { open(.capabilities) }
        sidebar.onRoutines = { open(.routines) }
        sidebar.onMemory = { open(.memory) }
        sidebar.onTerminal = { open(.terminal) }
        sidebar.onConnectors = { open(.connectors) }
        sidebar.onAgents = { open(.terminal) }
    }
}

/// The Routine page takes the chat's place, from the window's top (no grey bar).
func attachRoutinesPage(_ page: NSView, root: NSView, over chat: NSView) {
    guard page.superview == nil else { return }
    root.addSubview(page)
    NSLayoutConstraint.activate([
        page.topAnchor.constraint(equalTo: root.topAnchor),
        // Its form is tall (677 pt at its narrowest): the bottom gives way like the right edge, so a
        // short window or the bottom terminal never has to give it room (final26).
        { let bottom = page.bottomAnchor.constraint(equalTo: chat.bottomAnchor); bottom.priority = .giveWay; return bottom }(),
        page.leadingAnchor.constraint(equalTo: chat.leadingAnchor),
        pageTrailing(page, on: chat),
    ])
}
