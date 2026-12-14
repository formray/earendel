// Loads a chat URL in the system's WKWebView (the engine the Tauri shell uses) at WK_W × WK_H (default 1000 × 600),
// marks the page as the shell does, runs the probe script (argv[2]) and prints what it returns. Off screen: no clicks
// reach the Mac, the probe sends its own pointer events inside the page.
//   swiftc -O -o wk-menus main.swift && WK_W=1000 WK_H=600 ./wk-menus "$(earendel-host chat open)" probe.js
import AppKit
import WebKit

let url = URL(string: CommandLine.arguments[1])!
let probe = try! String(contentsOfFile: CommandLine.arguments[2], encoding: .utf8)
let W = Double(ProcessInfo.processInfo.environment["WK_W"] ?? "1000")!; let H = Double(ProcessInfo.processInfo.environment["WK_H"] ?? "600")!
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Runner: NSObject, WKNavigationDelegate {
  let web: WKWebView
  let window: NSWindow
  init(url: URL) {
    let config = WKWebViewConfiguration()
    config.userContentController.addUserScript(WKUserScript(source: "document.documentElement.dataset.shell = 'tauri';", injectionTime: .atDocumentStart, forMainFrameOnly: true))
    web = WKWebView(frame: NSRect(x: 0, y: 0, width: W, height: H), configuration: config)
    window = NSWindow(contentRect: NSRect(x: -4000, y: -4000, width: W, height: H), styleMask: [.borderless], backing: .buffered, defer: false)
    super.init()
    window.contentView = web
    window.orderFrontRegardless()
    web.navigationDelegate = self
    web.load(URLRequest(url: url))
    DispatchQueue.main.asyncAfter(deadline: .now() + 8) { if !self.started { print("no didFinish; running"); self.run() } }
  }
  var started = false
  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 3) { self.run() }
  }
  func run() {
    if started { return }
    started = true
    print("url now: \(web.url?.path ?? "-")")
    web.callAsyncJavaScript(probe, arguments: [:], in: nil, in: .page) { result in
      switch result {
      case .success(let v): print(v ?? "nil")
      case .failure(let e): print("error: \(e)")
      }
      exit(0)
    }
  }
}
let runner = Runner(url: url)
DispatchQueue.main.asyncAfter(deadline: .now() + 120) { print("timeout"); exit(2) }
app.run()
