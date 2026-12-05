import Cocoa

/// The sidebar's pages, driven through the real rows (tests/test_workspace_pages.py compiles and runs
/// it): the pages are attached as the window attaches them, each row is pressed, and the window is
/// asked which page is on top in the middle of the chat. First the wiring of final6 (each page only
/// shows itself), which must show the live bug, then WorkspacePages.
@main
enum WorkspacePagesCheck {
    static func expect(_ condition: Bool, _ message: String) {
        if !condition {
            FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
            exit(1)
        }
    }

    struct Window {
        let root = NSView()
        let chat = NSView()
        let sidebar = SessionsSidebarView(frame: .zero)
        let capabilities = CapabilitiesPresenter()
        let routines = RoutinesController()
        let memory = MemoryPresenter()
        let terminal = TerminalPresenter()
        let artifacts: ArtifactsPageView
        let window: NSWindow

        init() {
            chat.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(chat)
            root.addSubview(sidebar)
            NSLayoutConstraint.activate([
                sidebar.leadingAnchor.constraint(equalTo: root.leadingAnchor), sidebar.topAnchor.constraint(equalTo: root.topAnchor),
                sidebar.bottomAnchor.constraint(equalTo: root.bottomAnchor), sidebar.widthAnchor.constraint(equalToConstant: 260),
                chat.leadingAnchor.constraint(equalTo: sidebar.trailingAnchor), chat.trailingAnchor.constraint(equalTo: root.trailingAnchor),
                chat.topAnchor.constraint(equalTo: root.topAnchor, constant: 28), chat.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            ])
            artifacts = attachArtifactsPage(root: root, over: chat, client: WorkspaceClient())
            window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 700), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
            window.contentView = root
        }

        /// Shows each page as the window does.
        var show: [WorkspacePages.Page: () -> Void] {
            [
                .artifacts: { [artifacts] in artifacts.isHidden = false },
                .capabilities: { [capabilities, chat] in capabilities.show(over: chat) },
                .routines: { [routines, root, chat] in attachRoutinesPage(routines.view, root: root, over: chat); routines.view.isHidden = false },
                .memory: { [memory, chat] in memory.show(over: chat) },
                .terminal: { [terminal, chat] in terminal.show(over: chat, token: "") },
            ]
        }

        /// Which page the person sees in the middle of the chat (nil: the chat itself).
        func onTop() -> WorkspacePages.Page? {
            root.layoutSubtreeIfNeeded()
            let middle = chat.convert(NSPoint(x: chat.bounds.midX, y: chat.bounds.midY), to: root)
            var view = root.hitTest(middle)
            while let v = view {
                if v === artifacts { return .artifacts }
                if v === capabilities.view { return .capabilities }
                if v === routines.view { return .routines }
                if v === memory.view { return .memory }
                if v === terminal.view { return .terminal }
                if v === chat { return nil }
                view = v.superview
            }
            return nil
        }
    }

    static func press(_ row: SidebarActionRow) {
        expect(row.accessibilityPerformPress(), "\(row.title.stringValue) is a button")
    }

    static func main() {
        _ = NSApplication.shared

        // final6's wiring: each row only shows its own page.
        let old = Window()
        old.sidebar.onArtifacts = old.show[.artifacts]
        old.sidebar.onCapabilities = old.show[.capabilities]
        press(old.sidebar.artifactsRow)
        press(old.sidebar.capabilitiesRow)
        expect(old.onTop() == .artifacts, "the old wiring reproduces the live bug: \(String(describing: old.onTop()))")

        // WorkspacePages: one page at a time, whatever the order.
        let w = Window()
        let pages = WorkspacePages()
        pages.register(.artifacts) { w.artifacts }
        pages.register(.capabilities) { w.capabilities.view }
        pages.register(.routines) { w.routines.view }
        pages.register(.memory) { w.memory.view }
        pages.register(.terminal) { w.terminal.view }
        pages.connect(w.sidebar, show: w.show)
        w.sidebar.onNew = { pages.reveal(nil) }
        let rows: [(SidebarActionRow, WorkspacePages.Page)] = [
            (w.sidebar.artifactsRow, .artifacts), (w.sidebar.capabilitiesRow, .capabilities), (w.sidebar.routinesRow, .routines),
            (w.sidebar.capabilitiesRow, .capabilities), (w.sidebar.artifactsRow, .artifacts), (w.sidebar.routinesRow, .routines),
            (w.sidebar.artifactsRow, .artifacts), (w.sidebar.capabilitiesRow, .capabilities),
            (w.sidebar.memoryRow, .memory), (w.sidebar.terminalRow, .terminal), (w.sidebar.capabilitiesRow, .capabilities),
            (w.sidebar.terminalRow, .terminal), (w.sidebar.routinesRow, .routines), (w.sidebar.memoryRow, .memory),
            (w.sidebar.artifactsRow, .artifacts), (w.sidebar.capabilitiesRow, .capabilities),
        ]
        for (row, page) in rows {
            press(row)
            expect(w.onTop() == page, "\(row.title.stringValue) shows its page: on top is \(String(describing: w.onTop()))")
            expect(pages.shown == page, "shown \(String(describing: pages.shown))")
            let visible = [(WorkspacePages.Page.artifacts, w.artifacts as NSView), (.capabilities, w.capabilities.view), (.routines, w.routines.view),
                           (.memory, w.memory.view), (.terminal, w.terminal.view)]
                .filter { $0.1.superview != nil && !$0.1.isHidden }.map(\.0)
            expect(visible == [page], "one page at a time: \(visible)")
        }
        press(w.sidebar.agentsRow)
        expect(w.onTop() == .terminal && pages.shown == .terminal, "Agenti opens Attività di Arc over the page: \(String(describing: w.onTop()))")
        press(w.sidebar.memoryRow)
        expect(w.onTop() == .memory, "and the next row hides it again: \(String(describing: w.onTop()))")
        press(w.sidebar.newRow)
        expect(w.onTop() == nil && pages.shown == nil, "a conversation brings the chat back: \(String(describing: w.onTop()))")
        press(w.sidebar.capabilitiesRow)
        expect(w.onTop() == .capabilities, "Capacità again after the chat")
        print("PASS")
    }
}
