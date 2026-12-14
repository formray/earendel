// The title bar in the Mac's own WebKit, the engine the Tauri shell draws with (Playwright's WebKit does not show this):
// the sidebar is hidden and shown twice, and each time the top bar must leave the traffic lights their inset and the
// sidebar's buttons must stay inside it (Giuseppe, 2026-12-04: with Reduce motion on, the header kept its old padding
// and the title sat on the traffic lights; at 125% the sidebar's buttons sat on the title). Off-screen; it toggles the sidebar through its own buttons.
//   swiftc -O -o /tmp/wk-titlebar dev/wk-titlebar.swift && /tmp/wk-titlebar "$(earendel-host chat open)"
// Prints one line per check and exits 1 when one fails. The page is marked as the shell marks it (data-shell).
import AppKit
import WebKit

let url = URL(string: CommandLine.arguments[1])!
let probe = #"""
const wait = () => new Promise((d) => setTimeout(d, 400));
const bar = () => document.querySelector("header[data-tauri-drag-region]");
const button = (name) => [...document.querySelectorAll("button")].find((b) => b.getAttribute("aria-label") === name);
const lines = [];
let failed = 0;
const check = (ok, what) => { if (!ok) failed++; lines.push(`${ok ? "ok  " : "FAIL"} ${what}`); };
const look = (step) => {
  const header = bar();
  const pad = parseFloat(getComputedStyle(header).paddingLeft);
  const nav = document.querySelector('nav[aria-label="Chats"]');
  // The sidebar stays mounted while hidden (it slides): hidden is when its Show button is there.
  if (!button("Show the sidebar")) {
    const head = nav.querySelector("[data-tauri-drag-region]");
    const right = Math.max(...[...head.querySelectorAll("button")].map((b) => b.getBoundingClientRect().right));
    check(pad === 12 && right <= nav.getBoundingClientRect().right + 0.5, `${step}, sidebar shown: top bar padding ${pad}, sidebar's buttons end at ${right.toFixed(1)} of ${nav.getBoundingClientRect().right.toFixed(1)}`);
  } else {
    check(pad > 12, `${step}, sidebar hidden: top bar padding ${pad} (the traffic lights' inset plus 12)`);
  }
};
await new Promise((d) => setTimeout(d, 2500)); // the person's look and widths arrive after the first paint
// With Reduce motion on, as Giuseppe has it: its rule once turned every change into a transition WebKit never finished.
document.documentElement.dataset.reduceMotion = "true";
look("start");
for (let i = 1; i <= 2; i++) {
  for (const name of ["Hide the sidebar", "Show the sidebar"]) {
    const b = button(name);
    if (!b) continue;
    b.click();
    await wait();
    look(`${name.split(" ")[0].toLowerCase()} ${i}`);
  }
}
return JSON.stringify({ text: lines.join("\n"), failed });
"""#
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Runner: NSObject, WKNavigationDelegate {
  let web: WKWebView
  let window: NSWindow
  init(url: URL) {
    let config = WKWebViewConfiguration()
    config.userContentController.addUserScript(WKUserScript(source: "document.documentElement.dataset.shell = 'tauri';", injectionTime: .atDocumentStart, forMainFrameOnly: true))
    web = WKWebView(frame: NSRect(x: 0, y: 0, width: 1661, height: 1050), configuration: config)
    window = NSWindow(contentRect: NSRect(x: -4000, y: -4000, width: 1661, height: 1050), styleMask: [.borderless], backing: .buffered, defer: false)
    super.init()
    window.contentView = web
    window.orderFrontRegardless()
    web.navigationDelegate = self
    web.load(URLRequest(url: url))
    DispatchQueue.main.asyncAfter(deadline: .now() + 8) { self.run() }
  }
  var started = false
  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 3) { self.run() }
  }
  func run() {
    if started { return }
    started = true
        web.callAsyncJavaScript(probe, arguments: [:], in: nil, in: .page) { result in
      switch result {
      case .success(let v):
        let r = try! JSONSerialization.jsonObject(with: Data((v as! String).utf8)) as! [String: Any]
        print(r["text"] as! String)
        exit((r["failed"] as! Int) == 0 ? 0 : 1)
      case .failure(let e):
        print("error: \(e)")
        exit(1)
      }
    }
  }
}
let runner = Runner(url: url)
DispatchQueue.main.asyncAfter(deadline: .now() + 60) { print("timeout"); exit(2) }
app.run()
