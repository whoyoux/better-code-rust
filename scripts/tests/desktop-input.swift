// Mouse, keys and screenshots for queue-desktop.cjs on macOS. Keys go to one
// process only.
// Needs the Accessibility and Screen Recording permissions of the terminal.
import AppKit

var pid: pid_t = 0

func window() -> (id: Int, bounds: CGRect)? {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    for info in all where (info[kCGWindowOwnerPID as String] as? pid_t) == pid {
        guard let id = info[kCGWindowNumber as String] as? Int,
              let dict = info[kCGWindowBounds as String] as? NSDictionary,
              let bounds = CGRect(dictionaryRepresentation: dict), bounds.height > 300 else { continue }
        return (id, bounds)
    }
    return nil
}

// macOS does not deliver clicks posted to a process to a GPUI window, so
// these use the real pointer. A click is refused unless the tested window is
// on top at that point, and the pointer goes back afterwards.
func mouse(_ x: Double, _ y: Double, click: Bool) -> Bool {
    guard let (_, b) = window() else { return false }
    let point = CGPoint(x: b.minX + x, y: y < 0 ? b.maxY + y : b.minY + y)
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    let top = all.first { info in
        guard info[kCGWindowLayer as String] as? Int == 0,
              let dict = info[kCGWindowBounds as String] as? NSDictionary,
              let bounds = CGRect(dictionaryRepresentation: dict) else { return false }
        return bounds.contains(point)
    }
    guard top?[kCGWindowOwnerPID as String] as? pid_t == pid else { return false }
    let before = CGEvent(source: nil)!.location
    for type in click ? [.mouseMoved, .leftMouseDown, .leftMouseUp] : [CGEventType.mouseMoved] {
        let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!
        event.setIntegerValueField(.mouseEventClickState, value: type == .mouseMoved ? 0 : 1)
        event.post(tap: .cghidEventTap)
        usleep(50_000)
    }
    if click { CGWarpMouseCursorPosition(before) }
    return true
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = [], _ text: String? = nil) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
        event.flags = flags
        if let text { event.keyboardSetUnicodeString(stringLength: text.utf16.count, unicodeString: Array(text.utf16)) }
        event.postToPid(pid)
        usleep(12_000)
    }
}

while let line = readLine() {
    let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
    let rest = parts.count > 1 ? parts[1] : ""
    let numbers = rest.split(separator: " ").compactMap { Double($0) }
    var ok = true
    switch parts[0] {
    case "pid": pid = pid_t(rest)!
    case "window": ok = window() != nil
    case "activate": ok = NSRunningApplication(processIdentifier: pid)?.activate() ?? false
    case "move": ok = mouse(numbers[0], numbers[1], click: false)
    case "click": ok = mouse(numbers[0], numbers[1], click: true)
    case "scroll": // X Y LINES, down when positive
        ok = mouse(numbers[0], numbers[1], click: false)
        if ok {
            CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: Int32(-numbers[2]), wheel2: 0, wheel3: 0)!
                .post(tap: .cghidEventTap)
            usleep(200_000)
        }
    case "escape": key(53)
    case "type": for c in rest { key(0, [], String(c)) }
    case "enter": key(36, [], "\r")
    case "all": key(0, .maskCommand, "a")
    case "close": key(12, .maskCommand, "q")
    case "shot":
        guard let (id, _) = window() else { ok = false; break }
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        p.arguments = ["-x", "-o", "-l", String(id), rest]
        try! p.run(); p.waitUntilExit()
        ok = p.terminationStatus == 0
    default: ok = false
    }
    print(ok ? "ok" : "no"); fflush(stdout)
}
