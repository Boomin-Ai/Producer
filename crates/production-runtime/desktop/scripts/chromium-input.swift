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

let point = CGPoint(x: frame.minX + frame.width * 0.76, y: frame.minY + frame.height * 0.56)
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
case "click": click()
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
