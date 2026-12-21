// Input geometry is supplied by the resolved control or the page reader. This
// click-through indicator never moves the system pointer or scrolls the page.
import AppKit
import CoreGraphics

private enum Action: String, Decodable { case read, click, type }
private enum Edge: String { case above = "↑", below = "↓", left = "←", right = "→" }

private struct Location: Equatable {
    let owner: CGWindowID
    let bounds: CGRect
    let point: CGPoint
    let screen: CGRect
    let hint: Edge?
}

// Quartz and AX use a global top-left origin in points. Browser actions are in
// CSS pixels relative to the app-mode content area, which fills the width and
// ends at the lower window edge. Scaling from width also handles page zoom.
private struct Target: Decodable {
    let pid: Int32
    let window_id: CGWindowID?
    let viewport: [Double]?
    let browser_frame: [Double]?
    let x, y, width, height: Double
    let action: Action

    private func geometry(in window: CGRect) -> (content: CGRect, target: CGRect)? {
        guard let viewport else { return (window, CGRect(x: x, y: y, width: width, height: height)) }
        guard viewport.count == 2, viewport.allSatisfy({ $0.isFinite && $0 > 0 }) else { return nil }
        let scale = window.width / viewport[0]
        let extent = viewport[1] * scale
        // Discard implausible window/viewport pairs (resizing, wrong window,
        // device emulation). Allow a small rounding error in reported height.
        guard (0.2...5).contains(scale), (-2...200).contains(window.height - extent) else { return nil }
        let content = CGRect(x: window.minX, y: window.maxY - extent, width: window.width, height: extent)
        let target = CGRect(x: content.minX + x * scale, y: content.minY + y * scale,
                            width: width * scale, height: height * scale)
        return (content.intersection(window), target)
    }

    @MainActor private func owner() -> (CGWindowID, CGRect)? {
        guard pid > 1, (window_id == nil) != (viewport == nil),
              x.isFinite, y.isFinite, width > 0, height > 0,
              (x + width).isFinite, (y + height).isFinite else { return nil }
        let options: CGWindowListOption
        if let window_id {
            guard window_id != kCGNullWindowID else { return nil }
            options = .optionIncludingWindow
        } else {
            // No known window ID for the isolated browser. Never choose by title,
            // order or size, and never put a browser marker over another app.
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { return nil }
            options = [.optionOnScreenOnly, .excludeDesktopElements]
        }
        guard let rows = CGWindowListCopyWindowInfo(options, window_id ?? kCGNullWindowID) as? [[String: Any]]
        else { return nil }
        let candidates = rows.filter { row in
            guard row[kCGWindowOwnerPID as String] as? Int32 == pid,
                  row[kCGWindowIsOnscreen as String] as? Bool == true,
                  let id = row[kCGWindowNumber as String] as? CGWindowID, id != kCGNullWindowID
            else { return false }
            if let window_id { return id == window_id }
            // Chrome can add a small, same-level transient panel. A unique
            // match to the isolated page's exact desktop frame is required.
            guard row[kCGWindowLayer as String] as? Int == 0,
                  let frame = browser_frame, frame.count == 4,
                  frame.allSatisfy({ $0.isFinite }), frame[2] > 0, frame[3] > 0,
                  let b = row[kCGWindowBounds as String] as? [String: Double],
                  let x = b["X"], let y = b["Y"], let w = b["Width"], let h = b["Height"]
            else { return false }
            return zip(frame, [x, y, w, h]).allSatisfy { abs($0 - $1) <= 1 }
        }
        guard candidates.count == 1, let row = candidates.first,
              let id = row[kCGWindowNumber as String] as? CGWindowID,
              let b = row[kCGWindowBounds as String] as? [String: Double],
              let left = b["X"], let top = b["Y"], let w = b["Width"], let h = b["Height"], w > 0, h > 0
        else { return nil }
        return (id, CGRect(x: left, y: top, width: w, height: h))
    }

    @MainActor func resolve() -> Location? {
        guard let (id, bounds) = owner(), let (content, target) = geometry(in: bounds),
              let top = NSScreen.screens.first?.frame.maxY else { return nil }
        func flipped(_ rect: CGRect) -> CGRect {
            CGRect(x: rect.minX, y: top - rect.maxY, width: rect.width, height: rect.height)
        }
        let page = flipped(content)
        let item = flipped(target)
        let screens = NSScreen.screens.map(\.frame)
        let visible = page.intersection(item)
        if !visible.isEmpty {
            // A window can straddle monitors. Only point to the part of the
            // control that is on an actual screen.
            let parts = screens.map { ($0, visible.intersection($0)) }.filter { !$0.1.isEmpty }
            guard let (screen, area) = parts.max(by: { $0.1.width * $0.1.height < $1.1.width * $1.1.height })
            else { return nil }
            return Location(owner: id, bounds: bounds, point: CGPoint(x: area.midX, y: area.midY), screen: screen, hint: nil)
        }

        // A below-fold link has no on-screen control to point at. Show a
        // directional caption at the edge, never a dart on another control.
        let edge: Edge
        let point: CGPoint
        if item.maxY <= page.minY {
            edge = .below
            point = CGPoint(x: page.midX, y: page.minY + 19)
        } else if item.minY >= page.maxY {
            edge = .above
            point = CGPoint(x: page.midX, y: page.maxY - 19)
        } else {
            edge = item.maxX <= page.minX ? .left : .right
            point = CGPoint(x: edge == .left ? page.minX + 64 : page.maxX - 64, y: page.midY)
        }
        let caption = CGRect(x: point.x - 58, y: point.y - 13, width: 116, height: 26)
        guard page.contains(caption), let screen = screens.first(where: { $0.contains(caption) }) else { return nil }
        return Location(owner: id, bounds: bounds, point: point, screen: screen, hint: edge)
    }
}

private final class PointerPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

private final class Arrow: NSView {
    override var isFlipped: Bool { true }
    var horizontal: CGFloat = 1
    var vertical: CGFloat = 1
    var action = Action.click
    var hint: Edge?

    override func draw(_ dirtyRect: NSRect) {
        let tip = CGPoint(x: bounds.midX, y: bounds.midY)
        let ink = NSColor(srgbRed: 0.075, green: 0.075, blue: 0.16, alpha: 1)
        let typing = action == .type
        let accent = typing
            ? NSColor(srgbRed: 0.42, green: 0.95, blue: 0.82, alpha: 1)
            : NSColor(srgbRed: 0.76, green: 0.73, blue: 1, alpha: 1)
        let deep = typing
            ? NSColor(srgbRed: 0, green: 0.56, blue: 0.55, alpha: 1)
            : NSColor(srgbRed: 0.4, green: 0.32, blue: 0.97, alpha: 1)
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: tip.x + horizontal * x, y: tip.y + vertical * y)
        }
        if let hint {
            let italian = Locale.preferredLanguages.first?.hasPrefix("it") == true
            let status = italian ? "Fuori vista" : "Offscreen"
            let text = NSAttributedString(string: "Arc  \(hint.rawValue)  \(status)", attributes: [
                .font: NSFont.systemFont(ofSize: 11, weight: .semibold), .foregroundColor: NSColor.white
            ])
            let box = CGRect(x: tip.x - 57, y: tip.y - 12, width: 114, height: 24)
            let capsule = NSBezierPath(roundedRect: box, xRadius: 12, yRadius: 12)
            ink.setFill()
            capsule.fill()
            accent.setStroke()
            capsule.stroke()
            text.draw(at: CGPoint(x: tip.x - text.size().width / 2, y: tip.y - text.size().height / 2))
            return
        }
        if action == .read {
            // The eye marks an observed region, never a click or typing.
            let circle = NSBezierPath(ovalIn: CGRect(x: tip.x - 12, y: tip.y - 12, width: 24, height: 24))
            ink.setFill()
            circle.fill()
            accent.setStroke()
            circle.lineWidth = 1.5
            circle.stroke()
            let eye = NSBezierPath()
            eye.move(to: p(-8, 0))
            eye.curve(to: p(8, 0), controlPoint1: p(-3, -7), controlPoint2: p(3, -7))
            eye.curve(to: p(-8, 0), controlPoint1: p(3, 7), controlPoint2: p(-3, 7))
            eye.close()
            accent.setFill()
            eye.fill()
            ink.setFill()
            NSBezierPath(ovalIn: CGRect(x: tip.x - 3, y: tip.y - 3, width: 6, height: 6)).fill()
        } else {
            // A rounded paper dart. Keep its tip on the control in every screen corner.
            let dart = NSBezierPath()
            dart.move(to: p(0, 0))
            dart.curve(to: p(2, -0.1), controlPoint1: p(0.5, -0.6), controlPoint2: p(1.3, -0.5))
            dart.line(to: p(20, 10.4))
            dart.curve(to: p(19.5, 14), controlPoint1: p(21.9, 11.6), controlPoint2: p(21.5, 13.6))
            dart.line(to: p(11.9, 15.1))
            dart.curve(to: p(10.2, 16.2), controlPoint1: p(11.1, 15.2), controlPoint2: p(10.6, 15.6))
            dart.line(to: p(6.3, 22.1))
            dart.curve(to: p(2.8, 21.3), controlPoint1: p(5.2, 23.8), controlPoint2: p(3.1, 23.2))
            dart.line(to: p(-0.3, 1.8))
            dart.curve(to: p(0, 0), controlPoint1: p(-0.4, 1.1), controlPoint2: p(-0.4, 0.5))
            dart.close()
            dart.lineWidth = 1.5
            NSGraphicsContext.saveGraphicsState()
            let shadow = NSShadow()
            shadow.shadowBlurRadius = 3
            shadow.shadowOffset = NSSize(width: 0, height: -1.5)
            shadow.shadowColor = ink.withAlphaComponent(0.42)
            shadow.set()
            deep.setFill()
            dart.fill()
            NSGraphicsContext.restoreGraphicsState()
            NSGradient(starting: accent, ending: deep)?.draw(in: dart, angle: vertical * 70)
            let fold = NSBezierPath()
            fold.move(to: p(1.4, 2))
            fold.line(to: p(11, 14.6))
            fold.line(to: p(5, 21.1))
            fold.close()
            deep.withAlphaComponent(0.5).setFill()
            fold.fill()
            NSColor.white.setStroke()
            dart.stroke()
        }
        let box = CGRect(x: tip.x + (horizontal > 0 ? 13 : -45), y: tip.y + (vertical > 0 ? 17 : -34),
                         width: 32, height: 17)
        let badge = NSBezierPath(roundedRect: box, xRadius: 8.5, yRadius: 8.5)
        accent.setFill()
        badge.fill()
        badge.lineWidth = 0.8
        NSColor.white.withAlphaComponent(0.68).setStroke()
        badge.stroke()
        let label = NSAttributedString(string: "Arc", attributes: [
            .font: NSFont.systemFont(ofSize: 10.5, weight: .bold), .foregroundColor: ink
        ])
        label.draw(at: CGPoint(x: box.midX - label.size().width / 2, y: box.midY - label.size().height / 2))
    }
}

@MainActor
private final class Indicator: NSObject {
    private let arrow = Arrow(frame: NSRect(x: 0, y: 0, width: 128, height: 92))
    private let panel: PointerPanel
    private var timer: Timer?
    private var target: Target?
    private var location: Location?
    private var started = 0.0
    private var from = CGPoint.zero
    private var to = CGPoint.zero
    private var reduced = false
    private var pending: DispatchSemaphore?

    override init() {
        panel = PointerPanel(contentRect: arrow.bounds, styleMask: [.borderless, .nonactivatingPanel],
                             backing: .buffered, defer: false)
        super.init()
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
        panel.animationBehavior = .none
        panel.contentView = arrow
    }

    private func answer(_ result: String) {
        print(result)
        fflush(stdout)
        pending?.signal()
        pending = nil
    }

    private func hide() {
        timer?.invalidate()
        timer = nil
        target = nil
        location = nil
        panel.orderOut(nil)
        if pending != nil { answer("skipped") }
    }

    func show(_ line: String, done: DispatchSemaphore) {
        pending = done
        guard line.utf8.count <= 1024, let event = try? JSONDecoder().decode(Target.self, from: Data(line.utf8)),
              let next = event.resolve() else { hide(); return }
        let point = next.point
        timer?.invalidate()
        reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        arrow.horizontal = point.x > next.screen.maxX - 60 ? -1 : 1
        arrow.vertical = point.y < next.screen.minY + 42 ? -1 : 1
        arrow.action = event.action
        arrow.hint = next.hint
        arrow.needsDisplay = true
        to = CGPoint(x: point.x - arrow.bounds.midX, y: point.y - arrow.bounds.midY)
        if next.hint != nil {
            from = to
        } else if panel.isVisible, location?.owner == next.owner, location?.hint == nil, location?.screen == next.screen {
            from = panel.frame.origin
        } else {
            from = CGPoint(x: to.x + arrow.horizontal * 54, y: to.y - arrow.vertical * 36)
        }
        target = event
        location = next
        if reduced { from = to }
        panel.setFrameOrigin(from)
        panel.alphaValue = 1
        panel.orderFrontRegardless()
        started = ProcessInfo.processInfo.systemUptime
        timer = Timer.scheduledTimer(timeInterval: 1.0 / 60, target: self,
                                     selector: #selector(advance), userInfo: nil, repeats: true)
    }

    @objc private func advance() {
        let elapsed = ProcessInfo.processInfo.systemUptime - started
        if pending != nil {
            let t = min(1.0, elapsed / 0.34)
            let f = t * t * (3 - 2 * t)
            panel.setFrameOrigin(CGPoint(x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f))
            if elapsed >= 0.39 {
                // Recheck identity, bounds and visibility after motion. A changed
                // owner or a resized browser invalidates the resolved location.
                guard let location, target?.resolve() == location else { hide(); return }
                answer(location.hint == nil ? "ready" : "offscreen")
            }
        } else if elapsed >= 2.19 {
            hide()
        } else if !reduced && elapsed > 1.99 {
            panel.alphaValue = (2.19 - elapsed) / 0.2
        }
    }

    func finish() {
        hide()
        NSApp.terminate(nil)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
private let indicator = MainActor.assumeIsolated { Indicator() }
DispatchQueue.global(qos: .userInitiated).async {
    while let line = readLine() {
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.main.async { indicator.show(line, done: done) }
        done.wait()
    }
    DispatchQueue.main.async { indicator.finish() }
}
app.run()
