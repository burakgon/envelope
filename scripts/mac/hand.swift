// The hand and the eye of scripts/mac-e2e.mjs: the pointer and the keys as a person moves them, the windows on the
// screen, and how large the screen is.
//
//   swiftc -O scripts/mac/hand.swift -o hand
//   hand move X Y | click X Y [TIMES] | right X Y | drag X Y X Y [PAUSE] | scroll X Y DX DY | pinch X Y BY
//   hand key cmd+shift+n | type TEXT
//   hand windows [OWNER] | room | modes | mode WIDTH HEIGHT
//   hand things BUNDLE | does BUNDLE WORDS ACTION      what another program shows, and doing something with it
import AppKit

let args = Array(CommandLine.arguments.dropFirst())
func fail(_ why: String) -> Never {
    FileHandle.standardError.write(Data("\(why)\n".utf8))
    exit(1)
}
func number(_ i: Int) -> Double {
    guard i < args.count, let n = Double(args[i]) else { fail("a number is missing: \(args)") }
    return n
}
func rest(_ ms: UInt32) { usleep(ms * 1000) }

let source = CGEventSource(stateID: .hidSystemState)

func mouse(_ type: CGEventType, _ at: CGPoint, _ button: CGMouseButton = .left, times: Int64 = 1) {
    guard let e = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: at, mouseButton: button) else { fail("no event") }
    e.setIntegerValueField(.mouseEventClickState, value: times)
    // Else a key of a chord before it would still be held.
    e.flags = []
    e.post(tap: .cghidEventTap)
}
/// On its way it is seen, as a hand is.
func move(to: CGPoint, _ type: CGEventType = .mouseMoved, steps: Int = 12) {
    let from = CGEvent(source: nil)?.location ?? to
    for i in 1...steps {
        let k = Double(i) / Double(steps)
        mouse(type, CGPoint(x: from.x + (to.x - from.x) * k, y: from.y + (to.y - from.y) * k))
        rest(12)
    }
}

let codes: [String: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15,
    "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29,
    "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35, "enter": 36, "l": 37, "j": 38, "'": 39, "k": 40, ";": 41, "\\": 42,
    ",": 43, "/": 44, "n": 45, "m": 46, ".": 47, "tab": 48, "space": 49, "`": 50, "backspace": 51, "escape": 53, "f3": 99,
    "home": 115, "pageup": 116, "delete": 117, "end": 119, "pagedown": 121, "left": 123, "right": 124, "down": 125, "up": 126,
]
let held: [String: CGEventFlags] = ["cmd": .maskCommand, "shift": .maskShift, "alt": .maskAlternate, "ctrl": .maskControl, "fn": .maskSecondaryFn]

func key(_ chord: String) {
    var flags: CGEventFlags = []
    var code: CGKeyCode?
    for part in chord.lowercased().split(separator: "+").map(String.init) {
        if let flag = held[part] { flags.insert(flag) } else { code = codes[part] }
    }
    guard let code else { fail("no such key: \(chord)") }
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)
        e?.flags = flags
        e?.post(tap: .cghidEventTap)
        rest(20)
    }
}

func windows(of owner: String?) -> [[String: Any]] {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return all.compactMap { w in
        let name = w[kCGWindowOwnerName as String] as? String ?? ""
        guard owner == nil || owner == name, let b = w[kCGWindowBounds as String] as? [String: Double] else { return nil }
        return [
            "id": w[kCGWindowNumber as String] ?? 0, "owner": name, "title": w[kCGWindowName as String] as? String ?? "",
            "layer": w[kCGWindowLayer as String] ?? 0, "x": b["X"] ?? 0, "y": b["Y"] ?? 0, "width": b["Width"] ?? 0, "height": b["Height"] ?? 0,
        ]
    }
}

/// Something that another program shows, as those are told of it who don't see it.
struct Thing {
    let element: AXUIElement
    let role: String, words: String
    let frame: CGRect
    /// What it is called, and what is said of it.
    let actions: [(name: String, says: String)]
}
func things(in bundle: String) -> [Thing] {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: bundle).first else { fail("\(bundle) does not run") }
    func get(_ e: AXUIElement, _ name: String) -> AnyObject? {
        var value: AnyObject?
        return AXUIElementCopyAttributeValue(e, name as CFString, &value) == .success ? value : nil
    }
    var found: [Thing] = []
    func look(_ e: AXUIElement, _ depth: Int) {
        var (at, size) = (CGPoint.zero, CGSize.zero)
        if let v = get(e, kAXPositionAttribute) { AXValueGetValue(v as! AXValue, .cgPoint, &at) }
        if let v = get(e, kAXSizeAttribute) { AXValueGetValue(v as! AXValue, .cgSize, &size) }
        var names: CFArray?
        AXUIElementCopyActionNames(e, &names)
        let actions = (names as? [String] ?? []).map { name in
            var says: CFString?
            AXUIElementCopyActionDescription(e, name as CFString, &says)
            return (name: name, says: says as String? ?? "")
        }
        let words = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].compactMap { get(e, $0) as? String }.filter { !$0.isEmpty }
        let role = [kAXRoleAttribute, kAXSubroleAttribute].compactMap { get(e, $0) as? String }.joined(separator: " ")
        found.append(Thing(element: e, role: role, words: words.joined(separator: " | "), frame: CGRect(origin: at, size: size), actions: actions))
        guard depth < 24 else { return }
        for child in get(e, kAXChildrenAttribute) as? [AXUIElement] ?? [] { look(child, depth + 1) }
    }
    for window in get(AXUIElementCreateApplication(app.processIdentifier), kAXWindowsAttribute) as? [AXUIElement] ?? [] { look(window, 0) }
    return found
}

func modes() -> [CGDisplayMode] {
    let all = [kCGDisplayShowDuplicateLowResolutionModes: true] as CFDictionary
    return CGDisplayCopyAllDisplayModes(CGMainDisplayID(), all) as? [CGDisplayMode] ?? []
}

switch args.first {
case "move": move(to: CGPoint(x: number(1), y: number(2)))
case "click", "right":
    let at = CGPoint(x: number(1), y: number(2))
    let right = args[0] == "right"
    move(to: at)
    rest(60)
    for n in 1...(args.count > 3 ? Int(number(3)) : 1) {
        mouse(right ? .rightMouseDown : .leftMouseDown, at, right ? .right : .left, times: Int64(n))
        rest(40)
        mouse(right ? .rightMouseUp : .leftMouseUp, at, right ? .right : .left, times: Int64(n))
        rest(60)
    }
case "drag":
    let (from, to) = (CGPoint(x: number(1), y: number(2)), CGPoint(x: number(3), y: number(4)))
    // What something is let go over may need a moment to see it.
    let pause = args.count > 5 ? UInt32(number(5)) : 80
    move(to: from)
    rest(80)
    mouse(.leftMouseDown, from)
    rest(pause)
    move(to: to, .leftMouseDragged, steps: 30)
    rest(pause)
    mouse(.leftMouseUp, to)
case "scroll":
    move(to: CGPoint(x: number(1), y: number(2)))
    // As a trackpad does it: in many small pieces that begin and end.
    let (dx, dy, steps) = (number(3), number(4), 20)
    for i in 0...steps {
        guard let e = CGEvent(scrollWheelEvent2Source: source, units: .pixel, wheelCount: 2, wheel1: Int32(-dy / Double(steps)), wheel2: Int32(-dx / Double(steps)), wheel3: 0) else { fail("no event") }
        e.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        e.setIntegerValueField(.scrollWheelEventScrollPhase, value: i == 0 ? 1 : i == steps ? 4 : 2)
        e.flags = []
        e.post(tap: .cghidEventTap)
        rest(12)
    }
case "pinch":
    move(to: CGPoint(x: number(1), y: number(2)))
    // There is no public way to make one: these are the fields that AppKit reads (type, kind, amount, phase).
    let (by, steps) = (number(3), 20)
    for i in 0...(steps + 1) {
        guard let e = CGEvent(source: source) else { fail("no event") }
        e.type = CGEventType(rawValue: 29)!
        e.setIntegerValueField(CGEventField(rawValue: 110)!, value: 8)
        e.setDoubleValueField(CGEventField(rawValue: 113)!, value: i == 0 || i > steps ? 0 : by / Double(steps))
        e.setIntegerValueField(CGEventField(rawValue: 132)!, value: i == 0 ? 1 : i > steps ? 4 : 2)
        e.flags = []
        e.post(tap: .cghidEventTap)
        rest(16)
    }
case "key": key(args.count > 1 ? args[1] : "")
case "type":
    for letter in args.dropFirst().joined(separator: " ") {
        let units = Array(String(letter).utf16)
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down)
            e?.flags = []
            e?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            e?.post(tap: .cghidEventTap)
            rest(8)
        }
    }
case "windows":
    let found = windows(of: args.count > 1 ? args[1] : nil)
    print(String(decoding: try! JSONSerialization.data(withJSONObject: found), as: UTF8.self))
case "room":
    // What the menu bar and the Dock leave of the display, from its top left as everything else here.
    let (all, free) = (NSScreen.screens[0].frame, NSScreen.screens[0].visibleFrame)
    print("{\"x\":\(free.minX),\"y\":\(all.maxY - free.maxY),\"width\":\(free.width),\"height\":\(free.height),\"high\":\(all.height),\"wide\":\(all.width)}")
case "things":
    let found = things(in: args.count > 1 ? args[1] : "").map { t in
        ["role": t.role, "words": t.words, "x": t.frame.minX, "y": t.frame.minY, "width": t.frame.width, "height": t.frame.height, "actions": t.actions.map { $0.says.isEmpty ? $0.name : $0.says }] as [String: Any]
    }
    print(String(decoding: try! JSONSerialization.data(withJSONObject: found), as: UTF8.self))
case "does":
    guard args.count > 3 else { fail("in what, with what, and what?") }
    for t in things(in: args[1]) where t.words.contains(args[2]) {
        guard let action = t.actions.first(where: { $0.says == args[3] || $0.name == args[3] || $0.name.hasPrefix("Name:\(args[3])\n") }) else { continue }
        let done = AXUIElementPerformAction(t.element, action.name as CFString)
        guard done == .success || done == .cannotComplete else { fail("it does not do that: \(done.rawValue)") }
        exit(0)
    }
    fail("nothing there offers it")
case "modes":
    for m in modes() { print("\(m.width)x\(m.height) of \(m.pixelWidth)x\(m.pixelHeight) at \(m.refreshRate)\(m.isUsableForDesktopGUI() ? "" : " (not for the desktop)")") }
case "mode":
    let fits = modes().filter { Double($0.width) == number(1) && Double($0.height) == number(2) }
    guard let best = fits.max(by: { $0.pixelWidth < $1.pixelWidth }) else { fail("the screen has no such mode") }
    var config: CGDisplayConfigRef?
    CGBeginDisplayConfiguration(&config)
    CGConfigureDisplayWithDisplayMode(config, CGMainDisplayID(), best, nil)
    let done = CGCompleteDisplayConfiguration(config, .forSession)
    guard done == .success else { fail("the screen stays as it is: \(done.rawValue)") }
default: fail("what?")
}
