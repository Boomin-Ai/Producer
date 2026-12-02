import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func fail(_ reason: String) -> Never {
    FileHandle.standardError.write(Data((reason + "\n").utf8))
    exit(1)
}

guard CommandLine.arguments.count == 3, let pid = Int32(CommandLine.arguments[1]),
      let app = NSRunningApplication(processIdentifier: pid),
      app.bundleIdentifier == "ai.boomin.producer.chromium-dev" else {
    fail("Expected the running Chromium development bundle")
}
if CommandLine.arguments[2] == "windows" {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for item in windows where (item[kCGWindowLayer as String] as? Int) == 0 {
        print("On-screen window owner:", item[kCGWindowOwnerName as String] ?? "unknown",
              "pid:", item[kCGWindowOwnerPID as String] ?? "unknown",
              "bounds:", item[kCGWindowBounds as String] ?? "unknown")
    }
    exit(0)
}
if CommandLine.arguments[2] == "quit" {
    guard app.terminate() else { fail("Could not request normal studio termination") }
    exit(0)
}
guard CGPreflightPostEventAccess() else { fail("The runner does not permit native event posting") }
guard app.activate(options: [.activateIgnoringOtherApps]) else { fail("Could not activate studio") }
Thread.sleep(forTimeInterval: 0.4)
guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]],
      let window = windows.first(where: { ($0[kCGWindowOwnerPID as String] as? Int32) == pid && ($0[kCGWindowLayer as String] as? Int) == 0 }),
      let bounds = window[kCGWindowBounds as String] as? NSDictionary,
      let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary),
      let source = CGEventSource(stateID: .hidSystemState) else { fail("Unable to locate active studio window") }

// The browser viewport ends 6+8 points from the right window edge and
// 28+8 from the bottom. The fixture link is 92x44 with right/bottom 72/96.
let point = CommandLine.arguments[2] == "link"
    ? CGPoint(x: frame.maxX - 14 - 72 - 46, y: frame.maxY - 36 - 96 - 22)
    : CGPoint(x: frame.minX + frame.width * 0.76, y: frame.minY + frame.height * 0.56)
print("Native input target in studio window: \(point); window: \(frame)")
func click() {
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: source, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)!
        event.setIntegerValueField(.mouseEventClickState, value: 1)
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.12)
    }
}
func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
}
func button(_ label: String) -> AXUIElement? {
    let root = AXUIElementCreateApplication(pid)
    var pending = (attribute(root, kAXWindowsAttribute) as? [AXUIElement]) ?? []
    var visited = 0
    while let element = pending.popLast(), visited < 3000 {
        visited += 1
        if [kAXDescriptionAttribute, kAXTitleAttribute, kAXHelpAttribute].contains(where: {
            (attribute(element, $0) as? String) == label
        }) {
            if (attribute(element, kAXRoleAttribute) as? String) == kAXButtonRole { return element }
        }
        pending += (attribute(element, kAXChildrenAttribute) as? [AXUIElement]) ?? []
    }
    return nil
}
let command = CommandLine.arguments[2]
if command == "diagnostics" {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: 34, keyDown: down)!
        event.flags = [.maskCommand, .maskAlternate]
        event.post(tap: .cghidEventTap)
    }
    // The resource in this SDK sets this title only after the internal page loads.
    // The address field or the fallback host label alone doesn't prove that.
    let root = AXUIElementCreateApplication(pid)
    let deadline = Date().addingTimeInterval(10)
    while Date() < deadline {
        var pending = (attribute(root, kAXWindowsAttribute) as? [AXUIElement]) ?? []
        var visited = 0
        while let element = pending.popLast(), visited < 3000 {
            visited += 1
            if (attribute(element, kAXRoleAttribute) as? String) == kAXButtonRole &&
                [kAXTitleAttribute, kAXDescriptionAttribute].contains(where: {
                    (attribute(element, $0) as? String) == "WebRTC Internals"
                }) {
                print("The dev shortcut opened the real Chromium WebRTC Internals page.")
                exit(0)
            }
            pending += (attribute(element, kAXChildrenAttribute) as? [AXUIElement]) ?? []
        }
        Thread.sleep(forTimeInterval: 0.15)
    }
    fail("The WebRTC Internals page title did not appear in the native tab selector")
}
if command.hasPrefix("press:") {
    let label = String(command.dropFirst(6))
    guard let control = button(label), AXUIElementPerformAction(control, kAXPressAction as CFString) == .success else { fail("Could not press native control \(label)") }
    exit(0)
}
if command.hasPrefix("consent:") || command.hasPrefix("observe:") || command.hasPrefix("cancel:") {
    let cancel = command.hasPrefix("cancel:")
    let label = String(command.dropFirst(cancel ? 7 : 8))
    guard ["Allow", "Deny"].contains(label) else { fail("Expected a site permission choice") }
    let deadline = Date().addingTimeInterval(10)
    var control = button(label)
    while control == nil && Date() < deadline {
        Thread.sleep(forTimeInterval: 0.15)
        control = button(label)
    }
    guard let control = control, let p = attribute(control, kAXPositionAttribute),
          let s = attribute(control, kAXSizeAttribute) else { fail("No bounds for \(label)") }
    var origin = CGPoint.zero, size = CGSize.zero
    guard AXValueGetValue(p as! AXValue, .cgPoint, &origin),
          AXValueGetValue(s as! AXValue, .cgSize, &size), size.width > 0, size.height > 0
    else { fail("Invalid \(label) bounds") }
    let center = CGPoint(x: origin.x + size.width/2, y: origin.y + size.height/2)
    if command.hasPrefix("observe:") {
        print("Observed unanswered native consent at \(center)")
        exit(0)
    }
    let outside = CGPoint(x: center.x, y: center.y + size.height + 28)
    let events: [(CGEventType, CGPoint)] = [(.mouseMoved, center), (.leftMouseDown, center)] +
        (cancel ? [(.leftMouseDragged, outside), (.leftMouseUp, outside)] : [(.leftMouseUp, center)])
    for (kind, location) in events {
        let event = CGEvent(mouseEventSource: source, mouseType: kind, mouseCursorPosition: location, mouseButton: .left)!
        event.setIntegerValueField(.mouseEventClickState, value: 1)
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.09)
    }
    print("Posted native \(label) press at \(center), release at \(cancel ? outside : center)")
    exit(0)
}
if command.hasPrefix("drag:") {
    let parts = command.split(separator: ":")
    guard parts.count == 3, let width = Double(parts[1]), let delta = Double(parts[2]) else { fail("Expected browser width and drag distance") }
    let x = frame.maxX - 6 - (width + 16) + 4
    let y = frame.midY
    func post(_ kind: CGEventType, _ dx: Double) {
        let event = CGEvent(mouseEventSource: source, mouseType: kind,
                            mouseCursorPosition: CGPoint(x: x + dx, y: y), mouseButton: .left)!
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.07)
    }
    post(.mouseMoved, 0); post(.leftMouseDown, 0)
    for step in 1...8 { post(.leftMouseDragged, delta * Double(step) / 8) }
    post(.leftMouseUp, delta)
    exit(0)
}
switch CommandLine.arguments[2] {
case "click", "link": click()
case "type":
    // Physical US keyboard keys spell "studio". No paste or DOM assignment.
    for key: CGKeyCode in [1, 17, 32, 2, 34, 31] {
        for pressed in [true, false] {
            CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: pressed)!.post(tap: .cghidEventTap)
            Thread.sleep(forTimeInterval: 0.08)
        }
    }
default: fail("Expected click or type")
}
