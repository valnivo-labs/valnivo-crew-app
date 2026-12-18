use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Value};
use windows::core::{Interface, BOOL, BSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::rules::*;

type R<T> = Result<T, String>;
type El = IUIAutomationElement;
const UNREAD: &str = "the page in that window cannot be read: a browser does not load pages while its window is completely covered. Ask the person to leave a strip of that window in sight, then look again";
const SLOW: &str = "that app answers too slowly right now: nothing was done. Try again in a moment";
const PKEY_LINK_TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 }; // System.Link.TargetParsingPath

fn no<T>(s: &str) -> R<T> {
    Err(s.to_string())
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

// ---------------------------------------------------------------- the person
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static LAST: AtomicU64 = AtomicU64::new(0);
fn ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 60_000
}
/// Remembers when a mouse button or a window-switching key was last down: then a change of window is the person's. It looks at no other key.
fn watch_person() {
    std::thread::spawn(|| loop {
        let down = [VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_TAB, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8001 != 0);
        if down {
            LAST.store(ms(), Ordering::Relaxed);
        }
        nap(40);
    });
}
fn person(within: u64) -> bool {
    ms().saturating_sub(LAST.load(Ordering::Relaxed)) < within
}
fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}
fn pid_of(w: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    p
}
/// The person's window back in front. Windows lets a background program do that only together with the thread that has the front now.
fn give_back(w: HWND) {
    let (began, took) = (ms(), front());
    for _ in 0..8 {
        // the person switched meanwhile, or another window is in front by now: theirs stays
        if LAST.load(Ordering::Relaxed) > began || !front().is_invalid() && pid_of(front()) != pid_of(took) || unsafe { IsHungAppWindow(took) }.as_bool() {
            return;
        }
        unsafe {
            let (me, now) = (GetCurrentThreadId(), GetWindowThreadProcessId(front(), None));
            let joined = now != 0 && now != me && AttachThreadInput(me, now, true).as_bool();
            let _ = SetForegroundWindow(w);
            if joined {
                let _ = AttachThreadInput(me, now, false);
            }
            nap(20);
            if front() == w || !IsWindow(Some(w)).as_bool() {
                return;
            }
            SwitchToThisWindow(w, true);
            nap(30);
            if front() == w {
                return;
            }
        }
    }
}
/// Is this window in front the app that was just opened? A new command window belongs to conhost at first.
fn opened(f: HWND, id: &str) -> bool {
    app_of(f).is_some_and(|a| same_app(&a, id)) || terminal(id) && console(f)
}
/// For some seconds after an app was opened: when it takes the front, the person gets their window back.
fn guard_front(id: String, back: HWND, seconds: u64) {
    let back = back.0 as usize;
    std::thread::spawn(move || {
        let (mut back, end) = (HWND(back as *mut _), Instant::now() + Duration::from_secs(seconds));
        while Instant::now() < end {
            let f = front();
            if !f.is_invalid() && f != back {
                if opened(f, &id) {
                    if person(700) {
                        return;
                    }
                    give_back(back);
                } else {
                    back = f;
                }
            }
            nap(50);
        }
    });
}

// ---------------------------------------------------------------- apps and windows
/// Which app a process is: a Store app's id, else the path of its program.
fn app_of_pid(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut n = 512u32;
        let mut b = [0u16; 512];
        let store = GetApplicationUserModelId(h, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS;
        let id = if store {
            Some(String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)]))
        } else {
            let mut n = 512u32;
            QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(b.as_mut_ptr()), &mut n).ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
        };
        let _ = CloseHandle(h);
        id
    }
}
fn class_of(w: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(w, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
/// A command window, whatever program is in it: it can run anything.
fn console(w: HWND) -> bool {
    class_of(w) == "ConsoleWindowClass"
}
/// The process behind a window; Store apps sit in a frame of another program.
fn owner(w: HWND) -> u32 {
    let p = pid_of(w);
    if class_of(w) != "ApplicationFrameWindow" {
        return p;
    }
    unsafe extern "system" fn each(c: HWND, l: LPARAM) -> BOOL {
        let o = unsafe { &mut *(l.0 as *mut (u32, u32)) };
        let p = pid_of(c);
        if p != o.0 && p != 0 {
            o.1 = p;
            return false.into();
        }
        true.into()
    }
    let mut o = (p, 0);
    unsafe {
        let _ = EnumChildWindows(Some(w), Some(each), LPARAM(&mut o as *mut _ as isize));
    }
    if o.1 != 0 { o.1 } else { p }
}
fn app_of(w: HWND) -> Option<String> {
    app_of_pid(owner(w))
}
/// How much a process is trusted (an administrator's is higher). None = it cannot even be asked.
fn level(h: HANDLE) -> Option<u32> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(h, TOKEN_QUERY, &mut t).ok()?;
        let mut b = [0u64; 16];
        let mut n = 0;
        let r = GetTokenInformation(t, TokenIntegrityLevel, Some(b.as_mut_ptr() as *mut _), 128, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        let sid = (*(b.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        Some(*GetSidSubAuthority(sid, (*GetSidSubAuthorityCount(sid)) as u32 - 1))
    }
}
fn as_admin(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let theirs = level(h);
        let _ = CloseHandle(h);
        theirs.is_none_or(|t| t > level(GetCurrentProcess()).unwrap_or(0))
    }
}
/// The lock screen and Windows' own permission question are on another desktop: nothing is done while they are up.
fn desktop_free() -> bool {
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return false };
        let mut b = [0u16; 64];
        let ok = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(b.as_mut_ptr() as *mut _), 128, None).is_ok();
        let _ = CloseDesktop(d);
        ok && String::from_utf16_lossy(&b).trim_end_matches('\0').eq_ignore_ascii_case("default")
    }
}
fn title(w: HWND) -> String {
    let mut b = [0u16; 300];
    let n = unsafe { GetWindowTextW(w, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn rect(w: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(w, &mut r);
    }
    r
}
fn size(r: &RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}
fn every_window() -> Vec<HWND> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
        true.into()
    }
    let mut v: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
/// The command window of a process just started, also while it is hidden.
fn console_of(pid: u32) -> Option<HWND> {
    every_window().into_iter().find(|w| console(*w) && pid_of(*w) == pid)
}
fn top_windows() -> Vec<HWND> {
    let mut v = every_window();
    v.retain(|w| unsafe {
        let mut cloak = 0u32;
        let _ = DwmGetWindowAttribute(*w, DWMWA_CLOAKED, &mut cloak as *mut _ as *mut _, 4);
        let (x, y) = size(&rect(*w));
        IsWindowVisible(*w).as_bool() && cloak == 0 && (IsIconic(*w).as_bool() || x > 60 && y > 40) && GetWindowLongPtrW(*w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 && !title(*w).is_empty()
    });
    v
}
/// Explorer is also the desktop, the taskbar and the Run box: only its folder windows count.
fn counts(id: &str, w: HWND) -> bool {
    base(id) != "explorer" || ["CabinetWClass", "OperationStatusWindow"].contains(&class_of(w).as_str())
}

struct Item {
    el: El,
    r: RECT,
    field: bool,
    label: String,
}
struct Seen {
    items: Vec<Item>,
    w: i32,
    h: i32,
    k: f64,
    at: (i32, i32),
    url: String,
    asked: Option<El>,
}
struct Hands {
    ui: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    all: IUIAutomationCondition,
    walk: IUIAutomationTreeWalker,
    secret: fancy_regex::Regex,
    /// password fields by their id, also after "show password" made them plain
    secrets: HashSet<(isize, String)>,
    allowed: Vec<String>,
    typed: std::collections::HashMap<isize, String>, // window of an editor -> what the agent typed since the last Return: the question shows it
    seen: std::collections::HashMap<isize, Seen>,
    stop: Instant,
}
fn kind_name(t: UIA_CONTROLTYPE_ID) -> &'static str {
    [(UIA_ButtonControlTypeId, "button"), (UIA_HyperlinkControlTypeId, "link"), (UIA_CheckBoxControlTypeId, "checkbox"), (UIA_RadioButtonControlTypeId, "radiobutton"), (UIA_ComboBoxControlTypeId, "combobox"),
     (UIA_EditControlTypeId, "textfield"), (UIA_DocumentControlTypeId, "textarea"), (UIA_MenuItemControlTypeId, "menuitem"), (UIA_TabItemControlTypeId, "tab"), (UIA_ListItemControlTypeId, "row"), (UIA_DataItemControlTypeId, "cell"),
     (UIA_TreeItemControlTypeId, "treeitem"), (UIA_SliderControlTypeId, "slider"), (UIA_SpinnerControlTypeId, "spinner"), (UIA_SplitButtonControlTypeId, "splitbutton"), (UIA_TextControlTypeId, "statictext"), (UIA_ImageControlTypeId, "image"),
     (UIA_HeaderItemControlTypeId, "header"), (UIA_ProgressBarControlTypeId, "progress")].iter().find(|x| x.0 == t).map_or("", |x| x.1)
}
impl Hands {
    fn new() -> windows::core::Result<Hands> {
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(u) = ui.cast::<IUIAutomation2>() {
                let _ = u.SetAutoSetFocus(false); // else every press and fill brings the app to the front
                let _ = u.SetConnectionTimeout(2500);
                let _ = u.SetTransactionTimeout(6000);
            }
            let cache = ui.CreateCacheRequest()?;
            for p in [UIA_ControlTypePropertyId, UIA_NamePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsEnabledPropertyId, UIA_IsPasswordPropertyId, UIA_IsOffscreenPropertyId, UIA_HasKeyboardFocusPropertyId, UIA_AutomationIdPropertyId, UIA_ValueValuePropertyId, UIA_ToggleToggleStatePropertyId, UIA_SelectionItemIsSelectedPropertyId] {
                cache.AddProperty(p)?;
            }
            let (all, walk) = (ui.ControlViewCondition()?, ui.ControlViewWalker()?);
            Ok(Hands { ui, cache, all, walk, secret: fancy_regex::Regex::new(FIELD_SECRET).unwrap(), secrets: HashSet::new(), allowed: vec![], typed: Default::default(), seen: Default::default(), stop: Instant::now() })
        }
    }
    fn in_time(&self) -> R<()> {
        if Instant::now() > self.stop { no(SLOW) } else { Ok(()) }
    }

    /// The apps on this computer, open or not: the Start menu's list, plus what runs. Without the ones never touched.
    fn apps(&self) -> Value {
        let mut out: Vec<(String, String, bool)> = vec![];
        let open: Vec<(String, String)> = top_windows().into_iter().filter_map(|w| Some((app_of(w)?, title(w), w))).filter(|(a, _, w)| counts(a, *w)).map(|(a, t, _)| (a, t)).collect();
        let is_open = |id: &str| open.iter().any(|(a, _)| same_app(a, id));
        let _ = unsafe {
            (|| -> windows::core::Result<()> {
                let f: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
                let e: IEnumShellItems = f.BindToHandler(None, &BHID_EnumItems)?;
                loop {
                    let mut one = [None];
                    let mut n = 0;
                    if e.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                        return Ok(());
                    }
                    let Some(it) = one[0].take().and_then(|i: IShellItem| i.cast::<IShellItem2>().ok()) else { continue };
                    let text = |p: windows::core::Result<PWSTR>| p.ok().map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as *const _)); s }).unwrap_or_default();
                    let (name, aumid, target) = (text(it.GetDisplayName(SIGDN_NORMALDISPLAY)), text(it.GetString(&PKEY_AppUserModel_ID)), text(it.GetString(&PKEY_LINK_TARGET)));
                    let low = target.to_lowercase();
                    let id = if low.ends_with("\\update.exe") {
                        // a program that updates itself (Slack, Discord): its own starter sits beside Update.exe
                        let dir = std::path::Path::new(&target).parent().map(|d| d.to_path_buf()).unwrap_or_default();
                        let p = dir.join(format!("{}.exe", dir.file_name().unwrap_or_default().to_string_lossy()));
                        if p.is_file() { p.to_string_lossy().into_owned() } else { continue }
                    } else if low.ends_with(".exe") { target } else if aumid.contains('!') { aumid } else { continue };
                    if name.is_empty() || name.to_lowercase().contains("uninstall") || out.iter().any(|o| same_app(&o.0, &id)) { continue }
                    let on = is_open(&id);
                    out.push((id, name, on));
                }
            })()
        };
        for (id, _) in &open {
            if !out.iter().any(|o| same_app(&o.0, id)) {
                out.push((id.clone(), base(id), true));
            }
        }
        out.retain(|o| !never(&o.0));
        out.sort_by_key(|o| (!o.2, o.1.to_lowercase()));
        json!(out.iter().map(|o| json!({"id": o.0, "name": o.1, "on": o.2, "strong": strong(&o.0)})).collect::<Vec<_>>())
    }
    /// Open a chosen app without bringing it to the front.
    fn open(&self, id: &str) -> R<Value> {
        let Some(id) = self.allowed.iter().find(|a| same_app(a, id)) else { return no("that app is not one the person chose") };
        let (before, had) = (front(), self.mine(id).len());
        guard_front(id.clone(), before, 12);
        unsafe {
            if id.contains('!') && !id.contains('\\') {
                let f = wide(&format!("shell:AppsFolder\\{id}"));
                let mut x = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC, lpFile: PCWSTR(f.as_ptr()), nShow: SW_SHOWNOACTIVATE.0, ..Default::default() };
                ShellExecuteExW(&mut x).map_err(|e| format!("Windows did not open it: {}", clip(&e.message(), 100)))?;
            } else {
                // a command window starts hidden and is then shown without the focus: else Windows may start its Terminal app instead, in front and
                // outside what was picked, and a command window that has the front cannot be sent back
                let hidden = ["cmd", "powershell", "pwsh"].contains(&base(id).as_str());
                let (exe, mut line) = (wide(id), wide(&format!("\"{id}\"")));
                let dir = wide(&std::path::Path::new(id).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
                let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESHOWWINDOW, wShowWindow: if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE }.0 as u16, ..Default::default() };
                let mut pi = PROCESS_INFORMATION::default();
                CreateProcessW(PCWSTR(exe.as_ptr()), Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NEW_CONSOLE | CREATE_NEW_PROCESS_GROUP | CREATE_DEFAULT_ERROR_MODE, None, PCWSTR(dir.as_ptr()), &si, &mut pi)
                    .map_err(|e| if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() { "that app only runs as administrator: it stays out of reach".to_string() } else { format!("Windows did not open it: {}", clip(&e.message(), 100)) })?;
                let _ = CloseHandle(pi.hThread);
                if hidden {
                    let end = Instant::now() + Duration::from_secs(5);
                    let mut w = console_of(pi.dwProcessId);
                    while w.is_none() && Instant::now() < end {
                        nap(60);
                        w = console_of(pi.dwProcessId);
                    }
                    match w {
                        Some(w) => {
                            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
                        }
                        None => {
                            let _ = TerminateProcess(pi.hProcess, 1); // never leave one running out of sight
                            let _ = CloseHandle(pi.hProcess);
                            return no("Windows did not show that command window: ask the person to open it");
                        }
                    }
                }
                let _ = CloseHandle(pi.hProcess);
            }
        }
        let (end, mut ready, mut stole) = (Instant::now() + Duration::from_secs(8), 0, false);
        while Instant::now() < end && ready < 6 {
            nap(100);
            if front() != before && opened(front(), id) {
                stole = true;
            }
            if self.mine(id).len() > had {
                ready += 1;
            }
        }
        Ok(match (ready, stole) {
            (0, _) => json!({"note": "it was started but shows no new window yet: call windows in a moment, or ask the person"}),
            (_, true) if opened(front(), id) => json!({"note": "it came to the front and Windows did not let it be sent back: tell the person"}),
            (_, true) => json!({"note": "it came to the front for a moment; the person has their window back"}),
            _ => json!({}),
        })
    }
    fn mine(&self, id: &str) -> Vec<HWND> {
        top_windows().into_iter().filter(|w| app_of(*w).is_some_and(|a| same_app(&a, id)) && counts(id, *w)).collect()
    }
    fn windows(&self) -> Value {
        let mut out = vec![];
        for w in top_windows() {
            let Some(a) = app_of(w) else { continue };
            let Some(id) = self.allowed.iter().find(|x| same_app(x, &a)) else { continue };
            if never(&a) || !counts(&a, w) {
                continue;
            }
            let (t, mut o) = (clip(&title(w), 120), json!({"app": base(&a), "id": id}));
            if unsafe { IsIconic(w) }.as_bool() {
                o["note"] = json!("minimized: ask the person to open it");
                o["title"] = json!(t);
            } else if let Err(e) = self.window(w.0 as isize) {
                o["note"] = json!(e);
            } else if let Some(e) = browser(&a).then(|| self.in_time().and_then(|_| self.read(w)).and_then(|l| self.page(&a, &l)).err()).flatten() {
                o["note"] = json!(e);
            } else {
                o["window"] = json!(format!("w{}", w.0 as isize));
                o["title"] = json!(t);
            }
            out.push(o);
        }
        json!(out)
    }
    /// A window of a chosen app that can be used now, and which app it is.
    fn window(&self, key: isize) -> R<(HWND, String)> {
        let w = HWND(key as *mut _);
        let Some(a) = unsafe { IsWindow(Some(w)) }.as_bool().then(|| app_of(w)).flatten().filter(|a| !never(a) && counts(a, w) && self.allowed.iter().any(|x| same_app(x, a))) else {
            return no("that window is not open any more, or it is not one of the apps the person chose: call windows");
        };
        if as_admin(owner(w)) || as_admin(pid_of(w)) {
            return no("that app runs as administrator: it stays out of reach");
        }
        if console(w) && !strong(&a) {
            return no("that is a command window, and the person did not allow those");
        }
        if unsafe { IsIconic(w) }.as_bool() {
            return no("that window is minimized: ask the person to open it");
        }
        if unsafe { IsHungAppWindow(w) }.as_bool() {
            return no("that app does not answer right now");
        }
        Ok((w, a))
    }

    // ------------------------------------------------------------ read
    /// Everything in the window, in its order, asked for in one go.
    fn read(&self, w: HWND) -> R<Vec<El>> {
        unsafe {
            self.in_time()?;
            let root = self.ui.ElementFromHandle(w).map_err(|_| "that window cannot be read".to_string())?;
            let l = root.FindAllBuildCache(TreeScope_Descendants, &self.all, &self.cache).map_err(|_| SLOW.to_string())?;
            self.in_time()?;
            Ok((0..l.Length().unwrap_or(0).min(8000)).filter_map(|i| l.GetElement(i).ok()).collect())
        }
    }
    fn value(&self, e: &El) -> String {
        unsafe { e.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| BSTR::try_from(&v).ok()).map(|b| b.to_string()).unwrap_or_default() }
    }
    fn now_value(&self, e: &El) -> String {
        self.text(e, 2_000_000)
    }
    fn text(&self, e: &El, most: i32) -> String {
        unsafe {
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                return p.CurrentValue().map(|b| b.to_string()).unwrap_or_default();
            }
            e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).and_then(|p| p.DocumentRange()).and_then(|r| r.GetText(if most > 20_000 && !self.in_console(e) { 20_000 } else { most })).map(|b| b.to_string()).unwrap_or_default()
        }
    }
    /// The page a browser window shows ("" for an app without pages).
    fn page(&self, app: &str, l: &[El]) -> R<String> {
        if !browser(app) {
            let mut url = String::new();
            // an app made of web pages (Electron): its own files are fine, the sites never touched are not
            for e in l.iter().filter(|e| unsafe { e.CachedControlType() } == Ok(UIA_DocumentControlTypeId)) {
                let u = self.value(e);
                if ["http:", "https:", "about:", "chrome:", "edge:", "brave:", "opera:", "vivaldi:", "resource:", "moz-extension:", "chrome-extension:"].iter().any(|s| u.starts_with(s)) && bad_page(&u) {
                    return no("that page is off limits (Crew's own pages, browser settings, password sites)");
                }
                if url.is_empty() && u.starts_with("http") {
                    url = u;
                }
            }
            return Ok(url);
        }
        let docs: Vec<String> = l.iter().filter(|e| unsafe { e.CachedControlType() } == Ok(UIA_DocumentControlTypeId)).map(|e| self.value(e)).collect();
        let Some(u) = docs.iter().find(|u| !u.is_empty()) else { return no(UNREAD) };
        if docs.iter().any(|u| !u.is_empty() && bad_page(u)) {
            return no("that page is off limits (Crew's own pages, browser settings, password sites)");
        }
        Ok(u.clone())
    }
    fn name(&self, e: &El) -> String {
        unsafe { e.CurrentName() }.map(|b| clip(&b.to_string(), 3000)).unwrap_or_default()
    }
    /// The words on it: its own, else those inside it.
    fn words(&self, e: &El) -> String {
        let n = self.name(e);
        if !n.is_empty() {
            return n;
        }
        unsafe {
            let Ok(l) = e.FindAll(TreeScope_Descendants, &self.all) else { return String::new() };
            clip(&(0..l.Length().unwrap_or(0).min(12)).filter_map(|i| l.GetElement(i).ok()).map(|x| self.name(&x)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "), 3000)
        }
    }
    fn kind(&self, e: &El) -> UIA_CONTROLTYPE_ID {
        unsafe { e.CurrentControlType() }.unwrap_or_default()
    }
    fn is_field(&self, e: &El, web: bool) -> bool {
        let k = self.kind(e);
        k == UIA_EditControlTypeId || k == UIA_ComboBoxControlTypeId || k == UIA_DocumentControlTypeId && !web && !self.name_is_page(e)
    }
    fn name_is_page(&self, e: &El) -> bool {
        let v = self.text(e, 16);
        ["http:", "https:", "file:", "app:", "vscode-file:", "data:"].iter().any(|s| v.starts_with(s)) && unsafe { e.CurrentClassName() }.is_ok_and(|c| !c.to_string().to_lowercase().contains("edit"))
    }
    fn secure(&mut self, w: HWND, e: &El) -> bool {
        unsafe {
            let id = e.CurrentAutomationId().map(|b| b.to_string()).unwrap_or_default();
            if e.CurrentIsPassword().is_ok_and(|b| b.as_bool()) {
                if !id.is_empty() {
                    self.secrets.insert((w.0 as isize, id));
                }
                return true;
            }
            let k = self.kind(e);
            (k == UIA_EditControlTypeId || k == UIA_ComboBoxControlTypeId) && (!id.is_empty() && self.secrets.contains(&(w.0 as isize, id)) || self.secret.is_match(&self.name(e)).unwrap_or(true))
        }
    }
    /// Is every part of the window behind other windows?
    fn covered(&self, w: HWND) -> bool {
        let r = rect(w);
        let mut n = 0;
        for x in (r.left + 14..r.right - 8).step_by(14) {
            for y in (r.top + 4..r.bottom - 8).step_by(14) {
                unsafe {
                    let p = POINT { x, y };
                    if !MonitorFromPoint(p, MONITOR_DEFAULTTONULL).is_invalid() && GetAncestor(WindowFromPoint(p), GA_ROOT) == w {
                        n += 1;
                        if n >= 10 {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    fn look(&mut self, key: isize) -> R<Value> {
        let (w, app) = self.window(key)?;
        let wr = rect(w);
        let (ww, wh) = size(&wr);
        let k = (1280.0 / ww.max(wh) as f64).min(1.0);
        let web = browser(&app);
        let mut l = self.read(w)?;
        if l.len() < 8 && !web {
            nap(900); // Electron apps build their items only when first asked
            l = self.read(w)?;
        }
        let url = self.page(&app, &l)?;
        let (mut items, mut lines, mut dark, mut cut): (Vec<Item>, Vec<Value>, Vec<RECT>, bool) = (vec![], vec![], vec![], l.len() >= 8000);
        for e in &l {
            let (kind, r, off) = unsafe { (e.CachedControlType().unwrap_or_default(), e.CachedBoundingRectangle().unwrap_or_default(), e.CachedIsOffscreen().is_ok_and(|b| b.as_bool())) };
            let nm = kind_name(kind);
            if nm.is_empty() || size(&r).0 <= 2 || size(&r).1 <= 2 {
                continue;
            }
            let label = unsafe { e.CachedName() }.map(|b| b.to_string()).unwrap_or_default();
            let editable = kind == UIA_EditControlTypeId || kind == UIA_ComboBoxControlTypeId;
            let pass = unsafe { e.CachedIsPassword() }.is_ok_and(|b| b.as_bool()) || editable && self.secure(w, e);
            if pass {
                self.secure(w, e);
                dark.push(r);
            }
            if off || r.right <= wr.left || r.bottom <= wr.top || r.left >= wr.right || r.top >= wr.bottom {
                continue;
            }
            let doc = kind == UIA_DocumentControlTypeId;
            let mut v = if pass { String::new() } else { self.value(e) };
            if doc {
                if web || self.name_is_page(e) {
                    continue; // the page itself: what is in it follows
                }
                v = self.now_value(e);
            }
            if label.is_empty() && v.is_empty() && ["statictext", "image", "cell", "row"].contains(&nm) {
                continue;
            }
            if label.is_empty() && nm == "button" && ["Minimize", "Maximize", "Close"].contains(&unsafe { e.CachedAutomationId() }.map(|b| b.to_string()).unwrap_or_default().as_str()) {
                continue;
            }
            if items.len() >= 250 {
                cut = true;
                continue;
            }
            if kind == UIA_CheckBoxControlTypeId {
                v = unsafe { e.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId) }.ok().and_then(|x| i32::try_from(&x).ok()).map_or(v, |x| x.to_string());
            }
            if kind == UIA_RadioButtonControlTypeId || kind == UIA_TabItemControlTypeId {
                v = unsafe { e.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId) }.ok().and_then(|x| bool::try_from(&x).ok()).map_or(v, |x| if x { "1".into() } else { "0".into() });
            }
            let mut o = json!({"n": items.len() + 1, "r": if pass { "password field (the person's)" } else { nm }, "x": (((r.left + r.right) / 2 - wr.left) as f64 * k) as i32, "y": (((r.top + r.bottom) / 2 - wr.top) as f64 * k) as i32});
            if !label.is_empty() {
                o["l"] = json!(clip(&label, 120));
            }
            if !v.is_empty() && v != label {
                // of a command window the end counts
                let tail = console(w).then(|| v.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n").chars().rev().take(160).collect::<Vec<_>>().into_iter().rev().collect::<String>());
                o["v"] = json!(tail.unwrap_or_else(|| clip(&v, 160)));
            }
            if unsafe { e.CachedIsEnabled() }.is_ok_and(|b| !b.as_bool()) {
                o["off"] = json!(true);
            }
            if unsafe { e.CachedHasKeyboardFocus() }.is_ok_and(|b| b.as_bool()) {
                o["focus"] = json!(true);
            }
            lines.push(o);
            items.push(Item { el: e.clone(), r, field: editable || doc, label: clip(&label, 120) });
        }
        self.in_time()?;
        let behind = web && self.covered(w);
        let many = l.len() >= 8000;
        let scaled = !dark.is_empty() && unsafe { let (mut x, mut y) = (96, 96); let _ = GetDpiForMonitor(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y); x != GetDpiForWindow(w) }; // it draws itself smaller than its window: the black boxes would miss
        let pic = if behind || many || scaled { None } else { picture(w, k, &dark, &wr) };
        if pic.is_some() {
            // the window or a password field moved while the picture was taken: it is not handed out
            let again = self.read(w)?;
            let mut spots = vec![];
            for e in &again {
                if unsafe { e.CachedIsPassword() }.is_ok_and(|b| b.as_bool()) || self.secure_cached(w, e) {
                    spots.push(unsafe { e.CachedBoundingRectangle() }.unwrap_or_default());
                }
            }
            spots.retain(|r| size(r).0 > 2 && size(r).1 > 2);
            if rect(w) != wr || self.page(&app, &again)? != url || spots.iter().any(|s| !dark.contains(s)) {
                return no("the window changed while looking: look again");
            }
        }
        let mut o = json!({"app": base(&app), "title": clip(&title(w), 120), "url": clip(&url, 300), "items": lines, "cut": cut, "w": (ww as f64 * k) as i32, "h": (wh as f64 * k) as i32});
        match pic {
            Some(p) => o["jpeg"] = json!(base64::engine::general_purpose::STANDARD.encode(p)),
            None if behind => o["note"] = json!("no picture: that window is completely covered, so the browser stopped drawing it and loads no new page. The items are current. For a picture or a new page, ask the person to leave a strip of it in sight"),
            None if many => o["note"] = json!("no picture: this window has more in it than could be checked for password fields. Scroll, or work with the items"),
            None if scaled => o["note"] = json!("no picture: this app is drawn at another scale, so its password fields could not be covered safely. Work with the items"),
            None => o["note"] = json!("no picture: that window did not give one. Work with the items"),
        }
        let asked = self.seen.remove(&key).and_then(|s| s.asked); // a question that waits keeps its item, whatever the new numbers are
        self.seen.insert(key, Seen { items, w: ww, h: wh, k, at: (wr.left, wr.top), url, asked });
        Ok(o)
    }
    /// secure(), for an element just read: only fields are asked again.
    fn secure_cached(&mut self, w: HWND, e: &El) -> bool {
        let k = unsafe { e.CachedControlType() }.unwrap_or_default();
        (k == UIA_EditControlTypeId || k == UIA_ComboBoxControlTypeId) && self.secure(w, e)
    }

    // ------------------------------------------------------------ act
    fn target(&self, a: &Value, key: isize, w: HWND) -> R<El> {
        let s = &self.seen[&key];
        if a.get("yes").is_some() {
            return s.asked.clone().ok_or("look again, then do the step again".into()); // the very item they said yes to, wherever it is now
        }
        if let Some(n) = a["ref"].as_u64() {
            let Some(i) = (n as usize).checked_sub(1).and_then(|n| s.items.get(n)) else { return no(&format!("number {n} is not there any more: look again")) };
            if unsafe { i.el.CurrentProcessId() }.is_err() {
                return no(&format!("number {n} is not there any more: look again"));
            }
            return Ok(i.el.clone());
        }
        let (Some(x), Some(y)) = (a["x"].as_f64(), a["y"].as_f64()) else { return no("say which item: its number, or x and y in the picture") };
        let r = rect(w);
        if (r.left, r.top) != s.at {
            return no("the window was moved: look again");
        }
        let (x, y) = (r.left + (x / s.k) as i32, r.top + (y / s.k) as i32);
        let hit = |r: &RECT| r.left <= x && x < r.right && r.top <= y && y < r.bottom;
        s.items.iter().filter(|i| hit(&i.r)).min_by_key(|i| size(&i.r).0 as i64 * size(&i.r).1 as i64).map(|i| i.el.clone()).ok_or("nothing that can be used is at that spot".into())
    }
    fn parent(&self, e: &El) -> Option<El> {
        unsafe { self.walk.GetParentElement(e) }.ok()
    }
    fn can_press(&self, e: &El) -> bool {
        [UIA_IsInvokePatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId].iter()
            .any(|p| unsafe { e.GetCurrentPropertyValue(*p) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false))
    }
    fn pressable(&self, e: &El) -> Option<El> {
        let mut up = Some(e.clone());
        for _ in 0..8 {
            let u = up?;
            if self.can_press(&u) {
                return Some(u);
            }
            if self.kind(&u) == UIA_WindowControlTypeId {
                return None;
            }
            up = self.parent(&u);
        }
        None
    }
    /// An app that draws its own title bar: its close, minimize and maximize buttons sit in the top right corner.
    fn corner(&self, p: &El, w: HWND) -> bool {
        let (b, r) = (unsafe { p.CurrentBoundingRectangle() }.unwrap_or_default(), rect(w));
        let n = self.name(p).to_lowercase();
        b.top - r.top < 60 && r.right - b.left < 260 && ["close", "minimi", "maximi", "restore", "schlie", "wiederherst", "fermer", "réduire", "agrandir", "restaurer", "cerrar", "restaurar"].iter().any(|x| n.starts_with(x))
    }
    fn is_file(&self, p: &El) -> bool {
        [UIA_ListItemControlTypeId, UIA_DataItemControlTypeId].contains(&self.kind(p))
    }
    fn in_console(&self, e: &El) -> bool {
        let mut up = Some(e.clone());
        for _ in 0..4 {
            let Some(u) = up else { return false };
            if unsafe { u.CurrentNativeWindowHandle() }.is_ok_and(|h| !h.is_invalid() && console(h)) {
                return true;
            }
            up = self.parent(&u);
        }
        false
    }
    fn in_page(&self, e: &El) -> bool {
        let mut up = Some(e.clone());
        for _ in 0..60 {
            let Some(u) = up else { return false };
            if self.kind(&u) == UIA_DocumentControlTypeId {
                return true;
            }
            up = self.parent(&u);
        }
        false
    }
    /// The words that say what a step will really do: on the item, and in the question it belongs to ("OK" under "Delete this file?").
    fn meaning(&self, e: Option<&El>, w: HWND) -> String {
        let mut t = vec![];
        if let Some(e) = e {
            let p = self.pressable(e).map(|p| self.words(&p)).unwrap_or_default();
            t.push(if p.is_empty() { self.words(e) } else { p });
        }
        let mut dialog: Option<El> = None;
        let mut up = e.cloned();
        for _ in 0..30 {
            let Some(u) = up else { break };
            if unsafe { u.GetCurrentPropertyValue(UIA_IsDialogPropertyId) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false) || unsafe { u.CurrentClassName() }.is_ok_and(|c| c.to_string() == "#32770") {
                dialog = Some(u);
                break;
            }
            up = self.parent(&u);
        }
        if dialog.is_none() && (class_of(w) == "#32770" || unsafe { GetWindow(w, GW_OWNER) }.is_ok_and(|o| !o.is_invalid())) {
            dialog = unsafe { self.ui.ElementFromHandle(w) }.ok();
        }
        if let Some(d) = dialog {
            unsafe {
                if let Ok(c) = self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_TextControlTypeId.0)) {
                    if let Ok(l) = d.FindAll(TreeScope_Descendants, &c) {
                        t.push(clip(&(0..l.Length().unwrap_or(0).min(40)).filter_map(|i| l.GetElement(i).ok()).map(|x| self.name(&x)).collect::<Vec<_>>().join(" "), 3000));
                    }
                }
            }
            t.push(title(w));
        }
        t.retain(|s| !s.is_empty());
        t.join(" | ")
    }
    /// Must the person say yes to this first? The words that are really there, or None.
    fn must_ask(&self, a: &Value, e: Option<&El>, w: HWND, app: &str, url: &str) -> Option<String> {
        let kind = a["kind"].as_str().unwrap_or("");
        let k = a["key"].as_str().unwrap_or("").to_lowercase();
        let mods = a["mods"].as_array().is_some_and(|m| !m.is_empty());
        let (mut words, mut must) = (String::new(), a["ask"] == json!(true));
        match kind {
            "press" => {
                words = self.meaning(e, w);
                if base(app) == "explorer" && !e.and_then(|e| self.pressable(e)).is_some_and(|p| self.is_file(&p)) {
                    must = true; // Open, Run as administrator: only selecting is quiet
                }
                if words.is_empty() && !e.is_some_and(|e| self.is_field(e, !url.is_empty())) {
                    must = true;
                    words = format!("a {} without a name", e.map(|e| kind_name(self.kind(e))).filter(|s| !s.is_empty()).unwrap_or("item"));
                }
            }
            "fill" | "type" => {
                let t = a["text"].as_str().unwrap_or("");
                if terminal(app) || console(w) {
                    return Some(format!("run: {t} (typed, without Return)")); // some programs act on single keys
                }
                if strong(app) && t.contains('\n') {
                    must = true;
                    words = "several lines: they may run".into();
                } else if base(app) == "explorer" {
                    must = true; // its address bar also starts programs
                    words = format!("write \"{}\" in File Explorer", clip(t, 200));
                }
            }
            "key" => {
                let field = !terminal(app) && !console(w) && e.is_some_and(|e| self.is_field(e, !url.is_empty()));
                if k == "return" || k == "enter" {
                    if terminal(app) || console(w) {
                        must = true;
                        let line = clip(e.map(|e| self.now_value(e)).unwrap_or_default().lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(""), 3000);
                        words = format!("run: {}", if line.is_empty() { "a command that cannot be read here: look at the window first" } else { &line });
                    } else {
                        let e = e?;
                        let search = unsafe { e.CurrentAutomationId() }.is_ok_and(|b| b.to_string().to_lowercase().contains("search")) || self.name(e).to_lowercase().starts_with("search");
                        let quiet = !mods && field && (search && base(app) != "explorer" || browser(app) && !self.in_page(e) || self.kind(e) == UIA_DocumentControlTypeId && url.is_empty() && !chat(app) && !strong(app));
                        if !field || class_of(w) == "#32770" {
                            words = self.meaning(Some(e), w);
                        }
                        if !quiet {
                            must = true;
                            if words.is_empty() {
                                let l = self.name(e);
                                words = format!("Return in {}: it may send or confirm", if l.is_empty() { "that window".into() } else { clip(&l, 120) });
                            }
                            if let Some(t) = self.typed.get(&(w.0 as isize)) {
                                words = format!("run: {t} | {words}");
                            }
                        }
                    }
                } else if !["escape", "esc", "tab", "left", "right", "up", "down", "home", "end", "pageup", "pagedown"].contains(&k.as_str()) && !field {
                    must = true;
                    words = format!("the {k} key on {}", clip(&self.meaning(e, w), 200));
                }
            }
            _ => return None,
        }
        if !must {
            if let Some(src) = a["risk"].as_str() {
                must = fancy_regex::Regex::new(&format!("(?i){src}")).ok().and_then(|r| r.is_match(&words).ok()).unwrap_or(true); // cannot judge: ask
            }
        }
        must.then(|| if words.is_empty() { kind.to_string() } else { words })
    }
    /// The control that gets key messages: the item's own window, or the one it sits in.
    fn handle(&self, e: &El, w: HWND) -> HWND {
        let mut up = Some(e.clone());
        for _ in 0..40 {
            let Some(u) = up else { break };
            if let Ok(h) = unsafe { u.CurrentNativeWindowHandle() } {
                if !h.is_invalid() {
                    return h;
                }
            }
            up = self.parent(&u);
        }
        w
    }
    fn key_to(&self, h: HWND, vk: u16) -> R<()> {
        unsafe {
            let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as isize;
            let sent = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(vk as usize), LPARAM(1 | scan << 16)); // the app makes the character from it itself
            let _ = PostMessageW(Some(h), WM_KEYUP, WPARAM(vk as usize), LPARAM(1 | scan << 16 | 0xC000_0000));
            sent.map_err(|_| "Windows does not let keys through to that app".to_string())
        }
    }
    /// Put text in a plain Windows text control without the keyboard: select, then replace (both are passed between programs by Windows itself).
    fn put(&self, h: HWND, text: &str, all: bool) -> bool {
        let c = class_of(h).to_lowercase();
        if !(c == "edit" || c.contains("richedit")) {
            return false;
        }
        const EM_SETSEL: u32 = 0xB1;
        const EM_REPLACESEL: u32 = 0xC2;
        let t = wide(&text.replace('\n', "\r\n"));
        unsafe {
            let end = SendMessageTimeoutW(h, WM_GETTEXTLENGTH, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None);
            let _ = end;
            let from = if all { 0 } else { -1isize as usize };
            SendMessageTimeoutW(h, EM_SETSEL, WPARAM(from), LPARAM(-1), SMTO_ABORTIFHUNG, 2000, None);
            if !all {
                let mut n = 0usize;
                SendMessageTimeoutW(h, WM_GETTEXTLENGTH, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut n));
                SendMessageTimeoutW(h, EM_SETSEL, WPARAM(n), LPARAM(n as isize), SMTO_ABORTIFHUNG, 2000, None);
            }
            SendMessageTimeoutW(h, EM_REPLACESEL, WPARAM(1), LPARAM(t.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None).0 != 0
        }
    }
    fn eventually(&self, e: &El, want: &str, ms: u64) -> bool {
        let n = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n").trim_end_matches('\n').to_string();
        let (want, end) = (n(want), Instant::now() + Duration::from_millis(ms));
        loop {
            if n(&self.now_value(e)) == want {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            nap(60);
        }
    }
    fn act(&mut self, a: &Value) -> R<Value> {
        let key = win_key(a)?;
        let (w, app) = self.window(key)?;
        let Some(s) = self.seen.get(&key) else { return no("look at that window first") };
        let (url, sw, sh) = (s.url.clone(), s.w, s.h);
        if size(&rect(w)) != (sw, sh) {
            self.seen.remove(&key);
            return no("the window changed size: look again");
        }
        if browser(&app) {
            let l = self.read(w)?;
            if self.page(&app, &l)? != url {
                self.seen.remove(&key);
                return no("the page changed since the last look: look again");
            }
        }
        let (before, began) = (front(), ms());
        let held = |me: &mut Self, e: Option<&El>| -> R<Option<Value>> {
            let must = me.must_ask(a, e, w, &app, &url);
            me.in_time()?;
            if must.as_ref().is_some_and(|m| m.starts_with("run: ") && m.chars().count() > 260) {
                return no("that command is too long to show to the person in full: split it");
            }
            let yes = a["yes"].as_str();
            match (must.map(|m| clip(&m, 290)), yes) {
                (None, None) => Ok(None),
                (Some(m), Some(y)) if m == y => Ok(None),
                (_, Some(_)) => no("that item changed since the person was asked: look again"),
                (Some(m), None) => {
                    me.seen.get_mut(&key).unwrap().asked = e.cloned();
                    Ok(Some(json!({"ok": false, "held": true, "label": m, "app": base(&app)})))
                }
            }
        };
        let off = |e: &El| unsafe { e.CurrentIsEnabled() }.is_ok_and(|b| !b.as_bool());
        let mut note = String::new();
        let kind = a["kind"].as_str().unwrap_or("");
        match kind {
            "press" => {
                let e = self.target(a, key, w)?;
                if self.secure(w, &e) {
                    return no("that is a password field: only the person fills it in");
                }
                let Some(p) = self.pressable(&e) else { return no("that item cannot be pressed in the background") };
                if off(&e) || off(&p) {
                    return no("that item is switched off right now");
                }
                let id = unsafe { p.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
                if self.parent(&p).is_some_and(|b| self.kind(&b) == UIA_TitleBarControlTypeId) || ["Minimize", "Maximize", "Restore", "Close"].contains(&id.as_str()) || self.corner(&p, w) {
                    return no("that closes, hides or moves the person's window");
                }
                if let Some(h) = held(self, Some(&e))? {
                    return Ok(h);
                }
                let files = base(&app) == "explorer" && self.is_file(&p);
                let done = unsafe {
                    if let (true, Ok(x)) = (files, p.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)) {
                        note = "selected, not opened".into();
                        x.Select()
                    } else if let Ok(x) = p.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                        x.Invoke()
                    } else if let Ok(x) = p.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                        x.Toggle()
                    } else if let Ok(x) = p.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                        x.Select()
                    } else if let Ok(x) = p.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                        if x.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded) { x.Collapse() } else { x.Expand() }
                    } else {
                        return no("that item cannot be pressed in the background");
                    }
                };
                if done.is_err() {
                    note = "the app did not confirm it: check the picture".into();
                }
            }
            "fill" | "type" => {
                let text = a["text"].as_str().unwrap_or("").replace("\r\n", "\n");
                if (terminal(&app) || console(w)) && text.chars().any(char::is_control) {
                    return no("one line at a time in a terminal: type it, then key=return"); // a line break would run it
                }
                if a.get("ref").is_none() && a.get("x").is_none() {
                    return no("give the field's number: in the background Windows apps have no cursor");
                }
                let e = self.target(a, key, w)?;
                if self.secure(w, &e) {
                    return no("that is a password field: only the person fills it in");
                }
                let web = browser(&app);
                if !self.is_field(&e, web) {
                    return no("that is not a text field");
                }
                if off(&e) {
                    return no("that field is switched off");
                }
                let old = self.now_value(&e);
                let want = if kind == "fill" { text.clone() } else { format!("{}{text}", old.trim_end_matches(['\r', '\n'])) };
                if (web || !url.is_empty()) && !self.in_page(&e) && (bad_address(&want) || bad_address(&text)) {
                    return no("only web addresses and searches go in the address bar");
                }
                if console(w) && kind == "fill" {
                    return no("a command window has no field to fill: use type, then Return");
                }
                if console(w) && front() == w {
                    return no("the person is using that window right now: wait");
                }
                if let Some(h) = held(self, Some(&e))? {
                    return Ok(h);
                }
                if strong(&app) {
                    self.typed.entry(key).or_default().push_str(&text);
                }
                let h = self.handle(&e, w);
                if console(w) {
                    if front() == w {
                        return no("the person is using that window right now: wait");
                    }
                    for c in text.encode_utf16() {
                        unsafe { PostMessageW(Some(h), WM_CHAR, WPARAM(c as usize), LPARAM(1)) }.map_err(|_| "that window does not take keys in the background".to_string())?;
                    }
                    let end = Instant::now() + Duration::from_millis(1200);
                    while self.now_value(&e) == old && Instant::now() < end {
                        nap(60);
                    }
                    return Ok(if self.now_value(&e) == old { json!({"note": "the window shows no change: look again"}) } else { json!({}) });
                }
                let set = unsafe { e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }.ok().filter(|p| unsafe { p.CurrentIsReadOnly() }.is_ok_and(|b| !b.as_bool()));
                let mut ok = false;
                if let Some(p) = &set {
                    let _ = unsafe { p.SetValue(&BSTR::from(want.as_str())) };
                    ok = self.eventually(&e, &want, 900);
                }
                if !ok && self.now_value(&e) == old {
                    if self.put(h, &text, kind == "fill") {
                        ok = self.eventually(&e, &want, 900);
                    } else if set.is_none() {
                        return no("that field does not take text in the background: ask the person");
                    }
                }
                if !ok {
                    note = "the field does not show exactly that text: check the picture".into();
                }
            }
            "key" => {
                let k = a["key"].as_str().unwrap_or("").to_lowercase();
                if a["mods"].as_array().is_some_and(|m| !m.is_empty()) {
                    return no("shortcuts do not work in the background on Windows: press the button or menu item instead");
                }
                let Some(vk) = [("return", VK_RETURN), ("enter", VK_RETURN), ("tab", VK_TAB), ("space", VK_SPACE), ("delete", VK_BACK), ("backspace", VK_BACK), ("forwarddelete", VK_DELETE), ("escape", VK_ESCAPE), ("esc", VK_ESCAPE),
                    ("left", VK_LEFT), ("right", VK_RIGHT), ("up", VK_UP), ("down", VK_DOWN), ("home", VK_HOME), ("end", VK_END), ("pageup", VK_PRIOR), ("pagedown", VK_NEXT)].into_iter().find(|x| x.0 == k).map(|x| x.1) else {
                    return no("that key is not available in the background: use fill, type or press");
                };
                let e = if a.get("ref").is_some() || a.get("x").is_some() || a.get("yes").is_some() { self.target(a, key, w)? } else { return no("give the number of the item the key is for: in the background Windows apps have no cursor") };
                if self.secure(w, &e) {
                    return no("that is a password field: only the person fills it in");
                }
                if vk == VK_RETURN && (browser(&app) || !url.is_empty()) && !self.in_page(&e) && bad_address(&self.now_value(&e)) {
                    return no("only web addresses and searches go in the address bar");
                }
                if let Some(h) = held(self, Some(&e))? {
                    return Ok(h);
                }
                if front() == w {
                    return no("the person is using that window right now: wait");
                }
                // a key goes to a window, and there to whatever has the cursor: only when that is surely this item
                let own = unsafe { e.CurrentNativeWindowHandle() }.ok().filter(|h| !h.is_invalid() && *h != w);
                let here = unsafe { e.CurrentHasKeyboardFocus() }.is_ok_and(|b| b.as_bool());
                let Some(to) = own.or_else(|| here.then(|| self.handle(&e, w))) else { return no(if browser(&app) && !self.in_page(&e) { "the address bar does not take Return in the background on Windows: press a link in the page, or ask the person to open the page" } else { "keys do not reach that item in the background: press its button instead" }) };
                self.key_to(to, vk.0)?;
                if vk == VK_RETURN {
                    self.typed.remove(&key);
                }
                note = "a key in the background does not work in every app: check the picture".into();
            }
            "scroll" => {
                let dy = a["dy"].as_f64().unwrap_or(0.0);
                let mut at = if a.get("ref").is_some() || a.get("x").is_some() { Some(self.target(a, key, w)?) } else { None };
                let pat = |e: &El| unsafe { e.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId) }.ok().filter(|p| unsafe { p.CurrentVerticallyScrollable() }.is_ok_and(|b| b.as_bool()));
                let mut p = None;
                while let Some(e) = at {
                    p = pat(&e);
                    if p.is_some() {
                        break;
                    }
                    at = self.parent(&e);
                }
                let l = if p.is_none() { self.read(w)? } else { vec![] };
                let p = p.or_else(|| l.iter().filter_map(|e| pat(e).map(|p| { let s = size(&unsafe { e.CachedBoundingRectangle() }.unwrap_or_default()); (s.0 as i64 * s.1 as i64, p) })).max_by_key(|x| x.0).map(|x| x.1));
                if let Some(p) = p {
                    self.in_time()?;
                    unsafe {
                        let was = p.CurrentVerticalScrollPercent().unwrap_or(0.0);
                        let view = p.CurrentVerticalViewSize().unwrap_or(10.0).clamp(1.0, 100.0);
                        let to = (was + dy * view / 12.0).clamp(0.0, 100.0);
                        let _ = p.SetScrollPercent(UIA_ScrollPatternNoScroll, to);
                        nap(120);
                        if (p.CurrentVerticalScrollPercent().unwrap_or(was) - was).abs() < 0.01 {
                            let _ = p.Scroll(ScrollAmount_NoAmount, if dy < 0.0 { ScrollAmount_LargeDecrement } else { ScrollAmount_LargeIncrement });
                            nap(120);
                            if (p.CurrentVerticalScrollPercent().unwrap_or(was) - was).abs() < 0.01 {
                                note = "it did not move: that is the end, or that part does not scroll".into();
                            }
                        }
                    }
                } else {
                    // Firefox says nothing about scrolling: bring the item into sight that is about that far away
                    let r = rect(w);
                    let (h, want) = (size(&r).1.max(1) as f64, dy / 12.0);
                    let far = |e: &El| {
                        let b = unsafe { e.CachedBoundingRectangle() }.unwrap_or_default();
                        if size(&b).1 < 1 { 0.0 } else if dy > 0.0 { (b.bottom - r.bottom) as f64 / h } else { (b.top - r.top) as f64 / h }
                    };
                    let mut near: Vec<(f64, &El)> = l.iter().map(|e| (far(e), e)).filter(|x| x.0 * dy > 0.0).map(|x| ((x.0 - want).abs(), x.1)).collect();
                    near.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let to = near.iter().take(60).filter(|x| self.in_page(x.1)).find_map(|x| unsafe { x.1.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) }.ok()).ok_or("nothing in that window scrolls in the background, or that is the end")?;
                    self.in_time()?;
                    unsafe { to.ScrollIntoView() }.map_err(|_| "that page does not scroll in the background".to_string())?;
                    nap(200);
                    note = "look again: here it scrolls from item to item".into();
                }
            }
            _ => return no("unknown step"),
        }
        nap(180);
        // a window that came forward by itself: the person gets theirs back, and the agent is told
        let now = front();
        if now != before && !before.is_invalid() && !now.is_invalid() && !person(ms() - began + 500) {
            give_back(before);
            return Ok(json!({"note": "that step brought an app to the front; the person has their window back. Do not repeat it in the background: ask them", "front": true}));
        }
        Ok(if note.is_empty() { json!({}) } else { json!({"note": note}) })
    }

    fn answer(&mut self, m: &Value) -> R<Value> {
        self.stop = Instant::now() + Duration::from_secs(14); // the app ends this program after 18 s
        let a = &m["act"];
        match m["op"].as_str().unwrap_or("") {
            "status" => Ok(json!({"accessibility": true, "pictures": true})), // Windows asks for neither
            "apps" => Ok(json!({"apps": self.apps()})),
            "allow" => {
                let plus = m["strong"] == json!(true);
                self.allowed = m["apps"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|x| !never(x) && (plus || !strong(x))).map(str::to_string).collect();
                self.seen.clear();
                Ok(json!({"allowed": self.allowed.len()}))
            }
            "act" => {
                if !desktop_free() {
                    return no("the computer is locked, or Windows itself is asking something: nothing is done until the person has answered");
                }
                let mut r = match a["kind"].as_str().unwrap_or("") {
                    "windows" => json!({"windows": self.windows()}),
                    "look" => match self.look(win_key(a)?) {
                        Err(e) if e.starts_with("the window changed while looking") && self.stop.saturating_duration_since(Instant::now()) > Duration::from_secs(9) => {
                            nap(700); // an app made of web pages that just woke up, or a page that was still loading
                            self.look(win_key(a)?)?
                        }
                        r => r?,
                    },
                    "open" => self.open(a["app"].as_str().unwrap_or(""))?,
                    _ => self.act(a)?,
                };
                if r.get("ok").is_none() {
                    r["ok"] = json!(true);
                }
                Ok(r)
            }
            _ => no("unknown request"),
        }
    }
}
fn win_key(a: &Value) -> R<isize> {
    a["window"].as_str().and_then(|s| s.strip_prefix('w')).and_then(|s| s.parse().ok()).ok_or("window is one from the windows tool".into())
}

/// One window as a JPEG, also when others cover it; password fields are painted over.
fn picture(w: HWND, k: f64, dark: &[RECT], wr: &RECT) -> Option<Vec<u8>> {
    unsafe {
        let (ww, wh) = size(wr);
        let (pw, ph) = (((ww as f64 * k) as i32).max(1), ((wh as f64 * k) as i32).max(1));
        let screen = GetDC(None);
        let (big, small) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
        let full = CreateCompatibleBitmap(screen, ww, wh);
        let old = SelectObject(big, full.into());
        let ok = PrintWindow(w, big, PRINT_WINDOW_FLAGS(2)).as_bool(); // 2 = PW_RENDERFULLCONTENT: also what the graphics card drew
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut out = None;
        if let (false, Ok(d)) = (ok, &dib) {
            let _ = DeleteObject((*d).into());
        }
        if let (true, Ok(dib)) = (ok, dib) {
            let o2 = SelectObject(small, dib.into());
            SetStretchBltMode(small, HALFTONE);
            let _ = StretchBlt(small, 0, 0, pw, ph, Some(big), 0, 0, ww, wh, SRCCOPY);
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (pw * ph * 4) as usize);
            for d in dark {
                let at = |v: i32, o: i32, m: i32, up: i32| (((v - o) as f64 * k) as i32 + up).clamp(0, m);
                for y in at(d.top, wr.top, ph, -1)..at(d.bottom, wr.top, ph, 2) {
                    for x in at(d.left, wr.left, pw, -1)..at(d.right, wr.left, pw, 2) {
                        let i = ((y * pw + x) * 4) as usize;
                        px[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
                    }
                }
            }
            let blank = px.chunks_exact(4).all(|p| p[..3] == px[..3]);
            for q in [70, 50, 35] {
                let mut v = vec![];
                if !blank && jpeg_encoder::Encoder::new(&mut v, q).encode(px, pw as u16, ph as u16, jpeg_encoder::ColorType::Bgra).is_ok() && v.len() < 780_000 {
                    out = Some(v);
                    break;
                }
            }
            SelectObject(small, o2);
            let _ = DeleteObject(dib.into());
        }
        SelectObject(big, old);
        let _ = DeleteObject(full.into());
        let _ = DeleteDC(big);
        let _ = DeleteDC(small);
        ReleaseDC(None, screen);
        out
    }
}

pub fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    ms();
    watch_person();
    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Ok(mut h) = Hands::new() else { std::process::exit(1) };
        for m in rx {
            let mut r = h.answer(&m).unwrap_or_else(|why| json!({"ok": false, "why": why}));
            r["id"] = m["id"].clone();
            let mut o = std::io::stdout().lock();
            let _ = writeln!(o, "{r}").and_then(|_| o.flush());
        }
    });
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Ok(m) = serde_json::from_str(&line) {
            let _ = tx.send(m);
        }
    }
    std::process::exit(0); // the app closed its end or ended: so does this, also in the middle of a step
}
