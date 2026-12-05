import Cocoa
import UniformTypeIdentifiers
import UserNotifications
import WebKit

private let windowSessionID = UUID().uuidString
private let chatURL = URL(string: "http://127.0.0.1:47321")!

@main
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let chat = ChatWindow()

    static func main() {
        // The language before any window or menu: AppKit's own texts and the host's file (L10n.swift).
        L10n.bootstrap()
        // The composer keeps `--` and straight quotes as typed (ChatTyping.swift), before any web view.
        ChatTyping.typeAsWritten()
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Opened by «Riavvia ora»: the copy that asked waits on its quit; open once it has gone.
        if let old = Relaunch.predecessor(), Relaunch.alive(old) {
            Relaunch.afterExit(of: old) { [weak self] _ in self?.finishLaunching() }
            return
        }
        finishLaunching()
    }

    private func finishLaunching() {
        if focusExistingCopy() {
            NSApp.terminate(nil)
            return
        }
        // The terminal's Nerd Font, for this process only (TerminalFont.swift).
        TerminalFont.registerBundled()
        NSApp.setActivationPolicy(.regular)
        installMenus()
        chat.open()
        chat.startQuickEntry()
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        // The host and the engine stop with the app, so quitting ends the work in progress: ask first
        // (audit 2026-11-29: the red button and ⌘Q ended a long job without a question). The count is
        // the last poll's, at most 5 s old.
        func finishQuit() {
            chat.quit()
            chat.stopSetup()
            chat.stopProjects {}
            chat.stopShells()
            var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/stop")!)
            request.httpMethod = "POST"
            request.setValue(windowSessionID, forHTTPHeaderField: "X-Earendel-Window")
            // The host stops a window's work only for the account that owns it.
            request.setValue("Bearer " + chat.localToken, forHTTPHeaderField: "Authorization")
            // Allow the bounded preview/API startup and process cleanup to finish
            // before the native application replies to the quit request.
            request.timeoutInterval = 40
            URLSession.shared.dataTask(with: request) { _, response, error in
                if error != nil || (response as? HTTPURLResponse)?.statusCode != 200 {
                    NSLog("Earendel: cancellation was not acknowledged on quit")
                }
                // From the run loop, not the main queue: a quit begun inside a main-queue block
                // would otherwise never get its reply (Relaunch.onMain, live final27g).
                Relaunch.onMain { sender.reply(toApplicationShouldTerminate: true) }
            }.resume()
        }
        let running = quitNeedsQuestion(runningTurns: chat.arcActivity.runningTurns, relaunching: Relaunch.underway)
        if !Relaunch.underway, let alert = chat.fileEditor.quitAlert(running: running) {
            ConfirmAction.present(alert, on: chat.window) { response in
                self.chat.fileEditor.answerQuit(response, stopWork: self.chat.stopEditorWork) { allowed in
                    guard allowed else { sender.reply(toApplicationShouldTerminate: false); return }
                    if running { self.chat.showStopping() }
                    finishQuit()
                }
            }
        } else if running {
            let alert = NSAlert()
            alert.messageText = L("Arc sta ancora lavorando.")
            alert.informativeText = L("Se esci da Earendel, il lavoro in corso si ferma.")
            alert.addButton(withTitle: L("Esci e ferma il lavoro"))
            alert.addButton(withTitle: L("Annulla"))
            ConfirmAction.present(alert, on: chat.window) { response in
                guard response == .alertFirstButtonReturn else {
                    sender.reply(toApplicationShouldTerminate: false)
                    return
                }
                self.chat.showStopping()
                finishQuit()
            }
        } else {
            finishQuit()
        }

        return .terminateLater
    }
}

private func focusExistingCopy() -> Bool {
    let bundleID = Bundle.main.bundleIdentifier ?? "com.formray.earendel"
    let others = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
        .filter { $0.processIdentifier != ProcessInfo.processInfo.processIdentifier }
    guard !others.isEmpty else { return false }
    others.forEach { $0.activate(options: [.activateAllWindows]) }
    return true
}

/// «Riavvia ora» after a language change: a new copy through LaunchServices, then this one quits
/// (Relaunch.swift says why a child process cannot do it).
func relaunch() {
    func start() {
        Relaunch.start(failed: { error in
            NSLog("Earendel: relaunch refused: %@", error.localizedDescription)
            let alert = NSAlert()
            alert.messageText = L("Earendel non si è riaperto da solo.")
            alert.informativeText = L("Esci da Earendel e riaprilo: la nuova lingua vale da lì.")
            alert.runModal()
        })
    }
    if let chat = ChatWindow.current, let alert = chat.fileEditor.quitAlert(running: chat.arcActivity.runningTurns > 0) {
        ConfirmAction.present(alert, on: chat.window) { response in
            chat.fileEditor.answerQuit(response, stopWork: chat.stopEditorWork) { allowed in if allowed { start() } }
        }
    } else {
        start()
    }
}

private func installMenus() {
    let main = NSMenu()
    let appItem = NSMenuItem()
    main.addItem(appItem)
    let appMenu = NSMenu()
    appMenu.addItem(withTitle: L("Impostazioni…"), action: #selector(ChatWindow.showSettings(_:)), keyEquivalent: ",").target = ChatWindow.current
    appMenu.items.last?.identifier = NSUserInterfaceItemIdentifier("settings")
    appMenu.addItem(NSMenuItem.separator())
    // Every entry opens its section of Impostazioni (SettingsSections.swift); the settings live there.
    for (index, entry) in settingsMenuEntries.enumerated() {
        let item = NSMenuItem(title: entry.title, action: #selector(ChatWindow.showSettingsSection(_:)), keyEquivalent: "")
        item.tag = index
        item.target = ChatWindow.current
        appMenu.addItem(item)
    }
    appMenu.addItem(NSMenuItem.separator())
    appMenu.addItem(withTitle: L("Nascondi Earendel"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
    appMenu.items.last?.identifier = NSUserInterfaceItemIdentifier("hide")
    appMenu.addItem(NSMenuItem.separator())
    appMenu.addItem(withTitle: L("Esci da Earendel"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
    appMenu.items.last?.identifier = NSUserInterfaceItemIdentifier("quit")
    appItem.submenu = appMenu

    let editItem = NSMenuItem()
    main.addItem(editItem)
    let edit = NSMenu(title: L("Modifica"))
    edit.addItem(withTitle: L("Annulla", context: "undo"), action: Selector(("undo:")), keyEquivalent: "z")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("undo")
    edit.addItem(withTitle: L("Ripristina", context: "redo"), action: Selector(("redo:")), keyEquivalent: "Z")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("redo")
    edit.addItem(NSMenuItem.separator())
    edit.addItem(withTitle: L("Taglia"), action: #selector(NSText.cut(_:)), keyEquivalent: "x")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("cut")
    edit.addItem(withTitle: L("Copia"), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("copy")
    edit.addItem(withTitle: L("Incolla"), action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("paste")
    edit.addItem(withTitle: L("Seleziona tutto"), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    edit.items.last?.identifier = NSUserInterfaceItemIdentifier("selectAll")
    // The Files editor's find and go to line (CodeEditor.swift); off while the editor has no focus.
    edit.addItem(NSMenuItem.separator())
    EditorCommands.editItems().forEach(edit.addItem)
    editItem.submenu = edit

    let viewItem = NSMenuItem()
    main.addItem(viewItem)
    let view = NSMenu(title: L("Vista"))
    let target = ChatWindow.current
    view.addItem(withTitle: L("Nuova sessione"), action: #selector(ChatWindow.newConversation(_:)), keyEquivalent: "n").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("newSession")
    view.addItem(withTitle: L("Chiudi tab"), action: #selector(ChatWindow.closeTab(_:)), keyEquivalent: "w").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("closeTab")
    view.addItem(withTitle: L("Rinomina la sessione…"), action: #selector(ChatWindow.renameShownSession(_:)), keyEquivalent: "").target = target
    view.addItem(withTitle: L("Elimina la sessione…"), action: #selector(ChatWindow.deleteShownSession(_:)), keyEquivalent: "").target = target
    view.addItem(withTitle: L("Tab successiva"), action: #selector(ChatWindow.nextTab(_:)), keyEquivalent: "\t").keyEquivalentModifierMask = [.control]
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("nextTab")
    view.items.last?.target = target
    view.addItem(withTitle: L("Tab precedente"), action: #selector(ChatWindow.previousTab(_:)), keyEquivalent: "\u{19}").keyEquivalentModifierMask = [.control, .shift]
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("previousTab")
    view.items.last?.target = target
    view.addItem(NSMenuItem.separator())
    let modes = NSMenuItem(title: L("Cambia cosa vedi, non cosa sa fare Arc"), action: nil, keyEquivalent: "")
    modes.isEnabled = false
    view.addItem(modes)
    view.addItem(withTitle: L("Vista semplice"), action: #selector(ChatWindow.useSimpleView(_:)), keyEquivalent: "1").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("simpleView")
    view.addItem(withTitle: L("Vista avanzata"), action: #selector(ChatWindow.useAdvancedView(_:)), keyEquivalent: "2").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("advancedView")
    view.addItem(NSMenuItem.separator())
    view.addItem(withTitle: SidebarToggleButton.title(shown: true), action: #selector(ChatWindow.toggleSessions(_:)), keyEquivalent: "s").keyEquivalentModifierMask = [.command, .control]
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("toggleSessions")
    view.items.last?.target = target
    view.addItem(withTitle: PanelToggleButton.title(shown: false), action: #selector(ChatWindow.toggleRightColumn(_:)), keyEquivalent: "b").keyEquivalentModifierMask = [.command, .option]
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("toggleRightColumn")
    view.items.last?.target = target
    view.addItem(withTitle: L("Mostra il terminale"), action: #selector(ChatWindow.toggleTerminal(_:)), keyEquivalent: "t").keyEquivalentModifierMask = [.command, .control]
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("toggleTerminal")
    view.items.last?.target = target
    // The side panel's sections, as its «+» lists them (⌥⌘1…⌥⌘5, remappable).
    for panel in ChatSidePanel.allCases {
        let item = view.addItem(withTitle: panel.title, action: #selector(ChatWindow.openPanelSection(_:)), keyEquivalent: panel.defaultKey)
        item.keyEquivalentModifierMask = [.command, .option]
        item.identifier = NSUserInterfaceItemIdentifier(panel.shortcutID)
        item.image = NSImage(systemSymbolName: panel.symbol, accessibilityDescription: nil)
        item.target = target
    }
    view.addItem(NSMenuItem.separator())
    let appearanceItem = NSMenuItem(title: L("Aspetto"), action: nil, keyEquivalent: "")
    let appearance = NSMenu()
    for (title, value) in [(L("Sistema"), Appearance.system), (L("Chiaro"), .light), (L("Scuro"), .dark)] {
        let item = NSMenuItem(title: title, action: #selector(ChatWindow.chooseAppearance(_:)), keyEquivalent: "")
        item.representedObject = value.rawValue
        item.target = target
        appearance.addItem(item)
    }
    appearanceItem.submenu = appearance
    view.addItem(appearanceItem)
    // The interface scale of Impostazioni › Aspetto, in its steps (90–175 %).
    // One Ingrandisci (final26 #13: an alternate "+" item showed as a second entry); its keys are
    // AppShortcuts' zoomIn, remappable in Impostazioni › Scorciatoie. ⌘+ answers beside it from a
    // hidden item; AppShortcuts.apply keeps AppKit from remapping ⌘= on other layouts (⌘* on Italian).
    let zoomIn = view.addItem(withTitle: L("Ingrandisci"), action: #selector(ChatWindow.zoomInterface(_:)), keyEquivalent: "=")
    zoomIn.target = target
    zoomIn.keyEquivalentModifierMask = [.command]
    zoomIn.identifier = NSUserInterfaceItemIdentifier("zoomIn")
    view.addItem(AppShortcuts.zoomInPlusItem(target: target, action: #selector(ChatWindow.zoomInterface(_:))))
    view.addItem(withTitle: L("Rimpicciolisci"), action: #selector(ChatWindow.zoomInterface(_:)), keyEquivalent: "-").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("zoomOut")
    view.addItem(withTitle: L("Dimensione reale"), action: #selector(ChatWindow.zoomInterface(_:)), keyEquivalent: "0").target = target
    view.items.last?.identifier = NSUserInterfaceItemIdentifier("zoomReset")
    view.addItem(NSMenuItem.separator())
    view.addItem(withTitle: L("Usa la barra laterale di Open WebUI"), action: #selector(ChatWindow.toggleWebSidebar(_:)), keyEquivalent: "").target = target
    view.addItem(NSMenuItem.separator())
    view.addItem(EditorCommands.wrapItem())
    viewItem.submenu = view

    // Finestra and Aiuto, as every Mac app has them (final26); macOS lists the open windows in
    // Finestra and adds its search field to Aiuto.
    let windowItem = NSMenuItem()
    main.addItem(windowItem)
    let window = NSMenu(title: L("Finestra"))
    window.addItem(withTitle: L("Riduci a icona"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
    window.items.last?.identifier = NSUserInterfaceItemIdentifier("minimize")
    window.addItem(withTitle: L("Zoom"), action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
    window.addItem(NSMenuItem.separator())
    window.addItem(withTitle: L("Porta tutto in primo piano"), action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
    windowItem.submenu = window
    NSApp.windowsMenu = window

    let helpItem = NSMenuItem()
    main.addItem(helpItem)
    let help = NSMenu(title: L("Aiuto"))
    help.addItem(withTitle: EarendelHelp.title, action: #selector(ChatWindow.showHelp(_:)), keyEquivalent: "?").target = target
    help.items.last?.identifier = NSUserInterfaceItemIdentifier("help")
    help.addItem(withTitle: L("Rivedi la presentazione"), action: #selector(ChatWindow.replayOnboarding(_:)), keyEquivalent: "").target = target
    help.addItem(withTitle: L("Scorciatoie da tastiera"), action: #selector(ChatWindow.showShortcutsSettings(_:)), keyEquivalent: "").target = target
    helpItem.submenu = help
    NSApp.helpMenu = help

    // Impostazioni › Scorciatoie: the person's keys in place of the defaults above.
    AppShortcuts.apply(to: main)
    EditorCommands.wrapKeys = AppShortcuts.keycaps("toggleWrap").joined()
    NSApp.mainMenu = main
}

private final class ChatPageBridge: NSObject, WKScriptMessageHandler {
    var receive: ((URL, [String: Any]) -> Void)?
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let url = message.frameInfo.request.url, isChat(url),
              let body = message.body as? [String: Any] else { return }
        receive?(url, body)
    }
}

private final class ComposerProjectBridge: NSObject, WKScriptMessageHandlerWithReply {
    var token: () -> String = { "" }
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        let origin = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, origin.protocol == "http",
              isLocalChat(host: origin.host, port: origin.port),
              let path = message.webView?.url?.path,
              path.isEmpty || path == "/" || chatID(fromPath: path) != nil else {
            replyHandler(nil, "Project selection is available in chat.")
            return
        }
        loadProjectRows(token: token(), choicesOnly: true) { rows in
            guard let rows else {
                replyHandler(nil, "Project list unavailable.")
                return
            }
            replyHandler(rows.map { ["id": $0.id, "name": $0.name] }, nil)
        }
    }
}

final class ChatWindow: NSObject, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    static weak var current: ChatWindow?
    fileprivate let window: NSWindow
    private let setupView = SetupView(frame: .zero)
    private var webView: WKWebView?
    private var fileWebView: WKWebView?
    private enum DownloadIntent {
        case active, userCancelled, httpFailureHandled
    }
    private final class DownloadState {
        var previewPending: Bool
        var intent: DownloadIntent = .active
        var destinationDecisionPending = false
        var failurePending = false
        var failurePresented = false

        init(filePreview: Bool) {
            previewPending = filePreview
        }

        var suppressesFailureCallback: Bool {
            switch intent {
            case .userCancelled, .httpFailureHandled: return true
            case .active: return false
            }
        }

        var canPresentFailure: Bool {
            guard failurePending, !destinationDecisionPending, !failurePresented else { return false }
            if case .userCancelled = intent { return false }
            return true
        }
    }
    // Keep terminal intent for late callbacks without retaining the download or
    // confusing a new download with a reused ObjectIdentifier.
    private let downloadStates = NSMapTable<WKDownload, DownloadState>(
        keyOptions: [.weakMemory, .objectPointerPersonality], valueOptions: .strongMemory)
    private var attachmentEditor: CodeEditorView?
    private var filePanel: NSView?
    private var chatBesideFile: NSLayoutConstraint?
    private let root = NSView()
    /// The services behind the chat (audit 2026-11-29): ServiceRecovery (ArcActivity.swift, run by
    /// ArcActivityCheck) decides from the polls and the page's loads; the window shows its line over
    /// the chat and performs its restarts.
    private var services = ServiceRecovery()
    private let serviceBanner = ServiceBanner()
    private var setupProcess: Process?
    private var heavyToken = ""
    /// Arc's questions and approvals as cards inside the chat (ChatCards.swift): no native window.
    let chatCards = ChatCardsBridge()
    /// The local account's token, once the chat has opened; empty before.
    var localToken: String { heavyToken }

    private let prefs = WorkspacePrefs()
    private let client = WorkspaceClient()
    private let sidebar = SessionsSidebarView(frame: .zero)
    private let statusBar = StatusBarView(frame: .zero)
    private let capabilities = CapabilitiesPresenter()
    private let connectors = ConnectorsPresenter()
    /// Artefatti, Capacità and Routine take the chat's place one at a time (WorkspacePages.swift).
    private let pages = WorkspacePages()
    /// The project panel: the session's files and the terminals (ProjectPanel.swift).
    private let rightColumn = ProjectPanelView(frame: .zero)
    var fileEditor: FileEditor { rightColumn.editor.editor }
    private let panelHost = ChatPanelHost()
    /// The side panel's open sections and the shown one, remembered across launches.
    private var panelTabs = ChatPanelTabs(.standard)
    private var selectedPanel: ChatSidePanel { panelTabs.selected ?? .files }
    /// The panel's Changes (UndoJob.swift) and Background activity (the open chat's jobs only).
    private let changesView = ChangesPanelView(frame: .zero)
    private let panelActivity = TerminalPresenter()
    private var changesGeneration = 0
    private var changesProject: String?
    private var activitySelection = 0
    /// Arc's commands again, embedded as the panel's first terminal tab (TerminalPage.swift).
    private let panelArc = TerminalPresenter()
    /// The open sessions as tabs above the chat; the page's address decides the shown one. Remembered
    /// across launches: the page opens on the shown tab's chat.
    private var tabs = SessionTabs(.standard) { didSet { if tabs != oldValue { tabs.save(.standard) } } }
    /// The account's projects folder, once the signed-in person is known.
    private var accountFolder: URL?
    private var resizeObserver: NSObjectProtocol?
    private var artifactsPage: ArtifactsPageView?
    private var livePreview: LivePreviewWindow?
    /// The page a job of the chat on screen delivered, running beside the chat (ChatBrowser.swift).
    private var chatBrowser: ChatBrowserView?
    /// The sessions' states at the last read, and when each chat was first seen working.
    private var browserStates: [String: String]?
    private var workingSince: [String: Double] = [:]
    private var browserReading = false
    private var workspaceLayout: WorkspaceLayout?
    private var workspaceTimer: Timer?
    private var workspaceTicks = 0
    private var sessionsPending = false
    private var projectNamesPending = false
    private var projectNamesAsked: Set<String> = []
    /// The last automatic archiving (Impostazioni › Sessioni), at most once a minute.
    fileprivate var lastAutoArchive = Date.distantPast
    private var statusPending = false
    private var statusAfterChoice = false
    private var urlObservation: NSKeyValueObservation?
    private var shownChat: String? {
        // Another chat: the page delivered in the one before closes with it.
        didSet {
            if oldValue != shownChat {
                if chatBrowser?.isHidden == false { chatBrowser?.closePressed(nil) }
                if filePanel?.isHidden == false { hideFile() }
            }
        }
    }
    /// The shown chat's project as the host reads it for the turn (`/earendel/chat-files`).
    private var shownProject: String?
    /// A link in the page moved the chat and the unsaved-file sheet is up (chatChanged).
    private var askingSwitch = false
    /// A cloud choice made on the new chat (no id yet) and the chats that existed then: the first
    /// chat that appears and was not among them is that new chat, and the choice moves to it.
    private var pendingCloud: (model: String, known: Set<String>)?
    private var statusPopover: NSPopover?
    /// The last downloads seen, to notify once when a model becomes usable (EAR-132).
    private var lastDownloads: DownloadsStatus?

    private let verificationWindow = VerificationWindow()
    private let developerWindow = DeveloperWindow()
    /// Annulla questo lavoro, from the chat's project (UndoJob.swift).
    private let undoFlow = UndoJobFlow()
    let arcActivity = ArcActivityWatcher()
    let clientApprovals = ClientApprovals()
    /// The Routine page and the runner that opens due runs (RoutinesView.swift).
    private let routines = RoutinesController()
    private let routineRunner = RoutineRunner()
    /// Quick Entry: the panel of the global shortcut, sent through this window's chat (QuickEntry.swift).
    private let quickEntry = QuickEntryPanel()
    /// Memoria and Terminale take the chat's place like Capacità (MemoryPage.swift, TerminalPage.swift).
    private let memory = MemoryPresenter()
    private let terminal = TerminalPresenter()
    /// Impostazioni: one window, a section for each group of settings (SettingsWindow.swift).
    private lazy var settings: SettingsWindowController = makeSettings()
    private var avatarObserver: NSObjectProtocol?
    private var appearanceObserver: NSObjectProtocol?
    private var profileSave: DispatchWorkItem?
    /// La presentazione over the chat, while it is shown (OnboardingView.swift).
    fileprivate var onboarding: OnboardingView?
    /// Connettori opened from la presentazione's «Collega le tue app», above it.
    fileprivate let onboardingConnectors = ConnectorsPresenter()
    /// Drops the events meant for the chat while la presentazione is up.
    fileprivate var onboardingGuard: Any?
    /// AppShortcuts.routeMenuFirst's monitor, for the window's whole life.
    private var shortcutRoute: Any?

    deinit {
        [resizeObserver, avatarObserver, appearanceObserver].compactMap { $0 }.forEach(NotificationCenter.default.removeObserver)
        [onboardingGuard, shortcutRoute].compactMap { $0 }.forEach(NSEvent.removeMonitor)
        tokenRecovery?.invalidate()
        workspaceTimer?.invalidate()
    }

    @objc func showSettings(_ sender: Any?) {
        settings.show()
    }

    private lazy var helpWindow = HelpWindow()

    @objc func showHelp(_ sender: Any?) {
        helpWindow.show()
    }

    @objc func replayOnboarding(_ sender: Any?) {
        startOnboarding()
    }

    @objc func showShortcutsSettings(_ sender: Any?) {
        settings.show(.shortcuts)
    }

    /// An Earendel menu entry: its section of Impostazioni (`tag` indexes settingsMenuEntries).
    @objc func showSettingsSection(_ sender: NSMenuItem) {
        guard settingsMenuEntries.indices.contains(sender.tag) else { return settings.show() }
        let entry = settingsMenuEntries[sender.tag]
        settings.show(entry.section, pane: entry.pane)
    }

    private func makeSettings() -> SettingsWindowController {
        let settings = SettingsWindowController(client: client)
        // Impostazioni opens over this window, as large as it less a margin (SettingsWindow.swift).
        settings.anchorFrame = { [weak self] in self.flatMap { $0.window.isVisible ? $0.window.frame : nil } }
        settings.screenFrame = { [weak self] in (self?.window.screen ?? NSScreen.main)?.visibleFrame }
        settings.token = { [weak self] in self?.client.token ?? "" }
        settings.fetch = { [weak self] path, done in
            guard let self else { return done(0, nil) }
            self.client.request("GET", path, completion: done)
        }
        settings.onLanguage = { [weak self] locale in
            self?.webView?.evaluateJavaScript("localStorage.setItem('locale', '\(jsString(locale))'); location.reload();")
            // The presentation's «Rispondimi in …» line in Memoria follows the new language (never a
            // line the person edited or wrote): Arc reads it before every answer.
            self?.onboardingMemory().followLanguage(english: locale == "en-US")
        }
        settings.onRestart = { relaunch() }
        settings.onLevelStatusChanged = { [weak self] in self?.refreshAfterModelChoice() }
        settings.onWorkSettingsChanged = { [weak self] in self?.arcActivity.settingsChanged() }
        settings.onTestNotification = { [weak self] done in self?.arcActivity.postTest(done) }
        settings.arc.request = { [weak self] method, path, body, done in
            guard let self else { return done(0, nil) }
            if path.hasPrefix("/api/v1/chats/archived") {
                self.client.requestList(method, path) { code, list in done(code, list.map { ["chats": $0] }) }
            } else if let body {
                self.client.send(method, path, body: body, completion: done)
            } else {
                self.client.request(method, path) { code, value in
                    if path.contains("/archive") { self.refreshSessions(); self.refreshArchived() }
                    done(code, value)
                }
            }
        }
        settings.onShortcutsChanged = { [weak self] in
            AppShortcuts.apply(to: NSApp.mainMenu)
            EditorCommands.wrapKeys = AppShortcuts.keycaps("toggleWrap").joined()
            self?.rightColumn.editor.describe()
            self?.showShortcutKeys()
        }
        settings.onVoiceChanged = { [weak self] in self?.webView?.evaluateJavaScript(VoiceSettings.chatScript()) }
        // A voice picked in the menu: the open page reads the person's settings only when it loads,
        // so it loads again once they are saved (its next reading uses the new voice).
        settings.onVoicePicked = { [weak self] in
            self?.webView?.callAsyncJavaScript("return await " + VoiceSettings.chatScript(), arguments: [:], in: nil, in: .page) { result in
                if case .success(let saved) = result, (saved as? Bool) == true { self?.webView?.reload() }
            }
        }
        settings.onImportRepository = { [weak self] folder in self?.importProject(folder) }
        settings.onOpenProjects = { [weak self] in self?.openProjects(nil) }
        settings.onRedoOnboarding = { [weak self] in self?.startOnboarding() }
        settings.onLayout = { [weak self] _ in self?.applyLayoutPreset() }
        settings.onVerify = { [weak self] host in self?.verifyEarendel(over: host) }
        settings.onExportDiagnostics = { [weak self] host in self?.exportRuntimeDiagnostics(over: host) }
        settings.onBackup = { [weak self] in self?.makeBackup(nil) }
        settings.onRestore = { [weak self] in self?.restoreBackup(nil) }
        settings.latestBackup = { latestBackup() }
        return settings
    }

    /// The chat's token for a native panel; a new sign-in only when the chat has none yet, and that
    /// sign-in then reaches everything the first one should have (setToken).
    private func panelSessionToken() async -> String {
        if let token = await MainActor.run(body: { panelToken(chat: client.token) }) { return token }
        let token = await localSession()?.token ?? ""
        if !token.isEmpty { await MainActor.run { self.setToken(token) } }
        return token
    }

    /// The chat's sign-in, for everything that asks the host as the person: the workspace client,
    /// the panels, Arc's activity, the approvals and the routines. A sign-in that failed at launch
    /// left them all empty for the session; a later one now reaches them. Never "" over a token.
    private func setToken(_ token: String) {
        guard !token.isEmpty || heavyToken.isEmpty else { return }
        heavyToken = token
        client.token = token
        // Arc's terminal tab took the token once, when the workspace was built (startWorkspace).
        panelArc.client.token = token
        panelActivity.client.token = token
        arcActivity.start(token: token)
        clientApprovals.start(token: token)
        startRoutines(token: token)
    }

    @objc func openProjects(_ sender: Any?) {
        guard setupProcess?.isRunning != true else { return }
        Task {
            let token = await panelSessionToken()
            await MainActor.run {
                developerWindow.show(token: token, windowID: windowSessionID)
            }
        }
    }

    /// Impostazioni › Spazio di lavoro › Importa: a copy of that repository among Arc's projects.
    func importProject(_ folder: URL) {
        guard setupProcess?.isRunning != true else { return }
        Task {
            let token = await panelSessionToken()
            await MainActor.run {
                developerWindow.importFolder(folder, token: token, windowID: windowSessionID)
            }
        }
    }

    /// The terminal's shells end with the app, explicitly (applicationShouldTerminate).
    func stopShells() {
        rightColumn.terminals.closeAll()
    }

    func stopProjects(completion: @escaping () -> Void) {
        developerWindow.stop(completion: completion)
    }

    /// Impostazioni › Diagnostica; a sheet on `host`, the settings window.
    func verifyEarendel(over host: NSWindow) {
        guard setupProcess?.isRunning != true else {
            let alert = NSAlert()
            alert.messageText = L("Attendi il termine della preparazione")
            alert.informativeText = L("La verifica può partire quando la chat è pronta.")
            alert.beginSheetModal(for: host)
            return
        }
        Task {
            let token = await panelSessionToken()
            await MainActor.run { verificationWindow.show(token: token, windowID: windowSessionID) }
        }
    }

    private var diagnosticsExporting = false

    /// Impostazioni › Diagnostica; the save panel and the result are sheets on `host`.
    func exportRuntimeDiagnostics(over host: NSWindow) {
        guard !diagnosticsExporting else { return }
        let italian = !L10n.isEnglish
        let panel = NSSavePanel()
        panel.title = L("Esporta diagnostica runtime")
        panel.message = L("Ultime 24 ore, incluse richieste parziali o annullate. Senza conversazioni o documenti. Nessun invio automatico.")
        panel.nameFieldStringValue = "Earendel-runtime-\(ISO8601DateFormatter().string(from: Date()).replacingOccurrences(of: ":", with: "-" )).zip"
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: host) { [weak self] result in
            guard result == .OK, let destination = panel.url, let self = self else { return }
            self.diagnosticsExporting = true
            DispatchQueue.global(qos: .utility).async {
                let success = exportRuntimeArchive(to: destination)
                DispatchQueue.main.async {
                    self.diagnosticsExporting = false
                    let alert = NSAlert()
                    alert.messageText = success
                        ? L("Diagnostica esportata")
                        : L("Esportazione non riuscita")
                    alert.informativeText = success
                        ? L("Archivio locale salvato. Puoi ispezionarlo prima di condividerlo.")
                        : L("Controlla lo spazio e i permessi della cartella, poi riprova. Il file precedente non è stato sostituito.")
                    alert.beginSheetModal(for: host)
                }
            }
        }
    }

    func stopSetup() {
        if let process = setupProcess, process.isRunning { process.terminate() }
    }

    /// The red button while Arc works: closing this window quits Earendel, so the quit asks its
    /// question (applicationShouldTerminate) and the window stays when the person cancels.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard fileEditor.dirty || quitNeedsQuestion(runningTurns: arcActivity.runningTurns, relaunching: Relaunch.underway) else { return true }
        NSApp.terminate(nil)
        return false
    }

    /// The chat's own Stop must succeed, and a fresh session list must confirm this project is idle.
    func stopEditorWork(_ done: @escaping (Bool) -> Void) {
        guard let chat = shownChat else { return done(false) }
        runChatStop(in: webView, chat: chat) { code in
            guard code == 200 else { return done(false) }
            self.client.request("GET", "/earendel/sessions") { code, value in
                guard code == 200, self.shownChat == chat, let rows = value?["sessions"] as? [[String: Any]],
                      let row = rows.first(where: { $0["chat_id"] as? String == chat }),
                      let project = row["project"] as? String, !project.isEmpty,
                      let state = row["state"] as? String, ["idle", "done", "failed", "unread"].contains(state)
                else { return done(false) }
                done(!rows.contains { $0["project"] as? String == project && $0["state"] as? String == "working" })
            }
        }
    }

    /// «Fermo Arc…» over the window while the quit waits for the host to stop the work.
    func showStopping() {
        let spinner = NSProgressIndicator()
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.startAnimation(nil)
        let line = NSStackView(views: [spinner, NSTextField(labelWithString: L("Fermo Arc…"))])
        line.spacing = 8
        // The title bar is see-through (WindowChrome): the line starts below it.
        line.edgeInsets = NSEdgeInsets(top: 32, left: 24, bottom: 18, right: 24)
        let panel = WindowChrome.panel(.zero, style: [.titled])
        panel.title = L("Earendel")
        panel.isReleasedWhenClosed = false
        panel.contentView = line
        panel.setContentSize(line.fittingSize)
        if window.isVisible {
            let frame = window.frame
            panel.setFrameOrigin(NSPoint(x: frame.midX - panel.frame.width / 2, y: frame.midY - panel.frame.height / 2))
        } else {
            // On the screen the person is on, never AppKit's center() (WindowChrome.place).
            WindowChrome.place(panel)
        }
        panel.orderFrontRegardless()
        stoppingPanel = panel
    }
    private var stoppingPanel: NSPanel?

    override init() {
        window = WindowChrome.window(NSRect(x: 0, y: 0, width: 1100, height: 760),
                                     style: [.titled, .closable, .miniaturizable, .resizable])
        super.init()
        window.delegate = self
        ChatWindow.current = self
        ArcWorkSettings.register()
        arcActivity.openChat = { [weak self] id in self?.openChat(id) }
        arcActivity.onHealth = { [weak self] code, refused in
            guard let self else { return }
            self.perform(self.services.health(code: code, refused: refused))
        }
        arcActivity.onEngine = { [weak self] answered, refused in
            guard let self else { return }
            self.perform(self.services.engine(answered: answered, refused: refused))
        }
        serviceBanner.button.target = self
        serviceBanner.button.action = #selector(restartServicesPressed(_:))
        arcActivity.onConfirmations = { [weak self] cards in self?.chatCards.update(cards) }
        chatCards.onAnswer = { [weak self] card, answer, key, done in self?.arcActivity.send(card, answer, key: key, done) }
        chatCards.onOpen = { [weak self] chat in self?.openChat(chat) }
        UNUserNotificationCenter.current().delegate = arcActivity
        ArcActivityWatcher.registerCategories()
        let look = AppearanceSettings(.standard)
        look.activate()
        NSApp.appearance = look.nsAppearance
        window.appearance = windowAppearance(prefs.appearance)
        window.title = L("Earendel")
        window.isReleasedWhenClosed = false
        window.minSize = NSSize(width: 760, height: 650)
        window.setFrameAutosaveName("EarendelChat")
        // The saved size, on the screen the person is on and inside it (final22: 1646 pt on 1280;
        // final26: after a reset it opened on the other display).
        WindowChrome.place(window)
        setupView.onRetry = { [weak self] in self?.retrySetup(nil) }
        window.contentView = setupView
        // The app's shortcuts before the chat page's own (final26: ⇧⌘? opened «Chat temporanea»,
        // ⌃Tab and ⌃⇧Tab were lost in the web view).
        shortcutRoute = AppShortcuts.routeMenuFirst(in: window, menus: { AppShortcuts.routedMenus(NSApp.mainMenu) }, focusIsWeb: { [weak self] responder in
            // La presentazione covers the chat and drops its keys (onboardingGuard).
            guard self?.onboarding == nil else { return false }
            var view = responder as? NSView
            while let current = view {
                if current is WKWebView { return true }
                view = current.superview
            }
            return false
        })
    }

    func open() {
        window.makeKeyAndOrderFront(nil)
        Task { await prepare() }
    }

    private func prepare() async {
        // Finish setup before showing a chat that may still carry old filters.
        let code = await runSetup()
        let waiting = await MainActor.run { webView == nil }
        guard waiting else { return }
        if code == 0, await chatIsUp() {
            let session = await signInWithRetries()
            await MainActor.run { showChat(session: session) }
        } else {
            await MainActor.run {
                setupView.fail()
            }
        }
    }

    /// The first sign-in, tried again a few times a second apart when the chat's account exists but
    /// the chat did not answer it yet; the chat opens without one after that (reloadChat signs in again).
    private func signInWithRetries() async -> LocalSession? {
        var session = await localSession()
        var tries = 1
        while session == nil, tries < 4, localAccount() != nil {
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            session = await localSession()
            tries += 1
        }
        return session
    }

    /// The chat after the preparation said it is up, asked until chatProbeStep decides.
    private func chatIsUp() async -> Bool {
        let start = Date()
        while true {
            var request = URLRequest(url: chatURL)
            request.timeoutInterval = 10
            var code = 0
            var refused = false
            do {
                let (_, response) = try await URLSession.shared.data(for: request)
                code = (response as? HTTPURLResponse)?.statusCode ?? 0
            } catch {
                refused = (error as? URLError)?.code == .cannotConnectToHost
            }
            switch chatProbeStep(code: code, refused: refused, elapsed: Date().timeIntervalSince(start)) {
            case .up: return true
            case .down: return false
            case .again: try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
    }

    @objc private func retrySetup(_ sender: Any?) {
        guard setupProcess?.isRunning != true else { return }
        setupView.reset()
        Task { await prepare() }
    }

    private func runSetup() async -> Int32 {
        await runPreparation()
    }

    /// mac-setup.sh through setup-runner; `arguments` go to the script (`--engine`: only the model
    /// engine). Its lines go to the setup screen, and a failure's reason also to `failure`.
    private func runPreparation(_ arguments: [String] = [], failure: ((String) -> Void)? = nil) async -> Int32 {
        guard let script = Bundle.main.url(forResource: "mac-setup", withExtension: "sh"),
              let resources = Bundle.main.resourceURL else { return 1 }
        let process = Process()
        // earendel-setup setup-runner (host/crates/setup/src/setup_runner.rs): no Python script runs
        // the setup; the bundled interpreter stays on PATH for the chat and Arc's programs.
        process.executableURL = resources.appendingPathComponent("earendel-setup")
        process.arguments = ["setup-runner", script.path] + arguments
        setupProcess = process
        var environment = ProcessInfo.processInfo.environment
        environment["EARENDEL_WINDOW"] = "1"
        environment["EARENDEL_APP_VERSION"] = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "unknown"
        environment["PYTHONDONTWRITEBYTECODE"] = "1"
        environment["PATH"] = resources.appendingPathComponent("python/bin").path + ":" + (environment["PATH"] ?? "/usr/bin:/bin")
        if environment["EARENDEL_ROOT"] == nil {
            environment["EARENDEL_ROOT"] = FileManager.default.homeDirectoryForCurrentUser
                .appendingPathComponent("Library/Application Support/Earendel").path
        }
        process.environment = environment
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        return await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    try process.run()
                    // Pipe reads can split both a JSON line and a UTF-8 character.
                    // Decode complete lines only, including the last unterminated one.
                    var pending = Data()
                    while true {
                        let data = pipe.fileHandleForReading.availableData
                        if data.isEmpty { break }
                        pending.append(data)
                        while let end = pending.firstIndex(of: 10) {
                            let line = String(decoding: pending[..<end], as: UTF8.self)
                            pending.removeSubrange(...end)
                            DispatchQueue.main.async { self.preparationLine(line, failure: failure) }
                        }
                    }
                    if !pending.isEmpty {
                        let line = String(decoding: pending, as: UTF8.self)
                        DispatchQueue.main.async { self.preparationLine(line, failure: failure) }
                    }
                    process.waitUntilExit()
                    continuation.resume(returning: process.terminationStatus)
                } catch {
                    DispatchQueue.main.async {
                        self.preparationLine(L("Non riesco ad avviare la preparazione."))
                        failure?(L("Non riesco ad avviare la preparazione."))
                    }
                    continuation.resume(returning: 1)
                }
            }
        }
    }

    /// Setup's progress lines go to the setup screen; once the chat is shown that screen is hidden,
    /// so a failure's reason is also handed to `failure` (the banner over the chat).
    private func preparationLine(_ line: String, failure: ((String) -> Void)? = nil) {
        if let state = dockerChatsState(line) {
            dockerChatsWaiting = state
            return
        }
        setupView.receive(line)
        if let failure, let reason = preparationFailure(line) { failure(setupText(reason)) }
    }

    /// The conversations of the chat in Docker wait for Docker (setup's EARENDEL_DOCKER_CHATS): the
    /// state, asked about once the chat opens.
    private var dockerChatsWaiting: String?

    /// Once the chat is open: the conversations of the earlier install whose chat ran in Docker are
    /// readable only with Docker running. Without Docker Desktop the person reads where they are and
    /// how they come over; with it stopped, Earendel offers to open it and bring them over as soon as
    /// it answers (earendel-setup docker-chats, every 5 s for up to 10 minutes; after that, at the
    /// next start with Docker open).
    private func offerDockerChats() {
        guard let state = dockerChatsWaiting else { return }
        dockerChatsWaiting = nil
        let alert = NSAlert()
        alert.messageText = L("Le conversazioni della versione con Docker non sono ancora qui.")
        if state == "docker-missing" {
            alert.informativeText = L("Sono in Application Support/Earendel/data/postgres e si leggono solo con Docker Desktop, che non è su questo Mac. Installalo da docker.com e aprilo: al prossimo avvio di Earendel le porto nella chat.")
            alert.runModal()
            return
        }
        alert.informativeText = L("Sono in Application Support/Earendel/data/postgres e si leggono solo con Docker acceso. Apro Docker Desktop e le porto nella chat appena è pronto?")
        alert.addButton(withTitle: L("Apri Docker e portale qui"))
        alert.addButton(withTitle: L("Più tardi"))
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        if let docker = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.docker.docker") {
            NSWorkspace.shared.openApplication(at: docker, configuration: NSWorkspace.OpenConfiguration()) { _, _ in }
        }
        DispatchQueue.global(qos: .utility).async {
            var answer = DockerChatsAnswer.dockerStopped
            for _ in 0..<120 {
                let (status, output) = runBundled("earendel-setup", ["docker-chats"]) ?? (1, "")
                answer = dockerChatsAnswer(status: status, output: output)
                if answer != .dockerStopped { break }
                Thread.sleep(forTimeInterval: 5)
            }
            DispatchQueue.main.async {
                let done = NSAlert()
                switch answer {
                case let .imported(count):
                    done.messageText = count == 1 ? L("Ho portato nella chat una conversazione della versione con Docker.")
                        : L("Ho portato nella chat \(count) conversazioni della versione con Docker.")
                    done.informativeText = L("Gli allegati e i documenti caricati là restano nella versione con Docker, in Application Support/Earendel/data.")
                    self.refreshSessions()
                case .nothing:
                    done.messageText = L("Le conversazioni della versione con Docker sono già nella chat.")
                case .dockerStopped:
                    done.messageText = L("Docker non si è avviato.")
                    done.informativeText = L("Le porto nella chat al prossimo avvio di Earendel con Docker aperto.")
                case .dockerMissing:
                    done.messageText = L("Docker Desktop non è su questo Mac.")
                    done.informativeText = L("Installalo da docker.com e aprilo: al prossimo avvio di Earendel le porto nella chat.")
                case let .failed(reason):
                    done.messageText = L("Non sono riuscito a portare le conversazioni della versione con Docker.")
                    done.informativeText = (reason.isEmpty ? "" : setupText(reason) + "\n\n") + L("Riprovo al prossimo avvio di Earendel.")
                }
                done.runModal()
            }
        }
    }

    private func add(_ line: String) {
        setupView.appendDetail(line)
    }

    private func showChat(session: LocalSession?) {
        // The workspace client signs its first requests below; the rest starts at the end, as before.
        let token = session?.token ?? ""
        if !token.isEmpty || heavyToken.isEmpty { heavyToken = token; client.token = token }
        guard webView == nil else { return setToken(token) }
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        configuration.userContentController.addUserScript(startupScript(session: session))
        configuration.userContentController.addUserScript(workspaceScript())
        // The voice call's numbers (loader.js) go to Application Support/Earendel/voice.log.
        configuration.userContentController.add(VoiceLog(), name: VoiceLog.name)
        let turns = ChatPageBridge()
        turns.receive = { [weak self] _, body in
            guard let self, let id = body["id"] as? String else { return }
            if let chat = body["savedChat"] as? String, validChatID(chat) {
                _ = self.tabs.bindDraft(id, to: chat)
            } else if body["done"] as? Bool == true {
                self.tabs.endDraft(id)
                self.statusBar.turn.finish(id: id)
            } else if let chat = body["chat"] as? String, let line = body["line"] as? String {
                if body["firstSend"] as? Bool == true { self.tabs.beginDraft(id) }
                self.statusBar.turn.receive(id: id, chat: chat.isEmpty ? nil : chat, line: line, title: body["title"] as? String ?? "")
            }
            self.statusBar.update(status: self.statusBar.status, mode: self.prefs.mode, chat: self.shownChat, project: self.projectOfShownChat())
            self.renderTabs()
        }
        configuration.userContentController.add(turns, name: "earendelTurn")
        let attachment = ChatPageBridge()
        attachment.receive = { [weak self] _, body in
            guard let self, body["open"] as? Bool == true else { return }
            if self.filePanel?.isHidden == false { self.hideFile() }
            // Hiding the column keeps its tabs, editor and unsaved buffers alive.
            if self.prefs.rightColumnOpen { self.closePanel() }
        }
        configuration.userContentController.add(attachment, name: "earendelAttachment")
        let document = ChatPageBridge()
        document.receive = { [weak self] url, body in
            guard let self, self.webView?.url?.path == url.path,
                  let name = body["name"] as? String, let text = body["text"] as? String else { return }
            if let path = body["path"] as? String, !path.isEmpty,
                      chatID(fromPath: url.path) == self.shownChat,
                      let folder = self.rightColumn.folder, folder.lastPathComponent == self.projectOfShownChat(),
                      EditorText.matchesAttachment(path: path, text: text, in: folder) {
                self.openPanel(.files)
                self.rightColumn.select(path: path)
            } else {
                self.showAttachment(text: text, name: name, html: body["html"] as? Bool == true)
            }
        }
        configuration.userContentController.add(document, name: "earendelAttachmentDocument")
        let choices = ChatPageBridge()
        choices.receive = { [weak self] url, body in
            guard let self, (url.path == "/" || url.path.isEmpty || chatID(fromPath: url.path) != nil),
                  let model = body["model"] as? String else { return }
            if let downloads = self.statusBar.downloads,
               !downloads.models.contains(where: { $0.name == model && ["light", "medium", "heavy"].contains($0.role) }) { return }
            self.client.send("POST", "/earendel/models/download", body: ["model": model]) { [weak self] code, value in
                guard let self else { return }
                if code != 200 {
                    let alert = NSAlert()
                    alert.messageText = L("Non scaricato: \(engineReason(code, value))")
                    alert.beginSheetModal(for: self.window)
                }
                self.refreshAfterModelChoice()
            }
        }
        configuration.userContentController.add(choices, name: "earendelModelChoice")
        let composerProjects = ComposerProjectBridge()
        composerProjects.token = { [weak self] in self?.client.token ?? "" }
        configuration.userContentController.addScriptMessageHandler(composerProjects, contentWorld: .page, name: "earendelComposerProject")
        if let file = Bundle.main.url(forResource: "composer", withExtension: "js"), let code = try? String(contentsOf: file, encoding: .utf8) {
            configuration.userContentController.addUserScript(WKUserScript(source: code, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        }
        chatCards.attach(to: configuration.userContentController)
        if let url = Bundle.main.url(forResource: "heavy-discovery", withExtension: "js"),
           let script = try? String(contentsOf: url, encoding: .utf8) {
            configuration.userContentController.addUserScript(WKUserScript(source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        }
        let view = WKWebView(frame: root.bounds, configuration: configuration)
        chatCards.webView = view
        // Ferma on a job's row sends the chat's own Stop from this page (AgentsPanel.swift: runChatStop).
        let chatStop: (String, @escaping (Int) -> Void) -> Void = { [weak self] chat, done in runChatStop(in: self?.webView, chat: chat, done: done) }
        terminal.stopChat = chatStop
        panelArc.stopChat = chatStop
        panelActivity.stopChat = chatStop
        // Behind and around the page (overscroll, before the first paint): the page's own colour.
        view.underPageBackgroundColor = EarendelPalette.page
        view.pageZoom = CGFloat(AppearanceSettings(.standard).interfaceScale) / 100
        view.translatesAutoresizingMaskIntoConstraints = false
        view.navigationDelegate = self
        view.uiDelegate = self
        view.allowsBackForwardNavigationGestures = false
        // The terminals are in one place: with the bottom section shown, not in a tab.
        if bottomShown { panelTabs.close(.terminal) }
        let layout = layoutWorkspace(root: root, sidebar: sidebar, chat: view, right: panelHost, status: statusBar)
        artifactsPage = attachArtifactsPage(root: root, over: view, client: client)
        let browser = ChatBrowserView(frame: .zero, store: chatBrowserStore())
        browser.onClose = { [weak self] in
            if self?.selectedPanel == .browser { self?.closeSection(.browser) }
            self?.client.request("POST", "/earendel/artifacts/live/stop") { _, _ in }
        }
        chatBrowser = browser
        rightColumn.editor.onOpenHTML = { [weak self] html, name in
            self?.openPanel(.browser)
            self?.chatBrowser?.openAttachment(html: html, name: name)
        }
        workspaceLayout = layout
        layout.toggle.target = self
        layout.toggle.action = #selector(toggleSessions(_:))
        // The three toggles at the bar's right end: sessions, bottom section, side panel.
        layout.sessionsToggle.target = self
        layout.sessionsToggle.action = #selector(toggleSessions(_:))
        layout.bottomToggle.target = self
        layout.bottomToggle.action = #selector(toggleTerminal(_:))
        layout.panelToggle.target = self
        layout.panelToggle.action = #selector(toggleRightColumn(_:))
        panelHost.onSelect = { [weak self] panel in self?.openPanel(panel) }
        panelHost.onClose = { [weak self] panel in self?.closeSection(panel) }
        panelHost.onMenu = { [weak self] view in self?.showPanelMenu(view) }
        panelHost.onHide = { [weak self] in self?.closePanel() }
        panelHost.onExpand = { [weak self] in self?.workspaceLayout?.panelExpanded.toggle() }
        layout.onPanelExpanded = { [weak self] expanded in self?.panelHost.expanded = expanded }
        panelHost.onClear = { [weak self] in self?.rightColumn.terminals.activeShell?.write("\u{0C}") }
        rightColumn.onUnsavedChange = { [weak self] dirty in
            if dirty { self?.panelHost.unsaved.insert(.files) } else { self?.panelHost.unsaved.remove(.files) }
        }
        changesView.onOpen = { [weak self] path in
            self?.openPanel(.files)
            self?.rightColumn.select(path: path)
        }
        layout.tabs.onSelect = { [weak self] index in self?.showTab(index) }
        layout.tabs.onClose = { [weak self] index in self?.closeTab(at: index) }
        layout.tabs.onNew = { [weak self] in self?.newConversation(nil) }
        layout.tabs.onMenu = { [weak self] index in self?.tabMenu(index) }
        resizeObserver = NotificationCenter.default.addObserver(forName: NSWindow.didResizeNotification, object: window, queue: .main) { [weak self] _ in
            self?.workspaceLayout?.refit()
        }
        root.addSubview(serviceBanner, positioned: .above, relativeTo: nil)
        NSLayoutConstraint.activate([
            serviceBanner.topAnchor.constraint(equalTo: view.topAnchor, constant: 12),
            serviceBanner.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            serviceBanner.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -32),
        ])
        window.contentView = root
        layout.alignToggle(in: window)
        webView = view
        startWorkspace(view)
        // The first meeting with Arc, once after the installation; Impostazioni › Generale redoes it.
        if OnboardingStore.app().showAtLaunch() { startOnboarding() }
        // Fetch the local entry page so its versioned input assets cannot stay
        // on a previous application revision. Keep cookies and chat storage. The tabs saved at the last
        // launch come back with the shown one's chat.
        let start = tabs.activeChat.flatMap { URL(string: "/c/\($0)", relativeTo: chatURL) } ?? chatURL
        view.load(URLRequest(url: start, cachePolicy: .reloadIgnoringLocalCacheData))
        // No session (client.token is set above): the one the person makes on the page is taken.
        if client.token.isEmpty { startTokenRecovery() }
        DispatchQueue.main.async { [weak self] in self?.offerDockerChats() }
        setToken(token)
    }

    private var tokenRecovery: Timer?

    /// No session at launch (the sign-in refused and none could be made on this Mac: the chat in
    /// Docker with a changed password): the chat shows its own sign-in page, and once the person signs
    /// in there its session reaches the sidebar, Settings and the panels (recoveredToken), checked
    /// with the chat first. Every 2 s until the app has a token.
    private func startTokenRecovery() {
        guard tokenRecovery == nil else { return }
        tokenRecovery = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] timer in
            guard let self, self.client.token.isEmpty else {
                timer.invalidate()
                self?.tokenRecovery = nil
                return
            }
            self.webView?.evaluateJavaScript("localStorage.getItem('token')") { value, _ in
                guard let token = recoveredToken(page: value, chat: self.client.token) else { return }
                Task {
                    guard await sessionWorks(token) else { return }
                    await MainActor.run { self.setToken(token) }
                }
            }
        }
    }

    private func showAttachment(text: String, name: String, html: Bool) {
        if prefs.rightColumnOpen { closePanel() }
        let panel = ensureFilePanel()
        guard let page = fileWebView else { return }
        let editor = attachmentEditor ?? CodeEditorView(frame: .zero)
        if attachmentEditor == nil {
            editor.onOpenHTML = rightColumn.editor.onOpenHTML
            panel.addSubview(editor)
            NSLayoutConstraint.activate([
                editor.topAnchor.constraint(equalTo: page.topAnchor), editor.bottomAnchor.constraint(equalTo: page.bottomAnchor),
                editor.leadingAnchor.constraint(equalTo: page.leadingAnchor), editor.trailingAnchor.constraint(equalTo: page.trailingAnchor)
            ])
            attachmentEditor = editor
        }
        page.isHidden = true
        editor.isHidden = false
        editor.showAttachment(text: text, name: name, html: html)
        panel.isHidden = false
        workspaceLayout?.showFilePreview(beside: chatBesideFile)
    }

    private func showFile(_ url: URL) {
        webView?.evaluateJavaScript("window.__earendelCloseAttachment?.()")
        if prefs.rightColumnOpen { closePanel() }
        let panel = ensureFilePanel()
        panel.isHidden = false
        workspaceLayout?.showFilePreview(beside: chatBesideFile)
        attachmentEditor?.isHidden = true
        fileWebView?.isHidden = false
        fileWebView?.load(URLRequest(url: url))
    }

    private func hideFile() {
        fileWebView?.stopLoading()
        fileWebView?.load(URLRequest(url: URL(string: "about:blank")!))
        filePanel?.isHidden = true
        workspaceLayout?.showFilePreview(beside: nil)
    }

    private func discardFilePreview() {
        // A finished or cancelled file download no longer needs its provisional
        // web view. Restore the main chat as the window's input responder.
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(webView)
        fileWebView?.stopLoading()
        fileWebView?.navigationDelegate = nil
        fileWebView?.uiDelegate = nil
        filePanel?.isHidden = true
        workspaceLayout?.showFilePreview(beside: nil)
        filePanel?.removeFromSuperview()
        fileWebView = nil
        attachmentEditor = nil
        filePanel = nil
        chatBesideFile = nil
        root.layoutSubtreeIfNeeded()
    }

    private func downloadState(for download: WKDownload, filePreview: Bool = false) -> DownloadState {
        if let state = downloadStates.object(forKey: download) {
            return state
        }
        let state = DownloadState(filePreview: filePreview)
        downloadStates.setObject(state, forKey: download)
        return state
    }

    private func discardFilePreview(for state: DownloadState) {
        guard state.previewPending else { return }
        state.previewPending = false
        discardFilePreview()
    }

    private func ensureFilePanel() -> NSView {
        if let filePanel {
            return filePanel
        }
        let panel = NSView()
        panel.translatesAutoresizingMaskIntoConstraints = false
        let close = NSButton(title: L("Chiudi"), target: self, action: #selector(closeFile(_:)))
        close.keyEquivalent = "\u{1b}"
        close.keyEquivalentModifierMask = []
        close.bezelStyle = .rounded
        close.translatesAutoresizingMaskIntoConstraints = false
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        let page = WKWebView(frame: .zero, configuration: configuration)
        page.translatesAutoresizingMaskIntoConstraints = false
        page.navigationDelegate = self
        page.uiDelegate = self
        panel.addSubview(close)
        panel.addSubview(page)
        root.addSubview(panel)
        let beside = webView?.trailingAnchor.constraint(equalTo: panel.leadingAnchor)
        chatBesideFile = beside
        NSLayoutConstraint.activate([
            panel.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            panel.bottomAnchor.constraint(equalTo: statusBar.topAnchor),
            panel.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            panel.widthAnchor.constraint(equalToConstant: 440),
            close.topAnchor.constraint(equalTo: panel.topAnchor, constant: 10),
            close.trailingAnchor.constraint(equalTo: panel.trailingAnchor, constant: -12),
            page.leadingAnchor.constraint(equalTo: panel.leadingAnchor),
            page.trailingAnchor.constraint(equalTo: panel.trailingAnchor),
            page.topAnchor.constraint(equalTo: close.bottomAnchor, constant: 8),
            page.bottomAnchor.constraint(equalTo: panel.bottomAnchor),
        ])
        filePanel = panel
        fileWebView = page
        panel.isHidden = true
        return panel
    }

    @objc private func closeFile(_ sender: Any?) {
        hideFile()
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        preferences: WKWebpagePreferences,
        decisionHandler: @escaping (WKNavigationActionPolicy, WKWebpagePreferences) -> Void
    ) {
        let url = navigationAction.request.url
        if webView === self.webView, url?.host == "127.0.0.1", url?.port == 47321,
           url?.path == "/earendel/open-heavy" {
            // The chat's Heavy link: Impostazioni › Fornitori › Arc, where the menu's «Modelli di Arc…»
            // goes (the engine downloads Heavy itself). Modelli now holds only Sotto-agenti and Riserva.
            settings.show(.models, pane: 0)
            decisionHandler(.cancel, preferences)
            return
        }
        // The card under a job's answer opens Annulla questo lavoro, only on a click.
        if webView === self.webView, isUndoLink(host: url?.host, port: url?.port, path: url?.path) {
            if navigationAction.navigationType == .linkActivated { undoChatJob() }
            decisionHandler(.cancel, preferences)
            return
        }
        // A page job's «Open» shows the delivered page in the side panel's Browser tab, only on a click.
        if webView === self.webView, let page = openPageID(host: url?.host, port: url?.port, path: url?.path, query: url?.query) {
            if navigationAction.navigationType == .linkActivated {
                let name = url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false)?.queryItems }?.first(where: { $0.name == "name" })?.value
                openInChatBrowser(id: page, name: name ?? "")
            }
            decisionHandler(.cancel, preferences)
            return
        }
        // The status stack's "Agenti" link (loader.js) opens the native panel.
        if webView === self.webView, url?.host == "127.0.0.1", url?.port == 47321, url?.path == "/earendel/open-agents" {
            if navigationAction.navigationType == .linkActivated {
                openPanel(.activity)
                let query = url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false)?.queryItems }
                if let chat = query?.first(where: { $0.name == "chat" })?.value, chat == shownChat {
                    let message = query?.first(where: { $0.name == "message" })?.value ?? ""
                    if message.isEmpty { panelActivity.view.focus(chat: chat, job: nil) }
                    let generation = activitySelection
                    webView.callAsyncJavaScript("return await window.__earendelPanelTranscript.details(message, chat)",
                                                arguments: ["message": message, "chat": chat], in: nil, in: .page) { [weak self] result in
                        guard let self, self.shownChat == chat, self.selectedPanel == .activity, self.activitySelection == generation,
                              case .success(let value) = result, let text = value as? String else { return }
                        self.panelActivity.view.transcriptDetail = text
                    }
                }
            }
            decisionHandler(.cancel, preferences)
            return
        }
        if webView === fileWebView {
            let decision = chatNavigationDecision(
                scheme: url?.scheme,
                host: url?.host,
                port: url?.port,
                mainFrame: true,
                userActivated: navigationAction.navigationType == .linkActivated,
                wantsDownload: navigationAction.shouldPerformDownload,
                path: url?.path,
                query: url?.query
            )
            switch decision {
            case .allow, .preview:
                decisionHandler(.allow, preferences)
            case .download:
                decisionHandler(.download, preferences)
            case .external:
                if let url {
                    NSWorkspace.shared.open(url)
                }
                decisionHandler(.cancel, preferences)
            case .deny:
                decisionHandler(.cancel, preferences)
            }
            return
        }
        let decision = chatNavigationDecision(
            scheme: url?.scheme,
            host: url?.host,
            port: url?.port,
            mainFrame: navigationAction.targetFrame?.isMainFrame ?? true,
            userActivated: navigationAction.navigationType == .linkActivated,
            wantsDownload: navigationAction.shouldPerformDownload,
            path: url?.path,
            query: url?.query
        )
        switch decision {
        case .download:
            decisionHandler(.download, preferences)
        case .preview:
            if let url, webView === self.webView {
                showFile(url)
            }
            decisionHandler(.cancel, preferences)
        case .allow:
            decisionHandler(.allow, preferences)
        case .external:
            if let url {
                NSWorkspace.shared.open(url)
            }
            decisionHandler(.cancel, preferences)
        case .deny:
            decisionHandler(.cancel, preferences)
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
    ) {
        let disposition = (navigationResponse.response as? HTTPURLResponse)?
            .value(forHTTPHeaderField: "Content-Disposition")?.lowercased() ?? ""
        if disposition.contains("attachment") || !navigationResponse.canShowMIMEType {
            decisionHandler(.download)
        } else {
            decisionHandler(.allow)
        }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if webView === self.webView {
            perform(services.pageLoaded())
            webView.callAsyncJavaScript("window.earendelComposerLayout?.(layout)", arguments: ["layout": AppearanceSettings(.standard).composerStyle.layout], in: nil, in: .page)
        }
        // A voice the person picked stays theirs when the chat's default changes with the language
        // (Open WebUI drops a choice whose defaultVoice is not the chat's default).
        if webView === self.webView, VoiceSettings.chosenVoice() != nil { webView.evaluateJavaScript(VoiceSettings.chatScript()) }
    }

    // macOS may end the page's web process under memory pressure (a large model loaded); the
    // window then stays blank (founder test 2026-10-20). Reload the page instead.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        guard webView === self.webView else { return }
        webView.reload()
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        guard webView === self.webView else { return }
        recover(from: error)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        guard webView === self.webView else { return }
        recover(from: error)
    }

    private func recover(from error: Error) {
        perform(services.pageFailed(cancelled: (error as NSError).code == NSURLErrorCancelled))
    }

    /// The chat page again, with a fresh sign-in and the startup scripts.
    private func reloadChat() {
        Task {
            let session = await localSession()
            await MainActor.run {
                guard let view = self.webView else { return }
                let controller = view.configuration.userContentController
                // Keep document-end features (including the composer and isolated chat cards)
                // while replacing the document-start session and workspace scripts.
                let features = controller.userScripts.filter { $0.injectionTime == .atDocumentEnd }
                controller.removeAllUserScripts()
                controller.addUserScript(startupScript(session: session))
                controller.addUserScript(self.workspaceScript())
                features.forEach(controller.addUserScript)
                if let token = session?.token { self.setToken(token) }
                let start = self.tabs.activeChat.flatMap { URL(string: "/c/\($0)", relativeTo: chatURL) } ?? chatURL
                view.load(URLRequest(url: start, cachePolicy: .reloadIgnoringLocalCacheData))
            }
        }
    }

    /// The quit goes ahead: the host and the engine stop on purpose, nothing restarts them.
    func quit() {
        services.quit()
    }

    /// What ServiceRecovery decided, done: the line over the chat, a restart, the page again.
    private func perform(_ actions: [ServiceAction]) {
        for action in actions {
            switch action {
            case .show(let text, let button, let busy):
                serviceBanner.show(text, action: button.map(serviceButtonTitle), busy: busy)
            case .hide:
                serviceBanner.hide()
            case .restart(let kind):
                restart(kind)
            case .reloadChat(let delay):
                if delay <= 0 { reloadChat(); continue }
                DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.reloadChat() }
            }
        }
    }

    private func serviceButtonTitle(_ button: ServiceButton) -> String {
        switch button {
        case .reloadChat: return L("Ricarica la chat")
        case .restartServices: return L("Riavvia i servizi")
        case .retry: return L("Riprova")
        }
    }

    @objc private func restartServicesPressed(_ sender: Any?) {
        perform(services.pressed())
    }

    /// The preparation again (`prepare()` cannot: it stops once the chat is shown), or only the
    /// engine (`mac-setup.sh --engine`). The whole preparation runs only when nothing listens on
    /// the host's port (ServiceRecovery): it starts only what is down, and the engine's part leaves a
    /// live engine alone (ensure_engine returns at once when it answers).
    private func restart(_ kind: ServiceRestart) {
        guard setupProcess?.isRunning != true else {
            return perform(services.restartEnded(ok: false, reason: L("un’altra preparazione è in corso.")))
        }
        let reason = PreparationFailure()
        Task {
            let code = await runPreparation(kind == .engine ? ["--engine"] : [], failure: { reason.text = $0 })
            await MainActor.run { self.perform(self.services.restartEnded(ok: code == 0, reason: reason.text)) }
        }
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        _ = downloadState(for: download, filePreview: webView === fileWebView)
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        _ = downloadState(for: download, filePreview: webView === fileWebView)
        download.delegate = self
    }

    func download(
        _ download: WKDownload,
        decideDestinationUsing response: URLResponse,
        suggestedFilename: String,
        completionHandler: @escaping (URL?) -> Void
    ) {
        let state = downloadState(for: download)
        if let response = response as? HTTPURLResponse, !(200..<300).contains(response.statusCode) {
            state.intent = .httpFailureHandled
            completionHandler(nil)
            discardFilePreview(for: state)
            showDownloadFailure(for: state)
            return
        }
        let name = suggestedFilename.isEmpty ? "download" : suggestedFilename
        state.destinationDecisionPending = true
        DispatchQueue.main.async {
            let panel = NSSavePanel()
            panel.canCreateDirectories = true
            panel.nameFieldStringValue = name
            panel.directoryURL = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            panel.message = L("Scegli dove salvare il file.")
            guard panel.runModal() == .OK, let url = panel.url else {
                state.intent = .userCancelled
                state.destinationDecisionPending = false
                state.failurePending = false
                completionHandler(nil)
                // A cancelled download has no preview document. Clear that
                // provisional view while leaving the main chat and its URL intact.
                self.discardFilePreview(for: state)
                return
            }
            state.destinationDecisionPending = false
            completionHandler(url)
            if state.failurePending {
                self.showDownloadFailure(for: state)
            }
        }
    }

    func downloadDidFinish(_ download: WKDownload) {
        if let state = downloadStates.object(forKey: download) {
            discardFilePreview(for: state)
        }
        downloadStates.removeObject(forKey: download)
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        let failure = error as NSError
        NSLog("Earendel: download failed domain=%@ code=%ld", failure.domain, failure.code)
        let state = downloadState(for: download)
        guard !state.suppressesFailureCallback else { return }
        showDownloadFailure(for: state)
    }

    private func showDownloadFailure(for state: DownloadState) {
        state.failurePending = true
        guard state.canPresentFailure else { return }
        DispatchQueue.main.async {
            // The user may have cancelled after the callback queued this block,
            // or a nested Save modal loop may still own the destination decision.
            guard state.canPresentFailure else { return }
            state.failurePresented = true
            state.failurePending = false
            self.discardFilePreview(for: state)
            let alert = NSAlert()
            alert.messageText = !L10n.isEnglish
                ? L("Download non riuscito") : "Download failed"
            alert.informativeText = !L10n.isEnglish
                ? L("Il salvataggio non è stato completato. Riprova con Scarica dalla chat.")
                : "Saving did not complete. Try Download again from the chat."
            alert.runModal()
        }
    }

    /// A notification was clicked: show that chat (the id was checked by validChatID).
    private func openChat(_ id: String) {
        window.makeKeyAndOrderFront(nil)
        guard let webView, let url = URL(string: "/c/\(id)", relativeTo: chatURL) else { return }
        let open = { _ = webView.load(URLRequest(url: url)) }
        if id == shownChat { open() } else { leaveShownChat(open) }
    }

    /// A copy is being written: «Fai una copia ora…» waits for it (a second click started a second one).
    private var backingUp = false

    @objc func makeBackup(_ sender: Any?) {
        guard !backingUp else { return }
        let italian = !L10n.isEnglish
        let ask = NSAlert()
        ask.messageText = L("Faccio una copia.")
        var detail = L("Copio la chat, i progetti, la memoria di Arc e le impostazioni in un archivio cifrato in Application Support/Earendel/backups. La chat resta aperta.")
        // What stays out on purpose, one line per kind (native_backup.rs left_out_lines, NOT_COPIED).
        detail += L("\n\nNon copio:") + backupLeftOut().map { "\n• " + $0 }.joined()
        if let latest = latestBackup() {
            detail += L("\n\nUltima copia: \(latest)")
        }
        ask.informativeText = detail
        ask.addButton(withTitle: L("Continua"))
        ask.addButton(withTitle: L("Annulla"))
        guard ask.runModal() == .alertFirstButtonReturn else { return }
        backingUp = true
        settings.backup.isEnabled = false
        settings.backupRow?.say(L("Copia in corso…"))
        DispatchQueue.global(qos: .userInitiated).async {
            let result = runBackup()
            DispatchQueue.main.async {
                self.backingUp = false
                self.settings.backup.isEnabled = true
                self.settings.showLatestBackup()
                let done = NSAlert()
                done.messageText = result.title
                done.informativeText = result.detail
                done.runModal()
            }
        }
    }

    /// Ripristina una copia (Impostazioni › Memoria e copia): the person picks an archive and says
    /// yes; earendel-setup opens and checks it, stops the host and the chat, moves what is there to
    /// backups/before-restore-… and puts the copy in place; then Earendel opens again on it. A copy
    /// made on another Mac asks for that Mac's backup.key.
    @objc func restoreBackup(_ sender: Any?) {
        guard !backingUp else { return }
        let panel = NSOpenPanel()
        panel.message = L("Scegli la copia da ripristinare.")
        panel.directoryURL = backupsFolder()
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = ["earendel-backup", "gpg"].compactMap { UTType(filenameExtension: $0) }
        guard panel.runModal() == .OK, let archive = panel.url else { return }
        if archive.lastPathComponent.lowercased().hasSuffix(".tar.gpg") {
            let legacy = NSAlert()
            legacy.messageText = L("Ripristina una copia")
            legacy.informativeText = legacyBackupRecovery()
            legacy.runModal()
            return
        }
        let ask = NSAlert()
        ask.messageText = L("Ripristino questa copia?")
        ask.informativeText = L("Chat, progetti, memoria di Arc e impostazioni tornano come in \(archive.lastPathComponent). Quello che c’è adesso non si cancella: lo sposto in Application Support/Earendel/backups. Earendel ferma la chat, ripristina la copia e si riapre.")
        // The restore stops the host, so Arc's running work stops too: said first, as the quit does.
        if quitNeedsQuestion(runningTurns: arcActivity.runningTurns, relaunching: false) {
            ask.informativeText += L("\n\nArc sta ancora lavorando: il ripristino ferma il lavoro in corso.")
        }
        ask.addButton(withTitle: L("Ripristina"))
        ask.addButton(withTitle: L("Annulla"))
        ConfirmAction.present(ask, on: NSApp.keyWindow ?? window) { [weak self] response in
            if response == .alertFirstButtonReturn { self?.restore(archive, key: nil) }
        }
    }

    private func restore(_ archive: URL, key: URL?) {
        backingUp = true
        settings.backup.isEnabled = false
        settings.restore.isEnabled = false
        settings.restoreRow?.say(L("Ripristino in corso…"))
        // The host and the chat stop on purpose: nothing restarts them meanwhile (ServiceRecovery).
        services.hold()
        DispatchQueue.global(qos: .userInitiated).async {
            let (status, output) = runRestore(archive: archive, key: key)
            DispatchQueue.main.async {
                self.backingUp = false
                self.settings.backup.isEnabled = true
                self.settings.restore.isEnabled = true
                self.settings.restoreRow?.say("")
                let outcome = restoreOutcome(status: status, output: output)
                if case .restored = outcome {} else {
                    // Nothing changed: the services come back if the restore stopped them.
                    var stopped = false
                    if case let .failed(_, servicesStopped) = outcome { stopped = servicesStopped }
                    self.perform(self.services.release(stopped: stopped))
                }
                let alert = NSAlert()
                switch outcome {
                case let .restored(files, aside, keyInstalled):
                    alert.messageText = L("Copia ripristinata.")
                    var detail = files == 1
                        ? L("1 file tornato come nella copia. Quello che c’era prima è in \(aside).")
                        : L("\(files) file tornati come nella copia. Quello che c’era prima è in \(aside).")
                    if keyInstalled { detail += L(" La chiave che hai scelto è ora la chiave delle copie di questo Mac.") }
                    alert.informativeText = detail + L("\n\nEarendel si riapre adesso.")
                    alert.addButton(withTitle: L("Riapri"))
                    alert.runModal()
                    relaunch()
                case let .needsKey(message):
                    alert.messageText = L("Serve la chiave di questa copia.")
                    alert.informativeText = setupText(message)
                    alert.addButton(withTitle: L("Scegli la chiave…"))
                    alert.addButton(withTitle: L("Annulla"))
                    guard alert.runModal() == .alertFirstButtonReturn else { return }
                    let pick = NSOpenPanel()
                    pick.message = L("Scegli il file backup.key del Mac che ha fatto la copia.")
                    pick.canChooseDirectories = false
                    pick.allowsMultipleSelection = false
                    pick.showsHiddenFiles = true
                    guard pick.runModal() == .OK, let chosen = pick.url else { return }
                    self.restore(archive, key: chosen)
                case let .failed(message, servicesStopped):
                    alert.messageText = L("Il ripristino non è riuscito.")
                    alert.informativeText = setupText(message) + L("\n\nNon ho cambiato niente: chat, progetti e impostazioni sono come prima.")
                        + (servicesStopped ? L(" Riavvio la chat.") : "")
                    alert.runModal()
                }
            }
        }
    }

    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if let url = navigationAction.request.url {
            if webView === self.webView, isUndoLink(host: url.host, port: url.port, path: url.path) {
                undoChatJob()
            } else if isPreviewFileURL(url) {
                showFile(url)
            } else if isChat(url) {
                webView.load(navigationAction.request)
            } else {
                NSWorkspace.shared.open(url)
            }
        }
        return nil
    }

    // Dictation and voice conversation: the chat's microphone, granted without a second prompt to
    // the chat page only: its view and main frame, not a served file (macOS still asks once for
    // Earendel, NSMicrophoneUsageDescription).
    func webView(
        _ webView: WKWebView,
        requestMediaCapturePermissionFor origin: WKSecurityOrigin,
        initiatedByFrame frame: WKFrameInfo,
        type: WKMediaCaptureType,
        decisionHandler: @escaping (WKPermissionDecision) -> Void
    ) {
        let allowed = chatMicrophoneDecision(
            scheme: origin.protocol, host: origin.host, port: origin.port == 0 ? nil : origin.port,
            path: frame.request.url?.path, chatView: webView === self.webView, mainFrame: frame.isMainFrame,
            microphone: type == .microphone || type == .cameraAndMicrophone,
            camera: type == .camera || type == .cameraAndMicrophone)
        decisionHandler(allowed ? .grant : .deny)
    }

    // Without this the page's file inputs do nothing: "Carica File" never opened a picker
    // (0.2.9 native test, 2026-10-23).
    func webView(
        _ webView: WKWebView,
        runOpenPanelWith parameters: WKOpenPanelParameters,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping ([URL]?) -> Void
    ) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.canChooseFiles = true
        let finish: (NSApplication.ModalResponse) -> Void = { response in
            completionHandler(response == .OK ? panel.urls : nil)
        }
        if let window = webView.window {
            panel.beginSheetModal(for: window, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    func webView(
        _ webView: WKWebView,
        runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping () -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: L("Ok"))
        ConfirmAction.present(alert, on: webView.window ?? window) { _ in completionHandler() }
    }

    func webView(
        _ webView: WKWebView,
        runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping (Bool) -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: L("Ok"))
        alert.addButton(withTitle: L("Annulla"))
        ConfirmAction.present(alert, on: webView.window ?? window) { completionHandler($0 == .alertFirstButtonReturn) }
    }
}

/// Asks the person, the first time, whether an external client (an MCP app, an ACP editor) may
/// use Arc (`GET /earendel/clients`, external/clients.rs), and approves or removes it. The poll also
/// keeps the app's login bound for approved clients after the host restarts. Logic in ConnectedApps.swift.
final class ClientApprovals {
    private var timer: Timer?
    private var token = ""
    private var asking = false
    private var answered = Set<String>()

    deinit { timer?.invalidate() }

    func start(token: String) {
        self.token = token
        guard timer == nil, !token.isEmpty else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.poll() }
        poll()
    }

    private func poll() {
        guard !asking, !token.isEmpty else { return }
        send("GET", "/earendel/clients", body: nil) { [weak self] data in
            guard let self, !self.asking, let first = pendingClients(data, answered: self.answered)?.first else { return }
            self.ask(first)
        }
    }

    private func ask(_ client: PendingClient) {
        asking = true
        let prompt = clientPrompt(client)
        let alert = NSAlert()
        alert.messageText = prompt.title
        alert.informativeText = prompt.detail
        alert.addButton(withTitle: L("Consenti"))
        alert.addButton(withTitle: L("Non consentire"))
        ConfirmAction.present(alert, on: NSApp.mainWindow) { [weak self] response in
            guard let self else { return }
            self.answered.insert(client.id)
            let route = response == .alertFirstButtonReturn ? "/earendel/clients/approve" : "/earendel/clients/revoke"
            self.send("POST", route, body: ["client_id": client.id]) { [weak self] _ in self?.asking = false }
        }
    }

    private func send(_ method: String, _ path: String, body: [String: Any]?, completion: @escaping (Data?) -> Void) {
        guard let url = URL(string: "http://127.0.0.1:47321" + path) else { return completion(nil) }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.timeoutInterval = 6  // the module checks the login with the chat first
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        if let body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        URLSession.shared.dataTask(with: request) { data, response, _ in
            let ok = (response as? HTTPURLResponse)?.statusCode == 200
            DispatchQueue.main.async { completion(ok ? data : nil) }
        }.resume()
    }
}

/// Keeps the Mac awake while Arc works and posts a notification with the outcome when a developer
/// job ends. Running work comes from the task module's public health line (both hosts); outcomes
/// from `GET /earendel/jobs`, which needs the local login. Decisions live in ArcActivity.swift.
/// The awake hold is a process activity: macOS drops it if the app quits or crashes.
final class ArcActivityWatcher: NSObject, UNUserNotificationCenterDelegate {
    /// The notification of a confirmation, with its «Apri» button.
    static let confirmationCategory = "earendel.confirmation"
    static func registerCategories() {
        let open = UNNotificationAction(identifier: "open", title: L("Apri"), options: [.foreground])
        UNUserNotificationCenter.current().setNotificationCategories([UNNotificationCategory(identifier: confirmationCategory, actions: [open], intentIdentifiers: [])])
    }
    private var state = ArcActivity()
    private var timer: Timer?
    private var polling = false
    private var awake: NSObjectProtocol?
    private var permissionAsked = false
    private var token = ""
    /// The newest job already announced; nil until the first list was read, so old jobs stay quiet.
    private var seenJob: Int?
    /// Opens a chat by id when the person clicks a notification.
    var openChat: ((String) -> Void)?
    /// Every poll's status code (0 for no reply) and whether the connection was refused: the window
    /// watches the services with it.
    var onHealth: ((Int, Bool) -> Void)?
    /// Every poll of the model engine's port: whether it answered and whether it was refused.
    var onEngine: ((Bool, Bool) -> Void)?
    private var probingEngine = false

    deinit {
        timer?.invalidate()
        release()
    }

    /// The turns running at the last poll, for the question before a quit.
    var runningTurns: Int { state.running }

    func start(token: String) {
        self.token = token
        guard timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.poll() }
        poll()
    }

    /// The menu setting changed: take or drop the hold for work already running.
    func settingsChanged() {
        if state.busy && ArcWorkSettings.awake { hold() } else { release() }
    }

    private func poll() {
        guard !polling else { return }
        polling = true
        var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/task-loop")!)
        request.timeoutInterval = 4  // the module waits up to 2 s for the chat before answering
        URLSession.shared.dataTask(with: request) { [weak self] data, response, error in
            // 503 only says the chat behind the module is down; its turns are still current.
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            let running = code == 200 || code == 503 ? runningArcTurns(data) : nil
            // Refused: nothing listens on the port (a slow host times out instead).
            let refused = (error as? URLError)?.code == .cannotConnectToHost
            DispatchQueue.main.async {
                guard let self else { return }
                self.polling = false
                self.onHealth?(code, refused)
                self.apply(running)
            }
        }.resume()
        probeEngine()
    }

    /// The model engine (earendel-engine, or Ollama when chosen) at its address (EngineAddress, 11434
    /// unless another program held it): any HTTP answer is alive,
    /// a refused connection is nothing listening, a late answer is a busy engine.
    private func probeEngine() {
        guard !probingEngine else { return }
        probingEngine = true
        var request = URLRequest(url: EngineAddress.url("/api/version"))
        request.timeoutInterval = 4
        URLSession.shared.dataTask(with: request) { [weak self] _, response, error in
            let answered = response is HTTPURLResponse
            let refused = (error as? URLError)?.code == .cannotConnectToHost
            DispatchQueue.main.async {
                guard let self else { return }
                self.probingEngine = false
                self.onEngine?(answered, refused)
            }
        }.resume()
    }

    private func apply(_ running: Int?) {
        if seenJob == nil, running != nil { readJobs(announce: false) }
        // Confirmations at every poll, not only while turns run (final26 point 33: the card never came).
        if running != nil { readConfirmations() }
        switch state.observe(running: running) {
        case .started?:
            if ArcWorkSettings.awake { hold() }
            askPermission()
        case .fewer?:
            readJobs(announce: true)
        case .finished?:
            release()
            readJobs(announce: true)
        case .lost?:
            release()
        case nil:
            break
        }
    }

    private func hold() {
        guard awake == nil else { return }
        awake = ProcessInfo.processInfo.beginActivity(
            options: [.userInitiated, .idleSystemSleepDisabled], reason: L("Arc sta lavorando"))
    }

    private func release() {
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
    }

    private func readJobs(announce: Bool) {
        guard !token.isEmpty else { return }
        var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/earendel/jobs")!)
        request.timeoutInterval = 6  // the module checks the login with the chat first
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        URLSession.shared.dataTask(with: request) { [weak self] data, response, _ in
            let jobs = (response as? HTTPURLResponse)?.statusCode == 200 ? finishedArcJobs(data) : nil
            DispatchQueue.main.async {
                guard let self, let jobs else { return }
                guard let seen = self.seenJob else {
                    self.seenJob = jobs.map(\.seq).max() ?? 0
                    return
                }
                let (fresh, newest) = newArcJobs(jobs, after: seen)
                self.seenJob = newest
                if announce { fresh.filter { ArcNotice.of(result: $0.result)?.allowed(.standard) == true }.forEach(self.announce) }
            }
        }.resume()
    }

    /// Asked when the first job starts, while the person is at the Mac, not at launch.
    private func askPermission() {
        guard !permissionAsked, ArcWorkSettings.notify else { return }
        permissionAsked = true
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    /// What Arc waits on the person for (commands, connector writes, a job's questions): all of it
    /// to the chat's cards at every read, and the notification «Approvazione richiesta» once per
    /// request (Apri opens its chat, where the card is).
    private var confirmationsShown: Set<String> = []
    private var confirmationsReading = false
    /// The requests now pending, at every read; the work window gives them to the chat's cards.
    var onConfirmations: (([Confirmation]) -> Void)?
    private func readConfirmations() {
        guard !token.isEmpty, onConfirmations != nil, !confirmationsReading else { return }
        confirmationsReading = true
        let group = DispatchGroup()
        var commands: [String: Any]?
        var connectors: [String: Any]?
        var questions: [String: Any]?
        for (path, store) in [("/earendel/commands", 0), ("/earendel/connectors", 1), ("/earendel/questions", 2)] {
            group.enter()
            var request = URLRequest(url: URL(string: "http://127.0.0.1:47321" + path)!)
            request.timeoutInterval = 6
            request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
            URLSession.shared.dataTask(with: request) { data, response, _ in
                let value = (response as? HTTPURLResponse)?.statusCode == 200 ? data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } : nil
                DispatchQueue.main.async {
                    switch store {
                    case 0: commands = value
                    case 1: connectors = value
                    default: questions = value
                    }
                    group.leave()
                }
            }.resume()
        }
        group.notify(queue: .main) { [weak self] in
            guard let self else { return }
            self.confirmationsReading = false
            // A list that could not be read is skipped, not taken as «nothing pending».
            guard commands != nil, connectors != nil, questions != nil else { return }
            let cards = Confirmation.list(commands: commands, connectors: connectors, questions: questions)
            for card in cards where !self.confirmationsShown.contains(card.id) {
                self.confirmationsShown.insert(card.id)
                if ArcNotice.approval.allowed(.standard) {
                    self.post((card.title, String(card.text.prefix(240))), id: "arc-confirm-\(card.id)", chat: card.chatID, confirmation: card.id)
                }
            }
            self.onConfirmations?(cards)
        }
    }

    /// The person's answer from a chat card, sent with the app's token and the card's answer id
    /// (`key`, the same on every send of that card, so the host knows a repeat); `done` gets the
    /// host's status (0 when it did not answer) and its reply.
    func send(_ card: Confirmation, _ answer: CommandAnswer, key: String, _ done: @escaping (Int, [String: Any]?) -> Void) {
        let (path, base) = card.answer(answer)
        var body = base
        body["answer_id"] = key
        var request = URLRequest(url: URL(string: "http://127.0.0.1:47321" + path)!)
        request.httpMethod = "POST"
        // A busy host (a model loading) answers late; past this the card says the reply did not come.
        request.timeoutInterval = 20
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        URLSession.shared.dataTask(with: request) { data, response, _ in
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            let reply = data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            DispatchQueue.main.async { done(status, reply) }
        }.resume()
    }

    /// A chat now waiting for the person (a question, an approval): one notification each time.
    private var sessionStates: [String: String]?
    func sessionsChanged(_ rows: [SessionRow]) {
        let now = Dictionary(rows.map { ($0.chatID, $0.state) }, uniquingKeysWith: { a, _ in a })
        defer { sessionStates = now }
        for (chat, kind) in sessionsAsking(before: sessionStates, now: now) where kind.allowed(.standard) && validChatID(chat) {
            let title = rows.first { $0.chatID == chat }?.title ?? ""
            post(askingNotice(kind, title: title), id: "arc-\(kind.rawValue)-\(chat)-\(Int(Date().timeIntervalSince1970))", chat: chat)
        }
    }

    /// «Prova notifica»: asks for permission if needed, then one notification; false if refused.
    /// «Prova notifica»: asks macOS for the permission when it was never asked, reads how alerts
    /// show, sends one and checks it reached the Notification Centre (final26: «Inviata» with
    /// nothing on screen).
    func postTest(_ done: @escaping (TestNoticeResult) -> Void) {
        let center = UNUserNotificationCenter.current()
        let finish = { (result: TestNoticeResult) in DispatchQueue.main.async { done(result) } }
        center.requestAuthorization(options: [.alert, .sound]) { _, error in
            center.getNotificationSettings { settings in
                if let blocker = testNoticeBlocker(status: settings.authorizationStatus.rawValue, alertStyle: settings.alertStyle.rawValue,
                                                   alerts: settings.alertSetting.rawValue) {
                    return finish(blocker)
                }
                if settings.authorizationStatus == .notDetermined {
                    return finish(.failed(error?.localizedDescription ?? L("macOS non ha ancora risposto alla richiesta di permesso.")))
                }
                let id = "arc-test-\(UUID().uuidString)"
                let content = UNMutableNotificationContent()
                content.title = testNotice.title
                content.body = testNotice.body
                content.sound = .default
                center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil)) { error in
                    if let error { return finish(.failed(error.localizedDescription)) }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                        center.getDeliveredNotifications { delivered in
                            finish(delivered.contains { $0.request.identifier == id } ? .shown : .notDelivered)
                        }
                    }
                }
            }
        }
    }

    private func post(_ notice: (title: String, body: String), id: String, chat: String?, confirmation: String? = nil) {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.sound = .default
        var info: [String: Any] = [:]
        if let chat { info["chat_id"] = chat }
        if let confirmation {
            info["confirmation"] = confirmation
            content.categoryIdentifier = Self.confirmationCategory
        }
        content.userInfo = info
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    private func announce(_ job: FinishedArcJob) {
        let italian = !L10n.isEnglish
        guard let notice = arcJobNotice(job.result, italian: italian) else { return }
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.sound = .default
        if validChatID(job.chatID) { content.userInfo = ["chat_id": job.chatID] }
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: "arc-job-\(job.seq)-\(job.chatID)", content: content, trigger: nil))
    }

    // Shown also while Earendel is in front: the chat on screen may be another one.
    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .sound])
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                withCompletionHandler completionHandler: @escaping () -> Void) {
        let chat = response.notification.request.content.userInfo["chat_id"] as? String ?? ""
        DispatchQueue.main.async {
            NSApp.activate(ignoringOtherApps: true)
            if validChatID(chat) { self.openChat?(chat) }
            // «Apri» on a confirmation opens its chat too: the card is there (ChatCards.swift).
            completionHandler()
        }
    }
}

// MARK: - Workspace panels (design docs/design/journal-and-workspace-ui.md §3)

extension ChatWindow: NSMenuItemValidation {
    fileprivate func startWorkspace(_ view: WKWebView) {
        sidebar.onOpen = { [weak self] chat in self?.switchChat(to: "/c/" + chat) }
        sidebar.onNew = { [weak self] in self?.switchChat(to: "/") }
        artifactsPage?.onOpenChat = { [weak self] chat in self?.switchChat(to: "/c/" + chat) }
        // The question before the shown chat changes with an unsaved file: a sheet on this window.
        fileEditor.askSwitch = { [weak self] name, answer in
            guard let self else { return answer(.cancel) }
            ConfirmAction.present(FileEditor.leaveAlert(name, cancellable: true), on: self.window) { answer(FileEditor.leaveChoice($0)) }
        }
        artifactsPage?.onLive = { [weak self] row in self?.openLivePreview(row) }
        capabilities.token = { [weak self] in self?.client.token ?? "" }
        connectors.token = { [weak self] in self?.client.token ?? "" }
        pages.register(.artifacts) { [weak self] in self?.artifactsPage }
        pages.register(.capabilities) { [weak self] in self?.capabilities.view }
        pages.register(.routines) { [weak self] in self?.routines.view }
        pages.register(.memory) { [weak self] in self?.memory.view }
        memory.token = { [weak self] in self?.client.token ?? "" }
        pages.register(.connectors) { [weak self] in self?.connectors.view }
        pages.register(.terminal) { [weak self] in self?.terminal.view }
        pages.connect(sidebar, show: [
            .artifacts: { [weak self] in self?.artifactsPage?.isHidden = false; self?.artifactsPage?.reload() },
            .capabilities: { [weak self] in if let self, let chat = self.webView { self.capabilities.show(over: chat) } },
            .routines: { [weak self] in self?.showRoutines() },
            .memory: { [weak self] in if let self, let chat = self.webView { self.memory.show(over: chat) } },
            // Attività di Arc: every chat's work, over the chat; the panel's tab is the open chat's.
            .terminal: { [weak self] in if let self, let chat = self.webView { self.terminal.show(over: chat, token: self.client.token) } },
            .connectors: { [weak self] in if let self, let chat = self.webView { self.connectors.show(over: chat) } },
        ])
        sidebar.onSettings = { [weak self] in self?.showSettings(nil) }
        avatarObserver = NotificationCenter.default.addObserver(forName: AvatarPrefs.changed, object: nil, queue: .main) { [weak self] _ in
            self?.pushAvatars(profile: true)
        }
        pushAvatars(profile: false)
        // Impostazioni › Aspetto: the window's theme, the chat's style at once (no reload), Open
        // WebUI's "expand details" when that choice changed, the sidebar in the new type.
        appearanceObserver = NotificationCenter.default.addObserver(forName: AppearanceSettings.changed, object: nil, queue: .main) { [weak self] note in
            guard let self else { return }
            // What was applied, saved or only previewed (la presentazione's dots and themes).
            let look = note.userInfo?["settings"] as? AppearanceSettings ?? AppearanceSettings(.standard)
            self.window.appearance = windowAppearance(look.theme)
            self.webView?.pageZoom = CGFloat(look.interfaceScale) / 100
            self.webView?.evaluateJavaScript(look.pageScript(systemReduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
                                                             syncReasoning: note.userInfo?["syncReasoning"] as? Bool == true))
            self.reloadWithWorkspaceScript(reload: false)
        }
        sidebar.onPin = { [weak self] chat in
            self?.client.request("POST", "/api/v1/chats/\(chat)/pin") { _, _ in self?.refreshSessions() }
        }
        // Open WebUI's archive toggles: archived sessions leave the list and show under ARCHIVIATE.
        showShortcutKeys()
        sidebar.onRename = { [weak self] row in self?.renameSession(row.chatID, title: row.title) }
        sidebar.onDelete = { [weak self] row in self?.deleteSession(row.chatID, title: row.title) }
        sidebar.onArchive = { [weak self] chat in
            self?.client.request("POST", "/api/v1/chats/\(chat)/archive") { _, _ in
                self?.refreshSessions()
                self?.refreshArchived()
            }
        }
        sidebar.onMarkRead = { [weak self] chats in
            guard let self else { return }
            let group = DispatchGroup()
            for chat in chats {
                group.enter()
                self.client.request("POST", "/earendel/sessions/\(chat)/seen") { _, _ in group.leave() }
            }
            group.notify(queue: .main) { self.refreshSessions() }
        }
        sidebar.onFilterChange = { [weak self] filter in if filter.showArchived { self?.refreshArchived() } }
        sidebar.onSearch = { [weak self] query in
            // The host's index of past chats and jobs (session_search.rs); an older host answers 404.
            guard let self, let path = sessionSearchPath(query), !self.client.token.isEmpty else { return }
            self.client.request("GET", path) { [weak self] code, value in
                guard code == 200 else { return }
                self?.sidebar.showContent(sessionContentMatches(value), for: query)
            }
        }
        rightColumn.terminals.arcView = panelArc.embed(token: client.token)
        // The «■ Stop» on Arc's tab stops Arc's work, by the chat Stop the page sends (d3769b0d: it
        // only interrupted shells and, on Arc's tab, was off while a job ran).
        panelArc.openChat = { [weak self] in self?.shownChat }
        panelArc.onArcStopChat = { [weak self] chat in self?.rightColumn.terminals.arcChat = chat }
        rightColumn.terminals.onArcStop = { [weak self] chat, started, done in
            guard let self else { return done(false) }
            self.panelArc.stopArc(chat: chat, window: self.window, started: started, done: done)
        }
        _ = panelActivity.panel(token: client.token)
        panelActivity.openChat = { [weak self] in self?.shownChat }
        panelActivity.view.chatFilter = shownChat
        terminal.view.onOpenChat = { [weak self] chat in self?.switchChat(to: "/c/" + chat) }
        statusBar.onDetails = { [weak self] in self?.showStatusDetails() }
        statusBar.onProject = { [weak self] view in self?.showProjectMenu(view) }
        statusBar.onDownloads = { [weak self] in self?.showDownloads() }
        statusBar.onPauseDownloads = { [weak self] pause in self?.pauseDownloads(pause) }
        statusBar.onChooseCloud = { [weak self] name in self?.chooseCloud(name) }
        urlObservation = view.observe(\.url, options: [.initial, .new]) { [weak self] view, _ in
            DispatchQueue.main.async { self?.chatChanged(view.url) }
        }
        applyLayout()
        refreshStatus()
        refreshSessions()
        if sidebar.filter.showArchived { refreshArchived() }
        workspaceTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            guard let self, self.window.isVisible, !self.window.isMiniaturized else { return }
            self.workspaceTicks += 1
            if self.workspaceTicks % 2 == 0 { self.refreshSessions() }
            // Without the sidebar the sessions are not read for it: the chat's browser still is told.
            if self.workspaceTicks % 2 == 0 && !self.sessionsShown { self.readSessionsForBrowser() }
            if self.workspaceTicks % 3 == 0 { self.refreshStatus() }
            if self.workspaceTicks % 10 == 0 {
                self.pushProjectFiles()
                if !self.rightColumn.isHidden { self.rightColumn.reloadTree(nil) }
            }
        }
    }

    private var sessionsShown: Bool { !prefs.webSidebar && !UserDefaults.standard.bool(forKey: "EarendelSessionsHidden") }

    /// Widths follow the mode; nothing in the host depends on it (design §3.7).
    fileprivate func applyLayout(animated: Bool = false) {
        let mode = prefs.mode
        sidebar.mode = mode
        workspaceLayout?.showSidebar(sessionsShown, sidebar,
                                     animated: animated && !EarendelLook.reducesMotion)
        workspaceLayout?.toggle.isHidden = prefs.webSidebar
        if prefs.rightColumnOpen && workspaceLayout?.panelShown == false {
            webView?.evaluateJavaScript("window.__earendelCloseAttachment?.()")
            if filePanel?.isHidden == false { hideFile() }
        }
        workspaceLayout?.showPanel(prefs.rightColumnOpen)
        if !prefs.rightColumnOpen { panelHost.expanded = false }
        // The bottom section (⌃⌘T): the terminals across the window, under sessions, chat and panel.
        if let layout = workspaceLayout {
            if bottomShown { rightColumn.moveTerminals(toBottom: true, deck: layout.deck) }
            else if rightColumn.terminalsBelow { rightColumn.moveTerminals(toBottom: false, deck: layout.deck) }
            layout.showTerminal(bottomShown)
        }
        if prefs.rightColumnOpen && panelHost.placed == nil { openPanel(selectedPanel) }
        statusBar.update(status: statusBar.status, mode: mode, chat: shownChat, project: projectOfShownChat())
        webView?.evaluateJavaScript("try{localStorage.setItem('earendel-view-mode','\(mode.rawValue)')}catch(e){}")
    }

    /// The shown chat's project: the host's answer for this chat, else its sidebar row's receipt.
    /// Live on final22 the bar never showed it: the row's receipt is only a job's, not a project the
    /// chat continued or received (chat-files follows the same rule as the turn).
    private func projectOfShownChat() -> String? {
        statusProject(files: shownProject, row: sidebar.rows.first(where: { $0.chatID == shownChat })?.project)
    }

    /// The chat's project, clicked in the status bar: undo Arc's last job there, or open Progetti.
    private func showProjectMenu(_ view: NSView) {
        guard let project = projectOfShownChat() else { return }
        let menu = NSMenu()
        let undo = NSMenuItem(title: L("Annulla questo lavoro…"), action: #selector(undoShownJob(_:)), keyEquivalent: "")
        undo.target = self
        undo.representedObject = project
        undo.isEnabled = !undoFlow.running
        menu.addItem(undo)
        let projects = NSMenuItem(title: L("Apri Progetti"), action: #selector(openProjects(_:)), keyEquivalent: "")
        projects.target = self
        menu.addItem(projects)
        menu.autoenablesItems = false
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: view.bounds.height + 4), in: view)
    }

    /// Shows the files the project's last job changed, asks, then puts them back (UndoJob.swift).
    @objc private func undoShownJob(_ sender: NSMenuItem) {
        guard let project = sender.representedObject as? String else { return }
        undoJob(in: project)
    }

    /// The card under a job's answer ("N file cambiati · Rivedi o annulla"): the shown chat's project.
    private func undoChatJob() {
        guard let project = projectOfShownChat() else { return }
        undoJob(in: project)
    }

    private func undoJob(in project: String) {
        guard !client.token.isEmpty else { return }
        let token = client.token
        undoFlow.start(projectID: project, over: window, send: { suffix, body, completion in
            projectsRequest(suffix, body: body, token: token, windowID: windowSessionID, completion: completion)
        }, report: { _ in })
    }

    private func chatChanged(_ url: URL?) {
        let chat = url.flatMap { chatID(fromPath: $0.path) }
        guard chat != shownChat else { return }
        // A link inside the chat page (or its own New Chat) moved it with a file still unsaved:
        // the question here, and Cancel takes the page back to the chat the person was in.
        if fileEditor.dirty {
            guard !askingSwitch else { return }
            askingSwitch = true
            let back = shownChat.map { "/c/" + $0 } ?? "/"
            leaveShownChat(stay: { [weak self] in
                self?.askingSwitch = false
                self?.navigate(to: back)
            }) { [weak self] in
                self?.askingSwitch = false
                self?.chatChanged(self?.webView?.url)
            }
            return
        }
        if chat == nil { statusBar.turn.leaveDraft() }
        shownChat = chat
        shownProject = nil
        rightColumn.arcWorking = sidebar.rows.first { $0.chatID == chat }?.state == "working"
        panelActivity.view.transcriptDetail = ""
        panelActivity.view.chatFilter = chat
        if panelTabs.open.contains(.changes) { refreshChanges() }
        if let chat, let pending = pendingCloud {
            pendingCloud = nil
            if pending.known.contains(chat) {
                // The person went to an existing chat: the new chat's choice is dropped.
                client.send("POST", "/earendel/cloud/chat", body: ["chat_id": CloudState.newChat, "model": NSNull()]) { [weak self] _, _ in self?.refreshStatus() }
            } else {
                client.send("POST", "/earendel/cloud/chat", body: ["chat_id": chat, "model": pending.model, "from_new": true]) { [weak self] _, _ in self?.refreshStatus() }
            }
        }
        sidebar.select(chat)
        tabs.follow(chat)
        renderTabs()
        markSeen()
        // Files shows the new chat's project at once (its session row), never the last one's while
        // the host answers; pushProjectFiles then follows the host.
        showPanelProject(chat.flatMap { chat in statusProject(files: nil, row: sidebar.rows.first(where: { $0.chatID == chat })?.project) })
        pushProjectFiles()
        statusBar.update(status: statusBar.status, mode: prefs.mode, chat: chat, project: projectOfShownChat())
    }

    /// The avatars as the chat page draws them (loader.js "Avatars"): Arc's beside its answers.
    fileprivate func avatarScript() -> String {
        let prefs = AvatarPrefs()
        let arc = avatarDataURL(AvatarArt.arc(prefs.arc, side: 96)) ?? ""
        let person = avatarDataURL(AvatarArt.person(prefs, side: 96)) ?? ""
        return "window.__earendelAvatars={arc:'\(jsString(arc))',person:'\(jsString(person))'};" +
            "try{window.dispatchEvent(new Event('earendel-avatars'))}catch(e){}"
    }

    /// Sends the avatars to the page; after a change in Impostazioni also saves the person's as
    /// their Open WebUI profile image (its own route), a second after the last change.
    fileprivate func pushAvatars(profile: Bool) {
        webView?.evaluateJavaScript(avatarScript())
        guard profile else { return }
        profileSave?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.saveProfileImage() }
        profileSave = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: work)
    }

    private func saveProfileImage() {
        guard !client.token.isEmpty, let image = avatarDataURL(AvatarArt.person(AvatarPrefs(), side: 256), side: 256) else { return }
        client.request("GET", "/api/v1/auths/") { [weak self] code, value in
            guard let self, code == 200, let name = value?["name"] as? String else { return }
            var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/api/v1/auths/update/profile")!)
            request.httpMethod = "POST"
            request.setValue("Bearer \(self.client.token)", forHTTPHeaderField: "Authorization")
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: ["name": name, "profile_image_url": image])
            URLSession.shared.dataTask(with: request) { _, _, _ in }.resume()
        }
    }

    /// The shown chat's project files for the composer's @ references (loader.js), from the host
    /// (`GET /earendel/chat-files`, ai/at-references): the same project the turn will read the
    /// references from. None for a chat without a delivered project.
    fileprivate func pushProjectFiles() {
        guard let view = webView else { return }
        guard let chat = shownChat, !client.token.isEmpty else {
            view.evaluateJavaScript("window.__earendelProjectFiles=null;")
            showPanelProject(nil)
            return
        }
        let query = chat.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? chat
        client.request("GET", "/earendel/chat-files?chat=" + query) { [weak self] code, value in
            guard let self, self.shownChat == chat else { return }
            let files = code == 200 ? (value?["files"] as? [String] ?? []) : []
            let project = value?["project"] as? String ?? ""
            let known = code == 200 && !project.isEmpty ? project : nil
            // chat-files names a project only once the chat holds a delivery; while the first job runs
            // the session's row already names it (as the status bar shows): the panel follows that.
            self.showPanelProject(statusProject(files: known, row: self.sidebar.rows.first(where: { $0.chatID == chat })?.project))
            if known != self.shownProject {
                self.shownProject = known
                if self.panelTabs.open.contains(.changes) { self.refreshChanges() }
                self.statusBar.update(status: self.statusBar.status, mode: self.prefs.mode, chat: chat, project: self.projectOfShownChat())
            }
            let payload: [String: Any] = ["chat": chat, "project": project, "files": files]
            guard let data = try? JSONSerialization.data(withJSONObject: payload), let json = String(data: data, encoding: .utf8) else { return }
            self.webView?.evaluateJavaScript("window.__earendelProjectFiles=\(json);")
        }
    }

    /// The status bar's choice for the shown chat (nil: on the Mac).
    private func chooseCloud(_ name: String?) {
        let chat = shownChat ?? CloudState.newChat
        webView?.evaluateJavaScript("window.__earendelCloudSelected?.('\(jsString(name ?? ""))','\(jsString(shownChat ?? ""))')")
        if shownChat == nil {
            pendingCloud = name.map { ($0, Set(sidebar.rows.map(\.chatID))) }
        }
        client.send("POST", "/earendel/cloud/chat", body: ["chat_id": chat, "model": name ?? NSNull()]) { [weak self] code, _ in
            if code != 200 {
                self?.webView?.evaluateJavaScript("window.__earendelCloudSelected?.(null,'')")
                self?.showCloudError(code)
            }
            self?.webView?.evaluateJavaScript("window.__earendelCloudProjectRefresh?.()")
            self?.refreshStatus()
        }
    }

    private func showCloudError(_ code: Int) {
        let alert = NSAlert()
        alert.messageText = L("Scelta del modello non salvata")
        alert.informativeText = L("Il motore non ha accettato la scelta (\(code)). La chat resta sul Mac.")
        alert.runModal()
    }

    private func markSeen() {
        guard let chat = shownChat, window.isVisible else { return }
        client.request("POST", "/earendel/sessions/\(chat)/seen") { _, _ in }
    }

    /// Impostazioni › Sessioni: chats untouched for the chosen days go to the archive (never the
    /// pinned ones, never the one on screen). At most once a minute, a few at a time.
    private func autoArchive(_ rows: [SessionRow]) {
        let days = SessionSettings.archiveDays()
        guard days > 0, Date().timeIntervalSince(lastAutoArchive) > 60 else { return }
        lastAutoArchive = Date()
        let old = SessionSettings.toArchive(rows.map { ($0.chatID, $0.updatedAt, $0.pinned, $0.state) }, days: days).filter { $0 != shownChat && validChatID($0) }
        for chat in old.prefix(10) {
            client.request("POST", "/api/v1/chats/\(chat)/archive") { [weak self] _, _ in self?.refreshSessions() }
        }
    }

    fileprivate func refreshSessions() {
        guard sessionsShown, !sessionsPending, !client.token.isEmpty else { return }
        sessionsPending = true
        // The chat on screen is read: mark it before asking, so it never shows as unread.
        markSeen()
        client.request("GET", "/earendel/sessions") { [weak self] code, value in
            guard let self else { return }
            self.sessionsPending = false
            if code == 200, let list = value?["sessions"] as? [[String: Any]] {
                let rows = list.compactMap(SessionRow.init)
                self.bindRoutingDraft(rows)
                self.arcActivity.sessionsChanged(rows)
                self.openDeliveredPages(rows)
                self.chatCards.titles = Dictionary(rows.map { ($0.chatID, $0.title) }, uniquingKeysWith: { a, _ in a })
                self.autoArchive(rows)
                self.sidebar.show(rows: rows)
            } else if code == 404 {
                self.sidebar.show(rows: nil)
            }
            self.sidebar.select(self.shownChat)
            self.renderTabs()
            self.terminal.view.sessions = self.sidebar.rows
            // A job that started in the shown chat gives its row a project: the panel follows it.
            if let project = self.projectOfShownChat(), project != self.panelArc.project { self.showPanelProject(project) }
            self.refreshProjectNames()
            self.statusBar.update(status: self.statusBar.status, mode: self.prefs.mode, chat: self.shownChat, project: self.projectOfShownChat())
        }
    }

    /// The projects' readable names (the same list as Nuova routine), asked again only when a
    /// session names a project the window has not asked about yet (one without sources has no name).
    fileprivate func refreshProjectNames() {
        let named = Set(sidebar.rows.compactMap(\.project).filter { !$0.isEmpty })
        guard !projectNamesPending, !named.isSubset(of: projectNamesAsked) else { return }
        projectNamesPending = true
        projectNamesAsked.formUnion(named)
        loadRoutineProjects(token: client.token) { [weak self] projects in
            guard let self else { return }
            self.projectNamesPending = false
            let names = Dictionary(projects.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
            self.sidebar.projectNames = names
            self.terminal.view.projectNames = names
        }
    }

    /// If an older poll is in flight, read again as soon as it returns.
    private func refreshAfterModelChoice() {
        if statusPending { statusAfterChoice = true } else { refreshStatus() }
    }

    fileprivate func refreshStatus() {
        guard !statusPending, !client.token.isEmpty else { return }
        statusPending = true
        client.request("GET", "/earendel/status") { [weak self] code, value in
            guard let self else { return }
            self.statusPending = false
            self.statusBar.update(status: code == 200 ? value : nil, mode: self.prefs.mode, chat: self.shownChat, project: self.projectOfShownChat())
            let menu = self.statusBar.downloads?.menuProgress ?? [:]
            if !menu.isEmpty || self.lastDownloads?.menuProgress.isEmpty == false {
                self.webView?.callAsyncJavaScript("window.__earendelPicker?.downloads(labels)", arguments: ["labels": menu], in: nil, in: .page)
            }
            if let downloads = self.statusBar.downloads {
                let roles = downloads.pickerRoles
                if !roles.isEmpty && roles != self.lastDownloads?.pickerRoles {
                    self.webView?.callAsyncJavaScript("window.__earendelArcNames?.update(rows)", arguments: ["rows": roles], in: nil, in: .page)
                }
                for model in downloads.newlyUsable(since: self.lastDownloads) { self.announceReady(model) }
                self.lastDownloads = downloads
            }
            if self.statusAfterChoice {
                self.statusAfterChoice = false
                self.refreshStatus()
            }
        }
    }

    /// One notification when a background model becomes usable (the engine loads Heavy itself).
    private func announceReady(_ model: ModelDownload) {
        guard ArcNotice.background.allowed(.standard) else { return }
        let notice = readyNotice(model)
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
            guard granted else { return }
            let content = UNMutableNotificationContent()
            content.title = notice.title
            content.body = notice.body
            center.add(UNNotificationRequest(identifier: "model-ready-\(model.name)", content: content, trigger: nil))
        }
    }

    private func pauseDownloads(_ pause: Bool) {
        client.request("POST", pause ? "/earendel/downloads/pause" : "/earendel/downloads/resume") { [weak self] code, _ in
            guard let self else { return }
            // 404: Ollama or no engine, so there is nothing to pause; the button goes away.
            if code == 404 { self.statusBar.pauseAvailable = false }
            self.refreshStatus()
        }
    }

    private func showDownloads() {
        statusPopover?.close()
        let text = NSTextField(wrappingLabelWithString: statusBar.downloads?.details ?? "")
        text.font = .monospacedDigitSystemFont(ofSize: 13, weight: .regular)
        // The list has the toolchains and libraries too (Node.js, Rust, the Python libraries), not
        // only models.
        let title = NSTextField(labelWithString: L("Download"))
        title.font = .systemFont(ofSize: 13, weight: .semibold)
        let note = NSTextField(wrappingLabelWithString: L("Scaricano in background. Intanto risponde Arc Light; ogni modello entra in uso appena è pronto."))
        note.font = .systemFont(ofSize: 12)
        note.textColor = .secondaryLabelColor
        let stack = NSStackView(views: [title, text, note])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        stack.translatesAutoresizingMaskIntoConstraints = false
        let content = NSViewController()
        content.view = NSView()
        content.view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: content.view.topAnchor, constant: 12),
            stack.bottomAnchor.constraint(equalTo: content.view.bottomAnchor, constant: -12),
            stack.leadingAnchor.constraint(equalTo: content.view.leadingAnchor, constant: 14),
            stack.trailingAnchor.constraint(equalTo: content.view.trailingAnchor, constant: -14),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 380),
            text.widthAnchor.constraint(lessThanOrEqualToConstant: 380),
            note.widthAnchor.constraint(lessThanOrEqualToConstant: 380),
        ])
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = content
        popover.show(relativeTo: statusBar.downloadsChip.bounds, of: statusBar.downloadsChip, preferredEdge: .maxY)
        statusPopover = popover
    }

    private func showStatusDetails() {
        statusPopover?.close()
        let text = NSTextField(wrappingLabelWithString: statusDetails(statusBar.status))
        text.font = .systemFont(ofSize: 13)
        text.translatesAutoresizingMaskIntoConstraints = false
        let content = NSViewController()
        content.view = NSView()
        content.view.addSubview(text)
        NSLayoutConstraint.activate([
            text.topAnchor.constraint(equalTo: content.view.topAnchor, constant: 12),
            text.bottomAnchor.constraint(equalTo: content.view.bottomAnchor, constant: -12),
            text.leadingAnchor.constraint(equalTo: content.view.leadingAnchor, constant: 14),
            text.trailingAnchor.constraint(equalTo: content.view.trailingAnchor, constant: -14),
            text.widthAnchor.constraint(lessThanOrEqualToConstant: 320),
        ])
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = content
        popover.show(relativeTo: NSRect(x: 8, y: 0, width: 160, height: 24), of: statusBar, preferredEdge: .maxY)
        statusPopover = popover
    }

    /// A job of the chat on screen ended: the web page it delivered opens beside the chat and runs,
    /// with no click (founder, prova guidata 2026-11-27). Another chat's job opens nothing here.
    private func openDeliveredPages(_ rows: [SessionRow]) {
        // While a job of the chat on screen runs, Files' editor is read-only.
        rightColumn.arcWorking = rows.first { $0.chatID == shownChat }?.state == "working"
        let now = Dictionary(rows.map { ($0.chatID, $0.state) }, uniquingKeysWith: { a, _ in a })
        let clock = Date().timeIntervalSince1970
        for (chat, state) in now where state == "working" && workingSince[chat] == nil { workingSince[chat] = clock }
        let finished = chatsThatFinished(before: browserStates, now: now)
        browserStates = now
        for chat in finished {
            let since = (workingSince.removeValue(forKey: chat) ?? clock) - 5
            guard chat == shownChat else { continue }
            if panelTabs.open.contains(.changes) { refreshChanges() }
            lookForDeliveredPage(chat: chat, since: since, answersLeft: 6, failures: 0)
        }
    }

    /// The delivery's receipt may be written a moment after the session stops working: asked again
    /// while the host answers without it (six answers) or does not answer (deliveredPageStep).
    private func lookForDeliveredPage(chat: String, since: Double, answersLeft: Int, failures: Int) {
        client.request("GET", "/earendel/artifacts") { [weak self] code, value in
            guard let self, chat == self.shownChat else { return }
            let list = code == 200 ? value?["artifacts"] as? [[String: Any]] : nil
            let page = list.flatMap { deliveredWebPage($0, chat: chat, since: since) }
            let answered = deliveredPageAnswered(code: code)
            switch deliveredPageStep(answered: answered, found: page != nil, answersLeft: answersLeft, failures: failures + 1) {
            case .open:
                if let page { self.openInChatBrowser(id: page.id, name: page.name) }
            case .again(let delay, let left):
                let failed = answered ? 0 : failures + 1
                DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
                    self.lookForDeliveredPage(chat: chat, since: since, answersLeft: left, failures: failed)
                }
            case .stop:
                break
            }
        }
    }

    private func bindRoutingDraft(_ rows: [SessionRow]) {
        for row in rows {
            guard let message = row.routingMessage, validChatID(row.chatID), tabs.bindDraft(message, to: row.chatID) else { continue }
            let chat = row.chatID
            let script = "window.__earendelSavedTurn?.(id, chat); return !!document.getElementById('message-' + id)"
            webView?.callAsyncJavaScript(script, arguments: ["id": message, "chat": chat], in: nil, in: .page) { [weak self] result in
                // The person may already have returned to the draft after leaving its page.
                guard let self, case .success(let visible) = result, visible as? Bool == false,
                      self.tabs.activeChat == chat, self.shownChat == nil, self.webView?.url?.path == "/" else { return }
                self.switchChat(to: "/c/" + chat)
            }
            renderTabs()
        }
    }

    private func readSessionsForBrowser() {
        guard !browserReading, !client.token.isEmpty else { return }
        browserReading = true
        client.request("GET", "/earendel/sessions") { [weak self] code, value in
            guard let self else { return }
            self.browserReading = false
            if code == 200, let list = value?["sessions"] as? [[String: Any]] {
                let rows = list.compactMap(SessionRow.init)
                self.bindRoutingDraft(rows)
                self.openDeliveredPages(rows)
            }
        }
    }

    private func openInChatBrowser(id: String, name: String) {
        // One server at a time: Artifacts' live window gives way to the chat's browser.
        livePreview?.onClose = nil
        livePreview?.panel.close()
        livePreview = nil
        client.request("POST", "/earendel/artifacts/\(id)/live") { [weak self] code, value in
            guard let self, code == 200, let link = value?["url"] as? String, let url = URL(string: link),
                  url.scheme == "http", url.host == "127.0.0.1", url.port != nil, url.port != 47321 else { return }
            self.openPanel(.browser)
            self.chatBrowser?.open(url, name: name)
        }
    }

    /// A web page Arc delivered, running from a snapshot the host serves on a private port, with its
    /// console under it (LivePreviewWindow, DeveloperWindow.swift). One at a time; closing it stops
    /// the host's server.
    private func openLivePreview(_ row: ArtifactRow) {
        // The host replaces its server for the new page: the old window closes without stopping it.
        livePreview?.onClose = nil
        livePreview?.panel.close()
        livePreview = nil
        client.request("POST", "/earendel/artifacts/\(row.id)/live") { [weak self] code, value in
            guard let self else { return }
            guard code == 200, let link = value?["url"] as? String, let url = URL(string: link),
                  url.scheme == "http", url.host == "127.0.0.1", url.port != nil, url.port != 47321 else {
                self.artifactsPage?.status.stringValue = L("Anteprima dal vivo non disponibile per \(row.name).")
                return
            }
            let window = LivePreviewWindow(url: url, title: row.name)
            window.onClose = { [weak self] in
                self?.client.request("POST", "/earendel/artifacts/live/stop") { _, _ in }
                self?.livePreview = nil
            }
            self.livePreview = window
            window.show()
        }
    }

    /// The one place the shown chat changes: the sidebar, the session tabs (a click, ⌃Tab, closing,
    /// a deleted session), «+» and ⌘N, Artefatti, Attività di Arc, a notification, Quick Entry, and a
    /// link inside the chat page (chatChanged). With a file still unsaved in Files the person answers
    /// first, on a sheet: Save, Don't Save or Cancel; Cancel leaves chat, tabs and Files as they are.
    private func leaveShownChat(stay: @escaping () -> Void = {}, _ go: @escaping () -> Void) {
        guard fileEditor.dirty else { return go() }
        // Another sheet is up (quit, delete): the person stays and answers that one first.
        guard window.attachedSheet == nil else { return stay() }
        fileEditor.confirmSwitch(stay: stay, go)
    }

    /// Goes to `path` ("/c/<id>", "/" for a new session) through leaveShownChat; `next` (the tabs as
    /// they will be) is applied only when the person goes, then `then` runs.
    private func switchChat(to path: String, tabs next: SessionTabs? = nil, stay: @escaping () -> Void = {},
                            then: @escaping () -> Void = {}) {
        let go = { [weak self] in
            guard let self else { return }
            if let next { self.tabs = next }
            self.renderTabs()
            self.navigate(to: path)
            then()
        }
        if chatID(fromPath: path) == shownChat { go() } else { leaveShownChat(stay: stay, go) }
    }

    /// Client-side navigation: Open WebUI's router takes a click on a same-origin link. Only
    /// switchChat and chatChanged's way back call it.
    private func navigate(to path: String) {
        capabilities.hide()
        memory.hide()
        terminal.hide()
        connectors.hide()
        pages.reveal(nil)
        // The path goes in as a JSON string, never spliced into the source: a chat id comes from
        // the host's files and must not be able to end the string.
        guard let data = try? JSONSerialization.data(withJSONObject: path, options: [.fragmentsAllowed]),
              let literal = String(data: data, encoding: .utf8) else { return }
        let source = "(function(p){var a=document.createElement('a');a.href=p;a.style.display='none';" +
            "(document.querySelector('body > div')||document.body).appendChild(a);a.click();a.remove();})(\(literal))"
        webView?.evaluateJavaScript(source)
        window.makeFirstResponder(webView)
    }

    @objc func newConversation(_ sender: Any?) {
        openNewSession()
    }

    private func openNewSession(stay: @escaping () -> Void = {}, then: @escaping () -> Void = {}) {
        var next = tabs
        next.openNew()
        switchChat(to: "/", tabs: next, stay: stay, then: then)
    }

    // MARK: Tabs

    /// The tabs' titles and dots from the sidebar's rows (archived ones too); a chat the list does
    /// not know yet reads as "Sessione".
    private func renderTabs() {
        let known = sidebar.rows + sidebar.archived
        let shown = tabs.chats.map { chat -> SessionTabsBar.Tab in
            if let title = statusBar.turn.title(in: chat) { return .init(title: title, state: "working") }
            guard let chat else { return .init(title: L("Nuova sessione"), state: "idle") }
            guard let row = known.first(where: { $0.chatID == chat }) else { return .init(title: L("Sessione"), state: "idle") }
            return .init(title: row.title, state: row.state)
        }
        let title = statusBar.turn.title(in: shownChat) ?? known.first { $0.chatID == shownChat }?.title
        window.title = title.map { $0 + " / Earendel" } ?? L("Earendel")
        workspaceLayout?.tabs.show(shown, active: tabs.active)
    }

    private func showTab(_ index: Int) {
        var next = tabs
        next.select(index)
        showTabs(next)
    }

    /// The tabs as they will be, shown once the person may leave the chat (switchChat).
    private func showTabs(_ next: SessionTabs) {
        switchChat(to: next.activeChat.map { "/c/" + $0 } ?? "/", tabs: next, stay: { [weak self] in self?.renderTabs() })
    }

    private func closeTab(at index: Int) {
        var next = tabs
        if next.close(index) {
            showTabs(next)
        } else {
            tabs = next
            renderTabs()
        }
    }

    @objc func closeTab(_ sender: Any?) {
        // ⌘W belongs to the window in front (final26 #37: with Impostazioni in front it closed a chat tab).
        if let front = NSApp.keyWindow, front !== window {
            front.performClose(sender)
            return
        }
        closeTab(at: tabs.active)
    }

    // MARK: Rinomina, Elimina (the sidebar's menu, a tab's menu, Vista)

    private func title(of chat: String) -> String {
        (sidebar.rows + sidebar.archived).first { $0.chatID == chat }?.title ?? L("questa sessione")
    }

    /// A session tab's right-click menu: Rinomina, Elimina, Chiudi (a new session has only Chiudi).
    private func tabMenu(_ index: Int) -> NSMenu? {
        guard tabs.chats.indices.contains(index) else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        if let chat = tabs.chats[index] {
            menu.addItem(FilterMenuItem(title: L("Rinomina…")) { [weak self] in self?.renameSession(chat, title: self?.title(of: chat) ?? "") })
            let delete = FilterMenuItem(title: L("Elimina…")) { [weak self] in self?.deleteSession(chat, title: self?.title(of: chat) ?? "") }
            delete.attributedTitle = NSAttributedString(string: L("Elimina…"), attributes: [.foregroundColor: NSColor.systemRed])
            menu.addItem(delete)
            menu.addItem(.separator())
        }
        menu.addItem(FilterMenuItem(title: L("Chiudi tab")) { [weak self] in self?.closeTab(at: index) })
        return menu
    }

    /// A short sheet that says what did not happen and what to do.
    private func tell(_ title: String, _ text: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        alert.beginSheetModal(for: window)
    }

    /// The sidebar's drawn keys: the shortcuts in use for Nuova sessione and Impostazioni.
    fileprivate func showShortcutKeys() {
        let newKeys = AppShortcuts.keycaps("newSession")
        sidebar.newRow.show(keys: newKeys)
        if let layout = workspaceLayout {
            layout.tabs.newTab.toolTip = shortcutHelp(L("Nuova sessione"), newKeys.joined())
            layout.tabs.closeShortcut = AppShortcuts.keycaps("closeTab").joined()
            let sessions = AppShortcuts.keycaps("toggleSessions").joined()
            layout.toggle.shortcut = sessions
            layout.sessionsToggle.shortcut = sessions
            layout.panelToggle.shortcut = AppShortcuts.keycaps("toggleRightColumn").joined()
            layout.bottomToggle.shortcut = AppShortcuts.keycaps("toggleTerminal").joined()
        }
        sidebar.settingsRow.show(keys: AppShortcuts.keycaps("settings"))
    }

    @objc func renameShownSession(_ sender: Any?) {
        guard let chat = shownChat else { return }
        renameSession(chat, title: title(of: chat))
    }

    @objc func deleteShownSession(_ sender: Any?) {
        guard let chat = shownChat else { return }
        deleteSession(chat, title: title(of: chat))
    }

    /// Asks for the new title (one line), then Open WebUI's own update (`POST /api/v1/chats/{id}`
    /// with the title only: the chat's history stays as it is, and it does not move up the list).
    private func renameSession(_ chat: String, title current: String) {
        let alert = NSAlert()
        alert.messageText = L("Rinomina la sessione")
        alert.informativeText = L("Il nuovo nome compare nella barra laterale e nelle schede.")
        let field = NSTextField(string: current)
        field.frame = NSRect(x: 0, y: 0, width: 300, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: L("Rinomina"))
        alert.addButton(withTitle: L("Annulla")).keyEquivalent = "\u{1b}"
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { [weak self] answer in
            guard answer == .alertFirstButtonReturn, let self, let title = renamedTitle(field.stringValue, current: current) else { return }
            self.client.send("POST", "/api/v1/chats/\(chat)", body: ["chat": ["title": title]]) { [weak self] code, _ in
                guard let self else { return }
                if code != 200 { self.tell(L("Nome non cambiato"), L("Il servizio della chat non ha risposto. Riprova tra poco.")) }
                self.refreshSessions()
                // The page shows the title it loaded (final26 live): the shown chat reloads, unless an
                // answer is still coming in it.
                let busy = (self.statusBar.status?["busy"] as? [[String: Any]] ?? []).contains { $0["chat_id"] as? String == chat }
                if code == 200, chat == self.shownChat, !busy { self.webView?.reload() }
            }
        }
    }

    /// Asks first, always (Nega is the safe answer), then Open WebUI's delete; its tab closes.
    private func deleteSession(_ chat: String, title: String) {
        ConfirmAction.ask(window, title: L("Eliminare «\(title)»?"),
                          text: L("La sessione e i suoi messaggi vengono cancellati. I progetti e i loro file restano sul Mac."),
                          action: L("Elimina")) { [weak self] in
            guard let self else { return }
            self.client.request("DELETE", "/api/v1/chats/\(chat)") { [weak self] code, _ in
                guard let self else { return }
                guard code == 200 else {
                    self.tell(L("Sessione non eliminata"), L("Il servizio della chat non ha risposto. Riprova tra poco."))
                    return
                }
                var next = self.tabs
                if next.forget(chat) { self.showTabs(next) } else { self.tabs = next }
                self.renderTabs()
                self.refreshSessions()
            }
        }
    }

    @objc func nextTab(_ sender: Any?) {
        var next = tabs
        next.cycle(1)
        showTabs(next)
    }

    @objc func previousTab(_ sender: Any?) {
        var next = tabs
        next.cycle(-1)
        showTabs(next)
    }

    // MARK: Project panel

    /// The shown session's project folder in the panel (nil: none yet), and the session's project
    /// for the Comandi di Arc tab.
    private func showPanelProject(_ project: String?) {
        guard let project else {
            rightColumn.show(folder: nil, name: nil)
            panelArc.project = nil
            panelActivity.project = nil
            return
        }
        guard let account = accountFolder else {
            client.request("GET", "/api/v1/auths/") { [weak self] code, value in
                guard let self, code == 200, let id = value?["id"] as? String,
                      let folder = WorkspaceLocal.accountFolder(userID: id) else { return }
                self.accountFolder = folder
                self.showPanelProject(project)
            }
            return
        }
        let folder = account.appendingPathComponent(project, isDirectory: true)
        // The host names a folder inside the account's; anything else is not shown.
        guard folder.standardizedFileURL.path.hasPrefix(account.standardizedFileURL.path + "/"),
              FileManager.default.fileExists(atPath: folder.path) else {
            rightColumn.show(folder: nil, name: nil)
            panelArc.project = nil
            panelActivity.project = nil
            return
        }
        rightColumn.show(folder: folder, name: project)
        panelArc.project = project
        panelActivity.project = project
    }

    /// Open WebUI's archived chats, for the sidebar's ARCHIVIATE section.
    private func refreshArchived() {
        client.requestList("GET", "/api/v1/chats/archived?page=1") { [weak self] code, list in
            guard let self else { return }
            let rows = (code == 200 ? list ?? [] : []).compactMap { chat -> SessionRow? in
                guard let id = chat["id"] else { return nil }
                return SessionRow(["chat_id": id, "title": chat["title"] ?? "", "updated_at": chat["updated_at"] ?? 0, "state": "idle"])
            }
            self.sidebar.show(archived: rows)
            self.renderTabs()
        }
    }

    @objc func useSimpleView(_ sender: Any?) {
        prefs.mode = .simple
        applyLayout()
    }

    @objc func useAdvancedView(_ sender: Any?) {
        prefs.mode = .advanced
        applyLayout()
    }

    /// The panel's «+»: every section with its keys and live counts (the changes' lines, the open
    /// chat's running jobs); a choice opens its tab, or shows it when already open.
    /// The changes' total is read again as it opens (live 2026-11-30: it was known only once the Changes
    /// tab had loaded, so the menu showed none); the row updates when the answer lands.
    private func showPanelMenu(_ sender: NSView) {
        let menu = ChatPanelHost.menu(counts: panelCounts(), open: panelTabs.open) { [weak self] panel in self?.openPanel(panel) }
        AppShortcuts.apply(to: menu)
        refreshChanges { [weak self, weak menu] in
            guard let self, let menu, let row = menu.items.first else { return }
            let fresh = ChatPanelHost.menu(counts: self.panelCounts(), open: self.panelTabs.open) { _ in }.items[0]
            row.title = fresh.title
            row.attributedTitle = fresh.attributedTitle
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.maxY + 4), in: sender)
    }

    /// The «+» menu's counts for the open chat.
    private func panelCounts() -> ChatPanelCounts {
        // Only the review of the shown chat's project (another chat's may still be loaded).
        let current = changesView.review != nil && changesProject != nil && changesProject == projectOfShownChat()
        let totals = current ? changesView.totals : (added: 0, removed: 0)
        return ChatPanelCounts(added: totals.added, removed: totals.removed, running: panelActivity.running(in: shownChat), project: current)
    }

    /// View › a section (⌥⌘1…⌥⌘5): its tab opens and shows.
    @objc func openPanelSection(_ sender: NSMenuItem) {
        guard let panel = ChatSidePanel.allCases.first(where: { $0.shortcutID == sender.identifier?.rawValue }) else {
            NSLog("Earendel: unknown side panel section in the menu")
            return
        }
        openPanel(panel)
    }

    /// The bottom section shows the terminals (the founder's layout Sviluppo).
    private var bottomShown: Bool { prefs.terminalBottom && prefs.terminalShown }

    private func closePanel() {
        prefs.rightColumnOpen = false
        workspaceLayout?.panelExpanded = false
        panelHost.expanded = false
        applyLayout()
    }

    /// Sviluppo shows the terminals at the bottom: the Terminal tab gives them back first.
    private func closeTerminalTab() {
        panelTabs.close(.terminal)
        panelTabs.save(.standard)
        panelHost.show(panelTabs)
    }

    /// A tab's ×: the section leaves the panel; with the last one the panel closes.
    private func closeSection(_ panel: ChatSidePanel) {
        // Files with an edited file: saved, dropped or (Cancel) the tab stays.
        if panel == .files && rightColumn.unsaved {
            rightColumn.confirmLeave { [weak self] in self?.closeSection(panel) }
            return
        }
        panelTabs.close(panel)
        panelTabs.save(.standard)
        panelHost.show(panelTabs)
        if let next = panelTabs.selected { openPanel(next) } else { closePanel() }
    }

    /// Opens `panel`'s tab (beside the open ones) and shows it in place.
    private func openPanel(_ panel: ChatSidePanel) {
        panelTabs.show(panel)
        panelTabs.save(.standard)
        panelHost.show(panelTabs)
        prefs.rightColumnOpen = true
        panelHost.clearable = false
        switch panel {
        case .files:
            panelHost.place(rightColumn)
            pushProjectFiles()
        case .terminal:
            // One set of terminals: the tab takes them from the bottom section, which closes.
            if bottomShown { prefs.terminalShown = false }
            if let layout = workspaceLayout { rightColumn.moveTerminals(toBottom: false, deck: layout.deck); layout.showTerminal(false) }
            panelHost.place(rightColumn.terminals)
            panelHost.clearable = true
            pushProjectFiles()
        case .browser:
            guard let browser = chatBrowser else { return }
            panelHost.place(browser)
            browser.showEmpty()
        case .activity:
            activitySelection += 1
            panelHost.place(panelActivity.view)
            panelActivity.view.isHidden = false
        case .changes:
            panelHost.place(changesView)
            refreshChanges()
        }
        applyLayout()
    }

    private func refreshChanges(then done: (() -> Void)? = nil) {
        changesGeneration += 1
        let generation = changesGeneration
        guard let project = projectOfShownChat() else {
            changesProject = nil
            changesView.showMessage(L("Nessun progetto"))
            done?()
            return
        }
        // Another project: its old list (and the «+» menu's total) goes at once.
        if changesView.review == nil || changesProject != project { changesView.showMessage(L("Caricamento…")) }
        changesProject = project
        projectsRequest("/review", body: ["project_id": project], token: client.token, windowID: windowSessionID) { [weak self] code, value in
            defer { done?() }
            guard let self, self.changesGeneration == generation else { return }
            if code == 200, let review = UndoReview(value, projectID: project) {
                self.changesView.show(review)
            } else {
                if code == 200 { NSLog("Earendel: the project review had no valid file list") }
                self.changesView.showMessage(code == 200 ? L("Il runtime non ha restituito un elenco valido dei file.") : undoRefusal(code: code, value: value))
            }
        }
    }

    @objc func toggleRightColumn(_ sender: Any?) {
        if prefs.rightColumnOpen { closePanel() } else { openPanel(selectedPanel) }
    }

    /// ⌃⌘T and the bottom-section button: the terminals across the window's bottom open and close.
    /// Opened while the panel's Terminal tab holds them, the tab closes and they move down.
    @objc func toggleTerminal(_ sender: Any?) {
        if bottomShown {
            prefs.terminalShown = false
        } else {
            prefs.terminalBottom = true
            prefs.terminalShown = true
            if panelTabs.open.contains(.terminal) {
                panelTabs.close(.terminal)
                panelTabs.save(.standard)
                panelHost.show(panelTabs)
                if let next = panelTabs.selected { openPanel(next) } else { prefs.rightColumnOpen = false }
            }
        }
        applyLayout()
        if bottomShown { pushProjectFiles() }
    }

    @objc func toggleSessions(_ sender: Any?) {
        let hidden = UserDefaults.standard.bool(forKey: "EarendelSessionsHidden")
        UserDefaults.standard.set(!hidden, forKey: "EarendelSessionsHidden")
        applyLayout(animated: true)
        refreshSessions()
    }

    @objc func toggleWebSidebar(_ sender: Any?) {
        prefs.webSidebar.toggle()
        applyLayout()
        reloadWithWorkspaceScript()
    }

    /// ⌘+ / ⌘= one step up, ⌘− one step down, ⌘0 back to 100 %: saved and applied as in Impostazioni.
    @objc func zoomInterface(_ sender: NSMenuItem) {
        guard let step = ZoomStep.of(sender) else { return }
        var look = AppearanceSettings(.standard)
        switch step {
        case .zoomReset: look.interfaceScale = 100
        case .zoomOut: look.interfaceScale = AppearanceSettings.steppedScale(look.interfaceScale, up: false) ?? look.interfaceScale
        case .zoomIn: look.interfaceScale = AppearanceSettings.steppedScale(look.interfaceScale, up: true) ?? look.interfaceScale
        }
        look.save(.standard)
        applyEverywhere(look, syncReasoning: false)
    }

    /// View › Aspetto: the same theme as Impostazioni › Aspetto, applied the same way (no reload).
    @objc func chooseAppearance(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let value = Appearance(rawValue: raw) else { return }
        prefs.appearance = value
        applyEverywhere(AppearanceSettings(.standard), syncReasoning: false)
    }

    /// Puts the workspace script back with the current choices; `reload` shows them in the page now,
    /// otherwise the next page load picks them up (the appearance style is pushed live instead).
    private func reloadWithWorkspaceScript(reload: Bool = true) {
        guard let view = webView else { return }
        let controller = view.configuration.userContentController
        let scripts = controller.userScripts.filter { !$0.source.contains("earendel-workspace-style") }
        controller.removeAllUserScripts()
        scripts.forEach(controller.addUserScript)
        controller.addUserScript(workspaceScript())
        if reload { view.reload() }
    }

    /// At document start: Open WebUI follows the window's appearance, its sidebar stays closed
    /// and hidden while the native one shows, its own Controls panel starts closed, and the page
    /// knows the view mode.
    fileprivate func workspaceScript() -> WKUserScript {
        let native = sessionsShown
        let source = """
        (function() {
          try {
            localStorage.setItem('theme', 'system');
            localStorage.setItem('earendel-view-mode', '\(prefs.mode.rawValue)');
            // Open WebUI keeps its Controls panel (Valves, System Prompt, Advanced Params) open in every
            // chat once `showControls` was stored true (+layout.svelte restores it at load); live on
            // 197a969a–de314b63 it stayed open beside Earendel's own right-hand panel. Closed at each load.
            localStorage.setItem('showControls', 'false');
            \(native ? "localStorage.setItem('sidebar', 'false');" : "")
          } catch (e) {}
          function enablePanels() { document.documentElement.setAttribute('data-earendel-panels', 'right'); }
          if (document.documentElement) enablePanels(); else document.addEventListener('DOMContentLoaded', enablePanels, {once:true});
          var style = document.createElement('style');
          style.id = 'earendel-workspace-style';
          style.textContent = '\(webSidebarCSS(nativeSidebar: native))';
          (document.head || document.documentElement).appendChild(style);
        })();
        \(avatarScript())
        \(AppearanceSettings(.standard).pageScript(systemReduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, syncReasoning: false))
        """
        return WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true)
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(useSimpleView(_:)):
            menuItem.state = prefs.mode == .simple ? .on : .off
        case #selector(useAdvancedView(_:)):
            menuItem.state = prefs.mode == .advanced ? .on : .off
        case #selector(toggleRightColumn(_:)):
            menuItem.title = PanelToggleButton.title(shown: prefs.rightColumnOpen)
            return webView != nil
        case #selector(toggleTerminal(_:)):
            menuItem.title = PanelToggleButton.bottomTitle(shown: bottomShown)
            return webView != nil
        case #selector(openPanelSection(_:)):
            menuItem.state = prefs.rightColumnOpen && menuItem.identifier?.rawValue == selectedPanel.shortcutID ? .on : .off
            return webView != nil
        case #selector(renameShownSession(_:)), #selector(deleteShownSession(_:)):
            return webView != nil && shownChat != nil
        case #selector(closeTab(_:)), #selector(nextTab(_:)), #selector(previousTab(_:)):
            return webView != nil
        case #selector(toggleSessions(_:)):
            menuItem.title = SidebarToggleButton.title(shown: sessionsShown)
            return webView != nil && !prefs.webSidebar
        case #selector(toggleWebSidebar(_:)):
            menuItem.state = prefs.webSidebar ? .on : .off
        case #selector(zoomInterface(_:)):
            let scale = AppearanceSettings(.standard).interfaceScale
            switch ZoomStep.of(menuItem) {
            case .zoomReset: return scale != 100
            case .zoomOut: return AppearanceSettings.steppedScale(scale, up: false) != nil
            case .zoomIn: return AppearanceSettings.steppedScale(scale, up: true) != nil
            case nil: return false
            }
        case #selector(chooseAppearance(_:)):
            menuItem.state = menuItem.representedObject as? String == prefs.appearance.rawValue ? .on : .off
        case #selector(newConversation(_:)):
            return webView != nil
        default:
            break
        }
        return true
    }
}

private func windowAppearance(_ value: Appearance) -> NSAppearance? {
    switch value {
    case .system: return nil
    case .light: return NSAppearance(named: .aqua)
    case .dark: return NSAppearance(named: .darkAqua)
    }
}

private struct LocalSession {
    var token: String
    var locale: String
}

/// The chat's language: the one chosen in Impostazioni › Generale (L10n), «Come il Mac» resolved.
private func preferredLocale() -> String {
    SettingsWindowController.chatLocale()
}

private func startupScript(session: LocalSession?) -> WKUserScript {
    let tokenLine = session.map { "localStorage.setItem('token', '\(jsString($0.token))');" } ?? ""
    let italian = preferredLocale() == "it-IT"
    let stopLabel = L("Arresta il lavoro di Arc")
    let stoppingLabel = L("Arresto in corso…")
    let stopFailedLabel = L("Non sono riuscito a fermare il lavoro di Arc: riprova")
    // The note under the composer: stopping, stopped, or why it could not stop and what to do.
    let stoppedLabel = L("Lavoro di Arc fermato.")
    let stopNotYet = L("Il lavoro di Arc non si è ancora fermato. Premi di nuovo il pulsante per fermarlo.")
    let stopFailedNote = L("Non sono riuscito a fermare il lavoro di Arc: \("{reason}") Premi di nuovo il pulsante per riprovare.")
    let stopUnconfirmed = L("il lavoro non ha confermato l’arresto.")
    let statusUnanswered = L("Il servizio non risponde. Riprova tra qualche secondo.")
    let stopUnanswered = L("il servizio di Earendel non ha risposto.")
    let stopRefusedStatus = L("la chat ha rifiutato la richiesta (errore \("{status}")).")
    let source = """
    (function() {
      var host = location.hostname;
      var port = location.port || (location.protocol === 'https:' ? '443' : '80');
      var local = (host === '127.0.0.1' || host === 'localhost' || host === '::1' || host === '[::1]') && port === '47321';
      if (!local) return;
      const originalFetch = window.fetch;
      // The page's own requests in flight: Quick Entry's wait (QuickEntrySend) counts only while there
      // are none, so a page still waiting for the service is never given up by a clock.
      window.__earendelPending = 0;
      const counted = function(promise) {
        window.__earendelPending += 1;
        const done = function() { window.__earendelPending = Math.max(0, window.__earendelPending - 1); };
        promise.then(done, done);
        return promise;
      };
      let lastActivity = 0;
      document.addEventListener('input', function(event) {
        if (!event.target.closest('textarea, [contenteditable="true"]')) return;
        if (Date.now() - lastActivity < 1000) return;
        lastActivity = Date.now();
        originalFetch('/earendel/verification/activity', {method: 'POST', headers: {
          'Authorization': 'Bearer ' + (localStorage.getItem('token') || ''),
          'X-Earendel-Window': '\(windowSessionID)'
        }}).catch(() => {});
      }, true);
      const visibleResponse = function() {
        const messages = document.querySelectorAll('#messages-container .chat-user, #messages-container .chat-assistant');
        const last = messages[messages.length - 1]?.closest('[id^="message-"]');
        return last ? last.id.slice('message-'.length) : '';
      };
      window.fetch = function(input, init) {
        const url = new URL(input instanceof Request ? input.url : input, location.href);
        const method = String(init?.method || (input instanceof Request ? input.method : 'GET')).toUpperCase();
        const stop = method === 'POST' && (
          url.pathname.startsWith('/api/tasks/stop/') ||
          (url.pathname.startsWith('/api/tasks/chat/') && url.pathname.endsWith('/stop'))
        );
        if (url.origin === location.origin && (url.pathname.includes('/chat/completions') || stop)) {
          const request = new Request(input, init);
          const headers = new Headers(request.headers);
          // Open WebUI also issues chat-wide Stop from its own composer. A branch
          // can change before our next poll. Give the host the displayed reply.
          if (stop && url.pathname.startsWith('/api/tasks/chat/') && !headers.has('X-Earendel-Stop-Response')) {
            headers.set('X-Earendel-Stop-Response', visibleResponse() || 'unresolved');
          }
          headers.set('X-Earendel-Window', '\(windowSessionID)');
          return counted(originalFetch.call(this, new Request(request, { headers })));
        }
        return counted(originalFetch.call(this, input, init));
      };
      // The chat's own Stop goes away once the host takes a project job over. While the host says this
      // window's open chat has a job running, the composer's send button shows as Open WebUI's own Stop
      // (its classes and icon, in the same place); no composer, no Stop (the founder, 2026-11-05: the
      // floating red pill was detached from the composer and styled outside the theme).
      (function() {
        let button = null, chat = null, stopping = null, failed = null, misses = 0, polling = null;
        // The note: its element, the chat it speaks of, and the chat whose stop the host accepted.
        let note = null, noteChat = null, accepted = null;
        const say = function(text, target, kind) {
          noteChat = text ? target : null;
          const box = document.getElementById('message-input-container');
          if (!text) { if (note) note.style.display = 'none'; return; }
          if (!box) return;
          if (!note) {
            note = document.createElement('div');
            note.id = 'earendel-arc-stop-note';
            note.setAttribute('role', 'status');
            note.setAttribute('aria-live', 'polite');
          }
          // Open WebUI may draw the composer again: the note follows it, set only when it changes so
          // the page's observer below does not see a mutation at every call.
          if (note.nextElementSibling !== box) box.insertAdjacentElement('beforebegin', note);
          const look = 'text-xs px-3 pb-1 ' + (kind === 'error' ? 'text-red-600 dark:text-red-400' : 'text-gray-500 dark:text-gray-400');
          if (note.className !== look) note.className = look;
          if (note.textContent !== text) note.textContent = text;
          note.style.display = '';
        };
        const fade = function(target, text) {
          setTimeout(function() { if (noteChat === target && note && note.textContent === text) say('', null); }, 8000);
        };
        const login = function() {
          return {'Authorization': 'Bearer ' + (localStorage.getItem('token') || ''), 'X-Earendel-Window': '\(windowSessionID)'};
        };
        const openChat = function() {
          const match = location.pathname.match(/^\\/c\\/([0-9A-Za-z-]{1,64})$/);
          return match ? match[1] : null;
        };
        let jobs = [];
        const visibleJob = function() {
          const message = visibleResponse();
          return message && jobs.find(job => job.chat === openChat() && job.message === message);
        };
        const make = function() {
          const made = document.createElement('button');
          made.id = 'earendel-arc-stop';
          made.type = 'button';
          made.className = 'bg-white hover:bg-gray-100 text-gray-800 dark:bg-gray-700 dark:text-white dark:hover:bg-gray-800 transition rounded-full p-[0.3125rem] self-center';
          made.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" class="size-5" aria-hidden="true">' +
            '<path fill-rule="evenodd" d="M2.25 12c0-5.385 4.365-9.75 9.75-9.75s9.75 4.365 9.75 9.75-4.365 9.75-9.75 9.75S2.25 17.385 2.25 12zm6-2.438c0-.724.588-1.312 1.313-1.312h4.874c.725 0 1.313.588 1.313 1.313v4.874c0 .725-.588 1.313-1.313 1.313H9.564a1.312 1.312 0 01-1.313-1.313V9.564z" clip-rule="evenodd"/></svg>';
          made.addEventListener('click', function(event) {
            event.preventDefault();
            // Per chat: a Stop still pending in another chat never silences this one (d3769b0d).
            if (!chat || stopping === chat) return;
            const job = visibleJob();
            if (job) window.earendelStopChat(chat, job.task);
          });
          return made;
        };
        window.earendelStopChat = function(target, task) {
          const path = task ? '/api/tasks/stop/' + encodeURIComponent(task) : '/api/tasks/chat/' + encodeURIComponent(target) + '/stop';
          const request = () => window.fetch(path, {method: 'POST', signal: AbortSignal.timeout(15000), headers: {
            'Authorization': 'Bearer ' + (localStorage.getItem('token') || ''), 'Content-Type': 'application/json',
            'X-Earendel-Stop-Response': task ? '' : '*'
          }, body: '{}'});
          if (target !== openChat()) return request().then(r => r.status).catch(() => 0);
          if (stopping === target) return Promise.resolve(409);
          stopping = target;
          failed = null;
          accepted = null;
          say('\(jsString(stoppingLabel))', target);
          show(true);
          // Refused or unanswered: the note says why and what to do, the button can be pressed again.
          const refused = function(reason) {
            failed = target;
            say('\(jsString(stopFailedNote))'.replace('{reason}', reason), target, 'error');
            if (chat === target) show(true);
            setTimeout(function() { if (failed === target) { failed = null; if (chat === target) show(true); } }, 8000);
          };
          return request().then(r => {
            if (!r.ok && stopping === target) stopping = null;
            if (r.ok) {
              accepted = target;
              // Accepted, and the job still runs a while later: say so, and let it be pressed again.
              setTimeout(function() {
                if (stopping === target && chat === target) {
                  stopping = null;
                  say('\(jsString(stopNotYet))', target);
                  show(true);
                }
              }, 15000);
              return r.status;
            }
            // The host's own sentence when it gives one (403: the job belongs to another window).
            return Promise.resolve().then(() => r.json()).catch(() => null).then(body => {
              const detail = body && typeof body.detail === 'string' && body.detail.trim() ? body.detail.trim() : '';
              refused(detail || (r.status === 503 ? '\(jsString(stopUnconfirmed))'
                : '\(jsString(stopRefusedStatus))'.replace('{status}', String(r.status))));
              return r.status;
            });
          }).catch(() => { if (stopping === target) stopping = null; refused('\(jsString(stopUnanswered))'); return 0; })
            .finally(() => setTimeout(poll, 500));
        };
        // Where the Stop goes: Open WebUI's send button or, with nothing typed, the voice-mode button
        // it shows in the same place (MessageInput.svelte, 0.11.4). Wiped install a04c2a1c: with an
        // empty composer there was no #send-message-button, so a running job had no Stop in the chat.
        let hidden = null;
        const anchor = function() {
          const send = document.getElementById('send-message-button');
          if (send) return send;
          const box = document.getElementById('message-input-container');
          if (!box) return null;
          const round = Array.prototype.filter.call(box.querySelectorAll('button'), function(b) {
            return b.id !== 'earendel-arc-stop' && b.id !== 'voice-input-button' && String(b.className).indexOf('rounded-full') >= 0;
          });
          return round.length ? round[round.length - 1] : null;
        };
        const show = function(visible) {
          const send = anchor();
          if (hidden && hidden !== send) { hidden.style.display = ''; hidden = null; }
          if (!send) {
            if (button && button.parentElement) button.remove();
            return;
          }
          // Open WebUI may draw the composer again: the Stop follows its send button.
          if (visible && (!button || button.previousElementSibling !== send)) {
            button = button || make();
            send.insertAdjacentElement('afterend', button);
          }
          send.style.display = visible ? 'none' : '';
          hidden = visible ? send : null;
          if (!button) return;
          button.style.display = visible ? '' : 'none';
          button.disabled = stopping !== null && stopping === chat;
          const label = button.disabled ? '\(jsString(stoppingLabel))'
            : failed !== null && failed === chat ? '\(jsString(stopFailedLabel))' : '\(jsString(stopLabel))';
          button.setAttribute('aria-label', label);
          button.title = label;
        };
        const poll = function() {
          const id = openChat();
          if (noteChat !== null && noteChat !== id) say('', null);
          if (!id) { polling = null; chat = null; show(false); return; }
          if (polling && polling.id === id) return;
          const probe = {id};
          polling = probe;
          // One slow or failed answer keeps what the window last knew; three in a row, or another
          // chat open, and no Stop is offered for a job the window cannot see.
          originalFetch('/earendel/running', {headers: login(), signal: AbortSignal.timeout(5000)})
            .then(r => { if (!r.ok) throw new Error('running ' + r.status); return r.json(); })
            .then(v => {
              if (polling !== probe || openChat() !== id) return;
              misses = 0;
              if (noteChat === id && note?.textContent === '\(jsString(statusUnanswered))') say('', null);
              jobs = Array.isArray(v.jobs) ? v.jobs : [];
              const running = !!visibleJob();
              chat = running ? id : null;
              if (stopping !== null && stopping !== id) stopping = null;
              if (!running && accepted === id) {
                accepted = null;
                say('\(jsString(stoppedLabel))', id);
                fade(id, '\(jsString(stoppedLabel))');
              } else if (!running && noteChat === id) {
                say('', null);
              }
              if (!running && stopping === id) stopping = null;
              show(running);
            })
            .catch(() => {
              if (polling !== probe || openChat() !== id) return;
              misses += 1;
              if (misses >= 3 && chat === id) say('\(jsString(statusUnanswered))', id, 'error');
              if (misses >= 3 || chat !== id) { chat = null; show(false); }
            }).finally(() => { if (polling === probe) polling = null; });
        };
        setInterval(poll, 2000);
        // Typing swaps the voice-mode button for send (and back): the Stop follows at once, not at the next poll.
        // A composer drawn again takes the note along (say() moves it only when it is not in place).
        new MutationObserver(function() {
          if (chat) show(!!visibleJob());
          if (noteChat !== null && note && note.style.display !== 'none') say(note.textContent, noteChat, note.className.indexOf('text-red') >= 0 ? 'error' : '');
        }).observe(document.documentElement, {childList: true, subtree: true});
      })();
      \(tokenLine)
      localStorage.setItem('locale', '\(preferredLocale())');
      window.__earendelEN = \(L10n.loaderTableJSON());
    })();
    """
    return WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true)
}

private func jsString(_ value: String) -> String {
    value
        .replacingOccurrences(of: "\\", with: "\\\\")
        .replacingOccurrences(of: "'", with: "\\'")
        .replacingOccurrences(of: "\n", with: "")
}

/// The chat's session for the app: the sign-in with .env's first-run password, else (the chat
/// refused it: the password was changed in the chat) the session of .env's account made from this
/// Mac's own files (`earendel-setup session-token`, host/crates/setup/src/session.rs), once the chat
/// accepts it. Nil for the chat in Docker with a changed password: startTokenRecovery then takes the
/// session the person makes on the chat's page.
private func localSession() async -> LocalSession? {
    if let signed = await signedInSession() { return signed }
    guard localAccount() != nil, let made = runBundled("earendel-setup", ["session-token"]), made.0 == 0 else { return nil }
    let token = made.1.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !token.isEmpty, !token.contains("\n"), await sessionWorks(token) else { return nil }
    await keepSessionCookie(token)
    return LocalSession(token: token, locale: preferredLocale())
}

/// The chat answers `GET /api/v1/auths/` with this session.
private func sessionWorks(_ token: String) async -> Bool {
    var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/api/v1/auths/")!)
    request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
    request.timeoutInterval = 10
    guard let (_, response) = try? await URLSession.shared.data(for: request) else { return false }
    return (response as? HTTPURLResponse)?.statusCode == 200
}

/// The session as the chat's own cookie, so the page opens signed in.
private func keepSessionCookie(_ token: String) async {
    if let cookie = HTTPCookie(properties: [
        .domain: "127.0.0.1",
        .path: "/",
        .name: "token",
        .value: token,
        .expires: Date().addingTimeInterval(60 * 60 * 24 * 28),
    ]) {
        await WKWebsiteDataStore.default().httpCookieStore.setCookie(cookie)
    }
}

private func signedInSession() async -> LocalSession? {
    guard let account = localAccount() else { return nil }
    var request = URLRequest(url: URL(string: "http://127.0.0.1:47321/api/v1/auths/signin")!)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try? JSONSerialization.data(withJSONObject: [
        "email": account.email,
        "password": account.password,
    ])
    do {
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200,
              let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let token = json["token"] as? String,
              !token.isEmpty
        else { return nil }
        await keepSessionCookie(token)
        return LocalSession(token: token, locale: preferredLocale())
    } catch {
        return nil
    }
}

private struct LocalAccount {
    var email: String
    var password: String
}

private func localAccount() -> LocalAccount? {
    var roots: [String] = []
    if let env = ProcessInfo.processInfo.environment["EARENDEL_ROOT"], !env.isEmpty {
        roots.append(env)
    }
    let support = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/Earendel")
    // The chat runs inside the app and keeps its account in Application Support; Docker is never
    // asked (the chat in Docker left on 2026-11-29).
    roots.append(support.path)
    for root in roots {
        let values = envFile(URL(fileURLWithPath: root).appendingPathComponent(".env"))
        if let email = values["WEBUI_ADMIN_EMAIL"], let password = values["WEBUI_ADMIN_PASSWORD"],
           !email.isEmpty, !password.isEmpty {
            return LocalAccount(email: email, password: password)
        }
    }
    return nil
}

private func envFile(_ url: URL) -> [String: String] {
    guard let text = try? String(contentsOf: url, encoding: .utf8) else { return [:] }
    var values: [String: String] = [:]
    for line in text.split(whereSeparator: \.isNewline) {
        let row = String(line)
        if row.isEmpty || row.hasPrefix("#") || !row.contains("=") { continue }
        let parts = row.split(separator: "=", maxSplits: 1).map(String.init)
        values[parts[0]] = parts.count > 1 ? parts[1] : ""
    }
    return values
}

private func latestBackup() -> String? {
    let folder = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/Earendel/backups")
    let files = (try? FileManager.default.contentsOfDirectory(
        at: folder,
        includingPropertiesForKeys: [.contentModificationDateKey]
    )) ?? []
    return files
        .filter { $0.pathExtension == "earendel-backup" || $0.pathExtension == "gpg" }
        .max { left, right in
            let leftDate = (try? left.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let rightDate = (try? right.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return leftDate < rightDate
        }?
        .lastPathComponent
}

/// What the copy leaves out on purpose, one line per kind, as native_backup.rs `left_out_lines` says
/// it (tests/test_backup_line.py keeps the two the same).
private func backupLeftOut() -> [String] {
    [
        L("i modelli e gli strumenti scaricati: si scaricano di nuovo"),
        L("la chiave della copia, backup.key: tienila a parte, senza di lei la copia non si apre su un altro Mac"),
        L("le chiavi e gli accessi di questo Mac (l'accesso a ChatGPT, le app approvate): si rifanno"),
        L("i registri e le diagnosi"),
        L("cache e file che Earendel rifà a ogni avvio"),
        L("la vecchia chat in Docker, che l'avvio porta nella chat"),
    ]
}

private func backupsFolder() -> URL {
    FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Earendel/backups")
}

/// A program of the app's bundle (`earendel-setup`) with `arguments`: exit status and everything it
/// wrote; nil when it is missing.
private func runBundled(_ tool: String, _ arguments: [String]) -> (Int32, String)? {
    guard let resources = Bundle.main.resourceURL else { return nil }
    let setup = resources.appendingPathComponent(tool)
    guard FileManager.default.isExecutableFile(atPath: setup.path) else { return nil }
    let process = Process()
    process.executableURL = setup
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    do { try process.run() } catch { return nil }
    let output = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return (process.terminationStatus, String(data: output, encoding: .utf8) ?? "")
}

// The copy is made by earendel-setup (host/crates/setup/src/native_backup.rs): the chat's SQLite and
// Chroma files, the projects, Arc's memory and the settings, AES-256-GCM, no Docker and no gpg.
private func runBackup() -> (title: String, detail: String) {
    guard let (status, text) = runBundled("earendel-setup", ["backup", "native"]) else {
        return (L("Manca il programma della copia."), "")
    }
    return backupSummary(status: status, output: text)
}

/// `earendel-setup backup restore ARCHIVE [KEYFILE]` (native_backup.rs `restore`).
private func runRestore(archive: URL, key: URL?) -> (Int32, String) {
    runBundled("earendel-setup", ["backup", "restore", archive.path] + (key.map { [$0.path] } ?? [])) ?? (1, L("Manca il programma della copia."))
}

private func isChat(_ url: URL) -> Bool {
    isLocalChat(host: url.host, port: url.port)
}

private func isPreviewFileURL(_ url: URL) -> Bool {
    chatNavigationDecision(
        scheme: url.scheme,
        host: url.host,
        port: url.port,
        mainFrame: true,
        userActivated: true,
        wantsDownload: false,
        path: url.path,
        query: url.query
    ) == .preview
}

private func uniqueURL(in folder: URL, name: String) -> URL {
    let first = folder.appendingPathComponent(name)
    if !FileManager.default.fileExists(atPath: first.path) {
        return first
    }
    let stem = (name as NSString).deletingPathExtension
    let ext = (name as NSString).pathExtension
    var index = 2
    while true {
        let candidate = ext.isEmpty ? "\(stem) \(index)" : "\(stem) \(index).\(ext)"
        let url = folder.appendingPathComponent(candidate)
        if !FileManager.default.fileExists(atPath: url.path) {
            return url
        }
        index += 1
    }
}

private func exportRuntimeArchive(to destination: URL) -> Bool {
    guard let resources = Bundle.main.resourceURL else { return false }
    let process = Process()
    process.executableURL = resources.appendingPathComponent("earendel-host")
    process.arguments = ["diagnostics", "export", "--destination", destination.path]
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    do { try process.run() } catch { return false }
    process.waitUntilExit()
    return process.terminationStatus == 0
}

// MARK: - Routines (RoutinesView.swift)

extension ChatWindow {
    fileprivate func startRoutines(token: String) {
        routines.client.token = token
        routines.loadProjects = { done in loadRoutineProjects(token: token, done: done) }
        routineRunner.makeWebView = { [weak self] in self?.makeRoutineWebView(token: token) }
        routineRunner.onStarted = { [weak self] in
            self?.refreshSessions()
            self?.routines.reload()
        }
        routineRunner.start(token: token)
        // The page opened before the sign-in reached it asks again now.
        if routines.view.superview != nil && !routines.view.isHiddenOrHasHiddenAncestor { routines.reload() }
    }

    /// The page takes the chat's place (same edges, from the window's top: no grey bar).
    fileprivate func showRoutines() {
        guard let chat = webView else { return }
        let page = routines.view
        attachRoutinesPage(page, root: root, over: chat)
        page.isHidden = false
        routines.reload()
    }

    /// A web view with the window's own page scripts (login, window id), unseen behind the chat:
    /// the run's chat opens there and the person's open chat stays as it is.
    fileprivate func makeRoutineWebView(token: String) -> WKWebView? {
        guard !token.isEmpty else { return nil }
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        configuration.userContentController.addUserScript(startupScript(session: LocalSession(token: token, locale: preferredLocale())))
        configuration.userContentController.addUserScript(workspaceScript())
        // The run's chat from its completion request, not from the address (set only after the answer).
        configuration.userContentController.addUserScript(WKUserScript(source: RoutineRunner.chatScript, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        configuration.userContentController.add(routineRunner, name: RoutineRunner.chatMessage)
        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 900, height: 700), configuration: configuration)
        view.alphaValue = 0
        view.setAccessibilityElement(false)
        root.addSubview(view, positioned: .below, relativeTo: nil)
        return view
    }
}

/// The person's projects for the Routine editor, from the same list as Progetti.
private func loadRoutineProjects(token: String, done: @escaping ([(id: String, name: String)]) -> Void) {
    loadProjectRows(token: token, choicesOnly: false) { done($0 ?? []) }
}

private func loadProjectRows(token: String, choicesOnly: Bool, done: @escaping ([(id: String, name: String)]?) -> Void) {
    guard !token.isEmpty, let key = earendelNativeAccessKey() else { done(nil); return }
    let path = choicesOnly ? "/earendel/projects/choices" : "/earendel/projects"
    var request = URLRequest(url: URL(string: "http://127.0.0.1:47321" + path)!)
    request.timeoutInterval = 15
    request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
    request.setValue(windowSessionID, forHTTPHeaderField: "X-Earendel-Window")
    request.setValue(key, forHTTPHeaderField: "X-Earendel-Native")
    URLSession.shared.dataTask(with: request) { data, response, _ in
        let value = (response as? HTTPURLResponse)?.statusCode == 200
            ? data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } : nil
        let projects = (value?["projects"] as? [[String: Any]])?.compactMap { row -> (id: String, name: String)? in
            guard let id = row["project_id"] as? String else { return nil }
            return (id: id, name: row["name"] as? String ?? id)
        }
        DispatchQueue.main.async { done(projects) }
    }.resume()
}

// MARK: - Quick Entry (QuickEntry.swift)

extension ChatWindow {
    /// The global shortcut opens the panel; the panel lists the sidebar's sessions and sends here.
    func startQuickEntry() {
        quickEntry.recent = { [weak self] in
            (self?.sidebar.rows ?? []).map { (id: $0.chatID, title: $0.title, updatedAt: $0.updatedAt) }
        }
        quickEntry.onSend = { [weak self] text, target, done in
            guard let self else { return done(.failed(L("La chat non è ancora pronta: riprova tra poco."))) }
            self.quickEntrySend(text, to: target, done: done)
        }
        if OnboardingStore.dictation() { QuickEntryDictation.attach(to: quickEntry) }
        QuickEntryHotKeyCenter.shared.action = { [weak self] in self?.quickEntry.toggle() }
        QuickEntryHotKeyCenter.shared.start()
    }

    /// The same path as a person in the chat: open the session (a new one like "+", a recent one like
    /// a sidebar row), then the page's own box and send button (QuickEntrySend.script).
    fileprivate func quickEntrySend(_ text: String, to target: QuickEntryTarget, done: @escaping (QuickEntrySendResult) -> Void) {
        guard let webView, setupProcess?.isRunning != true else {
            return done(.failed(L("La chat non è ancora pronta. Il testo è ancora qui: riprova tra poco.")))
        }
        if let refused = QuickEntrySendResult.unavailable(servicesAnswering: services.answering) { return done(refused) }
        // Sent only once the window is on the session: an unsaved file in Files asks first.
        let send = { [weak self] in
            webView.callAsyncJavaScript(QuickEntrySend.script, arguments: ["text": text, "chat": target.chatID ?? ""],
                                        in: nil, in: .page) { result in
                switch result {
                case .success(let answer): done(QuickEntrySendResult.from(answer, error: nil))
                case .failure(let error): done(QuickEntrySendResult.from(nil, error: error))
                }
                self?.refreshSessions()
            }
        }
        let stay = { done(.failed(L("Sei rimasto nella sessione aperta per il file non salvato: il testo è ancora qui."))) }
        switch target {
        case .new: openNewSession(stay: stay, then: send)
        case .chat: switchChat(to: target.path, stay: stay, then: send)
        }
    }
}

// MARK: - La presentazione (Onboarding.swift, OnboardingView.swift)

extension ChatWindow {
    /// The presentation's writer to Memoria, through the host.
    func onboardingMemory(_ store: OnboardingStore = .app()) -> OnboardingMemory {
        OnboardingMemory(store: store) { [weak self] method, path, body, done in
            guard let self else { return done(0, nil) }
            if let body { self.client.send(method, path, body: body, completion: done) } else { self.client.request(method, path, completion: done) }
        }
    }

    /// Over the chat, under the window's title bar; the sidebar stays. The chat may still be loading
    /// behind it: nothing here needs the page or a model.
    func startOnboarding() {
        window.makeKeyAndOrderFront(nil)
        guard let chat = webView, onboarding == nil else { return }
        let store = OnboardingStore.app()
        let memory = onboardingMemory(store)
        let voice = Bundle.main.resourceURL.map { FileManager.default.fileExists(atPath: $0.appendingPathComponent("voice/voice.json").path) } ?? false
        let view = OnboardingView(look: .app(), store: store, memory: memory, voice: voice)
        view.translatesAutoresizingMaskIntoConstraints = false
        view.onLanguage = { [weak self] locale in
            self?.webView?.evaluateJavaScript("localStorage.setItem('locale', '\(jsString(locale))'); location.reload();")
        }
        view.onVoice = { [weak self] on in self?.applyVoice(on) }
        // The chat account was named from macOS at the first start: the name written here renames
        // it (Open WebUI's profile route wants the picture too, so the saved one is sent back).
        view.onName = { [weak self] name in
            guard let self else { return }
            self.client.request("GET", "/api/v1/auths/") { [weak self] code, profile in
                guard let self, code == 200, let profile, (profile["name"] as? String) != name else { return }
                let body: [String: Any] = ["name": name, "profile_image_url": profile["profile_image_url"] as? String ?? "/user.png"]
                self.client.send("POST", "/api/v1/auths/update/profile", body: body) { _, _ in }
            }
        }
        view.onLayout = { [weak self] in self?.applyLayoutPreset() }
        // The host's list also looks for installed desktop apps (Blender…): asked only after the
        // person's answer, and their rows shown only after a yes.
        view.loadConnectors = { [weak self] desktop, done in
            guard let self else { return done(nil) }
            self.client.request("GET", "/earendel/connectors") { code, value in
                guard code == 200, var value else { return done(nil) }
                if !desktop { value["connectors"] = (value["connectors"] as? [[String: Any]] ?? []).filter { $0["kind"] as? String != "desktop" } }
                done(ConnectorsListing(value)?.connectors)
            }
        }
        // The existing flow, whole: the Connettori page over the presentation; back returns to it.
        onboardingConnectors.token = { [weak self] in self?.client.token ?? "" }
        onboardingConnectors.view.onClose = { [weak self] in
            self?.onboardingConnectors.hide()
            self?.onboarding?.reloadConnectors()
        }
        view.openConnector = { [weak self, weak view] id in
            guard let self, let view else { return }
            self.onboardingConnectors.show(over: view, focus: id)
        }
        view.onClose = { [weak self] in
            guard let self, let view = self.onboarding else { return }
            self.onboardingConnectors.hide()
            if let guardMonitor = self.onboardingGuard { NSEvent.removeMonitor(guardMonitor) }
            self.onboardingGuard = nil
            view.uncover(chat)
            self.onboarding = nil
            self.window.makeFirstResponder(self.webView)
        }
        // final25 live: a click went through to the chat. The chat is hidden under the presentation,
        // and any click, scroll or key still meant for it is dropped here.
        view.cover(chat, in: root)
        onboarding = view
        onboardingGuard = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseUp, .rightMouseDown, .otherMouseDown, .scrollWheel, .keyDown, .keyUp]) { [weak self, weak view] event in
            guard let self, let view, event.window === self.window else { return event }
            return view.swallows(event, chat: chat) ? nil : event
        }
    }

    /// A layout from la presentazione or Aspetto › Finestra, already saved: the columns, the panel.
    fileprivate func applyLayoutPreset() {
        if bottomShown { closeTerminalTab() }
        if prefs.rightColumnOpen { openPanel(panelTabs.selected ?? .files) }
        applyLayout(animated: true)
        refreshSessions()
        if prefs.rightColumnOpen { pushProjectFiles() }
    }

    /// Voice yes or no: Open WebUI reads the answers aloud (`ui.responseAutoPlayback` in the
    /// person's settings, its own route) and Quick Entry shows its microphone. The page reloads
    /// once so the open chat follows.
    fileprivate func applyVoice(_ on: Bool) {
        if on { QuickEntryDictation.attach(to: quickEntry) } else { quickEntry.dictate = nil }
        client.request("GET", "/api/v1/users/user/settings") { [weak self] code, saved in
            guard let self, code == 200 else { return }
            var settings = saved ?? [:]
            var ui = settings["ui"] as? [String: Any] ?? [:]
            guard (ui["responseAutoPlayback"] as? Bool ?? false) != on else { return }
            ui["responseAutoPlayback"] = on
            settings["ui"] = ui
            self.client.send("POST", "/api/v1/users/user/settings/update", body: settings) { [weak self] code, _ in
                if code == 200 { self?.webView?.reload() }
            }
        }
    }
}

/// The last failure sentence a preparation printed, read on the main queue after it ended.
private final class PreparationFailure {
    var text: String?
}

/// The line over the chat when the services behind it stop (audit 2026-11-29): what happened, a
/// spinner while Earendel works on it, and a button when the person can do something.
final class ServiceBanner: NSView {
    private let label = NSTextField(wrappingLabelWithString: "")
    private let spinner = NSProgressIndicator()
    let button = NSButton(title: "", target: nil, action: nil)

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.cornerRadius = 10
        layer?.borderWidth = 1
        label.font = .systemFont(ofSize: 13)
        label.textColor = .labelColor
        label.maximumNumberOfLines = 3
        spinner.style = .spinning
        spinner.controlSize = .small
        button.bezelStyle = .rounded
        let line = NSStackView(views: [spinner, label, button])
        line.spacing = 10
        line.alignment = .centerY
        line.edgeInsets = NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14)
        line.translatesAutoresizingMaskIntoConstraints = false
        addSubview(line)
        NSLayoutConstraint.activate([
            line.leadingAnchor.constraint(equalTo: leadingAnchor), line.trailingAnchor.constraint(equalTo: trailingAnchor),
            line.topAnchor.constraint(equalTo: topAnchor), line.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        setAccessibilityRole(.group)
        isHidden = true
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
        layer?.borderColor = NSColor.systemOrange.cgColor
    }

    /// `action` names the button (nil hides it); `busy` turns the spinner.
    func show(_ text: String, action: String?, busy: Bool = false) {
        label.stringValue = text
        setAccessibilityLabel(text)
        button.title = action ?? ""
        button.isHidden = action == nil
        spinner.isHidden = !busy
        if busy { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
        if isHidden { NSAccessibility.post(element: self, notification: .announcementRequested, userInfo: [.announcement: text]) }
        isHidden = false
    }

    func hide() {
        spinner.stopAnimation(nil)
        isHidden = true
    }
}
