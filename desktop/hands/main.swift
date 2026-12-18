// crew-hands: works in chosen apps of this Mac in the background. Valnivo Crew's app starts it when the person gives control and ends it with the
// control; it talks only to the app, one JSON line in, one out (docs/side-by-side-steps.md). It reads and operates windows through macOS Accessibility
// and takes pictures of single windows. It never uses the clipboard. Only in a take-over, after the person's yes to that, does it bring an app forward
// and use the real mouse and keyboard; otherwise events go to the chosen app's process alone.
import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ScreenCaptureKit

typealias E = AXUIElement
/// A browser stops drawing a window that is completely covered: it loads no new page and its picture is an old one (measured 18 Dec, Chrome 159). A strip in sight is enough.
let UNREAD = "the page in that window cannot be read yet: look again in a moment. If its window is completely covered, the browser loads nothing: ask the person to leave a strip of it in sight, or use take_over"
struct No: Error { let why: String; init(_ w: String) { why = w } }

// MARK: what it may never touch, whatever the person picked
let NEVER = ["eu.valnivo.", "com.1password", "com.agilebits", "com.apple.passwords", "com.apple.keychainaccess", "com.bitwarden", "com.lastpass", "com.dashlane", "org.keepassx", "com.nordsec.nordpass",
  "me.proton.pass", "in.sinew.enpass", "com.callpod.keeper", "com.markmcguill.strongbox", "com.keepersecurity", "com.roboform", "com.apple.wallet", "com.raycast", "com.runningwithcrayons.alfred", "com.stairways.keyboardmaestro", "org.hammerspoon", "com.apple.securityagent", "com.apple.localauthentication", "com.apple.loginwindow", "com.apple.scripteditor2", "com.apple.automator", "com.apple.shortcuts", "com.apple.activitymonitor", "com.apple.diskutility", "com.apple.migrateassistant"]
/// These can run any command on the Mac, so they need the person's own extra yes (terminals). In a plain terminal every Return is asked about too.
let TERMS = ["com.apple.terminal", "com.googlecode.iterm2", "dev.warp.", "com.mitchellh.ghostty", "org.alacritty", "net.kovidgoyal.kitty", "com.github.wez.wezterm", "co.zeit.hyper", "org.tabby", "com.wavetermdev", "dev.commandline"]
let CODERS = ["com.microsoft.vscode", "com.vscodium", "com.todesktop.230313mzl4w4u92", "com.google.antigravity", "com.exafunction.windsurf", "dev.zed.", "com.jetbrains.", "com.google.android.studio", "com.apple.dt.xcode", "com.anthropic.claudefordesktop", "com.openai.codex", "com.docker.docker", "com.utmapp.", "com.visualstudio.code.oss", "com.cursor", "com.trae", "dev.kiro", "com.panic.nova", "co.posit.positron", "com.postgresql.pgadmin", "com.citrix", "com.parallels", "com.vmware",
  "org.python.", "com.apple.screensharing", "com.apple.screencontinuity", "com.apple.remotedesktop", "com.apple.dt.", "org.vim.", "org.gnu.emacs", "com.teamviewer", "com.anydesk", "com.philandro.anydesk", "com.microsoft.rdc", "com.realvnc", "com.tigervnc", "com.rustdesk", "com.parsecgaming", "tv.parsec", "com.nomachine", "com.splashtop", "com.sublimetext", "com.sublimemerge", "com.barebones.", "com.coteditor", "com.macromates", "abnerworks.typora", "org.r-project", "com.rstudio", "com.mathworks", "com.wolfram", "org.octave", "org.blender", "com.github.", "com.termius", "com.royaltsx", "com.lemonmojo.royaltsx"]
func inList(_ b: String, _ l: [String]) -> Bool { let x = b.lowercased(); return l.contains { x.hasPrefix($0) } }
/// The Mac's own settings: only after the same extra yes, only on these pages, and every change is asked about. Pages by macOS's own names, the same in
/// every language. Not here, so closed: privacy and security, passwords and Touch ID, users, lock screen, accounts, iCloud, Wallet, Family, Screen Time;
/// nor General (sharing, login items, device management, reset) and Network (firewall), because their inner pages cannot be told apart.
let PAGES: Set<String> = ["wifi", "bluetooth", "battery", "accessibility", "appearance", "desktopAndDock", "displayAndBrightness", "controlCenter", "siri", "search", "wallpaper", "screenSaver", "notifications", "sounds", "focus", "gameCenter", "keyboard", "trackpad", "mouse", "printerAndScanner"]
let CLOSED = "settings:closed", CLOSEDWHY = "that page of the settings is closed to agents (privacy and security, passwords, users, accounts, general, network): the person does that"
func settings(_ b: String) -> Bool { b.lowercased() == "com.apple.systempreferences" }
func settingsPage(_ id: String) -> Bool { id.hasPrefix("com.apple.settings.") && PAGES.contains(String(id.dropFirst(19))) }
/// Developer tools this program does not know by name count too.
var kinds: [String: Bool] = [:]
func strong(_ b: String) -> Bool {
  if inList(b, TERMS) || inList(b, CODERS) || settings(b) { return true }; if let k = kinds[b] { return k }
  let c = NSWorkspace.shared.urlForApplication(withBundleIdentifier: b).flatMap { Bundle(url: $0) }?.object(forInfoDictionaryKey: "LSApplicationCategoryType") as? String, k = c == "public.app-category.developer-tools"
  kinds[b] = k; return k
}
/// In "all apps", an app that says nothing about what it is counts as one that may run commands.
func unknown(_ b: String) -> Bool { !b.lowercased().hasPrefix("com.apple.") && NSWorkspace.shared.urlForApplication(withBundleIdentifier: b).flatMap { Bundle(url: $0) }?.object(forInfoDictionaryKey: "LSApplicationCategoryType") == nil && !["org.mozilla", "com.google.chrome", "com.kagi", "app.zen-browser", "com.duckduckgo", "com.brave", "com.microsoft.edgemac", "com.operasoftware", "com.vivaldi", "company.thebrowser"].contains { b.lowercased().hasPrefix($0) } }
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
func browser(_ a: NSRunningApplication) -> Bool { browserId(a.bundleIdentifier ?? "") }
func browserId(_ id: String) -> Bool { let b = id.lowercased(); return chromiumId(id) || ["com.apple.safari", "org.mozilla", "com.kagi", "app.zen-browser", "com.duckduckgo"].contains { b.hasPrefix($0) } }
func chromium(_ a: NSRunningApplication) -> Bool { chromiumId(a.bundleIdentifier ?? "") }
func chromiumId(_ id: String) -> Bool { let b = id.lowercased(); return ["com.google.chrome", "org.chromium", "com.microsoft.edgemac", "com.brave", "company.thebrowser", "com.operasoftware", "com.vivaldi"].contains { b.hasPrefix($0) } }
/// As Crew cleans what it shows: signs nobody can see become spaces, or a yes would never match the question.
func clip(_ s: String, _ n: Int) -> String { let t = String(String.UnicodeScalarView(s.unicodeScalars.map { [.control, .format, .surrogate, .privateUse, .unassigned].contains($0.properties.generalCategory) ? " " : $0 })).split(whereSeparator: \.isWhitespace).joined(separator: " "); return t.count > n ? String(t.prefix(n)) + "…" : t }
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
/// Counts the take-overs: one ends every guard, or it would push the app back again.
var takes = 0
func guardFront(_ pid: pid_t, _ back: pid_t?, _ seconds: Double) {
  guard var back, back != pid else { return }; let n = takes
  Thread.detachNewThread {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end, n == takes {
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
struct Seen { let win: Win; var refs: [E]; let origin: CGPoint; let scale: Double; let url: String; /** the item the person is being asked about */ var asked: E?; /** asked while the agent had the real mouse */ var askedReal = false; /** the step that was asked about */ var askedStep = "" }
/// A step without the person's answer: a yes counts for exactly the step it was given for.
func stepKey(_ a: [String: Any]) -> String { var b = a; for k in ["yes", "ask", "risk"] { b[k] = nil }; return (try? JSONSerialization.data(withJSONObject: b, options: .sortedKeys)).map { String(decoding: $0, as: UTF8.self) } ?? "?" }

let out = NSLock()
/// One line to the app. Answers and events come from different threads.
func say(_ r: [String: Any]) { guard let d = try? JSONSerialization.data(withJSONObject: r) else { return }; out.lock(); FileHandle.standardOutput.write(d + Data([10])); out.unlock() }
/// The app whose right-click menu is open right now: closed on every way out.
var menuOf: pid_t = 0
func escape(_ p: pid_t) { for d in [true, false] { CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: d)?.postToPid(p) } }
func leave(_ h: Hands, back: Bool) -> Never { if menuOf != 0 { escape(menuOf); usleep(40_000); escape(menuOf); usleep(40_000) }; h.real.end(back: back); exit(0) }
func middle(_ e: E) -> CGPoint? { frame(e).flatMap { $0.width > 0 && $0.height > 0 ? CGPoint(x: $0.midX, y: $0.midY) : nil } }
/// Keys the Mac itself listens to: they would lead out of the app.
func systemKey(_ k: String, _ m: [String]) -> Bool {
  let c = m.contains("cmd"), t = m.contains("ctrl"), a = m.contains("alt"), s = m.contains("shift")
  if c && ["space", "tab", "escape", "esc"].contains(k) || t && (["space", "tab", "escape", "esc", "left", "right", "up", "down"].contains(k) || k.count == 1 && k.first!.isNumber) || a && ["space", "escape", "esc"].contains(k) { return true }
  return c && s && ["3", "4", "5", "6", "q"].contains(k) || c && t && ["q", "f", "d"].contains(k) || c && a && ["d", "q", "h", "m"].contains(k)
}
/// Cell text that leaves the sheet: it loads from or sends to the network, or starts something.
func reaches(_ t: String) -> Bool {
  guard let f = t.trimmingCharacters(in: .whitespacesAndNewlines.union(.controlCharacters)).precomposedStringWithCompatibilityMapping.first, "=+-@".contains(f) else { return false }
  let x = t.precomposedStringWithCompatibilityMapping; if ["://", "\\\\", "[", "|", "'"].contains(where: { x.contains($0) }) { return true }      // an address, another file, another program
  // only functions that are known to stay in the sheet: any other name, also one in another language, is asked about
  guard let re = try? NSRegularExpression(pattern: "([\\p{L}_][\\p{L}\\p{N}_.]*)\\s*\\(") else { return true }
  return re.matches(in: x, range: NSRange(x.startIndex..., in: x)).contains { m in Range(m.range(at: 1), in: x).map { !CALC.contains(x[$0].lowercased()) } ?? true }
}
let CALC: Set<String> = ["sum", "sumif", "sumifs", "average", "averageif", "averageifs", "min", "max", "minifs", "maxifs", "count", "counta", "countif", "countifs", "countblank", "round", "roundup", "rounddown", "int", "abs", "mod", "power", "sqrt", "product", "sumproduct", "median", "mode", "stdev", "var", "rank", "large", "small", "if", "ifs", "iferror", "ifna", "and", "or", "not", "xor", "switch", "vlookup", "hlookup", "xlookup", "lookup", "match", "xmatch", "index", "choose", "row", "rows", "column", "columns", "date", "datevalue", "day", "month", "year", "today", "now", "time", "hour", "minute", "second", "weekday", "weeknum", "workday", "networkdays", "edate", "eomonth", "datedif", "text", "value", "left", "right", "mid", "len", "find", "search", "substitute", "replace", "trim", "upper", "lower", "proper", "concat", "concatenate", "textjoin", "rept", "exact", "char", "code", "isblank", "iserror", "isnumber", "istext", "pi", "exp", "ln", "log", "log10", "sin", "cos", "tan", "pmt", "fv", "pv", "npv", "irr", "rate", "filter", "sort", "unique", "transpose", "sequence",
  "somme", "somme.si", "moyenne", "si", "nb", "nbval", "arrondi", "et", "ou", "recherchev", "recherchex", "aujourdhui", "suma", "promedio", "contar", "redondear", "si.error", "buscarv", "hoy", "summe", "summewenn", "mittelwert", "wenn", "anzahl", "runden", "und", "oder", "sverweis", "heute"]
/// Kinds of files that open as a document; everything else may run something.
let DOCS: Set<String> = ["txt", "md", "rtf", "rtfd", "pdf", "csv", "tsv", "json", "xml", "yaml", "yml", "log", "doc", "docx", "odt", "pages", "xls", "xlsx", "ods", "numbers", "ppt", "pptx", "odp", "key", "png", "jpg", "jpeg", "gif", "heic", "tif", "tiff", "bmp", "webp", "svg", "mp3", "m4a", "wav", "aac", "flac", "mp4", "mov", "m4v", "avi", "mkv", "epub", "ics", "vcf", "eml", "psd", "ai", "sketch", "fig"]
/// Places that hold settings or start things by themselves.
func guarded(_ path: String) -> Bool { let p = path.split(separator: "/").map { $0.lowercased() }; return p.contains { $0.hasPrefix(".") } || p.contains("library") || p.contains { $0.hasSuffix(".app") } || ["system", "usr", "bin", "sbin", "etc", "private", "applications", "opt"].contains(p.first ?? "system") }

func locked() -> Bool { (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true }

/// The real mouse and keyboard, for a moment, after the person's yes. It ends as soon as the person touches theirs.
final class Real: @unchecked Sendable {
  static let MARK: Int64 = 0x56_4C_4E_56
  private let lock = NSRecursiveLock()
  private var pid: pid_t = 0, until = Date.distantPast, back: pid_t?, home = CGPoint.zero, held = false, tap: CFMachPort?, loop: CFRunLoop?, round = 0, moved = 0.0, byPerson = false
  private var win: E?, winId: CGWindowID = 0, page: () throws -> Void = {}, looked = Date.distantPast
  func isOn(_ p: pid_t) -> Bool { lock.lock(); defer { lock.unlock() }; if pid != 0, Date() > until { end(back: true) }; return pid != 0 && pid == p }
  func on(_ a: NSRunningApplication) -> Bool { isOn(a.processIdentifier) }
  func begin(_ app: NSRunningApplication, _ w: Win, _ seconds: Double, _ check: @escaping () throws -> Void) async throws {
    let win = w.ax
    end(back: true)
    let still = Date().addingTimeInterval(5); while CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .mouseMoved) < 0.5 || CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .keyDown) < 0.5 { if Date() > still { throw No("the person is using the mouse or the keyboard right now: wait a moment, then ask again") }; await pause(80) }
    takes += 1; await pause(80)
    let was = front(), at = CGEvent(source: nil)?.location ?? .zero, p = app.processIdentifier
    try listen()
    lock.withLock { self.win = win; winId = w.id; page = check; looked = .distantPast; pid = p; until = Date().addingTimeInterval(seconds + 1); back = was; home = at; moved = 0; byPerson = false; round += 1 }
    say(["event": "real", "on": true]); let r = lock.withLock { round }
    Thread.detachNewThread { [self] in while lock.withLock({ pid != 0 && round == r }) { if lock.withLock({ Date() > until }) || locked() { if lock.withLock({ round == r }) { end(back: true) }; return }; usleep(200_000) } }
    await pause(600)
    AXUIElementPerformAction(win, "AXRaise" as CFString); AXUIElementSetAttributeValue(win, "AXMain" as CFString, kCFBooleanTrue); AXUIElementSetAttributeValue(AXUIElementCreateApplication(p), "AXFrontmost" as CFString, kCFBooleanTrue)
    for _ in 0..<25 { if front() == p { break }; await pause(60) }
    guard isOn(p) else { throw No("the person took the mouse back") }
    guard front() == p else { end(back: true); throw No("macOS did not bring that app forward") }
  }
  /// Every mouse and key event on this Mac passes here while it is on: one without this program's mark is the person's.
  private func listen() throws {
    let kinds: [CGEventType] = [.mouseMoved, .leftMouseDown, .rightMouseDown, .otherMouseDown, .leftMouseDragged, .rightMouseDragged, .scrollWheel, .keyDown, .flagsChanged]
    let me = Unmanaged.passUnretained(self).toOpaque()
    guard let t = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap, eventsOfInterest: kinds.reduce(0) { $0 | 1 << UInt64($1.rawValue) }, callback: { _, type, ev, me in
      let r = Unmanaged<Real>.fromOpaque(me!).takeUnretainedValue()
      if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput { r.end(back: true); return Unmanaged.passUnretained(ev) }      // it cannot see the person any more
      if ev.getIntegerValueField(.eventSourceUserData) != Real.MARK { r.person(type, ev) }
      return Unmanaged.passUnretained(ev)
    }, userInfo: me) else { throw No("this Mac does not let Valnivo see when the person moves the mouse, so it cannot take over") }
    lock.withLock { tap = t }; let ready = DispatchSemaphore(value: 0)
    Thread.detachNewThread { [self] in
      let src = CFMachPortCreateRunLoopSource(nil, t, 0); CFRunLoopAddSource(CFRunLoopGetCurrent(), src, .commonModes); CGEvent.tapEnable(tap: t, enable: true); lock.withLock { loop = CFRunLoopGetCurrent() }; ready.signal(); CFRunLoopRun()
    }
    ready.wait()
  }
  private func person(_ type: CGEventType, _ ev: CGEvent) {
    lock.lock(); defer { lock.unlock() }; guard pid != 0 else { return }
    if type == .mouseMoved { moved += hypot(ev.getDoubleValueField(.mouseEventDeltaX), ev.getDoubleValueField(.mouseEventDeltaY)); if moved < 5 { return } }      // a table that shakes is not a person
    byPerson = true; end(back: false)
  }
  /// Give it back. back: also the window that was in front and the place of the mouse.
  func end(back again: Bool) {
    lock.lock(); guard pid != 0 else { lock.unlock(); return }
    let (b, at, p) = (back, home, pid); pid = 0; win = nil; page = {}; until = .distantPast
    if held, let up = CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: CGEvent(source: nil)?.location ?? at, mouseButton: .left) { up.setIntegerValueField(.eventSourceUserData, value: Real.MARK); up.post(tap: .cghidEventTap) }; held = false
    if let t = tap { CGEvent.tapEnable(tap: t, enable: false); CFMachPortInvalidate(t) }; if let l = loop { CFRunLoopStop(l) }; tap = nil; loop = nil; lock.unlock()
    if again { if let b, front() == p { AXUIElementSetAttributeValue(AXUIElementCreateApplication(b), "AXFrontmost" as CFString, kCFBooleanTrue) }; CGWarpMouseCursorPosition(at) }
    say(["event": "real", "on": false])
  }
  /// The last look before every event: still the agent's turn, the right app in front, and at that spot no other app's window.
  /// The yes was for one window: the cursor is in it or in its own sheet, the spot is on it, and its page is one the agent may use.
  func inside(_ p: pid_t, _ at: CGPoint?) throws {
    guard let win = lock.withLock({ self.win }) else { throw No("the time with the mouse is over") }
    let cur = el(AXUIElementCreateApplication(p), "AXFocusedWindow"), sheets = els(win, "AXSheets") + els(win, "AXChildren").filter { role($0) == "AXSheet" }
    guard let cur, CFEqual(cur, win) || sheets.contains(where: { CFEqual($0, cur) }) else { throw No("another window of that app is in use now: the yes was for one window only") }
    if let at {
      guard let o = Real.owner(at), o.pid == p else { throw No("another window is at that spot") }
      guard o.id == lock.withLock({ winId }) || o.layer == 101 || sheets.contains(where: { frame($0)?.contains(at) == true && frame($0).map { abs($0.width - o.rect.width) < 3 } == true }) else { throw No("another window of that app is at that spot: the yes was for one window only") }      // 101 = an open menu or list
    }
    if Date().timeIntervalSince(lock.withLock { looked }) > 0.25 { try lock.withLock { page }(); lock.withLock { looked = Date() } }
  }
  func send(_ ev: CGEvent, _ p: pid_t, _ at: CGPoint?, up: Bool = false) throws {
    if up, isOn(p) { ev.setIntegerValueField(.eventSourceUserData, value: Real.MARK); ev.post(tap: .cghidEventTap); return }      // what went down comes up
    guard isOn(p) else { throw No(lock.withLock { byPerson } ? "the person took the mouse back: go on in the background, or ask in the chat" : "the time with the mouse is over") }
    guard front() == p else { end(back: false); throw No("another app came to the front: the mouse was given back") }
    if locked() { end(back: false); throw No("the Mac is locked") }
    try inside(p, at)
    lock.lock(); defer { lock.unlock() }; guard pid == p else { throw No("the person took the mouse back") }
    ev.setIntegerValueField(.eventSourceUserData, value: Real.MARK); ev.post(tap: .cghidEventTap)
  }
  /// Whose window is on top at this spot? The menu bar and the Dock belong to the Mac.
  static func owner(_ p: CGPoint) -> (pid: pid_t, id: CGWindowID, layer: Int, rect: CGRect)? {
    for d in (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? [] {
      guard (d["kCGWindowAlpha"] as? Double ?? 1) > 0.02, let b = d["kCGWindowBounds"], let r = CGRect(dictionaryRepresentation: b as! CFDictionary), r.contains(p) else { continue }
      if let l = d["kCGWindowLayer"] as? Int, l >= 2_000 || l == 500 { continue }      // the cursor, and the little picture of what is being dragged
      return (pid_t(d["kCGWindowOwnerPID"] as? Int ?? 0), CGWindowID(d["kCGWindowNumber"] as? Int ?? 0), d["kCGWindowLayer"] as? Int ?? 0, r)
    }
    return nil
  }
  private func mouse(_ t: CGEventType, _ at: CGPoint, _ p: pid_t, right: Bool = false, clicks: Int64 = 1, check: Bool = true, up: Bool = false) throws { guard let ev = CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: at, mouseButton: right ? .right : .left) else { throw No("macOS gave no mouse event") }; ev.setIntegerValueField(.mouseEventClickState, value: clicks); ev.flags = []; try send(ev, p, check ? at : nil, up: up) }
  func click(_ at: CGPoint, _ p: pid_t, right: Bool = false, twice: Bool = false) async throws {
    try mouse(.mouseMoved, at, p); await pause(60)
    for n in 1...(twice ? 2 : 1) { lock.withLock { held = !right }; try mouse(right ? .rightMouseDown : .leftMouseDown, at, p, right: right, clicks: Int64(n)); await pause(40); try mouse(right ? .rightMouseUp : .leftMouseUp, at, p, right: right, clicks: Int64(n), up: true); lock.withLock { held = false }; await pause(60) }
  }
  func drag(_ a: CGPoint, _ b: CGPoint, _ p: pid_t) async throws {
    try inside(p, b)
    try mouse(.mouseMoved, a, p); await pause(60); lock.withLock { held = true }; try mouse(.leftMouseDown, a, p); await pause(180)
    do { for i in 1...20 { let k = Double(i) / 20; try mouse(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k), p, check: false); await pause(18) }; await pause(250); try inside(p, b); try mouse(.leftMouseUp, b, p, up: true) } catch {
      if isOn(p) { for d in [true, false] { if let k = CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: d) { k.setIntegerValueField(.eventSourceUserData, value: Real.MARK); k.post(tap: .cghidEventTap) } }; await pause(120) }      // called off: letting go would drop it here
      end(back: true); throw error
    }
    lock.withLock { held = false }
  }
  func scroll(_ dy: Int, _ at: CGPoint, _ p: pid_t) async throws {
    try mouse(.mouseMoved, at, p)
    for _ in 0..<min(50, abs(dy)) { guard let ev = CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: dy > 0 ? -2 : 2, wheel2: 0, wheel3: 0) else { return }; try send(ev, p, at); await pause(15) }
  }
}

final class Hands {
  var allowed: Set<String> = []
  var all = false, plus = false, quiet = false      // the person's choices at Start: every app, also those that run commands, no questions
  func may(_ id: String?) -> Bool { guard let id, !never(id) else { return false }; return all ? plus || !strong(id) && !unknown(id) : allowed.contains(id) }
  let real = Real()
  var dropWords = ""                             // where a drag ends, for the question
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
  /// A browser can be given an address: it then gets a new window of its own, and the person's windows and tabs stay as they are.
  func open(_ id: String, _ address: String? = nil) async throws -> [String: Any] {
    let id = all && !id.contains(".") ? apps().first { ($0["name"] as? String ?? "").lowercased() == id.lowercased() }?["id"] as? String ?? id : id
    guard may(id), let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) else { throw No(all ? "there is no such app here that may be used" : "that app is not one the person chose") }
    guard let address else { return try await launch(url, nil) }
    guard let u = URL(string: address), ["http", "https"].contains(u.scheme?.lowercased() ?? ""), !badPage(address) else { throw No("that page is off limits (Crew's own pages, browser settings, password sites)") }
    let on = NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier?.lowercased() == id.lowercased() }
    let mine = on.flatMap { $0.processIdentifier == front() ? el(axApp($0), "AXFocusedWindow") : nil }      // the person is in that browser: their window comes back to the front
    let had = Set(on.map { els(axApp($0), "AXWindows").map { CFHash($0) } } ?? [])
    guard chromiumId(id) || browserId(id) && had.isEmpty else { throw No(browserId(id) ? "that browser opens no window of its own in the background: use go in a window of it that shows no page of the person's, or ask them to open a new one" : "that app is not a browser") }
    let before = front(), c = NSWorkspace.OpenConfiguration(); c.activates = false; c.addsToRecentItems = false; c.promptsUserIfNeeded = false
    do {
      if chromiumId(id) { c.arguments = ["--new-window", u.absoluteString]; c.createsNewApplicationInstance = on != nil; _ = try await NSWorkspace.shared.openApplication(at: url, configuration: c) }      // a second start hands the address to the browser that runs, and ends
      else { _ = try await NSWorkspace.shared.open([u], withApplicationAt: url, configuration: c) }
    } catch { throw No("macOS did not open it: " + clip(error.localizedDescription, 100)) }
    let end = Date().addingTimeInterval(10); var pid: pid_t = 0, new = false
    while Date() < end, !new {
      await pause(80)
      for a in NSWorkspace.shared.runningApplications where a.bundleIdentifier?.lowercased() == id.lowercased() && !a.isTerminated && a.isFinishedLaunching {
        if pid != a.processIdentifier, a.processIdentifier == on?.processIdentifier || on == nil { pid = a.processIdentifier; guardFront(pid, before, 10) }
        if els(axApp(a), "AXWindows").contains(where: { !had.contains(CFHash($0)) }) { new = true }
      }
    }
    if let on, let mine { for _ in 0..<12 { await pause(80); if let f = el(axApp(on), "AXFocusedWindow"), !CFEqual(f, mine) { AXUIElementSetAttributeValue(mine, "AXMain" as CFString, kCFBooleanTrue); AXUIElementPerformAction(mine, "AXRaise" as CFString) } } }
    else { await pause(500) }
    return new ? ["went": true, "note": "its new window is in the windows list"] : ["note": "it shows no new window yet: call windows again in a moment"]
  }
  /// Start an app, or a file in it, behind the person's window.
  func launch(_ url: URL, _ file: URL?) async throws -> [String: Any] {
    let before = front(), c = NSWorkspace.OpenConfiguration(); c.activates = false; c.addsToRecentItems = false; c.promptsUserIfNeeded = false
    let a: NSRunningApplication; do { a = try await file == nil ? NSWorkspace.shared.openApplication(at: url, configuration: c) : NSWorkspace.shared.open([file!], withApplicationAt: url, configuration: c) } catch { throw No("macOS did not open it: " + clip(error.localizedDescription, 100)) }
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
    for a in running() where may(a.bundleIdentifier) {
      let mine = info.filter { ($0["kCGWindowOwnerPID"] as? Int) == Int(a.processIdentifier) && ($0["kCGWindowLayer"] as? Int) == 0 }
      var taken = Set<CGWindowID>()
      for w in els(axApp(a), "AXWindows") {
        let title = str(w, "AXTitle"), name = a.localizedName ?? ""
        guard let r = frame(w), r.width > 60, r.height > 40 else { continue }
        if chromium(a), title.isEmpty, str(w, "AXSubrole") == "AXUnknown" { continue }      // the strips of a full screen window, no windows
        let small = flag(w, "AXMinimized") == true
        let same = mine.compactMap { d -> CGWindowID? in
          guard let b = d["kCGWindowBounds"], let q = CGRect(dictionaryRepresentation: b as! CFDictionary), let n = d["kCGWindowNumber"] as? Int, !taken.contains(CGWindowID(n)) else { return nil }
          let t = d["kCGWindowName"] as? String
          return abs(q.minX - r.minX) < 2 && abs(q.minY - r.minY) < 2 && abs(q.width - r.width) < 2 && abs(q.height - r.height) < 2 && (t == nil || t!.isEmpty || title.isEmpty || t == title || title.hasPrefix(t!) || t!.hasPrefix(title)) ? CGWindowID(n) : nil
        }
        guard let id = same.first else { continue }
        taken.insert(id); out.append(("w\(id)", Win(app: a, ax: w, id: id, title: title, rect: r), name, title, small ? "minimized: restore brings it back" : "", a.bundleIdentifier ?? ""))
      }
    }
    return out
  }
  func window(_ key: String) throws -> Win {
    guard let w = windows().first(where: { $0.key == key && $0.win != nil })?.win else { throw No("that window is not open any more, or it is not one of the apps the person chose: call windows") }
    return w
  }
  /// The page a browser window shows ("" for an app without pages). An app with a page whose address cannot be read is refused.
  /// The page System Settings shows: the chosen line of its side list. One that cannot be told is closed.
  func settingsNow(_ w: Win) throws -> String {
    var q = [w.ax], n = 0, rows: [E] = []
    while !q.isEmpty, n < 400 { let u = q.removeFirst(); n += 1; if role(u) == "AXOutline" { rows = els(u, "AXSelectedRows"); if rows.isEmpty { rows = els(u, "AXRows").filter { flag($0, "AXSelected") == true } }; break }; q += els(u, "AXChildren") }
    var id = ""; q = rows.count == 1 ? rows : []; n = 0
    while !q.isEmpty, n < 40 { let u = q.removeFirst(); n += 1; let i = str(u, "AXIdentifier"); if i.hasPrefix("com.apple.") { id = i; break }; q += els(u, "AXChildren") }
    return settingsPage(id) ? id : CLOSED                          // also one that cannot be told
  }
  func page(_ w: Win) throws -> String {
    if settings(w.app.bundleIdentifier ?? "") { return try settingsNow(w) }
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

  /// A browser that is asked for the first time needs a moment until its page can be read. One that is completely covered never gets there.
  func ready(_ w: Win) async {
    guard browser(w.app), flag(w.ax, "AXMinimized") != true, !covered(w) else { return }
    let end = min(stopAt.addingTimeInterval(-8), Date().addingTimeInterval(4))
    while Date() < end { do { _ = try page(w); return } catch { guard (error as? No)?.why == UNREAD else { return } }; nudge(w.app, w.ax); await pause(150) }
  }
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
    let w = try window(key); if flag(w.ax, "AXMinimized") == true { throw No("that window is minimized: restore brings it back") }
    nudge(w.app, w.ax); await pause(40); let url = try page(w), pic = min(1, 1280 / max(w.rect.width, w.rect.height)), end = Date().addingTimeInterval(3.5)
    var refs: [E] = [], lines: [[String: Any]] = [], dark: [(E, CGRect)] = [], n = 0, cut = false, short = false
    let focused = el(axApp(w.app), "AXFocusedUIElement")
    func walk(_ e: E, _ d: Int, _ box: CGRect) {
      n += 1; if n > 6000 || Date() > end { cut = true; short = true; return }; if d > 60 { short = true; return }
      let r = role(e), f = frame(e), vis = f.map { $0.intersection(box) } ?? .null
      if let f, f.width > 0, f.height > 0, vis.isNull || vis.isEmpty, r != "AXGroup" { return }                // scrolled out of sight
      if secure(e) { if let f { dark.append((e, f)) } }
      if frameButton(e) { return }
      if url == CLOSED, !nav(e) { return kids(e, d, box) }                     // a closed page: only the way to the open ones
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
    try inTime(); guard try page(w) == url else { throw No("the page changed while looking: look again") }      // what was read belongs to the page it started on
    var im: Data?
    let behind = !url.isEmpty && url != CLOSED && !settings(w.app.bundleIdentifier ?? "") && covered(w)
    if behind || short || url == CLOSED { im = nil } else {
      im = try await picture(w, pic, dark.map(\.1))
      // the window, the page or a password field moved while the picture was taken: it is not handed out
      guard try page(w) == url, frame(w.ax) == w.rect, dark.allSatisfy({ frame($0.0) == $0.1 }), url.isEmpty || settings(w.app.bundleIdentifier ?? "") || !covered(w) else { throw No("the window changed while looking: look again") }
      try inTime()
    }
    seen[key] = Seen(win: w, refs: refs, origin: w.rect.origin, scale: pic, url: url, asked: seen[key]?.asked, askedReal: seen[key]?.askedReal ?? false, askedStep: seen[key]?.askedStep ?? "")
    var out: [String: Any] = ["app": w.app.localizedName ?? "", "title": clip(w.title, 120), "url": clip(url, 300), "items": lines, "cut": cut, "w": Int(w.rect.width * pic), "h": Int(w.rect.height * pic)]
    if url == CLOSED { out["note"] = CLOSEDWHY + ". The items are the way to the open pages" } else if let im { out["jpeg"] = im.base64EncodedString() } else if !behind { out["note"] = "no picture: this window has more in it than could be checked for password fields. Scroll, or work with the items" } else { out["note"] = "no picture: that window is completely covered, so the browser stopped drawing it and loads no new page. The items are current. For a picture or a new page, ask the person to leave a strip of it in sight" }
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
    guard a["kind"] as? String == "key", m.contains("cmd"), case let bars = menus(s), !bars.isEmpty else { return nil }
    let want = (m.contains("shift") ? 1 : 0) | (m.contains("alt") ? 2 : 0) | (m.contains("ctrl") ? 4 : 0), code = KEYS[k].map(Int.init); var n = 0
    func find(_ e: E, _ d: Int) -> E? {
      if services(e) { return nil }; n += 1; if n > 1500 || d > 6 { return nil }
      if role(e) == "AXMenuItem", (attr(e, "AXMenuItemCmdModifiers") as? Int) == want {
        let c = str(e, "AXMenuItemCmdChar").lowercased(); if c == k && !c.isEmpty { return e }
        if c.isEmpty, let v = attr(e, "AXMenuItemCmdVirtualKey") as? Int, v == code { return e }
      }
      for x in els(e, "AXChildren") { if let f = find(x, d + 1) { return f } }
      return nil
    }
    for b in bars { if let f = find(b, 0) { return f } }; return nil
  }
  /// Must the person say yes to this first? The words that are really there, or nil. Crew sends the list of words (risk) and says when the step itself is one (ask).
  func mustAsk(_ a: [String: Any], _ e: E?, _ s: Seen, _ cmd: E? = nil) -> String? {
    guard settings(s.win.app.bundleIdentifier ?? "") else { return asks(a, e, s, cmd) }
    // settings: every change is asked about, in every mode, with the page, the item and how it is now
    let kind = a["kind"] as? String ?? "", k = (a["key"] as? String ?? "").lowercased(); if !["press", "fill", "type", "key", "menu", "drag"].contains(kind) { return nil }
    if a["ask"] as? Bool != true, kind == "press" && e.map(nav) == true || kind == "key" && ["tab", "pageup", "pagedown"].contains(k) { return nil }
    let e = kind == "menu" ? nil : e ?? el(axApp(s.win.app), "AXFocusedUIElement")      // keys go where the cursor is
    let t = e.map { pressable($0) ?? $0 }, now = t.map(state)
    var key = "", item = ""
    if kind == "key" {
      key = "the " + ((a["mods"] as? [String] ?? []) + [k]).joined(separator: "+") + " key"
      if let cmd { key += ": " + label(cmd) } else if ["return", "enter"].contains(k), let d = el(s.win.ax, "AXDefaultButton") { key += ": " + label(d) }
    }
    if let x = e {
      let y = t ?? x, said = meaning(x, s); if role(y) == "AXMenuItem", let o = owner(y) { item = o + ": " }
      if words(y).isEmpty, words(x).isEmpty { item += beside(y) + (said.isEmpty ? "" : " | ") }
      item += said
    }
    let what = [key, kind == "menu" ? (a["path"] as? [String] ?? []).joined(separator: " > ") : item, (a["pick"] as? String).map { "choose \"\($0)\"" } ?? "", ["fill", "type"].contains(kind) ? "put in: \(a["text"] as? String ?? "")" : ""].filter { !$0.isEmpty }.joined(separator: " | ")
    return "Settings, \(s.win.title): \(what)" + (now.map { $0.isEmpty ? "" : " (now \($0))" } ?? "")
  }
  /// How an item is now: on or off, the choice, the number.
  func state(_ e: E) -> String {
    let v = attr(e, "AXValue"); if let n = v as? Int, ["AXCheckBox", "AXSwitch", "AXRadioButton"].contains(role(e)) { return n == 0 ? "off" : "on" }
    return (v as? String).map { clip($0, 60) } ?? (v as? NSNumber).map { String(format: "%g", (($0.doubleValue * 100).rounded() / 100)) } ?? ""
  }
  /// An item without a name of its own: the words on the same line.
  func beside(_ e: E) -> String {
    guard let f = frame(e) else { return "" }; var up = el(e, "AXParent")
    for _ in 0..<4 {
      guard let u = up, !["AXWindow", "AXSplitGroup"].contains(role(u)) else { break }; var q = [u], n = 0, l: [(CGFloat, String)] = []
      while !q.isEmpty, n < 200 { let x = q.removeFirst(); n += 1; if role(x) == "AXStaticText", let g = frame(x), g.minY < f.maxY, g.maxY > f.minY, !str(x, "AXValue").isEmpty { l.append((g.minX, str(x, "AXValue"))) }; q += els(x, "AXChildren") }
      if !l.isEmpty { return clip(l.sorted { $0.0 < $1.0 }.map(\.1).joined(separator: " "), 120) }; up = el(u, "AXParent")
    }
    return ""
  }
  /// The list a menu entry belongs to.
  func owner(_ e: E) -> String? { var up = el(e, "AXParent"); for _ in 0..<4 { guard let u = up else { return nil }; if ["AXPopUpButton", "AXMenuButton"].contains(role(u)) { let n = words(u); return (n.isEmpty ? beside(u) : n) + " (now \(state(u)))" }; up = el(u, "AXParent") }; return nil }
  /// The list of pages, and back and forward: they change nothing. A page that is closed cannot be chosen.
  func nav(_ e: E) -> Bool { var up: E? = e; for _ in 0..<6 { guard let u = up else { return false }; let i = str(u, "AXIdentifier"); if ["chevron.backward", "chevron.forward"].contains(i) || settingsPage(i) && inside(u, "AXOutline") { return true }; up = el(u, "AXParent") }; return false }
  func closedPage(_ e: E) -> Bool { var q = [e], n = 0, up: E? = e; for _ in 0..<4 { guard let u = up else { break }; q.append(u); if role(u) == "AXRow" { break }; up = el(u, "AXParent") }; guard inside(e, "AXOutline") else { return false }; while !q.isEmpty, n < 40 { let u = q.removeFirst(); n += 1; let i = str(u, "AXIdentifier"); if i.hasPrefix("com.apple."), !i.contains("sidebar") { return !settingsPage(i) }; if ["AXRow", "AXCell"].contains(role(u)) { q += els(u, "AXChildren") } }; return true }
  func inside(_ e: E, _ what: String) -> Bool { var up: E? = e; for _ in 0..<12 { guard let u = up else { return false }; if role(u) == what { return true }; if role(u) == "AXWindow" { return false }; up = el(u, "AXParent") }; return false }
  func asks(_ a: [String: Any], _ e: E?, _ s: Seen, _ cmd: E?) -> String? {
    let kind = a["kind"] as? String ?? "", k = (a["key"] as? String ?? "").lowercased(), m = a["mods"] as? [String] ?? [], b = s.win.app.bundleIdentifier ?? ""
    var words = "", must = a["ask"] as? Bool == true
    let code = strong(b), sheet = sheety(s)
    let files = b.lowercased() == "com.apple.finder"                  // it opens programs: only selecting and moving around is quiet
    switch kind {
    case "take": return "use your mouse and keyboard in \(s.win.app.localizedName ?? "that app") for up to \(a["seconds"] as? Int ?? 0) seconds"
    case "drag": words = meaning(e, s); if words.isEmpty { words = "an item without a name" }; words = "drag " + words + " to " + (dropWords.isEmpty ? "a spot without a name" : dropWords); if files || code { must = true }; if dropWords.isEmpty { must = must || !quiet }
    case "menu": words = (a["path"] as? [String] ?? []).joined(separator: " > "); if let cmd { words = words + (label(cmd).isEmpty ? "" : " | " + label(cmd)) }; if closes(cmd, words) { must = must || !quiet }; if files && !harmless(cmd, ["a", "n", "1", "2", "3", "4", "[", "]"]) || code && !harmless(cmd, ["s", "z", "f", "a"]) { must = true }
    case "cells":
      let v = (a["values"] as? [[String]] ?? []).flatMap { $0 }; if v.isEmpty { return nil }
      let x = v.filter(reaches); if !x.isEmpty { must = true; words = "put this in \(a["range"] as? String ?? "a cell"): " + x.joined(separator: " ; ") } else { words = "write in the cells \(a["range"] as? String ?? "")" }
    case "press":
      words = meaning(e, s); if files, let e, pressable(e) != nil { must = must || !quiet }
      if code, e.map({ !FIELDS.union(["AXRow", "AXCell", "AXRadioButton", "AXTabButton", "AXDisclosureTriangle", "AXScrollBar"]).contains(role($0)) }) ?? true { must = true }
      if a["button"] as? String == "right" {                          // reading its menu asks nothing; a command of it is asked about like any other
        guard let p = a["pick"] as? String else { return nil }; words = p + (words.isEmpty ? "" : " | " + words)
        if closes(nil, p) { must = must || !quiet }; if files { must = true }
      } else {
      if let p = a["pick"] as? String { words = (words.isEmpty ? e.map { beside(pressable($0) ?? $0) } ?? "" : words) + ": choose \"\(p)\"" + (e.map { " (now \(state(pressable($0) ?? $0)))" } ?? ""); if files { must = true } }
      if e == nil { words = "a spot without a name"; must = must || !quiet }
      if let e, role(pressable(e) ?? e) == "AXButton", let p = panel(s) { must = true; words = words + " | " + p }
      // a browser's own list of downloads: a press there opens the file
      if let e, browser(s.win.app), !inPage(e), !["AXRadioButton", "AXTextField"].contains(role(e)), words.range(of: "(^|[^\\p{L}])(open|ouvrir|abrir|öffnen|apri|run|install)([^\\p{L}]|$)|\\.(?!com\\b|org\\b|net\\b|eu\\b|lu\\b)[a-z][a-z0-9]{1,9}(\\s|,|\\)|\\||$)", options: [.regularExpression, .caseInsensitive]) != nil { must = true }
      if !quiet, words.isEmpty, let e, !FIELDS.union(["AXRow", "AXCell"]).contains(role(e)) { must = true; words = "a " + String(role(e).dropFirst(2)).lowercased() + " without a name" } }      // only the agent says what it is: the person decides
    case "fill", "type":
      if inList(b, TERMS) { must = true; words = "run: " + (a["text"] as? String ?? "") + " (typed, without Return)"; break }      // some programs act on single keys
      let text = a["text"] as? String ?? "", f = el(axApp(s.win.app), "AXFocusedUIElement")
      if code, text.contains("\n") { must = true; words = "several lines: they may run" }
      if sheet { let whole = kind == "fill" ? text : (typed[a["window"] as? String ?? ""] ?? "") + text, now = kind == "type" ? (f.map { str($0, "AXValue") } ?? "") + text : text; if let x = [whole, now].first(where: reaches) { must = true; words = "put this in a cell: \(x)" } }
      if kind == "type", real.on(s.win.app), f.map({ !FIELDS.contains(role($0)) }) ?? true { must = must || !quiet || code; words = "type \"\(text)\" where no text field is" + (f.map { " | " + meaning($0, s) } ?? "") }      // letters and spaces press things there
    case "key":
      let f = el(axApp(s.win.app), "AXFocusedUIElement"), field = f.map { FIELDS.contains(role($0)) } ?? false, plain = !m.contains { $0 != "shift" }
      if sheet, let x = [typed[a["window"] as? String ?? ""] ?? "", f.map { str($0, "AXValue") } ?? ""].first(where: reaches) { must = true; words = "finish this cell: \(x)"; break }
      if let cmd { words = label(cmd); if closes(cmd, words) { must = must || !quiet }; if files { must = must || !quiet || !harmless(cmd, ["a", "n", "1", "2", "3", "4", "[", "]"]) }; if code, !harmless(cmd, ["s", "z", "f", "a"]) { must = true }; break }
      if k == "return" || k == "enter" || k == "space", let p = panel(s), k != "space" || !field { must = true; words = p; break }
      if k == "return" || k == "enter" {
        if let f, !field { words = meaning(f, s) }                                            // it presses what is selected
        if let d = el(s.win.ax, "AXDefaultButton") ?? els(s.win.ax, "AXSheets").first.flatMap({ el($0, "AXDefaultButton") }) { words += (words.isEmpty ? "" : " | ") + meaning(d, s) }
        if inList(b, TERMS) { must = true; let line = clip(str(f ?? s.win.ax, "AXValue").split(separator: "\n").last.map(String.init) ?? "", 3000); words = "run: " + (line.isEmpty ? "a command that cannot be read here: look at the window first" : line); break }
        // quiet only where Return cannot send: a search field, the address bar (its address is checked), a new line in a document
        let chat = ["com.apple.mobilesms", "net.whatsapp", "com.tinyspeck", "ru.keepcoder", "org.telegram", "com.hnc.discord", "com.microsoft.teams", "org.whispersystems", "com.facebook.archon", "us.zoom", "com.openai", "com.google.gemini"].contains { b.lowercased().hasPrefix($0) }
        let quiet = f.map { f in field && (str(f, "AXSubrole") == "AXSearchField" || role(f) == "AXSearchField" || (browser(s.win.app) && !inPage(f)) || (role(f) == "AXTextArea" && s.url.isEmpty && !chat && !strong(b))) } ?? false
        if strong(b) || !self.quiet && (!quiet || !plain) { must = true; if words.isEmpty { words = "Return in " + (f.map(label).flatMap { $0.isEmpty ? nil : $0 } ?? "that window") + ": it may send or confirm" }; if let t = typed[a["window"] as? String ?? ""] { words = "run: \(t) | \(words)" } }
      } else if (plain && ["tab", "escape", "esc", "left", "right", "up", "down", "home", "end", "pageup", "pagedown"].contains(k)) || (m == ["cmd"] && k == "a") || (field && plain && !inList(b, TERMS)) { break }      // moving, selecting, editing inside a field
      else if self.quiet && !strong(b) && !files { break }
      else { must = true; words = f.map { field ? "" : meaning($0, s) } ?? ""; words = "the " + (m + [k]).joined(separator: "+") + " key" + (words.isEmpty ? "" : " on " + clip(words, 200)) }
    default: return nil
    }
    if !must, !quiet, let src = a["risk"] as? String {
      guard let re = try? NSRegularExpression(pattern: src, options: .caseInsensitive) else { return words.isEmpty ? k : words }      // cannot judge: ask
      must = re.firstMatch(in: words, range: NSRange(words.startIndex..., in: words)) != nil
    }
    return must ? words : nil
  }
  /// A panel that saves or opens a file: where it goes can start things by itself, so it is always asked about, with the name and the place.
  func panel(_ s: Seen) -> String? {
    guard let p = ([s.win.ax] + els(s.win.ax, "AXSheets") + els(s.win.ax, "AXChildren").filter { role($0) == "AXSheet" }).first(where: { ["save-panel", "open-panel"].contains(str($0, "AXIdentifier")) }) else { return nil }
    let save = str(p, "AXIdentifier") == "save-panel"; var q = [p], n = 0, name = "", place: [String] = []
    while !q.isEmpty, n < 900 { let u = q.removeFirst(); n += 1; if FIELDS.contains(role(u)), str(u, "AXIdentifier") == "saveAsNameTextField" || name.isEmpty && save { name = str(u, "AXValue") }; if role(u) == "AXPopUpButton" { place.append(str(u, "AXValue")) }; if flag(u, "AXSelected") == true, !save { place.append(words(u)) }; q += els(u, "AXChildren") }
    return (save ? "save \(name.isEmpty ? "a file whose name cannot be read" : name)" : "open a file") + " | " + place.filter { !$0.isEmpty }.joined(separator: ", ")
  }
  /// Closing, hiding and quitting touch the person's windows: asked about like deleting.
  func closes(_ cmd: E?, _ words: String) -> Bool {
    if let cmd, (attr(cmd, "AXMenuItemCmdModifiers") as? Int) ?? 0 < 8, ["w", "q", "h", "m"].contains(str(cmd, "AXMenuItemCmdChar").lowercased()) { return true }
    return words.range(of: "(^|[^\\p{L}])(close|quit|hide|minimi[sz]e|fermer|quitter|masquer|cerrar|salir|ocultar|schließen|beenden|ausblenden|im dock ablegen)([^\\p{L}]|$)", options: [.regularExpression, .caseInsensitive]) != nil
  }
  /// A command known by its shortcut, in any language: only these go without a question in Finder and in apps that can run commands.
  func harmless(_ cmd: E?, _ keys: Set<String>) -> Bool { guard let cmd else { return false }; let m = (attr(cmd, "AXMenuItemCmdModifiers") as? Int) ?? 0; return keys.contains(str(cmd, "AXMenuItemCmdChar").lowercased()) && (m == 0 || m == 1 && ["n", "z"].contains(str(cmd, "AXMenuItemCmdChar").lowercased())) }
  /// Cells, in an app or in a web page: what is put there may reach out.
  func sheety(_ s: Seen) -> Bool { let b = (s.win.app.bundleIdentifier ?? "").lowercased(), u = s.url.lowercased(); return sheets(s) != nil || ["org.libreoffice", "org.openoffice", "com.softmaker"].contains { b.hasPrefix($0) } || ["/spreadsheets/", "excel", "officeapps", "sharepoint.com", "onedrive.live", "sheet"].contains { u.contains($0) } }
  func copies(_ cmd: E) -> Bool { let c = str(cmd, "AXMenuItemCmdChar").lowercased(); return ["c", "x", "v"].contains(c) && ((attr(cmd, "AXMenuItemCmdModifiers") as? Int) ?? 0) & 4 == 0 || isCopy(label(cmd)) }
  func isCopy(_ t: String) -> Bool { t.trimmingCharacters(in: .whitespaces).range(of: "^(copy|cut|paste|copier|couper|coller|copiar|cortar|pegar|kopieren|ausschneiden|einsetzen)([^\\p{L}]|$)", options: [.regularExpression, .caseInsensitive]) != nil }
  /// The page of a window; a covered or minimized one that nobody can read yet may still be brought into sight. Every step after that checks it again.
  func pageNow(_ w: Win, _ a: [String: Any]) throws -> String {
    if flag(w.ax, "AXMinimized") == true { return "" }
    do { return try page(w) } catch let e as No { if e.why == UNREAD, a["kind"] as? String == "take" { return "" }; throw e }
  }
  func current(_ a: [String: Any]) throws -> Seen {
    let key = a["window"] as? String ?? ""
    if seen[key] == nil, ["menu", "cells", "file", "go", "restore", "take"].contains(a["kind"] as? String ?? "") { let w = try window(key), u = try pageNow(w, a); seen[key] = Seen(win: w, refs: [], origin: w.rect.origin, scale: 1, url: u, asked: nil) }      // these need no numbers
    guard let s = seen[key] else { throw No("look at that window first") }
    let w = try window(key), u = try pageNow(w, a); try inTime(); guard u == s.url || ["take", "restore"].contains(a["kind"] as? String ?? "") else { seen[key] = nil; throw No("the page changed since the last look: look again") }
    guard abs(w.rect.width - s.win.rect.width) < 2, abs(w.rect.height - s.win.rect.height) < 2 else { seen[key] = nil; throw No("the window changed size: look again") }
    return Seen(win: w, refs: s.refs, origin: w.rect.origin, scale: s.scale, url: u, asked: s.asked, askedReal: s.askedReal, askedStep: s.askedStep)
  }
  /// Keys go to the app's own current window: make that the one we mean, and only while the person is not in that app.
  func aim(_ s: Seen, _ e: E?, text: Bool = false) async throws {
    if real.on(s.win.app) { if let e { try await realClick(e, s); await pause(120) } else { try realReady(s.win.app) }; return try typable(s, e, text) }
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
  /// In a take-over: is the cursor where a text may go?
  func typable(_ s: Seen, _ e: E?, _ text: Bool) throws {
    if IsSecureEventInputEnabled() { throw No("a password is being typed on this Mac: only the person does that") }
    guard let f = el(axApp(s.win.app), "AXFocusedUIElement") else { return }
    if secure(f) { throw No("that is a password field: only the person fills it in") }
    if let cur = el(axApp(s.win.app), "AXFocusedWindow"), !CFEqual(cur, s.win.ax), role(cur) != "AXSheet" { throw No("another window of that app is in use now: the yes was for one window only") }
  }
  func post(_ pid: pid_t, _ code: CGKeyCode, _ f: CGEventFlags, _ text: String? = nil) async throws {
    if real.isOn(pid) {
      for down in [true, false] {
        if IsSecureEventInputEnabled() { throw No("the cursor went into a password field: stopped") }
        guard let ev = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { return }; ev.flags = f; if let text { let u = Array(text.utf16); ev.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u) }
        try real.send(ev, pid, nil, up: !down); await pause(9)
      }
      return
    }
    if locked() { throw No("the Mac was locked: stopped") }
    if front() == pid { throw No("stopped: the person went into that app") }      // right before every key
    for down in [true, false] { guard let ev = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { return }; ev.flags = f; if let text { let u = Array(text.utf16); ev.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u) }; ev.postToPid(pid); await pause(8) }
  }
  func act(_ a: [String: Any]) async throws -> [String: Any] {
    let s = try current(a), pid = s.win.app.processIdentifier, kind = a["kind"] as? String ?? ""; var note = ""
    if flag(s.win.ax, "AXMinimized") == true, kind != "restore" { throw No("that window is minimized: restore brings it back") }
    if settings(s.win.app.bundleIdentifier ?? "") {
      if ["take", "drag", "go", "cells", "file"].contains(kind) { throw No("that does not work in the settings: use press and fill") }
      if kind == "press", a["button"] as? String == "right" || a["double"] as? Bool == true { throw No("only plain presses work in the settings") }
      if ["press", "fill", "type", "key"].contains(kind) {             // a question nobody can understand is not asked
        let e = a["yes"] != nil && s.asked != nil || a["ref"] != nil || a["x"] != nil ? try target(a, s) : el(axApp(s.win.app), "AXFocusedUIElement")
        guard let e, !meaning(e, s).isEmpty || !beside(pressable(e) ?? e).isEmpty || nav(e) else { throw No("which setting that is cannot be told: the person does that") }
      }
      if kind == "press", a["yes"] == nil, let e = try? target(a, s), closedPage(e) { throw No(CLOSEDWHY) }
      if s.url == CLOSED { guard kind == "press", a["yes"] == nil, a["button"] as? String != "right", let e = try? target(a, s), nav(e) else { throw No(CLOSEDWHY) } }
    }
    if kind == "take" { return try await take(a, s) }
    // a yes to a step that was held in a take-over: the click on it ended that, so this one step gets the mouse once more
    let once = a["yes"] != nil && s.askedReal && !real.isOn(pid); if once { try await real.begin(s.win.app, s.win, 12) { [self] in guard try page(s.win) == s.url else { throw No("the page changed since the person was asked: look again") } } }
    defer { if once { real.end(back: true) } }
    let byReal = real.isOn(pid), before = front(), began = Date()
    func after(_ n: String = "") -> [String: Any] { n.isEmpty ? [:] : ["note": n] }
    /// The step waits for the person, or goes on because they said yes to exactly these words.
    func held(_ e: E?, _ cmd: E? = nil, item: E? = nil) throws -> [String: Any]? {
      let must = mustAsk(a, e, s, cmd); try inTime()
      if let w = must, w.hasPrefix("run: "), w.count > 260 { throw No("that command is too long to show to the person in full: split it") }
      if let w = must, w.count > 280, ["cells", "drag", "menu", "type", "key", "fill"].contains(kind) || settings(s.win.app.bundleIdentifier ?? ""), !w.hasPrefix("run: ") { throw No("that is too long to show to the person in full: do it in smaller parts") }
      guard let words = must else { if a["yes"] != nil { throw No("that item changed since the person was asked: look again") }; return nil }
      if let yes = a["yes"] as? String { if yes == clip(words, 290), s.askedStep == stepKey(a) { return nil }; throw No("that item changed since the person was asked: look again") }
      seen[a["window"] as? String ?? ""]?.asked = e ?? item; seen[a["window"] as? String ?? ""]?.askedReal = real.isOn(pid); seen[a["window"] as? String ?? ""]?.askedStep = stepKey(a)
      return ["ok": false, "held": true, "label": clip(words, 290), "app": s.win.app.localizedName ?? ""]
    }
    switch kind {
    case "menu":
      let path = a["path"] as? [String] ?? []; if path.isEmpty { return ["list": menuList(s)] }
      let cmd = try menuItem(s, path); if copies(cmd) { throw No("the clipboard is the person's: use fill or type instead") }
      if !els(cmd, "AXChildren").isEmpty { throw No("that is a menu with more in it: go one step further in path") }
      if flag(cmd, "AXEnabled") == false { if let n = try await save(cmd, s, { try held(nil, cmd) }) { return n }; throw No("\(label(cmd)) is switched off while that app is in the background: take_over can do it, or the person") }
      if let h = try held(nil, cmd) { return h }
      let r = AXUIElementPerformAction(cmd, "AXPress" as CFString); guard r == .success || r == .cannotComplete else { throw No("the app did not take \(label(cmd))") }
    case "cells":
      guard let c = sheets(s) else { throw No("cells works in Numbers and Excel on a Mac: in this app use press, fill or take_over") }
      if let h = try held(nil) { return h }
      return ["cells": try await cells(a, s, c)]
    case "file":
      return try await file(a, s)
    case "go":
      let url = a["url"] as? String ?? ""; guard webby(s) else { throw No("that is not a browser window") }
      if badPage(url) { throw No("that page is off limits (Crew's own pages, browser settings, password sites)") }
      guard let bar = addressBar(s) else { throw No("the address bar of that browser cannot be found: ask the person to open the page") }
      let was = str(bar, "AXValue"); AXUIElementSetAttributeValue(bar, "AXValue" as CFString, url as CFString); _ = await eventually(bar, url, 700, s.win.app)
      guard str(bar, "AXValue").contains(URL(string: url)?.host ?? url) else { AXUIElementSetAttributeValue(bar, "AXValue" as CFString, was as CFString); throw No("the address bar does not take an address in the background: take_over can do it") }
      try await aim(s, bar, text: true); try await post(pid, 36, [])
      let end = Date().addingTimeInterval(4); var there = false
      while Date() < end, !there { await pause(150); nudge(s.win.app, s.win.ax); let u = (try? page(s.win)) ?? ""; there = !u.isEmpty && u != s.url }
      seen[a["window"] as? String ?? ""] = nil
      if !there { note = "the page is not there yet: look again in a moment. A browser loads nothing while its window is completely covered" }
    case "drag":
      guard byReal else { throw No("dragging needs the real mouse: take_over asks the person for it") }
      let e = try target(a, s); if secure(e) { throw No("that is a password field") }
      guard var t = a["to"] as? [String: Any] else { throw No("say where to") }; t["window"] = a["window"]
      let on: E?; do { on = try target(t, s) } catch { guard spot(t, s) != nil else { throw error }; on = nil }; dropWords = meaning(on, s); defer { dropWords = "" }
      if let h = try held(e) { return h }
      guard let f = (a["yes"] == nil ? spot(a, s) : nil) ?? middle(e), let goal = spot(t, s) ?? on.flatMap(middle) else { throw No("that place is not in sight") }
      guard covers(e, f, s) else { throw No("something else is at that spot now: look again") }
      try await real.drag(f, goal, pid)
    case "restore":
      guard flag(s.win.ax, "AXMinimized") == true else { note = "it was not minimized"; break }
      let mine = before.flatMap { el(AXUIElementCreateApplication($0), "AXFocusedWindow") }
      guardFront(pid, before, 3); AXUIElementSetAttributeValue(s.win.ax, "AXMinimized" as CFString, kCFBooleanFalse); await pause(700)
      if let mine { AXUIElementPerformAction(mine, "AXRaise" as CFString) }
    case "press":
      let e: E; do { e = try target(a, s) } catch {
        guard byReal, a["ref"] == nil, s.win.app.bundleIdentifier?.lowercased() != "com.apple.finder", (error as? No)?.why.hasPrefix("another window") != true, let p = spot(a, s) else { throw error }      // a drawing without items
        if a["yes"] != nil { var b = a; b["yes"] = nil; if (try? target(b, s)) != nil { throw No("something else is at that spot now: look again") } }
        if let h = try held(nil) { return h }; try await real.click(p, pid, right: a["button"] as? String == "right", twice: a["double"] as? Bool == true); break }
      if secure(e) { throw No("that is a password field: only the person fills it in") }
      if frameButton(e) { throw No("that closes, hides or moves the person's window") }
      if a["button"] as? String == "right" || a["double"] as? Bool == true { return try await extra(a, e, s, byReal) { try held(e) } }
      if let want = a["pick"] as? String {
        guard let p = pressable(e), ["AXPopUpButton", "AXMenuButton"].contains(role(p)) else { throw No("pick without button=right is for a list that opens: this item is none") }
        if isCopy(want) { throw No("the clipboard is the person's: use fill or type instead") }; if let h = try held(e) { return h }
        return try await rightMenu(a, p, p, s, false, "AXPress")
      }
      let rows = s.win.app.bundleIdentifier?.lowercased() == "com.apple.finder"      // two clicks on a file would open it
      if byReal, !rows { if let h = try held(e) { return h }; try await realClick(e, s, a["yes"] == nil ? spot(a, s) : nil); break }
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
      if strong(s.win.app.bundleIdentifier ?? "") || sheety(s) { typed[a["window"] as? String ?? "", default: ""] += text }
      let f0 = el(axApp(s.win.app), "AXFocusedUIElement"), was = f0.map { str($0, "AXValue") } ?? ""
      for ch in text { try await post(pid, 0, [], String(ch)) }
      if let f = el(axApp(s.win.app), "AXFocusedUIElement"), secure(f) { throw No("the cursor went into a password field: stopped") }
      // some apps ignore letters while they are in the background: put the text at the end of the field instead
      if !byReal, let f0, FIELDS.contains(role(f0)), !strong(s.win.app.bundleIdentifier ?? "") {
        for _ in 0..<8 { nudge(s.win.app, f0); if str(f0, "AXValue") != was { break }; await pause(70) }
        if str(f0, "AXValue") == was, settable(f0, "AXValue") { AXUIElementSetAttributeValue(f0, "AXValue" as CFString, (was + text) as CFString); if !(await eventually(f0, was + text, 700, s.win.app)) { note = "the field does not show that text: check the picture, or use fill" } }
      }
    case "key":
      let k = (a["key"] as? String ?? "").lowercased(), m = (a["mods"] as? [String] ?? []).map { $0.lowercased() }; guard let code = KEYS[k] else { throw No("that key is not available in the background") }
      if (m.contains("cmd") || m.contains("ctrl")) && ["c", "x", "v"].contains(k) { throw No("the clipboard is the person's: use fill or type instead") }
      if systemKey(k, m) { throw No("that key belongs to the Mac, not to the app") }
      if m.contains("ctrl") && ["m", "j", "o"].contains(k) { throw No("use key=return") }
      let e = a["ref"] != nil || a["x"] != nil ? try target(a, s) : nil; try await aim(s, e)
      if k == "return" || k == "enter", webby(s), let f = el(axApp(s.win.app), "AXFocusedUIElement"), !inPage(f), badAddress(str(f, "AXValue")) { throw No("only web addresses and searches go in the address bar") }
      let cmd = command(a, s); if let cmd, copies(cmd) { throw No("the clipboard is the person's: use fill or type instead") }
      if cmd == nil, m.contains("cmd"), ["q", "h", "m", "w"].contains(k) { throw No("that app has no such command: use menu") }
      if let cmd, flag(cmd, "AXEnabled") == false { if let n = try await save(cmd, s, { try held(nil, cmd, item: e) }) { return n }; throw No("\(label(cmd)) is switched off while that app is in the background: use a button in the window, or take_over") }
      if let h = try held(nil, cmd, item: e) { return h }
      if let cmd { let r = AXUIElementPerformAction(cmd, "AXPress" as CFString); guard r == .success || r == .cannotComplete else { throw No("the app did not take \(label(cmd))") }; break }
      if ["return", "enter"].contains(k) || ["escape", "esc"].contains(k) && !strong(s.win.app.bundleIdentifier ?? "") || k == "tab" && sheety(s) { typed[a["window"] as? String ?? ""] = nil }
      try await post(pid, code, m.reduce(into: CGEventFlags()) { if let f = MODS[$1] { $0.insert(f) } })
    case "scroll":
      if byReal { try await real.scroll(Int(a["dy"] as? Double ?? Double(a["dy"] as? Int ?? 0)), spot(a, s) ?? (a["ref"] != nil ? middle(try target(a, s)) : nil) ?? CGPoint(x: s.win.rect.midX, y: s.win.rect.midY), pid); break }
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
    if byReal { return after(note) }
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

  // MARK: menus, cells, files, the real mouse
  func spot(_ a: [String: Any], _ s: Seen) -> CGPoint? { guard a["ref"] == nil, let x = (a["x"] as? NSNumber)?.doubleValue, let y = (a["y"] as? NSNumber)?.doubleValue else { return nil }; let p = CGPoint(x: s.origin.x + x / s.scale, y: s.origin.y + y / s.scale); return s.win.rect.contains(p) ? p : nil }
  func realReady(_ a: NSRunningApplication) throws { guard front() == a.processIdentifier else { throw No("another app came to the front") } }
  func realClick(_ e: E, _ s: Seen, _ at: CGPoint? = nil) async throws {
    if at == nil { AXUIElementPerformAction(e, "AXScrollToVisible" as CFString) }
    guard let p = at ?? middle(e) else { throw No("that item is not in sight") }
    guard covers(e, p, s) else { throw No("something else is at that spot now: look again") }
    try await real.click(p, s.win.app.processIdentifier)
  }
  /// Is this item, or something in it, really at this spot?
  func covers(_ e: E, _ p: CGPoint, _ s: Seen) -> Bool {
    for _ in 0..<4 {
      var h: E?; if AXUIElementCopyElementAtPosition(axApp(s.win.app), Float(p.x), Float(p.y), &h) == .success, let h {
        if let x = pressable(h), let y = pressable(e), !CFEqual(x, y) { return false }      // a button that only shows up under the mouse
        for (a, b) in [(h, e), (e, h)] { var up: E? = a; for _ in 0..<12 { guard let u = up, role(u) != "AXWindow", role(u) != "AXWebArea" else { break }; if CFEqual(u, b) { return true }; up = el(u, "AXParent") } }
      }
      usleep(60_000)
    }
    return false
  }
  func take(_ a: [String: Any], _ s: Seen) async throws -> [String: Any] {
    let n = a["seconds"] as? Int ?? 0, key = a["window"] as? String ?? "", w = mustAsk(a, nil, s) ?? ""
    if n <= 0 { real.end(back: true); return ["real": 0] }
    guard n <= 120 else { throw No("at most 120 seconds") }
    if let yes = a["yes"] as? String { guard yes == clip(w, 290) else { throw No("that changed since the person was asked: ask again") } } else { seen[key]?.askedReal = false; return ["ok": false, "held": true, "label": clip(w, 290), "app": s.win.app.localizedName ?? ""] }
    try await real.begin(s.win.app, s.win, Double(n)) { [self] in _ = try page(s.win) }
    // a browser that was covered builds its page only now; a page that is off limits ends it at once
    for _ in 0..<25 { do { _ = try page(s.win); break } catch let e as No { if e.why != UNREAD { real.end(back: true); throw e }; nudge(s.win.app, s.win.ax); await pause(100) } }
    return ["real": n]
  }
  /// A right click or a double click: in the background only where the item offers it.
  func extra(_ a: [String: Any], _ e: E, _ s: Seen, _ byReal: Bool, _ held: () throws -> [String: Any]?) async throws -> [String: Any] {
    let right = a["button"] as? String == "right", pid = s.win.app.processIdentifier, want = right ? "AXShowMenu" : "AXOpen", finder = s.win.app.bundleIdentifier?.lowercased() == "com.apple.finder"
    if !right, finder { throw No("to open a file or folder use file with act=open") }      // it looks at what kind of file it is
    if let p = a["pick"] as? String, isCopy(p) { throw No("the clipboard is the person's: use fill or type instead") }
    if let h = try held() { return h }
    if byReal, !right { guard let p = (a["yes"] == nil ? spot(a, s) : nil) ?? middle(e) else { throw No("that item is not in sight") }; guard covers(e, p, s) else { throw No("something else is at that spot now: look again") }; try await real.click(p, pid, twice: true); await pause(250); return [:] }
    var up: E? = e, hit: E?; for _ in 0..<6 { guard let u = up else { break }; if actions(u).contains(want) { hit = u; break }; if role(u) == "AXWindow" { break }; up = el(u, "AXParent") }
    if right { return try await rightMenu(a, e, hit, s, byReal) }
    guard let hit else { throw No("that item cannot be opened by a double click in the background: take_over can do it") }
    let r = AXUIElementPerformAction(hit, want as CFString); await pause(250)
    guard r == .success || r == .cannotComplete else { throw No("the app did not take it") }
    return [:]
  }
  /// The menu of a right click: opened, read or used, and closed in the same step. One left open blocks the app until someone closes it.
  func rightMenu(_ a: [String: Any], _ e: E, _ hit: E?, _ s: Seen, _ byReal: Bool, _ how: String = "AXShowMenu") async throws -> [String: Any] {
    let pid = s.win.app.processIdentifier, before = front(), pick = a["pick"] as? String; menuOf = pid; defer { menuOf = 0 }
    if byReal, hit == nil { guard let p = spot(a, s) ?? middle(e) else { throw No("that item is not in sight") }; try await real.click(p, pid, right: true) }
    else { guard let hit else { throw No("that item opens no menu in the background: use menu, or take_over") }; Task.detached { AXUIElementPerformAction(hit, how as CFString) } }
    var m: E?; for _ in 0..<15 { await pause(80); m = openMenu(s); if m != nil { break } }
    func close() async { for _ in 0..<4 { guard let m = openMenu(s) else { break }; AXUIElementPerformAction(m, "AXCancel" as CFString); await pause(120); if openMenu(s) == nil { break }; escape(pid); await pause(120) }; if !byReal { giveBack(before, pid) } }
    guard let m else { escape(pid); await close(); throw No("no menu opened there") }
    let l = els(m, "AXChildren").filter { !plainName(str($0, "AXTitle")).isEmpty }
    guard let pick else { let t = l.map { clip(str($0, "AXTitle"), 80) + (els($0, "AXChildren").isEmpty ? "" : " > ...") + (flag($0, "AXEnabled") == false ? " (off)" : "") }; await close(); return ["list": t] }
    guard let x = l.first(where: { plainName(str($0, "AXTitle")) == plainName(pick) }), !copies(x), els(x, "AXChildren").isEmpty, flag(x, "AXEnabled") != false else { await close(); throw No("\(clip(pick, 60)) is not in that menu, or it is switched off") }
    AXUIElementPerformAction(x, "AXPress" as CFString); await pause(200); await close(); return [:]
  }
  /// A menu that is open: it belongs to the app, beside its windows or inside an item.
  func openMenu(_ s: Seen) -> E? {
    if let m = els(axApp(s.win.app), "AXChildren").first(where: { role($0) == "AXMenu" }) { return m }
    var q = [s.win.ax], n = 0; while !q.isEmpty, n < 700 { let u = q.removeFirst(); n += 1; if role(u) == "AXMenu" { return u }; q += els(u, "AXChildren") }; return nil
  }
  func giveBack(_ was: pid_t?, _ pid: pid_t) { if let was, was != pid, front() == pid, !person(0.6) { AXUIElementSetAttributeValue(AXUIElementCreateApplication(was), "AXFrontmost" as CFString, kCFBooleanTrue) } }
  func plainName(_ t: String) -> String { t.replacingOccurrences(of: "…", with: "").replacingOccurrences(of: "...", with: "").split(whereSeparator: \.isWhitespace).joined(separator: " ").lowercased() }
  /// The menus of the app, without the Apple menu (it belongs to the Mac) and without Services (they belong to other apps).
  func menus(_ s: Seen) -> [E] { el(axApp(s.win.app), "AXMenuBar").map { Array(els($0, "AXChildren").dropFirst()) } ?? [] }
  func entries(_ e: E) -> [E] { els(e, "AXChildren").flatMap { role($0) == "AXMenu" ? els($0, "AXChildren") : [] }.filter { !plainName(str($0, "AXTitle")).isEmpty && !services($0) } }
  func services(_ e: E) -> Bool { ["services", "servicios", "dienste", "servizi", "diensten", "serviços", "tjänster", "tjenester", "palvelut", "usługi", "služby", "hizmetler", "службы", "служби", "υπηρεσίες", "サービス", "服务", "服務", "서비스", "serveis", "servicii", "szolgáltatások", "usluge", "layanan", "dịch vụ", "บริการ", "الخدمات", "שירותים"].contains(plainName(str(e, "AXTitle"))) }
  func menuList(_ s: Seen) -> [String] {
    var out: [String] = []
    func add(_ e: E, _ way: String, _ d: Int) {
      for x in entries(e) where out.count < 200 {
        let t = way + " > " + clip(str(x, "AXTitle"), 60), k = str(x, "AXMenuItemCmdChar"), m = (attr(x, "AXMenuItemCmdModifiers") as? Int) ?? 0
        if d < 2, !els(x, "AXChildren").isEmpty { add(x, t, d + 1); continue }
        out.append(t + (k.isEmpty || m >= 8 ? "" : " (" + (m & 4 != 0 ? "ctrl+" : "") + (m & 2 != 0 ? "alt+" : "") + (m & 1 != 0 ? "shift+" : "") + "cmd+" + k.lowercased() + ")") + (flag(x, "AXEnabled") == false ? " (off)" : ""))
      }
    }
    for b in menus(s) { add(b, clip(str(b, "AXTitle"), 60), 0) }
    return out
  }
  func menuItem(_ s: Seen, _ path: [String]) throws -> E {
    guard var at = menus(s).first(where: { plainName(str($0, "AXTitle")) == plainName(path[0]) }) else { throw No("there is no menu \(clip(path[0], 40)): call menu without path") }
    if path.count < 2 { throw No("say which command in that menu: call menu without path") }
    for p in path.dropFirst() { guard let n = entries(at).first(where: { plainName(str($0, "AXTitle")) == plainName(p) }) else { throw No("\(clip(p, 40)) is not in that menu: call menu without path") }; at = n }
    return at
  }
  /// A script of this program's own, with the agent's words only as arguments. The app it talks to is always the picked one.
  func script(_ text: String, _ args: [String]) async throws -> String {
    let p = Process(), o = Pipe(), e = Pipe(); p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript"); p.arguments = ["-e", text, "--"] + args; p.standardOutput = o; p.standardError = e; p.standardInput = FileHandle.nullDevice
    try p.run(); let end = min(stopAt, Date().addingTimeInterval(11)); let text = Task.detached { o.fileHandleForReading.readDataToEndOfFile() }, err = Task.detached { e.fileHandleForReading.readDataToEndOfFile() }
    while p.isRunning { if Date() > end { p.terminate(); throw No("that app did not answer. If this Mac asks whether Valnivo Crew may control it, the person has to choose Allow") }; await pause(30) }
    let w = String(decoding: await err.value, as: UTF8.self)
    if p.terminationStatus != 0 { throw No(w.contains("-1743") ? "this Mac does not let Valnivo Crew control that app (System Settings > Privacy & Security > Automation): the person can allow it" : "the app refused: " + clip(w.replacingOccurrences(of: "^.*execution error: ", with: "", options: .regularExpression), 140)) }
    var t = String(decoding: await text.value, as: UTF8.self); if t.hasSuffix("\n") { t.removeLast() }; return t
  }
  /// Save is often switched off in the background: the app's own scripting does it, for a document that has a file already.
  func save(_ cmd: E, _ s: Seen, _ held: () throws -> [String: Any]?) async throws -> [String: Any]? {
    let id = s.win.app.bundleIdentifier ?? "", m = (attr(cmd, "AXMenuItemCmdModifiers") as? Int) ?? 0
    guard str(cmd, "AXMenuItemCmdChar").lowercased() == "s", m == 0 else { return nil }
    let doc = str(s.win.ax, "AXDocument"); guard let file = URL(string: doc), file.isFileURL else { throw No("this document has no file yet: take_over can save it under a name, or the person") }
    let office = ["com.microsoft.word", "com.microsoft.excel", "com.microsoft.powerpoint"].contains(id.lowercased())
    guard office || s.win.app.bundleURL.map({ Bundle(url: $0)?.object(forInfoDictionaryKey: "NSAppleScriptEnabled") != nil || Bundle(url: $0)?.object(forInfoDictionaryKey: "OSAScriptingDefinition") != nil }) == true else { return nil }
    if let h = try held() { return h }
    let name = file.lastPathComponent
    if office {                                                       // the same by name: Office names its documents in its own way. Two with one name: neither
      let (app, what) = id.lowercased().hasSuffix("word") ? ("Microsoft Word", "documents") : id.lowercased().hasSuffix("excel") ? ("Microsoft Excel", "workbooks") : ("Microsoft PowerPoint", "presentations")
      _ = try await script("on run a\nusing terms from application \"\(app)\"\ntell application id (item 1 of a)\nwith timeout of 9 seconds\nset l to {}\nrepeat with d in (get \(what))\nif (name of d) is (item 2 of a) then set end of l to d\nend repeat\nif (count of l) is not 1 then error \"that document is not open, or there are two with this name\"\nsave (item 1 of l)\nend timeout\nend tell\nend using terms from\nend run", [id, name])
      return ["note": "saved \(clip(name, 80))"]
    }
    _ = try await script("on run a\nusing terms from application \"TextEdit\"\ntell application id (item 1 of a)\nwith timeout of 9 seconds\nset n to 0\nrepeat with d in (get documents)\nif (path of d) is (item 2 of a) then\nsave d\nset n to 1\nend if\nend repeat\nif n is 0 then error \"that document is not open\"\nend timeout\nend tell\nend using terms from\nend run", [id, file.path])
    return ["note": "saved \(clip(name, 80))"]
  }
  func sheets(_ s: Seen) -> String? { let b = (s.win.app.bundleIdentifier ?? "").lowercased(); return b.hasPrefix("com.apple.iwork.numbers") || b == "com.apple.numbers" ? "numbers" : b == "com.microsoft.excel" ? "excel" : nil }
  func cells(_ a: [String: Any], _ s: Seen, _ app: String) async throws -> [[String]] {
    let id = s.win.app.bundleIdentifier ?? "", n = { (k: String) in a[k] as? Int ?? 1 }, rows = n("rows"), cols = n("cols"), v = a["values"] as? [[String]], range = a["range"] as? String ?? ""
    let file = URL(string: str(s.win.ax, "AXDocument"))?.lastPathComponent ?? "", title = file.isEmpty ? s.win.title : file
    let find = "set w to missing value\nrepeat with d in (get documents)\nset m to name of d\nif m is (item 2 of a) or m is (item 3 of a) then set w to d\nend repeat\nif w is missing value then error \"that document is not open\"\n"
    let args = [id, title, (title as NSString).deletingPathExtension, range] + (v ?? []).flatMap { $0 }
    if app == "numbers" {
      let head = "on run a\nset text item delimiters to character id 31\nusing terms from application \"Numbers\"\ntell application id (item 1 of a)\nwith timeout of 9 seconds\n" + find + "tell active sheet of w\nset t to missing value\ntry\nset t to (first table whose class of selection range is range)\nend try\nif t is missing value then set t to table 1\nend tell\n"
      let tail = "\nend timeout\nend tell\nend using terms from\nend run"
      if v != nil { _ = try await script(head + "set i to 5\nrepeat with c in (get cells of range (item 4 of a) of t)\nset value of c to (item i of a)\nset i to i + 1\nend repeat" + tail, args) }
      let t = try await script(head + "set r to formatted value of cells of range (item 4 of a) of t\nset q to formula of cells of range (item 4 of a) of t\nset o to {}\nrepeat with i from 1 to count of r\nset x to item i of r\nset y to item i of q\nif x is not missing value then\nset end of o to (x as text)\nelse if y is not missing value then\nset end of o to ((y as text) & \" (an error, or no result yet)\")\nelse\nset end of o to \"\"\nend if\nend repeat\nreturn o as text" + tail, Array(args.prefix(4)))
      let f = t.components(separatedBy: "\u{1F}"); guard f.count == rows * cols else { throw No("the table in front is smaller than \(range)") }
      return (0..<rows).map { r in (0..<cols).map { f[r * cols + $0] } }
    }
    // Excel: the active sheet of the workbook in that window
    let head = "on run a\nset text item delimiters to character id 31\nusing terms from application \"Microsoft Excel\"\ntell application id (item 1 of a)\nwith timeout of 9 seconds\nset w to missing value\nrepeat with d in (get workbooks)\nset m to name of d\nif m is (item 2 of a) or m is (item 3 of a) then set w to d\nend repeat\nif w is missing value then error \"that workbook is not open\"\nset g to range (item 4 of a) of active sheet of w\n", tail = "\nend timeout\nend tell\nend using terms from\nend run"
    if v != nil { _ = try await script(head + "repeat with i from 1 to (count of cells of g)\nset formula of cell i of g to (item (i + 4) of a)\nend repeat" + tail, args) }
    let f = try await script(head + "set o to {}\nrepeat with i from 1 to (count of cells of g)\nset end of o to (string value of cell i of g)\nend repeat\nreturn o as text" + tail, Array(args.prefix(4))).components(separatedBy: "\u{1F}")
    guard f.count == rows * cols else { throw No("Excel answered something else for \(range)") }
    return (0..<rows).map { r in (0..<cols).map { f[r * cols + $0] } }
  }
  /// The address bar: a text field of the window that is not in a page.
  func addressBar(_ s: Seen) -> E? {
    var q = [s.win.ax], n = 0, all: [E] = []
    while !q.isEmpty, n < 900 { let u = q.removeFirst(); n += 1; let r = role(u); if r == "AXWebArea" { continue }; if FIELDS.contains(r), !secure(u), settable(u, "AXValue") { all.append(u) }; q += els(u, "AXChildren") }
    return all.max { (frame($0)?.width ?? 0) < (frame($1)?.width ?? 0) }
  }
  /// The folder a Finder window shows. nil for windows without one (Recents, a search).
  func folder(_ w: Win) async throws -> String {
    guard w.app.bundleIdentifier?.lowercased() == "com.apple.finder" else { throw No("file works in a Finder window") }
    let p = try await script("on run a\ntell application \"Finder\"\nwith timeout of 8 seconds\nreturn POSIX path of ((target of (first Finder window whose id is ((item 1 of a) as integer))) as alias)\nend timeout\nend tell\nend run", ["\(w.id)"])
    guard p.hasPrefix("/") else { throw No("that window shows no folder") }; return p.hasSuffix("/") ? p : p + "/"
  }
  var fileAsked = ""                             // the file step the person is being asked about, and which file it was
  func file(_ a: [String: Any], _ s: Seen) async throws -> [String: Any] {
    let act = a["act"] as? String ?? "", name = a["name"] as? String ?? "", to = a["to"] as? String ?? "", here = try await folder(s.win), bad = { (x: String) in x.isEmpty || x.contains("/") || x.contains(":") || x == "." || x == ".." }
    if bad(name) || act == "rename" && bad(to) || !to.isEmpty && to.contains("/") { throw No("give the name of one file or folder, not a path") }
    let tellF = { (body: String) in "on run a\ntell application \"Finder\"\nwith timeout of 9 seconds\nset f to (POSIX file (item 1 of a)) as alias\n" + body + "\nend timeout\nend tell\nend run" }
    // the name as the window shows it (it may hide the ending) -> the real one
    func real(_ n: String) async throws -> String { try await script(tellF("if exists item (item 2 of a) of f then return name of item (item 2 of a) of f\nset l to (every item of f whose displayed name is (item 2 of a))\nif (count of l) is 1 then return name of item 1 of l\nif (count of l) > 1 then return \"//several\"\nreturn \"\""), [here, n]) }
    func taken(_ dir: String, _ n: String) async throws -> Bool { try await script(tellF("return (exists item (item 2 of a) of f) as text"), [dir, n]) == "true" }
    var about = name
    /// Which file it is, beyond its name: another one put in its place meanwhile is refused.
    func ident() -> String { let t = (try? FileManager.default.attributesOfItem(atPath: here + about)) ?? [:]; return "\(stepKey(a)) \(t[.systemNumber] ?? "") \(t[.systemFileNumber] ?? "") \(t[.size] ?? "") \((t[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0)" }
    /// Asked always: places with settings, and files that may run something. Otherwise like the rest: the bin counts as deleting.
    func ask(_ words: String, always: Bool) throws -> [String: Any]? {
      let words = words + " (folder \((here as NSString).lastPathComponent))"
      let must = a["ask"] as? Bool == true || always || !quiet && act == "bin", l = clip(words, 290); if must, l != words, words.count > 280 || l.hasSuffix("…") { throw No("that name is too long to show to the person in full") }
      if let yes = a["yes"] as? String { guard yes == l, must else { throw No("that changed since the person was asked: look again") }; guard fileAsked == ident() else { throw No("that is not the file the person was asked about any more: look again") }; return nil }
      if must { fileAsked = ident() }
      return must ? ["ok": false, "held": true, "label": l, "app": "Finder"] : nil
    }
    if act == "folder" {
      if try await taken(here, name) { throw No("there is already something called \(name)") }
      if let h = try ask("make the folder \(name) in \(here)", always: guarded(here + name)) { return h }
      _ = try await script(tellF("make new folder at f with properties {name:(item 2 of a)}"), [here, name]); return ["note": "made the folder \(clip(name, 80))"]
    }
    let n = try await real(name); if n == "//several" { throw No("several items there are called \(name): give the full name with its ending") }; guard !n.isEmpty else { throw No("\(clip(name, 80)) is not in that window") }; about = n
    let what = try await script(tellF("return (class of item (item 2 of a) of f) as text"), [here, n]), path = here + n, dir = what == "folder"
    if what == "alias file", act != "bin" { throw No("that is an alias: it only points to another file. Use the file itself") }
    switch act {
    case "open":
      let url = URL(fileURLWithPath: path, isDirectory: dir), ext = url.pathExtension.lowercased()
      if dir { if let h = try ask("open the folder \(n)", always: false) { return h }; _ = try await script(tellF("open item (item 2 of a) of f"), [here, n]); await pause(200); return ["note": "the folder is open: call windows"] }
      let app: URL? = ext == "app" ? url : NSWorkspace.shared.urlForApplication(toOpen: url)
      guard let app, let b = Bundle(url: app)?.bundleIdentifier else { throw No("no app opens that file") }
      if settings(b) || ["mobileconfig", "configprofile", "prefpane", "terminal", "inetloc", "fileloc", "webloc"].contains(ext) { throw No("that kind of file is opened by the person") }
      let title = FileManager.default.displayName(atPath: app.path); guard may(b) else { throw No("it opens in \(title), which the person did not choose") }
      if let h = try ask(ext == "app" ? "start the program \(n)" : "open \(n) in \(title)", always: !DOCS.contains(ext) || strong(b)) { return h }
      return try await launch(app, ext == "app" ? nil : url)
    case "rename":
      if try await taken(here, to), to.lowercased() != n.lowercased() { throw No("there is already something called \(to)") }
      let kind = { (x: String) in (x as NSString).pathExtension.lowercased() }
      if let h = try ask("rename \(n) to \(to)", always: guarded(here + to) || guarded(path) || !dir && kind(n) != kind(to) && !DOCS.contains(kind(to))) { return h }
      _ = try await script(tellF("set name of item (item 2 of a) of f to (item 3 of a)"), [here, n, to]); return ["note": "renamed"]
    case "bin":
      if let h = try ask("move \(n) to the bin", always: guarded(path)) { return h }
      _ = try await script(tellF("delete item (item 2 of a) of f"), [here, n]); return ["note": "it is in the bin"]
    case "move", "copy":
      let goal: String
      if to.range(of: "^w\\d{1,10}$", options: .regularExpression) != nil { goal = try await folder(try window(to)) }
      else { let t = try await real(to); guard !t.isEmpty, t != "//several", (try await script(tellF("return (class of item (item 2 of a) of f) as text"), [here, t])) == "folder" else { throw No("\(clip(to, 80)) is not a folder in that window") }; goal = here + t + "/" }
      if goal == here { throw No("it is in that folder already") }; if goal.hasPrefix(path + "/") { throw No("a folder cannot go into itself") }
      if try await taken(goal, n) { throw No("there is already something called \(n) there: nothing is overwritten") }
      if let h = try ask("\(act) \(n) to \(goal)", always: guarded(goal) || act == "move" && guarded(path)) { return h }
      _ = try await script(tellF("set g to (POSIX file (item 3 of a)) as alias\n\(act == "move" ? "move" : "duplicate") item (item 2 of a) of f to g"), [here, n, goal]); return ["note": act == "move" ? "moved" : "copied"]
    default: throw No("act is open, rename, move, copy, bin or folder")
    }
  }
  func answer(_ m: [String: Any]) async -> [String: Any] {
    stopAt = Date().addingTimeInterval(14)                           // the app ends this program after 18 s
    do {
      let a = m["act"] as? [String: Any] ?? [:]
      switch m["op"] as? String ?? "" {
      case "status": return status(ask: m["ask"] as? Bool == true)
      case "apps": return ["apps": apps()]
      case "allow":
        real.end(back: false); plus = m["strong"] as? Bool == true; all = m["all"] as? Bool == true; quiet = m["quiet"] as? Bool == true
        for x in running() where woken.contains(x.processIdentifier) && chromium(x) { AXUIElementSetAttributeValue(AXUIElementCreateApplication(x.processIdentifier), "AXEnhancedUserInterface" as CFString, kCFBooleanFalse) }      // leave the browser as it was
        woken = []; allowed = Set((m["apps"] as? [String] ?? []).filter { !never($0) && (plus || !strong($0)) }); seen = [:]; return ["allowed": all ? max(1, allowed.count) : allowed.count]
      case "act":
        guard AXIsProcessTrusted() else { throw No("this Mac has not allowed Valnivo Crew Accessibility (System Settings > Privacy & Security > Accessibility)") }
        if locked() { throw No("the Mac is locked: nothing is done until the person unlocks it") }
        if !["windows", "open", "take"].contains(a["kind"] as? String ?? ""), let w = try? window(a["window"] as? String ?? "") { await ready(w) }
        switch a["kind"] as? String ?? "" {
        case "windows": return ["ok": true, "windows": windows().map { w -> [String: Any] in var o: [String: Any] = ["app": w.name, "id": w.id]; if let x = w.win { do { _ = try page(x); o["window"] = w.key; o["title"] = clip(w.title, 120); if !w.note.isEmpty { o["note"] = w.note } } catch { let w0 = (error as? No)?.why ?? "not readable"; o["note"] = w0; if w0 == UNREAD { o["window"] = w.key; o["title"] = clip(w.title, 120) } } } else { o["title"] = clip(w.title, 120); o["note"] = w.note }; return o }]
        case "look": var r = try await look(a["window"] as? String ?? ""); r["ok"] = true; return r
        case "open": var r = try await open(a["app"] as? String ?? "", a["url"] as? String); r["ok"] = true; return r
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
    signal(SIGTERM, SIG_IGN); let term = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .global()); term.setEventHandler { leave(h, back: true) }; term.resume()      // Stop in a take-over: let go of the mouse first
    Thread.detachNewThread {                                         // the main thread keeps its run loop: without it the list of running apps never changes
      let q = DispatchQueue(label: "steps")                          // one at a time; the reader stays free to see the app go away in the middle of a step
      while let line = readLine(strippingNewline: true) {
        guard let m = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
        q.async { let done = DispatchSemaphore(value: 0)
        Task.detached {
          var r = await h.answer(m); r["id"] = m["id"]
          say(r)
          done.signal()
        }
        done.wait() }
      }
      leave(h, back: true)                                // the app closed its end or ended: so does this
    }
    RunLoop.main.run()
  }
}
