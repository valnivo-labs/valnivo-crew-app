// crew-hands: works in chosen apps of this Mac in the background (card 1322, Kabil 18 Dec: "cant it just work in my computer while i'm working on it
// as well without a screenshare"). Valnivo Crew's app starts it when the person gives control and ends it with the control; it talks only to the app,
// one JSON line in, one out. It reads and operates windows through macOS Accessibility and takes pictures of single windows. It never moves the mouse,
// never uses the clipboard, never brings an app forward, and never posts an event to the whole system: only to the chosen app's process.
import AppKit
import ApplicationServices
import ScreenCaptureKit

typealias E = AXUIElement
/// A browser stops drawing a window that is completely covered: it loads no new page and its picture is an old one (measured 18 Dec, Chrome 159). A strip in sight is enough.
let UNREAD = "the page in that window cannot be read: a browser does not load pages while its window is completely covered. Ask the person to leave a strip of that window in sight, then look again"
struct No: Error { let why: String; init(_ w: String) { why = w } }

// MARK: what it may never touch, whatever the person picked
let NEVER = ["eu.valnivo.", "com.1password", "com.agilebits", "com.apple.passwords", "com.apple.keychainaccess", "com.bitwarden", "com.lastpass", "com.dashlane", "org.keepassx", "com.nordsec.nordpass",
  "me.proton.pass", "in.sinew.enpass", "com.callpod.keeper", "com.markmcguill.strongbox", "com.keepersecurity", "com.roboform", "com.apple.wallet", "com.raycast", "com.runningwithcrayons.alfred", "com.stairways.keyboardmaestro", "org.hammerspoon", "com.apple.systempreferences", "com.apple.securityagent", "com.apple.localauthentication", "com.apple.loginwindow", "com.apple.scripteditor2", "com.apple.automator", "com.apple.shortcuts", "com.apple.activitymonitor", "com.apple.diskutility", "com.apple.migrateassistant"]
/// These can run any command on the Mac, so they need the person's own extra yes (terminals). In a plain terminal every Return is asked about too.
let TERMS = ["com.apple.terminal", "com.googlecode.iterm2", "dev.warp.", "com.mitchellh.ghostty", "org.alacritty", "net.kovidgoyal.kitty", "com.github.wez.wezterm", "co.zeit.hyper", "org.tabby", "com.wavetermdev", "dev.commandline"]
let CODERS = ["com.microsoft.vscode", "com.vscodium", "com.todesktop.230313mzl4w4u92", "com.google.antigravity", "com.exafunction.windsurf", "dev.zed.", "com.jetbrains.", "com.google.android.studio", "com.apple.dt.xcode", "com.anthropic.claudefordesktop", "com.openai.codex", "com.docker.docker", "com.utmapp.", "com.visualstudio.code.oss", "com.cursor", "com.trae", "dev.kiro", "com.panic.nova", "co.posit.positron", "com.postgresql.pgadmin", "com.citrix", "com.parallels", "com.vmware"]
func inList(_ b: String, _ l: [String]) -> Bool { let x = b.lowercased(); return l.contains { x.hasPrefix($0) } }
func strong(_ b: String) -> Bool { inList(b, TERMS) || inList(b, CODERS) }
func never(_ bundle: String) -> Bool { let b = bundle.lowercased(); return b.isEmpty || NEVER.contains { b.hasPrefix($0) } }
/// A page the agent may not see or use: Crew and the other Valnivo sites (it would answer its own questions there) and a browser's own settings and passwords.
func badPage(_ url: String) -> Bool {
  guard let u = URL(string: url), let s = u.scheme?.lowercased() else { return true }
  let h = (u.host ?? "").lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "."))
  if s == "about" { return !["about:blank", "about:newtab", "about:home", "about:srcdoc"].contains(url.lowercased()) }      // about:logins has passwords
  if ["chrome", "edge", "brave", "arc", "opera", "vivaldi"].contains(s) { return !["newtab", "new-tab-page"].contains(h) }
  if !["http", "https", "data", "blob"].contains(s) { return true }
  return h == "valnivo.eu" || h.hasSuffix(".valnivo.eu") || h == "passwords.google.com" || h.hasSuffix("1password.com") || h.hasSuffix("1password.eu") || h.hasSuffix("bitwarden.com") || h.hasSuffix("bitwarden.eu") || h.hasSuffix("pass.proton.me") || h.hasSuffix("keepersecurity.com") || h.hasSuffix("keepersecurity.eu") || h.hasSuffix("nordpass.com") || h.hasSuffix("lastpass.com") || h.hasSuffix("dashlane.com")
}

// MARK: Accessibility
/// A step has one end: an app that answers slowly is not asked any more after it (each question may take it seconds), and then nothing is done or handed out.
var stopAt = Date.distantFuture
func inTime() throws { if Date() > stopAt { throw No("that app answers too slowly right now: nothing was done. Try again in a moment") } }
func attr(_ e: E, _ a: String) -> AnyObject? { if Date() > stopAt { return nil }; var v: AnyObject?; return AXUIElementCopyAttributeValue(e, a as CFString, &v) == .success ? v : nil }
func el(_ e: E, _ a: String) -> E? { guard let v = attr(e, a), CFGetTypeID(v) == AXUIElementGetTypeID() else { return nil }; return (v as! E) }
func els(_ e: E, _ a: String) -> [E] { (attr(e, a) as? [AnyObject])?.filter { CFGetTypeID($0) == AXUIElementGetTypeID() }.map { $0 as! E } ?? [] }
func str(_ e: E, _ a: String) -> String { (attr(e, a) as? String) ?? "" }
func flag(_ e: E, _ a: String) -> Bool? { attr(e, a) as? Bool }
func role(_ e: E) -> String { str(e, "AXRole") }
/// A password field: macOS says so, its own words say so, or it was one a moment ago ("show password" turns it into plain text).
var secrets: [E] = []
let SECRET = try! NSRegularExpression(pattern: "pass ?(word|code|phrase)|passwort|kennwort|mot de passe|contrase|\\bpin\\b|\\bcvv|\\bcvc|one.time code|seed phrase|secret|api key|token", options: .caseInsensitive)
func secure(_ e: E) -> Bool {
  if str(e, "AXSubrole") == "AXSecureTextField" || role(e) == "AXSecureTextField" { if !secrets.contains(where: { CFEqual($0, e) }) { secrets.append(e); if secrets.count > 200 { secrets.removeFirst() } }; return true }
  guard FIELDS.contains(role(e)) else { return false }
  let l = label(e); return secrets.contains { CFEqual($0, e) } || SECRET.firstMatch(in: l, range: NSRange(l.startIndex..., in: l)) != nil
}
/// The red, yellow and green buttons close, hide or move the person's window.
func frameButton(_ e: E) -> Bool { ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"].contains(str(e, "AXSubrole")) }
func frame(_ e: E) -> CGRect? {
  guard let a = attr(e, "AXPosition"), let b = attr(e, "AXSize"), CFGetTypeID(a) == AXValueGetTypeID(), CFGetTypeID(b) == AXValueGetTypeID() else { return nil }
  var p = CGPoint.zero, s = CGSize.zero; AXValueGetValue(a as! AXValue, .cgPoint, &p); AXValueGetValue(b as! AXValue, .cgSize, &s); return CGRect(origin: p, size: s)
}
func actions(_ e: E) -> [String] { if Date() > stopAt { return [] }; var n: CFArray?; return AXUIElementCopyActionNames(e, &n) == .success ? (n as? [String]) ?? [] : [] }
func settable(_ e: E, _ a: String) -> Bool { var c = DarwinBoolean(false); return AXUIElementIsAttributeSettable(e, a as CFString, &c) == .success && c.boolValue }
func browser(_ a: NSRunningApplication) -> Bool { let b = (a.bundleIdentifier ?? "").lowercased(); return chromium(a) || ["com.apple.safari", "org.mozilla", "com.kagi", "app.zen-browser", "com.duckduckgo"].contains { b.hasPrefix($0) } }
func chromium(_ a: NSRunningApplication) -> Bool { let b = (a.bundleIdentifier ?? "").lowercased(); return ["com.google.chrome", "org.chromium", "com.microsoft.edgemac", "com.brave", "company.thebrowser", "com.operasoftware", "com.vivaldi"].contains { b.hasPrefix($0) } }
func clip(_ s: String, _ n: Int) -> String { let t = s.split(whereSeparator: \.isWhitespace).joined(separator: " "); return t.count > n ? String(t.prefix(n)) + "…" : t }
/// The words on it: its own, else those inside it.
func label(_ e: E) -> String { clip(words(e), 120) }
func words(_ e: E, _ depth: Int = 0) -> String {
  for a in ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp"] { let s = str(e, a); if !s.isEmpty { return clip(s, 3000) } }
  if let t = el(e, "AXTitleUIElement") { let s = str(t, "AXValue"); if !s.isEmpty { return clip(s, 3000) } }
  if depth < 3 { let s = els(e, "AXChildren").prefix(6).map { role($0) == "AXStaticText" ? str($0, "AXValue") : words($0, depth + 1) }.filter { !$0.isEmpty }.joined(separator: " "); if !s.isEmpty { return clip(s, 3000) } }
  return ""
}
/// Did the person click, hold cmd (cmd+tab) or press Return (Spotlight) in the last seconds? (Events this program posts do not count.) Then a change of window is theirs.
/// Ordinary typing does not count: it must not stop the person from getting their window back.
var cmdDown = Date.distantPast
func watchPerson() { Thread.detachNewThread { while true { if CGEventSource.flagsState(.hidSystemState).contains(.maskCommand) || CGEventSource.keyState(.hidSystemState, key: 36) { cmdDown = Date() }; usleep(40_000) } } }
func person(_ within: Double) -> Bool { Date().timeIntervalSince(cmdDown) < within || [CGEventType.leftMouseDown, .leftMouseUp, .rightMouseDown].contains { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) < within } }
/// For some seconds after an app was opened: when it pushes itself to the front, the person gets their window back.
func guardFront(_ pid: pid_t, _ back: pid_t?, _ seconds: Double) {
  guard var back, back != pid else { return }
  Thread.detachNewThread {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
      if let now = front() { if now != pid { back = now } else if person(0.6) { return } else { AXUIElementSetAttributeValue(AXUIElementCreateApplication(back), "AXFrontmost" as CFString, kCFBooleanTrue) } }
      usleep(60_000)
    }
  }
}
func inPage(_ e: E) -> Bool { var up: E? = e; for _ in 0..<60 { guard let u = up else { return false }; if role(u) == "AXWebArea" { return true }; if role(u) == "AXWindow" { return false }; up = el(u, "AXParent") }; return false }
/// An address that runs a script or leads out of the browser (shortcuts:, mailto:, file:). host:8080 is no scheme.
/// A browser, also one this program does not know by name: it shows a web page.
func webby(_ s: Seen) -> Bool { browser(s.win.app) || s.url.lowercased().hasPrefix("http") }
func badAddress(_ t: String) -> Bool {
  let s = t.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(); guard let r = s.range(of: "^[a-z][a-z0-9+.\\-]*:", options: .regularExpression) else { return false }
  return !["http:", "https:"].contains(String(s[r])) && s[r.upperBound...].range(of: "^[0-9]+(/|$)", options: .regularExpression) == nil
}
func pause(_ ms: Int) async { try? await Task.sleep(nanoseconds: UInt64(ms) * 1_000_000) }
func front() -> pid_t? {
  let sys = AXUIElementCreateSystemWide(); AXUIElementSetMessagingTimeout(sys, 1)
  if let a = el(sys, "AXFocusedApplication") { var p: pid_t = 0; if AXUIElementGetPid(a, &p) == .success { return p } }
  return NSWorkspace.shared.frontmostApplication?.processIdentifier
}

let FIELDS: Set<String> = ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"]
let USEFUL: Set<String> = FIELDS.union(["AXButton", "AXLink", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXMenuItem", "AXSlider", "AXIncrementor", "AXDisclosureTriangle", "AXTab", "AXSwitch", "AXHeading", "AXStaticText", "AXImage", "AXRow", "AXCell"])
let KEYS: [String: CGKeyCode] = ["return": 36, "enter": 76, "tab": 48, "space": 49, "delete": 51, "backspace": 51, "escape": 53, "esc": 53, "left": 123, "right": 124, "down": 125, "up": 126, "home": 115, "end": 119, "pageup": 116, "pagedown": 121, "forwarddelete": 117,
  "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46,
  "1": 18, "2": 19, "3": 20, "4": 21, "5": 23, "6": 22, "7": 26, "8": 28, "9": 25, "0": 29]
let MODS: [String: CGEventFlags] = ["cmd": .maskCommand, "shift": .maskShift, "alt": .maskAlternate, "ctrl": .maskControl]

struct Win { let app: NSRunningApplication; let ax: E; let id: CGWindowID; let title: String; let rect: CGRect }
struct Seen { let win: Win; var refs: [E]; let origin: CGPoint; let scale: Double; let url: String; /** the item the person is being asked about */ var asked: E? }

final class Hands {
  var allowed: Set<String> = []
  var woken: Set<pid_t> = []
  var typed: [String: String] = [:]              // window of an editor -> what the agent typed since the last Return: the question shows it
  var seen: [String: Seen] = [:]                 // window -> its last look: what the numbers mean

  func status(ask: Bool) -> [String: Any] {
    if ask {
      let k = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
      if !AXIsProcessTrustedWithOptions([k: true] as CFDictionary) { return ["accessibility": false, "pictures": CGPreflightScreenCaptureAccess()] }      // one system question at a time
      if !CGPreflightScreenCaptureAccess() { CGRequestScreenCaptureAccess() }
    }
    return ["accessibility": AXIsProcessTrusted(), "pictures": CGPreflightScreenCaptureAccess()]
  }
  func running() -> [NSRunningApplication] { NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular && !$0.isTerminated && !never($0.bundleIdentifier ?? "") } }
  /// The apps on this Mac, open or not, without the ones never touched. strong = can run any command: needs its own yes.
  func apps() -> [[String: Any]] {
    var out: [String: [String: Any]] = [:]; let open = Set(running().compactMap(\.bundleIdentifier)), fm = FileManager.default
    func add(_ id: String, _ name: String) { if out[id] == nil, !never(id) { out[id] = ["id": id, "name": name, "on": open.contains(id), "strong": strong(id)] } }
    for a in running() { add(a.bundleIdentifier!, a.localizedName ?? a.bundleIdentifier!) }
    let home = fm.homeDirectoryForCurrentUser.path
    func scan(_ dir: String, _ deep: Int) {
      for f in (try? fm.contentsOfDirectory(atPath: dir)) ?? [] where !f.hasPrefix(".") {
        let p = dir + "/" + f
        if f.hasSuffix(".app") {
          guard let b = Bundle(path: p), let id = b.bundleIdentifier, b.object(forInfoDictionaryKey: "LSUIElement") as? Bool != true, b.object(forInfoDictionaryKey: "LSBackgroundOnly") as? Bool != true else { continue }
          let n = fm.displayName(atPath: p); add(id, n.hasSuffix(".app") ? String(n.dropLast(4)) : n)
        } else if deep > 0 { scan(p, deep - 1) }
      }
    }
    for d in ["/Applications", "/System/Applications", home + "/Applications"] { scan(d, 1) }
    return out.values.sorted { let a = $0["on"] as! Bool, b = $1["on"] as! Bool; return a != b ? a : ($0["name"] as! String).lowercased() < ($1["name"] as! String).lowercased() }
  }
  /// Open a chosen app without bringing it to the front. Some come forward anyway: then the person gets their window back at once.
  func open(_ id: String) async throws -> [String: Any] {
    guard allowed.contains(id), let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) else { throw No("that app is not one the person chose") }
    let before = front(), c = NSWorkspace.OpenConfiguration(); c.activates = false; c.addsToRecentItems = false; c.promptsUserIfNeeded = false
    let a: NSRunningApplication; do { a = try await NSWorkspace.shared.openApplication(at: url, configuration: c) } catch { throw No("macOS did not open it: " + clip(error.localizedDescription, 100)) }
    guardFront(a.processIdentifier, before, 12)
    var stole = false, ready = 0; let end = Date().addingTimeInterval(8)
    while Date() < end && ready < 6 {                               // until its window is there, and a little longer: that is when apps push forward
      await pause(100)
      if before != a.processIdentifier, front() == a.processIdentifier { stole = true }
      if !els(axApp(a), "AXWindows").isEmpty { ready += 1 }
    }
    var o: [String: Any] = [:]; if stole { o["note"] = "it came to the front for a moment; the person has their window back" }
    if ready == 0 { o["note"] = "it is open but shows no window yet: call windows again in a moment, or ask the person" }
    return o
  }
  func axApp(_ a: NSRunningApplication) -> E {
    let e = AXUIElementCreateApplication(a.processIdentifier); AXUIElementSetMessagingTimeout(e, 2)
    guard woken.insert(a.processIdentifier).inserted else { return e }                                    // once: Chrome waits a moment after each time it is told, and starts that wait again
    AXUIElementSetAttributeValue(e, "AXManualAccessibility" as CFString, kCFBooleanTrue)                    // Chrome and Electron apps build their tree only when asked
    if chromium(a) { AXUIElementSetAttributeValue(e, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue) }
    return e
  }
  /// The open windows of the chosen apps; a minimized one or one on another desktop is named but cannot be used (bringing it back would put it in front).
  func windows() -> [(key: String, win: Win?, name: String, title: String, note: String, id: String)] {
    let info = (CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? []
    var out: [(String, Win?, String, String, String, String)] = []
    for a in running() where allowed.contains(a.bundleIdentifier ?? "") {
      let mine = info.filter { ($0["kCGWindowOwnerPID"] as? Int) == Int(a.processIdentifier) && ($0["kCGWindowLayer"] as? Int) == 0 }
      var taken = Set<CGWindowID>()
      for w in els(axApp(a), "AXWindows") {
        let title = str(w, "AXTitle"), name = a.localizedName ?? ""
        guard let r = frame(w), r.width > 60, r.height > 40 else { continue }
        if flag(w, "AXMinimized") == true { out.append(("", nil, name, title, "minimized: ask the person to open it", a.bundleIdentifier ?? "")); continue }
        let same = mine.compactMap { d -> CGWindowID? in
          guard let b = d["kCGWindowBounds"], let q = CGRect(dictionaryRepresentation: b as! CFDictionary), let n = d["kCGWindowNumber"] as? Int, !taken.contains(CGWindowID(n)) else { return nil }
          let t = d["kCGWindowName"] as? String
          return abs(q.minX - r.minX) < 2 && abs(q.minY - r.minY) < 2 && abs(q.width - r.width) < 2 && abs(q.height - r.height) < 2 && (t == nil || t!.isEmpty || title.isEmpty || t == title || title.hasPrefix(t!) || t!.hasPrefix(title)) ? CGWindowID(n) : nil
        }
        guard let id = same.first else { continue }
        taken.insert(id); out.append(("w\(id)", Win(app: a, ax: w, id: id, title: title, rect: r), name, title, "", a.bundleIdentifier ?? ""))
      }
    }
    return out
  }
  func window(_ key: String) throws -> Win {
    guard let w = windows().first(where: { $0.key == key && $0.win != nil })?.win else { throw No("that window is not open any more, or it is not one of the apps the person chose: call windows") }
    return w
  }
  /// The page a browser window shows ("" for an app without pages). An app with a page whose address cannot be read is refused.
  func page(_ w: Win) throws -> String {
    var found: [String] = [], n = 0, unknown = false
    func walk(_ e: E, _ d: Int) {
      n += 1; if n > 1500 || d > 30 { return }
      if role(e) == "AXWebArea" { let u = (attr(e, "AXURL") as? URL)?.absoluteString ?? str(e, "AXURL"); if u.isEmpty { unknown = true } else { found.append(u) }; return }      // the page itself; what is inside it belongs to it
      for k in els(e, "AXChildren") { walk(k, d + 1) }
    }
    walk(w.ax, 0)
    let browser = browser(w.app)
    if found.contains(where: { badPage($0) && (browser || !($0.hasPrefix("app://") || $0.hasPrefix("file://") || $0.hasPrefix("vscode"))) }) { throw No("that page is off limits (Crew's own pages, browser settings, password sites)") }
    if browser && (unknown || found.isEmpty) { throw No(UNREAD) }
    return found.first ?? ""
  }

  /// A covered Chrome window tells its changes only when asked something (measured 18 Dec): asking what is at a spot changes nothing and wakes it.
  func nudge(_ app: NSRunningApplication, _ e: E) { if let f = frame(e) { var h: E?; AXUIElementCopyElementAtPosition(AXUIElementCreateApplication(app.processIdentifier), Float(f.midX), Float(f.midY), &h) } }
  func eventually(_ e: E, _ want: String, _ ms: Int, _ app: NSRunningApplication) async -> Bool { for _ in 0..<(ms / 60) { nudge(app, e); if str(e, "AXValue") == want { return true }; await pause(60) }; return str(e, "AXValue") == want }

  /// Is every part of the window behind other windows?
  func covered(_ w: Win) -> Bool {
    var over: [CGRect] = []
    for d in (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? [] {      // front to back
      if (d["kCGWindowNumber"] as? Int) == Int(w.id) {
        var n = 0; let cell = 12.0
        for x in stride(from: w.rect.minX + cell, to: w.rect.maxX, by: cell) { for y in stride(from: w.rect.minY + cell, to: w.rect.maxY, by: cell) {
          let p = CGPoint(x: x, y: y); var screen: CGDirectDisplayID = 0, c: UInt32 = 0; CGGetDisplaysWithPoint(p, 1, &screen, &c)
          if c > 0, !over.contains(where: { $0.contains(p) }) { n += 1; if n >= 12 { return false } }
        } }
        return true
      }
      if 0..<20 ~= (d["kCGWindowLayer"] as? Int ?? 99), (d["kCGWindowAlpha"] as? Double ?? 1) > 0.95, let b = d["kCGWindowBounds"], let q = CGRect(dictionaryRepresentation: b as! CFDictionary) { over.append(q) }
    }
    return true                                                      // not on this desktop
  }

  // MARK: look
  func look(_ key: String) async throws -> [String: Any] {
    guard CGPreflightScreenCaptureAccess() else { throw No("this Mac has not allowed Valnivo Crew to take pictures of windows (System Settings > Privacy & Security > Screen & System Audio Recording)") }
    let w = try window(key); nudge(w.app, w.ax); await pause(40); let url = try page(w), pic = min(1, 1280 / max(w.rect.width, w.rect.height)), end = Date().addingTimeInterval(3.5)
    var refs: [E] = [], lines: [[String: Any]] = [], dark: [(E, CGRect)] = [], n = 0, cut = false, short = false
    let focused = el(axApp(w.app), "AXFocusedUIElement")
    func walk(_ e: E, _ d: Int, _ box: CGRect) {
      n += 1; if n > 6000 || Date() > end { cut = true; short = true; return }; if d > 60 { short = true; return }
      let r = role(e), f = frame(e), vis = f.map { $0.intersection(box) } ?? .null
      if let f, f.width > 0, f.height > 0, vis.isNull || vis.isEmpty, r != "AXGroup" { return }                // scrolled out of sight
      if secure(e) { if let f { dark.append((e, f)) } }
      if frameButton(e) { return }
      if refs.count >= 250 { cut = true }
      if refs.count < 250, USEFUL.contains(r), let f, vis.width > 2, vis.height > 2 {
        let v = attr(e, "AXValue"), l = label(e); var t = secure(e) ? "" : (v as? String).map { clip($0, 160) } ?? (v as? NSNumber).map { "\($0)" } ?? ""
        if r == "AXStaticText" || r == "AXHeading" || r == "AXImage" || r == "AXCell" || r == "AXRow" { if t.isEmpty { t = l }; if t.isEmpty { return kids(e, d, box) } }
        if t == l && !FIELDS.contains(r) { t = "" }
        var o: [String: Any] = ["n": refs.count + 1, "r": secure(e) ? "password field (the person's)" : String(r.dropFirst(2)).lowercased(), "x": Int((f.midX - w.rect.minX) * pic), "y": Int((f.midY - w.rect.minY) * pic)]
        if !l.isEmpty { o["l"] = l }; if !t.isEmpty { o["v"] = t }; if flag(e, "AXEnabled") == false { o["off"] = true }; if let focused, CFEqual(focused, e) { o["focus"] = true }
        refs.append(e); lines.append(o)
        if ["AXButton", "AXLink", "AXStaticText", "AXHeading", "AXTextField", "AXSearchField", "AXCheckBox", "AXRadioButton"].contains(r) { return }
      }
      kids(e, d, box)
    }
    func kids(_ e: E, _ d: Int, _ box: CGRect) { let b = ["AXScrollArea", "AXWebArea"].contains(role(e)) ? (frame(e).map { $0.intersection(box) } ?? box) : box; for k in els(e, "AXChildren") { walk(k, d + 1, b) } }
    walk(w.ax, 0, w.rect)
    if refs.isEmpty && !short { woken.remove(w.app.processIdentifier); _ = axApp(w.app); await pause(900); nudge(w.app, w.ax); n = 0; walk(w.ax, 0, w.rect) }      // Electron apps build their items only when first asked
    try inTime()
    var im: Data?
    let behind = !url.isEmpty && covered(w)
    if behind || short { im = nil } else {
      im = try await picture(w, pic, dark.map(\.1))
      // the window, the page or a password field moved while the picture was taken: it is not handed out
      guard try page(w) == url, frame(w.ax) == w.rect, dark.allSatisfy({ frame($0.0) == $0.1 }), url.isEmpty || !covered(w) else { throw No("the window changed while looking: look again") }
      try inTime()
    }
    seen[key] = Seen(win: w, refs: refs, origin: w.rect.origin, scale: pic, url: url, asked: seen[key]?.asked)
    var out: [String: Any] = ["app": w.app.localizedName ?? "", "title": clip(w.title, 120), "url": clip(url, 300), "items": lines, "cut": cut, "w": Int(w.rect.width * pic), "h": Int(w.rect.height * pic)]
    if let im { out["jpeg"] = im.base64EncodedString() } else if !behind { out["note"] = "no picture: this window has more in it than could be checked for password fields. Scroll, or work with the items" } else { out["note"] = "no picture: that window is completely covered, so the browser stopped drawing it and loads no new page. The items are current. For a picture or a new page, ask the person to leave a strip of it in sight" }
    return out
  }
  func picture(_ w: Win, _ k: Double, _ dark: [CGRect]) async throws -> Data {
    let c = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
    guard let sw = c.windows.first(where: { $0.windowID == w.id && $0.owningApplication?.processID == w.app.processIdentifier }) else { throw No("that window cannot be pictured now") }
    let cfg = SCStreamConfiguration(); cfg.width = max(1, Int(w.rect.width * k)); cfg.height = max(1, Int(w.rect.height * k)); cfg.showsCursor = false
    cfg.ignoreShadowsSingleWindow = true
    let im = try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: sw), configuration: cfg)
    guard let g = CGContext(data: nil, width: im.width, height: im.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { throw No("no picture") }
    g.draw(im, in: CGRect(x: 0, y: 0, width: im.width, height: im.height)); g.setFillColor(CGColor(gray: 0, alpha: 1))
    for f in dark { g.fill(CGRect(x: (f.minX - w.rect.minX) * k, y: Double(im.height) - (f.maxY - w.rect.minY) * k, width: f.width * k, height: f.height * k)) }      // password fields are painted over, also when they show their text
    guard let out = g.makeImage() else { throw No("no picture") }
    for q in [0.7, 0.5, 0.35] { if let d = NSBitmapImageRep(cgImage: out).representation(using: .jpeg, properties: [.compressionFactor: q]), d.count < 780_000 { return d } }
    throw No("the picture is too large")
  }

  // MARK: act
  /// The element a step means: a number from the last look, or the spot in its picture.
  func target(_ a: [String: Any], _ s: Seen) throws -> E {
    if a["yes"] != nil { guard let e = s.asked else { throw No("look again, then do the step again") }; guard !role(e).isEmpty else { throw No("that item is not there any more: look again") }; return e }      // the very item they said yes to, wherever it is now
    if let n = a["ref"] as? Int { guard n >= 1, n <= s.refs.count, !role(s.refs[n - 1]).isEmpty else { throw No("number \(n) is not there any more: look again") }; return s.refs[n - 1] }
    guard let x = a["x"] as? Double ?? (a["x"] as? Int).map(Double.init), let y = a["y"] as? Double ?? (a["y"] as? Int).map(Double.init) else { throw No("say which item: its number, or x and y in the picture") }
    var hit: E?; let p = CGPoint(x: s.origin.x + x / s.scale, y: s.origin.y + y / s.scale), app = axApp(s.win.app)
    for i in 0..<4 {                                                 // a browser answers the first time with what it remembered: ask until it is stable and really covers the spot
      var now: E?; guard AXUIElementCopyElementAtPosition(app, Float(p.x), Float(p.y), &now) == .success, let now else { usleep(60_000); continue }
      let same = hit.map { CFEqual($0, now) } ?? false; hit = now
      if i > 0, same, frame(now)?.insetBy(dx: -2, dy: -2).contains(p) == true { break }
      usleep(60_000)
    }
    guard let h = hit, frame(h)?.insetBy(dx: -2, dy: -2).contains(p) == true else {
      // a spot past the edge of the screen: take the smallest item of the last look that covers it
      let here = s.refs.compactMap { e in frame(e).flatMap { $0.contains(p) ? (e, $0.width * $0.height) : nil } }.min { $0.1 < $1.1 }
      if let here { return here.0 }; throw No("nothing that can be used is at that spot")
    }
    var up: E? = h; for _ in 0..<60 { guard let u = up else { break }; if CFEqual(u, s.win.ax) { return h }; up = el(u, "AXParent") }
    throw No("another window of that app is at that spot: look at that one instead")
  }
  func pressable(_ e: E) -> E? { var up: E? = e; for _ in 0..<8 { guard let u = up else { return nil }; if actions(u).contains("AXPress") { return u }; if role(u) == "AXWindow" { return nil }; up = el(u, "AXParent") }; return nil }
  /// The words that say what a step will really do: on the item, and in the question it belongs to ("OK" under "Delete this file?").
  func meaning(_ e: E?, _ s: Seen) -> String {
    var t: [String] = []
    if let e { let p = pressable(e) ?? e; t.append(words(p).isEmpty ? words(e) : words(p)) }
    var up = e, box: E?; for _ in 0..<30 { guard let u = up else { break }; let r = role(u); if r == "AXSheet" || str(u, "AXSubrole").contains("Dialog") || str(u, "AXSubrole") == "AXApplicationAlert" { box = u; break }; if r == "AXWindow" { break }; up = el(u, "AXParent") }
    if box == nil { box = els(s.win.ax, "AXSheets").first }
    if let box { var q = [box], n = 0, said: [String] = []; while !q.isEmpty, n < 60 { let u = q.removeFirst(); n += 1; if role(u) == "AXStaticText" { said.append(str(u, "AXValue")) }; q += els(u, "AXChildren") }; t.append(clip(said.joined(separator: " "), 3000)) }
    return t.filter { !$0.isEmpty }.joined(separator: " | ")
  }
  /// The menu command behind a shortcut: its name says what it does (cmd+shift+D is Send in Mail), and whether it works in the background.
  func command(_ a: [String: Any], _ s: Seen) -> E? {
    let m = a["mods"] as? [String] ?? [], k = (a["key"] as? String ?? "").lowercased()
    guard a["kind"] as? String == "key", m.contains("cmd"), let bar = el(axApp(s.win.app), "AXMenuBar") else { return nil }
    let want = (m.contains("shift") ? 1 : 0) | (m.contains("alt") ? 2 : 0) | (m.contains("ctrl") ? 4 : 0), code = KEYS[k].map(Int.init); var n = 0
    func find(_ e: E, _ d: Int) -> E? {
      n += 1; if n > 1500 || d > 6 { return nil }
      if role(e) == "AXMenuItem", (attr(e, "AXMenuItemCmdModifiers") as? Int) == want {
        let c = str(e, "AXMenuItemCmdChar").lowercased(); if c == k && !c.isEmpty { return e }
        if c.isEmpty, let v = attr(e, "AXMenuItemCmdVirtualKey") as? Int, v == code { return e }
      }
      for x in els(e, "AXChildren") { if let f = find(x, d + 1) { return f } }
      return nil
    }
    return find(bar, 0)
  }
  /// Must the person say yes to this first? The words that are really there, or nil. Crew sends the list of words (risk) and says when the step itself is one (ask).
  func mustAsk(_ a: [String: Any], _ e: E?, _ s: Seen, _ cmd: E? = nil) -> String? {
    let kind = a["kind"] as? String ?? "", k = (a["key"] as? String ?? "").lowercased(), m = a["mods"] as? [String] ?? [], b = s.win.app.bundleIdentifier ?? ""
    var words = "", must = a["ask"] as? Bool == true
    let files = b.lowercased() == "com.apple.finder"                  // it opens programs: only selecting and moving around is quiet
    switch kind {
    case "press":
      words = meaning(e, s); if files, let e, pressable(e) != nil { must = true }
      if words.isEmpty, let e, !FIELDS.union(["AXRow", "AXCell"]).contains(role(e)) { must = true; words = "a " + String(role(e).dropFirst(2)).lowercased() + " without a name" }      // only the agent says what it is: the person decides
    case "fill", "type":
      if inList(b, TERMS) { must = true; words = "run: " + (a["text"] as? String ?? "") + " (typed, without Return)"; break }      // some programs act on single keys
      if strong(b), (a["text"] as? String ?? "").contains("\n") { must = true; words = "several lines: they may run" }
    case "key":
      let f = el(axApp(s.win.app), "AXFocusedUIElement"), field = f.map { FIELDS.contains(role($0)) } ?? false, plain = !m.contains { $0 != "shift" }
      if let cmd { words = label(cmd); if files { must = true }; break }
      if k == "return" || k == "enter" {
        if let f, !field { words = meaning(f, s) }                                            // it presses what is selected
        if let d = el(s.win.ax, "AXDefaultButton") ?? els(s.win.ax, "AXSheets").first.flatMap({ el($0, "AXDefaultButton") }) { words += (words.isEmpty ? "" : " | ") + meaning(d, s) }
        if inList(b, TERMS) { must = true; let line = clip(str(f ?? s.win.ax, "AXValue").split(separator: "\n").last.map(String.init) ?? "", 3000); words = "run: " + (line.isEmpty ? "a command that cannot be read here: look at the window first" : line); break }
        // quiet only where Return cannot send: a search field, the address bar (its address is checked), a new line in a document
        let chat = ["com.apple.mobilesms", "net.whatsapp", "com.tinyspeck", "ru.keepcoder", "org.telegram", "com.hnc.discord", "com.microsoft.teams", "org.whispersystems", "com.facebook.archon", "us.zoom", "com.openai", "com.google.gemini"].contains { b.lowercased().hasPrefix($0) }
        let quiet = f.map { f in field && (str(f, "AXSubrole") == "AXSearchField" || role(f) == "AXSearchField" || (browser(s.win.app) && !inPage(f)) || (role(f) == "AXTextArea" && s.url.isEmpty && !chat && !strong(b))) } ?? false
        if !quiet || !plain { must = true; if words.isEmpty { words = "Return in " + (f.map(label).flatMap { $0.isEmpty ? nil : $0 } ?? "that window") + ": it may send or confirm" }; if let t = typed[a["window"] as? String ?? ""] { words = "run: \(t) | \(words)" } }
      } else if (plain && ["tab", "escape", "esc", "left", "right", "up", "down", "home", "end", "pageup", "pagedown"].contains(k)) || (m == ["cmd"] && k == "a") || (field && plain && !inList(b, TERMS)) { break }      // moving, selecting, editing inside a field
      else { must = true; words = f.map { field ? "" : meaning($0, s) } ?? ""; words = "the " + (m + [k]).joined(separator: "+") + " key" + (words.isEmpty ? "" : " on " + clip(words, 200)) }
    default: return nil
    }
    if !must, let src = a["risk"] as? String {
      guard let re = try? NSRegularExpression(pattern: src, options: .caseInsensitive) else { return words.isEmpty ? k : words }      // cannot judge: ask
      must = re.firstMatch(in: words, range: NSRange(words.startIndex..., in: words)) != nil
    }
    return must ? words : nil
  }
  func current(_ a: [String: Any]) throws -> Seen {
    let key = a["window"] as? String ?? ""; guard let s = seen[key] else { throw No("look at that window first") }
    let w = try window(key), u = try page(w); try inTime(); guard u == s.url else { seen[key] = nil; throw No("the page changed since the last look: look again") }
    guard abs(w.rect.width - s.win.rect.width) < 2, abs(w.rect.height - s.win.rect.height) < 2 else { seen[key] = nil; throw No("the window changed size: look again") }
    return Seen(win: w, refs: s.refs, origin: w.rect.origin, scale: s.scale, url: u, asked: s.asked)
  }
  /// Keys go to the app's own current window: make that the one we mean, and only while the person is not in that app.
  func aim(_ s: Seen, _ e: E?, text: Bool = false) async throws {
    if front() == s.win.app.processIdentifier { throw No("the person is using \(s.win.app.localizedName ?? "that app") right now: typing would land in their window. press and fill still work; or wait") }
    let app = axApp(s.win.app)
    AXUIElementSetAttributeValue(s.win.ax, "AXMain" as CFString, kCFBooleanTrue)
    if let e { AXUIElementSetAttributeValue(e, "AXFocused" as CFString, kCFBooleanTrue) }
    await pause(80)
    let cur = el(app, "AXFocusedWindow") ?? el(app, "AXMainWindow"); try inTime(); guard let cur, CFEqual(cur, s.win.ax) else { throw No("that app has another window as its current one: typing is not possible in this one in the background. Use fill, or ask the person") }
    guard let f = el(app, "AXFocusedUIElement") else { if e != nil || text { throw No("that field does not take the cursor in the background: use fill") }; return }
    if secure(f) { throw No("that is a password field: only the person fills it in") }
    if let e, !CFEqual(f, e) { var up: E? = f, inside = false; for _ in 0..<6 { guard let u = up else { break }; if CFEqual(u, e) { inside = true; break }; up = el(u, "AXParent") }; if !inside { throw No("the cursor did not go into that field: use fill") } }
    try inTime()
    if text, !FIELDS.contains(role(f)) { throw No("the cursor is not in a text field: give the field's number") }      // a space or a letter presses or runs something elsewhere
  }
  func post(_ pid: pid_t, _ code: CGKeyCode, _ f: CGEventFlags, _ text: String? = nil) async throws {
    if front() == pid { throw No("stopped: the person went into that app") }      // right before every key
    for down in [true, false] { guard let ev = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { return }; ev.flags = f; if let text { let u = Array(text.utf16); ev.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u) }; ev.postToPid(pid); await pause(8) }
  }
  func act(_ a: [String: Any]) async throws -> [String: Any] {
    let s = try current(a), pid = s.win.app.processIdentifier, before = front(), began = Date(); var note = ""
    /// The step waits for the person, or goes on because they said yes to exactly these words.
    func held(_ e: E?, _ cmd: E? = nil, item: E? = nil) throws -> [String: Any]? {
      let must = mustAsk(a, e, s, cmd); try inTime()
      if let w = must, w.hasPrefix("run: "), w.count > 260 { throw No("that command is too long to show to the person in full: split it") }
      guard let words = must else { if a["yes"] != nil { throw No("that item changed since the person was asked: look again") }; return nil }
      if let yes = a["yes"] as? String { if yes == clip(words, 290) { return nil }; throw No("that item changed since the person was asked: look again") }
      seen[a["window"] as? String ?? ""]?.asked = e ?? item
      return ["ok": false, "held": true, "label": clip(words, 290), "app": s.win.app.localizedName ?? ""]
    }
    switch a["kind"] as? String ?? "" {
    case "press":
      let e = try target(a, s); if secure(e) { throw No("that is a password field: only the person fills it in") }
      if frameButton(e) { throw No("that closes, hides or moves the person's window") }
      if flag(e, "AXEnabled") == false { throw No("that item is switched off right now (some apps switch items off while they are in the background)") }
      if pressable(e) == nil {                                       // a row or a file: select it
        var up: E? = e; for _ in 0..<5 { guard let u = up else { break }; if settable(u, "AXSelected") { break }; up = role(u) == "AXWindow" ? nil : el(u, "AXParent") }
        if let u = up, settable(u, "AXSelected") {
          if let h = try held(e) { return h }
          AXUIElementSetAttributeValue(u, "AXSelected" as CFString, kCFBooleanTrue); await pause(120)
          guard flag(u, "AXSelected") == true else { throw No("that item cannot be selected in the background") }
          note = "selected, not opened"; break
        }
      }
      guard let p = pressable(e), !frameButton(p) else { throw No("that item cannot be pressed in the background") }
      if flag(p, "AXEnabled") == false { throw No("that item is switched off right now (some apps switch items off while they are in the background)") }
      if let h = try held(e) { return h }
      let r = AXUIElementPerformAction(p, "AXPress" as CFString); guard r != .actionUnsupported && r != .invalidUIElement else { throw No("the app did not take the press (\(r.rawValue))") }      // some apps (Word) answer with an error and do it
      if r != .success { note = "the app did not confirm it: check the picture" }
    case "fill":
      let e = try target(a, s), text = a["text"] as? String ?? ""; if secure(e) { throw No("that is a password field: only the person fills it in") }
      guard FIELDS.contains(role(e)) || settable(e, "AXValue") else { throw No("that is not a field") }
      if flag(e, "AXEnabled") == false { throw No("that field is switched off") }
      if webby(s), !inPage(e), badAddress(text) { throw No("only web addresses and searches go in the address bar") }
      if let h = try held(e) { return h }
      let old = str(e, "AXValue"); if settable(e, "AXValue") { AXUIElementSetAttributeValue(e, "AXValue" as CFString, text as CFString) }
      if !(await eventually(e, text, 900, s.win.app)) {
        guard str(e, "AXValue") == old else { throw No("the field took something else (\(clip(str(e, "AXValue"), 60))): check the picture") }
        if text.contains("\n") { throw No("that field does not take several lines in the background: fill it with one line") }
        if text.count > 500 { throw No("that field only takes typing in the background: at most 500 characters at a time") }
        try await aim(s, e, text: true); try await post(pid, 0, .maskCommand); for ch in text { try await post(pid, 0, [], String(ch)) }; _ = await eventually(e, text, 600, s.win.app)
        if str(e, "AXValue").trimmingCharacters(in: .whitespacesAndNewlines) != text.trimmingCharacters(in: .whitespacesAndNewlines) { note = "the field does not show exactly that text: check the picture" }
      }
    case "type":
      let e = a["ref"] != nil || a["x"] != nil ? try target(a, s) : nil, text = a["text"] as? String ?? ""
      if inList(s.win.app.bundleIdentifier ?? "", TERMS), text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) { throw No("one line at a time in a terminal: type it, then key=return") }      // a line break would run it
      try await aim(s, e, text: true)
      if webby(s), let f = el(axApp(s.win.app), "AXFocusedUIElement"), !inPage(f), badAddress(str(f, "AXValue") + text) || badAddress(text) { throw No("only web addresses and searches go in the address bar") }
      if let h = try held(nil, item: e) { return h }
      if strong(s.win.app.bundleIdentifier ?? "") { typed[a["window"] as? String ?? "", default: ""] += text }
      for ch in text { try await post(pid, 0, [], String(ch)) }
      if let f = el(axApp(s.win.app), "AXFocusedUIElement"), secure(f) { throw No("the cursor went into a password field: stopped") }
    case "key":
      let k = (a["key"] as? String ?? "").lowercased(), m = (a["mods"] as? [String] ?? []).map { $0.lowercased() }; guard let code = KEYS[k] else { throw No("that key is not available in the background") }
      if m.contains("cmd") && ["c", "x", "v", "q", "h", "m", "w"].contains(k) || m.contains("ctrl") && ["c", "x", "v"].contains(k) { throw No(["c", "x", "v"].contains(k) ? "the clipboard is the person's: use fill or type instead" : "that would hide or close the person's windows") }
      if m.contains("ctrl") && ["m", "j", "o"].contains(k) { throw No("use key=return") }
      let e = a["ref"] != nil || a["x"] != nil ? try target(a, s) : nil; try await aim(s, e)
      if k == "return" || k == "enter", webby(s), let f = el(axApp(s.win.app), "AXFocusedUIElement"), !inPage(f), badAddress(str(f, "AXValue")) { throw No("only web addresses and searches go in the address bar") }
      let cmd = command(a, s); if let cmd, flag(cmd, "AXEnabled") == false { throw No("\(label(cmd)) is switched off while that app is in the background: ask the person to do it, or use a button in the window") }
      if let h = try held(nil, cmd, item: e) { return h }
      if let cmd { let r = AXUIElementPerformAction(cmd, "AXPress" as CFString); guard r == .success || r == .cannotComplete else { throw No("the app did not take \(label(cmd))") }; break }
      if k == "return" || k == "enter" { typed[a["window"] as? String ?? ""] = nil }
      try await post(pid, code, m.reduce(into: CGEventFlags()) { if let f = MODS[$1] { $0.insert(f) } })
    case "scroll":
      let dy = a["dy"] as? Double ?? Double(a["dy"] as? Int ?? 0), e = a["ref"] != nil || a["x"] != nil ? try target(a, s) : s.win.ax
      if a["to"] as? Bool == true, AXUIElementPerformAction(e, "AXScrollToVisible" as CFString) == .success { break }
      if let moved = scrollPage(s, dy) { if !moved { note = "that is the end of the page" }; break }
      var up: E? = e, bar: E?; for _ in 0..<40 { guard let u = up else { break }; if let b = el(u, "AXVerticalScrollBar") { bar = b; break }; up = el(u, "AXParent") }
      if bar == nil { var q = [s.win.ax], n = 0; while !q.isEmpty, n < 400 { let u = q.removeFirst(); n += 1; if let b = el(u, "AXVerticalScrollBar") { bar = b; break }; q += els(u, "AXChildren") } }
      if let b = bar, let v = attr(b, "AXValue") as? Double, settable(b, "AXValue") {
        let part = (frame(b)?.height ?? 600), step = dy * 40 / max(part * 3, 600); AXUIElementSetAttributeValue(b, "AXValue" as CFString, max(0, min(1, v + step)) as CFNumber)
      } else { try await aim(s, nil); try await post(pid, dy < 0 ? 116 : 121, []) }
    default: throw No("unknown step")
    }
    nudge(s.win.app, s.win.ax); await pause(150)
    // an app that came forward by itself: the person gets their window back, and the agent is told
    if let now = front(), let b = before, now != b, !person(Date().timeIntervalSince(began) + 0.5) { AXUIElementSetAttributeValue(AXUIElementCreateApplication(b), "AXFrontmost" as CFString, kCFBooleanTrue); return ["note": "that step brought an app to the front; the person has their window back. Do not repeat it in the background: ask them", "front": true] }
    return note.isEmpty ? [:] : ["note": note]
  }

  /// A web page has no scroll bar to set: bring the item about that far away into sight. nil = not a page.
  func scrollPage(_ s: Seen, _ dy: Double) -> Bool? {
    var web: E?, q = [s.win.ax], n = 0
    while !q.isEmpty, n < 1500 { let u = q.removeFirst(); n += 1; if role(u) == "AXWebArea" { web = u; break }; q += els(u, "AXChildren") }
    guard let web, let view = (el(web, "AXParent").flatMap(frame) ?? frame(web)).map({ $0.intersection(s.win.rect) }), !view.isEmpty else { return nil }
    var out: [E] = []; n = 0; let end = Date().addingTimeInterval(2)      // what is out of sight sits flattened at the edge: its place in the page is its order
    func walk(_ e: E, _ d: Int) {
      n += 1; if n > 8000 || d > 60 || Date() > end { return }
      let k = els(e, "AXChildren")
      if k.isEmpty || ["AXButton", "AXLink", "AXHeading"].contains(role(e)), let f = frame(e), dy > 0 ? f.maxY >= view.maxY - 1 && f.minY > view.minY + 1 : f.minY <= view.minY + 1 && f.maxY < view.maxY - 1 { out.append(e); return }
      for c in k { walk(c, d + 1) }
    }
    walk(web, 0)
    if dy < 0 { out.reverse() }
    guard !out.isEmpty else { return false }
    return AXUIElementPerformAction(out[min(out.count - 1, max(0, Int(abs(dy)) - 1))], "AXScrollToVisible" as CFString) == .success
  }

  func answer(_ m: [String: Any]) async -> [String: Any] {
    stopAt = Date().addingTimeInterval(14)                           // the app ends this program after 18 s
    do {
      let a = m["act"] as? [String: Any] ?? [:]
      switch m["op"] as? String ?? "" {
      case "status": return status(ask: m["ask"] as? Bool == true)
      case "apps": return ["apps": apps()]
      case "allow":
        let plus = m["strong"] as? Bool == true
        for x in running() where allowed.contains(x.bundleIdentifier ?? "") && chromium(x) { AXUIElementSetAttributeValue(AXUIElementCreateApplication(x.processIdentifier), "AXEnhancedUserInterface" as CFString, kCFBooleanFalse) }      // leave the browser as it was
        woken = []; allowed = Set((m["apps"] as? [String] ?? []).filter { !never($0) && (plus || !strong($0)) }); seen = [:]; return ["allowed": allowed.count]
      case "act":
        guard AXIsProcessTrusted() else { throw No("this Mac has not allowed Valnivo Crew Accessibility (System Settings > Privacy & Security > Accessibility)") }
        if (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true { throw No("the Mac is locked: nothing is done until the person unlocks it") }
        switch a["kind"] as? String ?? "" {
        case "windows": return ["ok": true, "windows": windows().map { w -> [String: Any] in var o: [String: Any] = ["app": w.name, "id": w.id]; if let x = w.win { do { _ = try page(x); o["window"] = w.key; o["title"] = clip(w.title, 120) } catch { o["note"] = (error as? No)?.why ?? "not readable" } } else { o["title"] = clip(w.title, 120); o["note"] = w.note }; return o }]
        case "look": var r = try await look(a["window"] as? String ?? ""); r["ok"] = true; return r
        case "open": var r = try await open(a["app"] as? String ?? ""); r["ok"] = true; return r
        default: var r = try await act(a); if r["ok"] == nil { r["ok"] = true }; return r
        }
      default: throw No("unknown request")
      }
    } catch let e as No { return ["ok": false, "why": e.why] } catch { return ["ok": false, "why": "macOS refused: " + clip(error.localizedDescription, 120)] }
  }
}

@main struct Main {
  static func main() {
    _ = NSApplication.shared                                         // the window server's connection; no Dock icon, no window
    NSApp.setActivationPolicy(.prohibited)
    let h = Hands(); watchPerson()
    Thread.detachNewThread {                                         // the main thread keeps its run loop: without it the list of running apps never changes
      let q = DispatchQueue(label: "steps")                          // one at a time; the reader stays free to see the app go away in the middle of a step
      while let line = readLine(strippingNewline: true) {
        guard let m = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
        q.async { let done = DispatchSemaphore(value: 0)
        Task.detached {
          var r = await h.answer(m); r["id"] = m["id"]
          if let d = try? JSONSerialization.data(withJSONObject: r) { FileHandle.standardOutput.write(d + Data([10])) }
          done.signal()
        }
        done.wait() }
      }
      exit(0)                                                        // the app closed its end or ended: so does this
    }
    RunLoop.main.run()
  }
}
