import AppKit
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
