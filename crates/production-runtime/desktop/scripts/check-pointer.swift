import AppKit
import ApplicationServices
import CoreGraphics

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message+"\n").utf8))
    exit(1)
}
if CommandLine.arguments.last == "--focus-window" {
    let nsapp = NSApplication.shared
    nsapp.setActivationPolicy(.regular)
    let window = NSWindow(contentRect:NSRect(x:15,y:35,width:130,height:82), styleMask:[.titled], backing:.buffered,defer:false)
    window.title = "Test focus"
    window.makeKeyAndOrderFront(nil)
    nsapp.run()
    exit(0)
}
guard CommandLine.arguments.count == 3, let pid = Int32(CommandLine.arguments[1]),
      let studio = NSRunningApplication(processIdentifier: pid),
      studio.bundleIdentifier == "ai.boomin.producer.chromium-dev",
      let source = CGEventSource(stateID: .hidSystemState),
      CGPreflightPostEventAccess() else { fail("Expected a Chromium studio and permission to post native events") }
let parts = CommandLine.arguments[2].components(separatedBy: ":")
guard parts.count == 3, let hold = Double(parts[2]), (0.01...0.8).contains(hold) else {
    fail("Expected foreground mode, target and mouse hold duration")
}
func attr(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
}
let root = AXUIElementCreateApplication(pid)
func control(_ title: String) -> AXUIElement? {
    var queue = attr(root, kAXWindowsAttribute) as? [AXUIElement] ?? []
    while let item = queue.popLast() {
        if [kAXDescriptionAttribute,kAXTitleAttribute,kAXHelpAttribute].contains(where: {attr(item,$0) as? String == title}) {
            return item
        }
        queue += attr(item,kAXChildrenAttribute) as? [AXUIElement] ?? []
    }
    return nil
}
func geometry(_ element: AXUIElement) -> CGRect {
    guard let pos = attr(element,kAXPositionAttribute), let size = attr(element,kAXSizeAttribute) else { fail("Missing AX control bounds") }
    var p=CGPoint.zero, s=CGSize.zero
    guard AXValueGetValue(pos as! AXValue,.cgPoint,&p), AXValueGetValue(size as! AXValue,.cgSize,&s), s.width>0,s.height>0 else { fail("Invalid AX bounds") }
    return CGRect(origin:p,size:s)
}
func windows() -> [(pid:pid_t, rect:CGRect)] {
    let rows = CGWindowListCopyWindowInfo([.optionOnScreenOnly,.excludeDesktopElements],kCGNullWindowID) as? [[String:Any]] ?? []
    return rows.compactMap { row in
        guard (row[kCGWindowLayer as String] as? Int) == 0, let id = row[kCGWindowOwnerPID as String] as? Int32,
              let dict = row[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation:dict as CFDictionary) else { return nil }
        return (id,rect)
    }
}
func frontPID() -> pid_t? {
    guard let item = attr(AXUIElementCreateSystemWide(),kAXFocusedApplicationAttribute) else {return nil}
    var current:pid_t = 0
    AXUIElementGetPid(item as! AXUIElement,&current)
    return current
}
if parts[0] == "background" {
    guard let idText=ProcessInfo.processInfo.environment["POINTER_FOCUS_PEER_PID"], let other=Int32(idText),
          let rect=windows().first(where:{$0.pid == other})?.rect else {fail("Cannot locate isolated focus window")}
    let focusPoint = CGPoint(x:rect.midX,y:rect.midY)
    guard windows().first(where:{$0.rect.contains(focusPoint)})?.pid == other else {fail("Focus helper is obscured")}
    for kind in [CGEventType.mouseMoved,.leftMouseDown,.leftMouseUp] {
        let event=CGEvent(mouseEventSource:source,mouseType:kind,mouseCursorPosition:focusPoint,mouseButton:.left)!
        event.setIntegerValueField(.mouseEventClickState,value:1)
        event.post(tap:.cghidEventTap)
        RunLoop.current.run(until:Date().addingTimeInterval(0.1))
    }
    let deadline=Date().addingTimeInterval(3)
    while frontPID() != other && Date() < deadline { RunLoop.current.run(until:Date().addingTimeInterval(0.05)) }
    guard frontPID() == other else { fail("Independent focus helper failed to take focus") }
} else if parts[0] == "activate" {
    guard studio.activate(options:[.activateIgnoringOtherApps]) else { fail("Could not activate studio") }
    Thread.sleep(forTimeInterval:0.3)
}
let before = NSWorkspace.shared.frontmostApplication?.localizedName ?? "unknown"
let target = parts[1]
guard let frame = windows().first(where:{$0.pid == pid})?.rect else {fail("Missing studio window")}
var point = CGPoint(x:frame.minX+frame.width*0.76,y:frame.minY+frame.height*0.56)
let link = CGPoint(x:frame.maxX-14-72-46,y:frame.maxY-36-96-22)
var native: AXUIElement?
switch target {
case "field": break
case "link": point=link
case "near-link": point=CGPoint(x:link.x-56,y:link.y)
case "read-address":
    guard let address=control("Website address"), let value=attr(address,kAXValueAttribute) as? String,
          value.hasPrefix("http://127.0.0.1:") && value.hasSuffix("#studio") else { fail("Native website-address control did not receive physical typing") }
    print("Verified text in native website address")
    exit(0)
case "type", "replace":
    if target == "replace" {
        for down in [true,false] {
            let event=CGEvent(keyboardEventSource:source,virtualKey:124,keyDown:down)!
            event.flags=[.maskCommand]; event.post(tap:.cghidEventTap)
        }
        for down in [true,false] {
            let event=CGEvent(keyboardEventSource:source,virtualKey:20,keyDown:down)!
            event.flags=[.maskShift]; event.post(tap:.cghidEventTap)
        }
    }
    for key: CGKeyCode in [1,17,32,2,34,31] {
        for down in [true,false] {
            CGEvent(keyboardEventSource:source,virtualKey:key,keyDown:down)!.post(tap:.cghidEventTap)
            Thread.sleep(forTimeInterval:0.035)
        }
    }
    exit(0)
default:
    var found = control(target)
    let deadline = Date().addingTimeInterval(8)
    while found == nil && Date() < deadline {
        Thread.sleep(forTimeInterval:0.1)
        found = control(target)
    }
    guard let control=found else {fail("No control named "+target)}
    native=control
    let bounds=geometry(control)
    point=CGPoint(x:bounds.midX,y:bounds.midY)
    print("Control geometry:",target,bounds)
}
if ["field","link","near-link"].contains(target) {
    guard let raw=ProcessInfo.processInfo.environment["POINTER_COORDS"],
          let coords=(try? JSONSerialization.jsonObject(with:Data(raw.utf8))) as? [String:[Double]],
          let measured=coords[target], measured.count==2 else { fail("Missing measured native page coordinates") }
    point=CGPoint(x:measured[0],y:measured[1])
}
guard windows().first(where:{$0.rect.contains(point)})?.pid == pid else {fail("Another window obscures Studio at target coordinate")}
var hit: AXUIElement?
let code = native == nil ? AXError.noValue : AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),Float(point.x),Float(point.y),&hit)
if let hit=hit {
    let role=attr(hit,kAXRoleAttribute) as? String ?? "unknown"
    print("System hit:",role,attr(hit,kAXTitleAttribute) as? String ?? "", "same control:",native.map{CFEqual(hit,$0)} ?? false)
    var hitPid: pid_t=0
    AXUIElementGetPid(hit,&hitPid)
    if hitPid != pid && role != "AXWebArea" { print("Hit process differs from Studio:",hitPid) }
} else {print("System hit code:",code.rawValue)}
for (type,seconds) in [(CGEventType.mouseMoved,0.08),(.leftMouseDown,hold),(.leftMouseUp,0.15)] {
    let event=CGEvent(mouseEventSource:source,mouseType:type,mouseCursorPosition:point,mouseButton:.left)!
    event.setIntegerValueField(.mouseEventClickState,value:1)
    event.post(tap:.cghidEventTap); RunLoop.current.run(until:Date().addingTimeInterval(seconds))
}
print("CG pointer",target,point,"held",hold,"frontmost",before,"→",NSWorkspace.shared.frontmostApplication?.localizedName ?? "unknown","focused PID:",frontPID() ?? -1)
