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
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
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

#[path = "menu.rs"]
mod menu;
#[path = "real.rs"]
mod real;
#[path = "sheet.rs"]
mod sheet;
#[path = "shell.rs"]
mod shell;

type R<T> = Result<T, String>;
type El = IUIAutomationElement;
const UNREAD: &str = "the page in that window cannot be read: a browser does not load pages while its window is completely covered. Ask the person to leave a strip of that window in sight, then look again";
const SLOW: &str = "that app answers too slowly right now: nothing was done. Try again in a moment";
const LOCKED: &str = "the computer is locked, or Windows itself is asking something: nothing is done until the person has answered";
const CLOSED: &str = "that page of the settings is closed to agents (accounts, sign-in, privacy and security, update and recovery, and every page that is not known): the person does that";
const OTHER: &str = "the person was asked about another step: do this one again";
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
        let down = [VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_TAB, VK_MENU, VK_LWIN, VK_RWIN, VK_APPS, VK_F10].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8001 != 0);
        if down && !real::busy() {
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
fn thread_of(w: HWND) -> u32 {
    unsafe { GetWindowThreadProcessId(w, None) }
}
fn pid_of(w: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    p
}
/// The person's window back in front. Windows lets a background program do that only together with the thread that has the front now.
fn give_back(w: HWND) {
    let (began, took) = (ms(), front());
    unsafe {
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE); // only a thread that can get messages can be joined with another
    }
    for i in 0..8 {
        if i == 1 && desktop_free() {
            real::nudge();
        }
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
            let there = || (0..8).any(|_| front() == w || { nap(2); false });
            if there() || !IsWindow(Some(w)).as_bool() {
                return;
            }
            SwitchToThisWindow(w, true);
            if there() {
                return;
            }
        }
    }
}
/// How often an app came to the front by itself during a step.
static CAME: AtomicU64 = AtomicU64::new(0);
/// While a step runs in the background, and a moment longer: when that app takes the front, the person has theirs back at once.
struct Watch {
    over: std::sync::Arc<std::sync::atomic::AtomicBool>,
    came: u64,
}
impl Watch {
    fn new(w: HWND, before: HWND, began: u64) -> Watch {
        let (over, pid, mut back) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), pid_of(w), before.0 as usize);
        let (me, done) = (Watch { over: over.clone(), came: CAME.load(Ordering::SeqCst) }, over);
        std::thread::spawn(move || {
            let mut end = None::<Instant>;
            while back != 0 && !real::busy() && end.is_none_or(|e| Instant::now() < e) {
                let f = front();
                if !f.is_invalid() && f.0 as usize != back {
                    if pid_of(f) != pid || person(ms() - began + 500) {
                        back = f.0 as usize; // the person's own change
                    } else {
                        CAME.fetch_add(1, Ordering::SeqCst);
                        give_back(HWND(back as *mut _));
                    }
                }
                if end.is_none() && done.load(Ordering::SeqCst) {
                    end = Some(Instant::now() + Duration::from_millis(400));
                }
                nap(3);
            }
        });
        me
    }
    fn came(&self) -> bool {
        CAME.load(Ordering::SeqCst) != self.came
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}
/// Is this window in front the app that was just opened? A new command window belongs to conhost at first.
fn opened(f: HWND, id: &str) -> bool {
    app_of(f).is_some_and(|a| same_app(&a, id)) || terminal(id) && console(f)
}
/// For some seconds after something was opened: when a window of it takes the front, the person gets theirs back.
fn guard_front(of_it: impl Fn(HWND) -> bool + Send + 'static, back: HWND, seconds: u64) {
    let back = back.0 as usize;
    std::thread::spawn(move || {
        let (mut back, end) = (HWND(back as *mut _), Instant::now() + Duration::from_secs(seconds));
        while Instant::now() < end {
            let f = front();
            if real::busy() {
                return;
            }
            if !f.is_invalid() && f != back {
                if of_it(f) {
                    if person(700) {
                        return;
                    }
                    give_back(back);
                } else {
                    back = f;
                }
            }
            nap(4);
        }
    });
}
/// One line to the app, never mixed with another.
fn say(v: &Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}").and_then(|_| o.flush());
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
/// The program file of a process, also of a Store app.
fn image_of(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// How a process was started. Only looked at, never passed on.
fn command_line(pid: u32) -> Option<String> {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = (vec![0u64; 9000], 0u32); // a UNICODE_STRING, then its text
        let r = NtQueryInformationProcess(h, ProcessCommandLineInformation, b.as_mut_ptr() as *mut _, 72_000, &mut n);
        let _ = CloseHandle(h);
        let u = &*(b.as_ptr() as *const UNICODE_STRING);
        (r.is_ok() && !u.Buffer.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(u.Buffer.0, u.Length as usize / 2)))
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
    let p = owner(w);
    // a minimized Store app is taken out of its frame; the frame still carries its name
    if class_of(w) == "ApplicationFrameWindow" && p == pid_of(w) {
        return store_name(w).or_else(|| app_of_pid(p));
    }
    app_of_pid(p)
}
fn store_name(w: HWND) -> Option<String> {
    unsafe {
        let s: PropertiesSystem::IPropertyStore = PropertiesSystem::SHGetPropertyStoreForWindow(w).ok()?;
        BSTR::try_from(&s.GetValue(&PKEY_AppUserModel_ID).ok()?).ok().map(|b| b.to_string()).filter(|s| s.contains('!'))
    }
}
/// The Settings app sits in a frame of another program: only a frame with the real program in it counts.
fn settings_frame(w: HWND) -> bool {
    let mut b = [0u16; 300];
    let n = unsafe { windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut b)) } as usize;
    let real = format!("{}\\ImmersiveControlPanel\\SystemSettings.exe", String::from_utf16_lossy(&b[..n.min(300)]));
    class_of(w) == "ApplicationFrameWindow" && n > 0 && image_of(owner(w)).is_some_and(|i| i.eq_ignore_ascii_case(&real))
}
/// The small windows in a window, also the ones out of sight.
fn children(w: HWND) -> Vec<HWND> {
    unsafe extern "system" fn each(c: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(c) };
        true.into()
    }
    let mut v: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(w), Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
/// The text of a control of another program.
fn control_text(h: HWND) -> String {
    let (mut b, mut n) = ([0u16; 1024], 0usize);
    unsafe { SendMessageTimeoutW(h, WM_GETTEXT, WPARAM(1024), LPARAM(b.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 800, Some(&mut n)) };
    String::from_utf16_lossy(&b[..n.min(1023)])
}
/// Which control of that window has the cursor, also while the window is behind others.
fn cursor_in(w: HWND) -> Option<HWND> {
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(thread_of(w), &mut g) }.ok().map(|_| g.hwndFocus).filter(|h| !h.is_invalid())
}
/// Excel with a cell or the formula bar open for editing.
fn excel_edits(w: HWND) -> bool {
    cursor_in(w).is_some_and(|h| ["EXCEL6", "EXCEL<"].contains(&class_of(h).as_str()))
}
/// A program that says nowhere who made it: it counts as one that can run anything.
fn unknown(id: &str) -> bool {
    static SIGNED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    if harmless(id) || SIGNED.lock().unwrap().iter().any(|x| x == id) {
        return false;
    }
    let says = unsafe {
        let f = wide(id);
        let n = GetFileVersionInfoSizeW(PCWSTR(f.as_ptr()), None);
        let mut b = vec![0u32; n as usize / 4 + 1];
        n > 0 && GetFileVersionInfoW(PCWSTR(f.as_ptr()), None, n, b.as_mut_ptr() as *mut _).is_ok() && {
            let get = |what: &str, unit: u32| -> Option<&[u16]> {
                let (q, mut p, mut n) = (wide(what), std::ptr::null_mut(), 0u32);
                (VerQueryValueW(b.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut p, &mut n).as_bool() && !p.is_null()).then(|| std::slice::from_raw_parts(p as *const u16, (n / unit) as usize))
            };
            // of the languages the length is in bytes, of a text in letters
            let mut l: Vec<(u16, u16)> = get("\\VarFileInfo\\Translation", 2).map(|t| t.chunks_exact(2).map(|c| (c[0], c[1])).collect()).unwrap_or_default();
            l.extend([(0x409, 0x4B0), (0x409, 0x4E4), (0, 0x4B0)]);
            l.iter().any(|(a, c)| ["CompanyName", "ProductName"].iter().any(|k| get(&format!("\\StringFileInfo\\{a:04x}{c:04x}\\{k}"), 1).is_some_and(|t| !clean(String::from_utf16_lossy(t).trim_end_matches('\0')).is_empty())))
        }
    };
    if says {
        SIGNED.lock().unwrap().push(id.to_string());
    }
    !says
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
}
struct Seen {
    items: Vec<Item>,
    w: i32,
    h: i32,
    k: f64,
    at: (i32, i32),
    url: String,
    asked: Option<Asked>,
    asked_real: bool, // the question came up while the agent had the real mouse
}
/// The question that waits: which item, the words, and the step it was about.
struct Asked {
    el: Option<El>,
    label: String,
    step: Value,
    mark: String,
}
/// Kept outside, so that it outlives a worker that was given up: what the agent typed since the last Return in an editor or a cell (the question shows it),
/// and the password fields by their id, also after "show password" made them plain.
static TYPED: std::sync::Mutex<Option<std::collections::HashMap<isize, String>>> = std::sync::Mutex::new(None);
static SECRETS: std::sync::Mutex<Option<HashSet<(isize, String)>>> = std::sync::Mutex::new(None);
fn typed(key: isize) -> Option<String> {
    TYPED.lock().unwrap().as_ref().and_then(|t| t.get(&key).cloned())
}
fn set_typed(key: isize, t: Option<String>) {
    let mut l = TYPED.lock().unwrap();
    let l = l.get_or_insert_with(Default::default);
    match t { Some(t) => l.insert(key, t), None => l.remove(&key) };
}
/// What is being done right now: said when an app does not answer.
static STAGE: std::sync::Mutex<&str> = std::sync::Mutex::new("");
fn stage(s: &'static str) {
    *STAGE.lock().unwrap() = s;
}
const ADDRESS: &str = "the address bar of a folder window also starts programs: open a folder or a file with the file step";
/// A question for the person. must: in the normal mode; always: also when they chose not to be asked.
#[derive(Default)]
struct Ask {
    words: String,
    must: bool,
    always: bool,
    /// the words must fit on the screen to the last one
    whole: bool,
    /// the list of risky words does not count here
    calm: bool,
    /// which file it is about
    mark: String,
}
struct Hands {
    ui: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    all: IUIAutomationCondition,
    walk: IUIAutomationTreeWalker,
    secret: fancy_regex::Regex,
    allowed: Vec<String>,
    every: bool, // every app, except the ones never touched
    plus: bool,  // also those that can run any command
    quiet: bool, // no questions, except the ones always asked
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
            Ok(Hands { ui, cache, all, walk, secret: fancy_regex::Regex::new(FIELD_SECRET).unwrap(), allowed: vec![], every: false, plus: false, quiet: false, seen: Default::default(), stop: Instant::now() })
        }
    }
    /// Can it run any command? With all apps allowed also every program nobody can name.
    fn strong(&self, id: &str) -> bool {
        strong(id) || self.every && !self.allowed.iter().any(|x| same_app(x, id)) && !never(id) && unknown(id)
    }
    fn may(&self, id: &str) -> bool {
        !never(id) && (self.plus || !self.strong(id)) && (self.every || self.allowed.iter().any(|x| same_app(x, id)))
    }
    fn in_time(&self) -> R<()> {
        if Instant::now() > self.stop { no(SLOW) } else if !desktop_free() { no(LOCKED) } else { Ok(()) }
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
    /// A browser can be given an address: it then gets a new window of its own, and the person's windows and tabs stay as they are.
    fn open(&self, id: &str, address: Option<&str>) -> R<Value> {
        // with all apps allowed: still only one that is installed or open, never just any program file
        let known = self.allowed.iter().find(|a| same_app(a, id)).cloned().or_else(|| if self.every { self.apps().as_array()?.iter().filter_map(|a| a["id"].as_str()).find(|a| same_app(a, id)).map(str::to_string) } else { None });
        let Some(id) = known.filter(|x| self.may(x)) else { return no("that app is not one the person chose") };
        let id = id.as_str();
        if changes_computer(id) || !id.contains('!') && !id.to_lowercase().ends_with(".exe") {
            return no("that is no program: only the person opens it");
        }
        let address = match address {
            None => None,
            Some(u) => {
                let u = web_address(u).ok_or("url is a whole web address, starting with http:// or https://")?;
                if bad_page(&u) {
                    return no("that page is off limits (Crew's own pages, browser settings, password sites)");
                }
                // it goes into a command line: nothing in it may end the address or start another option
                let (Some(flag), false) = (new_window(id), u.chars().any(|c| c.is_whitespace() || c.is_control() || "\"\\".contains(c))) else {
                    return no("that app opens no address in a window of its own: use go in a window of it, or ask the person");
                };
                Some(format!(" {flag} \"{u}\""))
            }
        };
        let (before, had) = (front(), self.mine(id).len());
        let it = id.to_string();
        guard_front(move |f| opened(f, &it), before, 12);
        unsafe {
            if id.contains('!') && !id.contains('\\') {
                shell::launch(format!("shell:AppsFolder\\{id}"), None, SEE_MASK_FLAG_NO_UI)?;
            } else {
                // a command window starts hidden and is then shown without the focus: else Windows may start its Terminal app instead, in front and
                // outside what was picked, and a command window that has the front cannot be sent back
                let hidden = ["cmd", "powershell", "pwsh"].contains(&base(id).as_str());
                let (exe, mut line) = (wide(id), wide(&format!("\"{id}\"{}", address.as_deref().unwrap_or(""))));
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
        let (end, mut ready, mut stole) = ((Instant::now() + Duration::from_secs(8)).min(self.stop), 0, false);
        while Instant::now() < end && ready < 6 {
            nap(100);
            if front() != before && opened(front(), id) {
                stole = true;
            }
            if self.mine(id).len() > had {
                ready += 1;
            }
        }
        let mut out = match (ready, stole) {
            (0, _) => json!({"note": "it was started but shows no new window yet: call windows in a moment, or ask the person"}),
            (_, true) if opened(front(), id) => json!({"note": "it came to the front and Windows did not let it be sent back: tell the person"}),
            (_, true) => json!({"note": "it came to the front for a moment; the person has their window back"}),
            _ => json!({}),
        };
        if address.is_some() && ready > 0 {
            out["went"] = json!(true);
        }
        Ok(out)
    }
    fn mine(&self, id: &str) -> Vec<HWND> {
        top_windows().into_iter().filter(|w| app_of(*w).is_some_and(|a| same_app(&a, id)) && counts(id, *w)).collect()
    }
    fn windows(&self) -> Value {
        let mut out = vec![];
        for w in top_windows() {
            let Some(a) = app_of(w) else { continue };
            if class_of(w) == "ApplicationFrameWindow" && owner(w) == pid_of(w) && !a.contains('!') && (self.every || self.allowed.iter().any(|x| x.contains('!'))) {
                out.push(json!({"app": "a Store app", "note": "minimized, and Windows does not say which app it is: ask the person to open it"}));
                continue;
            }
            if !self.may(&a) || !counts(&a, w) {
                continue;
            }
            let id = self.allowed.iter().find(|x| same_app(x, &a)).unwrap_or(&a);
            let (t, mut o) = (clip(&title(w), 120), json!({"app": base(&a), "id": id}));
            if unsafe { IsIconic(w) }.as_bool() {
                match self.usable(w.0 as isize) {
                    Ok(_) => {
                        o["window"] = json!(format!("w{}", w.0 as isize));
                        o["note"] = json!("minimized: restore brings it back");
                        o["title"] = json!(t);
                    }
                    Err(e) => o["note"] = json!(e),
                }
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
        let r = self.usable(key)?;
        if unsafe { IsIconic(r.0) }.as_bool() { no("that window is minimized: restore brings it back") } else { Ok(r) }
    }
    /// The same, also while it is minimized.
    fn usable(&self, key: isize) -> R<(HWND, String)> {
        let w = HWND(key as *mut _);
        let Some(a) = unsafe { IsWindow(Some(w)) }.as_bool().then(|| app_of(w)).flatten().filter(|a| self.may(a) && counts(a, w)) else {
            return no("that window is not open any more, or it is not one of the apps the person chose: call windows");
        };
        if as_admin(owner(w)) || as_admin(pid_of(w)) {
            return no("that app runs as administrator: it stays out of reach");
        }
        if console(w) && !(self.strong(&a) || self.every && self.plus) {
            return no("that is a command window, and the person did not allow those");
        }
        if settings(&a) && !unsafe { IsIconic(w) }.as_bool() && !settings_frame(w) {
            return no("it cannot be told that this is the Settings app: it stays out of reach");
        }
        // the Control Panel and other settings live in the same windows as folders
        if class_of(w) == "CabinetWClass" && !shell::place(w).is_some_and(|p| folder_ok(&p)) {
            return no("that window shows settings of the computer, or a place that cannot be read: it stays out of reach");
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
            stage("reading the window");
            self.in_time()?;
            let root = self.ui.ElementFromHandle(w).map_err(|_| "that window cannot be read".to_string())?;
            // a window that is just building itself anew refuses at once: a moment later it answers
            let (began, mut l) = (Instant::now(), root.FindAllBuildCache(TreeScope_Descendants, &self.all, &self.cache));
            while l.is_err() && began.elapsed() < Duration::from_millis(1800) {
                nap(150);
                self.in_time()?;
                l = self.ui.ElementFromHandle(w).and_then(|r| r.FindAllBuildCache(TreeScope_Descendants, &self.all, &self.cache));
            }
            let l = l.map_err(|_| if began.elapsed() > Duration::from_secs(5) { SLOW } else { "that window is changing and cannot be read right now: nothing was done. Try again in a moment" }.to_string())?;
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
        if settings(app) {
            return Ok(self.settings_now(l));
        }
        if !browser(app) {
            let mut url = String::new();
            // an app made of web pages (Electron): its own files are fine, the sites never touched are not
            for e in l.iter().filter(|e| unsafe { e.CachedControlType() } == Ok(UIA_DocumentControlTypeId)) {
                let u = self.value(e);
                let low = u.trim_start().to_lowercase();
                if ["devtools:", "view-source:", "http:", "https:", "about:", "chrome:", "edge:", "brave:", "opera:", "vivaldi:", "resource:", "moz-extension:", "chrome-extension:"].iter().any(|s| low.starts_with(s)) && bad_page(&u) {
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
    /// The page the Settings app shows, by the ids of its items.
    fn settings_now(&self, l: &[El]) -> String {
        let (mut chosen, mut there) = (vec![], vec![]);
        for e in l {
            let (id, kind) = unsafe { (e.CachedAutomationId().map(|b| b.to_string()).unwrap_or_default(), e.CachedControlType().unwrap_or_default()) };
            if [UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId, UIA_TabItemControlTypeId].contains(&kind) && (matches!(settings_place(&id), Place::Page(_) | Place::Group(_) | Place::Closed) || self.in_list_of_pages(e)) {
                if unsafe { e.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId) }.ok().and_then(|x| bool::try_from(&x).ok()) == Some(true) {
                    if !id.is_empty() {
                        chosen.push(id); // newer versions give the lines of the list no id: then the content alone decides
                    }
                    continue;
                }
                if self.in_list_of_pages(e) {
                    continue;
                }
            }
            there.push(id);
        }
        settings_page(&chosen, &there)
    }
    fn in_list_of_pages(&self, e: &El) -> bool {
        let t = self.around(e, 6);
        ["navigation", "navview", "menuitemshost", "pageslist"].iter().any(|x| t.contains(x))
    }
    /// Does this item only lead to another page of the settings? Some(true) = to one that may be used. None = it changes something.
    fn settings_way(&self, e: &El) -> Option<bool> {
        let id = unsafe { e.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
        let (low, kind) = (id.to_lowercase(), self.kind(e));
        if kind == UIA_ButtonControlTypeId && ["navigationviewbackbutton", "backbutton", "togglepanebutton"].contains(&low.as_str()) {
            return Some(true);
        }
        let toggles = unsafe { e.GetCurrentPropertyValue(UIA_IsTogglePatternAvailablePropertyId) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(true);
        let line = [UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId, UIA_TabItemControlTypeId, UIA_HyperlinkControlTypeId, UIA_ButtonControlTypeId].contains(&kind) && !toggles;
        if !line {
            return None;
        }
        // a line of the page that leads to another page: the id is on the line around the button
        if low == "entityitembutton" {
            let mut up = self.parent(e);
            for _ in 0..3 {
                let Some(u) = up else { break };
                let id = unsafe { u.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
                if id.to_lowercase().starts_with("settingspage") {
                    return Some(matches!(settings_place(id.trim_end_matches("_ButtonEntityItem")), Place::Page(_) | Place::Group(_)));
                }
                up = self.parent(&u);
            }
        }
        if low.starts_with("settingspage") || low.starts_with("settingsgroup") {
            return Some(matches!(settings_place(&id), Place::Page(_) | Place::Group(_)));
        }
        self.in_list_of_pages(e).then_some(false)
    }
    /// In the settings every change is asked about, in every mode: the page, the item, and how it is now.
    fn settings_ask(&self, a: &Value, e: Option<&El>, w: HWND, url: &str) -> R<Ask> {
        let t = e.and_then(|e| self.pressable(e)).or_else(|| e.cloned());
        let (kind, c) = (a["kind"].as_str().unwrap_or(""), keys_of(a));
        if kind == "press" {
            match t.as_ref().and_then(|t| self.settings_way(t)) {
                Some(true) => return Ok(Ask { words: self.meaning(e, w), calm: true, ..Default::default() }),
                Some(false) => return no(CLOSED),
                None => {}
            }
        }
        if url == SETTINGS_CLOSED {
            return no(CLOSED);
        }
        if kind == "key" && ["tab", "shift+tab", "pageup", "pagedown"].contains(&c.as_str()) {
            return Ok(Ask { words: format!("the {c} key"), calm: true, ..Default::default() });
        }
        if let Some(t) = t.as_ref().filter(|t| kind == "press" && self.kind(t) == UIA_ListItemControlTypeId) {
            // an entry of an open list says nothing by itself: the setting and what is chosen now belong in the question
            let list = unsafe { t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).and_then(|p| p.CurrentSelectionContainer()) }.ok();
            let combo = self.combo_of(t).or_else(|| list.as_ref().and_then(|l| self.combo_of(l)));
            let name = list.as_ref().map(|l| self.name(l)).unwrap_or_default();
            if combo.is_none() && (name.is_empty() || self.around(t, 6).contains("popup")) {
                return no("it cannot be told which setting that entry belongs to: press the list itself with pick");
            }
            let (name, now) = combo.map(|c| self.combo_says(&c)).unwrap_or((name, String::new()));
            return Ok(Ask { words: format!("Settings, {}: {name}: choose \"{}\"{}", url.trim_start_matches("settings:"), self.words(t), if now.is_empty() { String::new() } else { format!(" (now {now})") }), always: true, whole: true, ..Default::default() });
        }
        let now = t.as_ref().map(|t| unsafe {
            if let Ok(p) = t.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                match p.CurrentToggleState().map(|s| s.0) { Ok(1) => "on".into(), Ok(0) => "off".into(), _ => String::new() } // 2 = neither
            } else if let Ok(p) = t.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                p.CurrentValue().map(|v| v.to_string()).unwrap_or_default()
            } else if let Ok(p) = t.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                p.CurrentValue().map(|b| clip(&b.to_string(), 60)).unwrap_or_default()
            } else if let Ok(p) = t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                p.CurrentIsSelected().map(|b| if b.as_bool() { "on" } else { "off" }.to_string()).unwrap_or_default()
            } else {
                String::new()
            }
        }).unwrap_or_default();
        let mut item = self.meaning(e, w);
        if item.is_empty() {
            item = "an item without a name".into();
        }
        match kind {
            "fill" | "type" => item += &format!(", put in \"{}\"", a["text"].as_str().unwrap_or("")),
            "key" => item = format!("the {c} key on {item}"),
            _ => {}
        }
        let now = if now.is_empty() { now } else { format!(" (now {now})") };
        Ok(Ask { words: format!("Settings, {}: {item}{now}", url.trim_start_matches("settings:")), always: true, whole: true, ..Default::default() })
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
    /// A password field, or one that was one before "show password". Its id is remembered.
    fn secure(&mut self, w: HWND, e: &El) -> bool {
        if unsafe { e.CurrentIsPassword() }.is_ok_and(|b| b.as_bool()) {
            let id = unsafe { e.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
            if !id.is_empty() {
                SECRETS.lock().unwrap().get_or_insert_with(Default::default).insert((w.0 as isize, id));
            }
            return true;
        }
        self.hidden(w, e)
    }
    fn hidden(&self, w: HWND, e: &El) -> bool {
        unsafe {
            let (id, k) = (e.CurrentAutomationId().map(|b| b.to_string()).unwrap_or_default(), self.kind(e));
            e.CurrentIsPassword().is_ok_and(|b| b.as_bool())
                || (k == UIA_EditControlTypeId || k == UIA_ComboBoxControlTypeId) && (!id.is_empty() && SECRETS.lock().unwrap().as_ref().is_some_and(|s| s.contains(&(w.0 as isize, id))) || self.secret.is_match(&self.name(e)).unwrap_or(true))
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
        let shut = url == SETTINGS_CLOSED;
        let all = l.len();
        if shut {
            l.retain(|e| unsafe { e.CachedControlType() } != Ok(UIA_TextControlTypeId) && self.settings_way(e) == Some(true)); // of a closed page only the way out of it
        }
        let (mut items, mut lines, mut dark, mut cut): (Vec<Item>, Vec<Value>, Vec<RECT>, bool) = (vec![], vec![], vec![], all >= 8000);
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
            items.push(Item { el: e.clone(), r });
        }
        self.in_time()?;
        let behind = web && self.covered(w);
        let many = all >= 8000;
        let scaled = !dark.is_empty() && unsafe { let (mut x, mut y) = (96, 96); let _ = GetDpiForMonitor(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y); x != GetDpiForWindow(w) }; // it draws itself smaller than its window: the black boxes would miss
        let pic = if behind || many || scaled || shut { None } else { picture(w, k, &dark, &wr) };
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
            None if shut => o["note"] = json!(format!("{CLOSED}. The items here lead to pages that can be used")),
            None if behind => o["note"] = json!("no picture: that window is completely covered, so the browser stopped drawing it and loads no new page. The items are current. For a picture or a new page, ask the person to leave a strip of it in sight"),
            None if many => o["note"] = json!("no picture: this window has more in it than could be checked for password fields. Scroll, or work with the items"),
            None if scaled => o["note"] = json!("no picture: this app is drawn at another scale, so its password fields could not be covered safely. Work with the items"),
            None => o["note"] = json!("no picture: that window did not give one. Work with the items"),
        }
        let (asked, asked_real) = self.seen.remove(&key).map(|s| (s.asked, s.asked_real)).unwrap_or_default(); // a question that waits keeps its item, whatever the new numbers are
        self.seen.insert(key, Seen { items, w: ww, h: wh, k, at: (wr.left, wr.top), url, asked, asked_real });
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
            return match &s.asked { Some(x) if x.step == step_of(a) => x.el.clone().ok_or("look again, then do the step again".into()), Some(_) => no(OTHER), None => no("nobody is being asked about that step: do it again") }; // the very item they said yes to, wherever it is now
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
    /// What an item is made of, up to the parts around it: class names and ids, which are the same in every language.
    fn around(&self, e: &El, n: usize) -> String {
        let (mut up, mut t) = (Some(e.clone()), String::new());
        for _ in 0..n {
            let Some(u) = up else { break };
            unsafe { t += &format!("{} {};", u.CurrentClassName().map(|b| b.to_string()).unwrap_or_default(), u.CurrentAutomationId().map(|b| b.to_string()).unwrap_or_default()) };
            up = self.parent(&u);
        }
        t.to_lowercase()
    }
    /// The address bar of a folder window: what is written there is also started as a command.
    fn in_address(&self, e: &El) -> bool {
        let t = self.around(e, 8);
        ["address", "breadcrumb", "41477"].iter().any(|x| t.contains(x))
    }
    /// A row of the list of files itself, not of a list that drops down from the address bar.
    fn in_files(&self, e: &El, w: HWND) -> bool {
        let mut h = self.handle(e, w);
        for _ in 0..8 {
            if h.is_invalid() {
                break;
            }
            if class_of(h) == "SHELLDLL_DefView" {
                return true;
            }
            h = unsafe { GetAncestor(h, GA_PARENT) };
        }
        false
    }
    /// The open or save window an item is in. It can also be reached through the window it belongs to.
    fn file_dialog(&self, e: Option<&El>, w: HWND) -> Option<HWND> {
        let own = e.map(|e| unsafe { GetAncestor(self.handle(e, w), GA_ROOT) }).filter(|h| !h.is_invalid());
        [own, Some(w)].into_iter().flatten().find(|h| menu::dialog(*h))
    }
    /// What an open or save window is about to do, read from the window itself. What cannot be read is not done.
    fn dialog_words(&self, d: HWND) -> R<String> {
        const WHY: &str = "the name and the folder in that window cannot be read, so the person cannot be asked about them: they do this one themselves";
        let l = self.read(d)?;
        let id = |e: &El| unsafe { e.CachedAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
        let has = |x: &str| l.iter().any(|e| id(e) == x);
        let act = if has("FileNameControlHost") { "save" } else if has("1148") { "open" } else { "save or open" };
        let holds = |e: &El| ["1001", "1148", "1152"].contains(&id(e).as_str()) || self.parent(e).is_some_and(|p| unsafe { p.CurrentAutomationId() }.is_ok_and(|b| ["FileNameControlHost", "1148"].contains(&b.to_string().as_str())));
        let mut name = l.iter().filter(|e| unsafe { e.CachedControlType() } == Ok(UIA_EditControlTypeId) && holds(e)).map(|e| clean(&self.now_value(e))).find(|s| !s.is_empty()).ok_or(WHY)?;
        // the line above the files, "Address: C:\x"; in older windows the list "Look in"
        let bar = children(d).into_iter().find(|h| class_of(*h) == "ToolbarWindow32" && unsafe { GetParent(*h) }.is_ok_and(|p| class_of(p) == "Breadcrumb Parent")).map(control_text).unwrap_or_default();
        let mut folder = clean(if on_disk(&bar) { &bar } else { bar.split_once(':').map_or("", |x| x.1) });
        if folder.is_empty() {
            folder = l.iter().find(|e| id(e) == "1137").map(|e| clean(&self.now_value(e))).unwrap_or_default();
        }
        if folder.is_empty() {
            return no(WHY);
        }
        if act == "save" && !name.contains('.') {
            let kind = l.iter().find(|e| id(e) == "FileTypeControlHost").map(|e| clean(&self.now_value(e))).unwrap_or_default();
            if !kind.is_empty() {
                name += &format!(" ({kind})");
            }
        } else if act != "save" && on_disk(&folder) && !folder.starts_with(r"\\") {
            // the window may hide the ending: the names that are really there
            let low = name.to_lowercase();
            let real: Vec<String> = std::fs::read_dir(&folder).into_iter().flatten().take(20_000).flatten().filter_map(|f| f.file_name().into_string().ok()).filter(|n| { let n = n.to_lowercase(); n == low || n.rsplit_once('.').is_some_and(|x| x.0 == low) }).collect();
            if !real.is_empty() {
                name = real.join(" or ");
            }
        }
        Ok(format!("{act} {name} in {folder}"))
    }
    /// The question of a command in File Explorer, with the real names of what it is done to.
    fn with_selected(&self, words: String, w: HWND) -> R<String> {
        if class_of(w) != "CabinetWClass" {
            return Ok(words);
        }
        let l = shell::selected(w).ok_or("it cannot be read what is selected there, so the person cannot be asked about it")?;
        Ok(if l.is_empty() { words } else { format!("{words} | {}", l.join(", ")) })
    }
    /// Select this one file, and its real name.
    fn only(&self, p: &El, w: HWND) -> R<String> {
        let shown = self.name(p);
        let x = unsafe { p.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) }.map_err(|_| "that item cannot be selected in the background".to_string())?;
        let _ = unsafe { x.Select() };
        let end = Instant::now() + Duration::from_millis(900);
        loop {
            if let Some([one]) = shell::selected(w).as_deref() {
                let n = clean(one);
                if n == shown || n.rsplit_once('.').is_some_and(|x| x.0 == shown) {
                    return Ok(one.clone());
                }
            }
            if Instant::now() > end {
                return no("the real name of that item cannot be read: use the file step");
            }
            nap(60);
        }
    }
    /// What stands in a cell that is still being edited, when it reaches out of the sheet: the next key or press could finish it.
    fn cell(&self, key: isize, w: HWND, app: &str, url: &str, e: Option<&El>) -> Option<String> {
        if !sheety(app, url) {
            return None;
        }
        let field = |e: &El| if self.is_field(e, browser(app)) { self.now_value(e) } else { String::new() };
        let mut l = vec![typed(key).unwrap_or_default(), e.map(field).unwrap_or_default(), self.focused(w).map(|f| field(&f)).unwrap_or_default()];
        if base(app) == "excel" && excel_edits(w) {
            let bar = unsafe {
                self.ui.ElementFromHandle(w).and_then(|r| r.FindFirst(TreeScope_Descendants, &self.ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &windows::Win32::System::Variant::VARIANT::from("FormulaBar"))?))
            };
            match bar { Ok(b) => l.push(self.now_value(&b)), Err(_) => return Some("a text that cannot be read here".into()) }
        }
        l.into_iter().find(|t| reaches(t))
    }
    /// Selecting, moving around and putting the cursor somewhere: never a command.
    fn free(&self, k: UIA_CONTROLTYPE_ID) -> bool {
        [UIA_ListItemControlTypeId, UIA_DataItemControlTypeId, UIA_TreeItemControlTypeId, UIA_TabItemControlTypeId, UIA_EditControlTypeId, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId, UIA_ScrollBarControlTypeId].contains(&k)
    }
    /// May pressing this start something? Then it is asked about in every mode.
    fn starts(&self, e: Option<&El>, words: &str, w: HWND, app: &str) -> bool {
        let t = e.and_then(|e| self.pressable(e)).or_else(|| e.cloned());
        let kind = t.as_ref().map(|t| self.kind(t)).unwrap_or_default();
        let strong = self.strong(app) || console(w);
        if strong {
            // a row that can only be opened, not selected, is a command too
            let row = [UIA_ListItemControlTypeId, UIA_DataItemControlTypeId, UIA_TreeItemControlTypeId].contains(&kind);
            let opens_only = row && !t.as_ref().is_some_and(|t| unsafe { t.GetCurrentPropertyValue(UIA_IsSelectionItemPatternAvailablePropertyId) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false));
            let name = t.as_ref().map(|t| self.words(t)).unwrap_or_default();
            // in a list of commands the row is the command
            if opens_only || !self.free(kind) && !everyday(&name) || kind == UIA_ListItemControlTypeId && (runs(words) || macros(words)) {
                return true;
            }
        }
        if e.is_some_and(|e| self.in_page(e)) {
            return false;
        }
        let field = kind == UIA_EditControlTypeId || kind == UIA_ComboBoxControlTypeId || kind == UIA_TabItemControlTypeId;
        macros(words) || !strong && !e.is_some_and(|e| self.in_files(e, w)) && names_program(words) || browser(app) && !field && opens_download(words)
    }
    /// Must the person say yes to this first? The words that are really there decide, not what the agent says. Err = not even with a yes.
    fn ask_for(&self, a: &Value, e: Option<&El>, key: isize, w: HWND, app: &str, url: &str) -> R<Ask> {
        if settings(app) {
            return self.settings_ask(a, e, w, url);
        }
        let (files, term, web) = (base(app) == "explorer", terminal(app) || console(w), !url.is_empty());
        let strong = self.strong(app) || console(w);
        let always = |words: String| Ask { words, always: true, whole: true, ..Default::default() };
        let dialog = self.file_dialog(e, w);
        let t = e.and_then(|e| self.pressable(e)).or_else(|| e.cloned());
        let kind = t.as_ref().map(|t| self.kind(t)).unwrap_or_default();
        let field = !term && e.is_some_and(|e| self.is_field(e, web));
        // in a folder window only the search box takes text; in an open or save window everything but its address bar
        let address = |e: &El| if files { !self.around(e, 5).contains("search") } else { dialog.is_some() && self.in_address(e) };
        let mut q = Ask::default();
        match a["kind"].as_str().unwrap_or("") {
            "press" => {
                q.words = self.meaning(e, w);
                let name = t.as_ref().map(|t| self.words(t)).unwrap_or_default();
                let row = t.as_ref().is_some_and(|t| self.is_file(t));
                if files || dialog.is_some() {
                    let listed = t.as_ref().is_some_and(|t| self.in_files(t, w));
                    if row && !listed && (files || t.as_ref().is_some_and(|t| class_of(unsafe { GetAncestor(self.handle(t, w), GA_ROOT) }) == "Auto-Suggest Dropdown")) {
                        return no(ADDRESS); // a suggestion of the address bar
                    }
                    let place = t.as_ref().map(|t| self.around(t, 8)).unwrap_or_default();
                    let crumb = place.contains("breadcrumb");
                    if !self.free(kind) && (goes_to(&name) || t.as_ref().is_some_and(|t| self.in_address(t)) && !crumb && !browsing(&name)) {
                        return no(ADDRESS);
                    }
                    if let Some(d) = dialog.filter(|_| !self.free(kind)) {
                        let id = t.as_ref().and_then(|t| unsafe { t.CurrentAutomationId() }.ok()).map(|b| b.to_string()).unwrap_or_default();
                        if id == "2" {
                            return Ok(always(format!("{}: close the file window without doing it", if name.is_empty() { "cancel" } else { &name })));
                        }
                        let does = self.dialog_words(d)?;
                        return Ok(always(if id == "1" { does } else { format!("press {}: {does}", if name.is_empty() { "a button without a name" } else { &name }) }));
                    }
                    if files && !row {
                        q.must = true; // only selecting is quiet
                        if !self.free(kind) && !crumb && !browsing(&name) {
                            q.always = true;
                            q.words = self.with_selected(q.words, w)?;
                        }
                    }
                }
                if kind == UIA_MenuItemControlTypeId && closes(&q.words) {
                    q.must = true;
                }
                q.always |= self.starts(e, &q.words, w, app) || strong && a["double"] == json!(true);
                if q.words.is_empty() && (strong && !self.free(kind) || !e.is_some_and(|e| self.is_field(e, web))) {
                    q.must = true;
                    q.words = format!("a {} without a name", e.map(|e| kind_name(self.kind(e))).filter(|s| !s.is_empty()).unwrap_or("item"));
                }
                if let Some(x) = self.cell(key, w, app, url, None) {
                    return Ok(always(format!("finish this cell: {x} | {}", q.words)));
                }
            }
            "fill" | "type" => {
                let t = a["text"].as_str().unwrap_or("");
                let more = a["kind"] == "type"; // it comes after what is there already
                if term {
                    return Ok(always(format!("run: {t} (typed, without Return)"))); // some programs act on single keys
                }
                if field && e.is_some_and(address) {
                    return no(ADDRESS);
                }
                if !field && (files || dialog.is_some()) {
                    return no("the cursor is in no text field there: letters would press things"); // a save window reads them as its buttons
                }
                if strong && t.contains(['\n', '\r']) {
                    return Ok(always(format!("run: {t}")));
                }
                if sheety(app, url) {
                    let all = format!("{}{t}", typed(key).filter(|_| more).unwrap_or_default());
                    let there = e.filter(|_| more).map(|e| format!("{}{t}", self.now_value(e))).unwrap_or_default();
                    if let Some(x) = [t.to_string(), all, there].into_iter().find(|x| reaches(x)).or_else(|| self.cell(key, w, app, url, None)) {
                        return Ok(always(format!("put this in a cell: {x}")));
                    }
                }
                if files {
                    q = Ask { words: format!("search for \"{}\" in File Explorer", clip(t, 200)), must: true, ..q };
                } else if more && !field && real::on(key) && !(sheets(app) && kind == UIA_DataItemControlTypeId) {
                    let on = clip(&self.meaning(e, w), 120);
                    q = Ask { words: format!("type \"{t}\" where no text field is{}", if on.is_empty() { String::new() } else { format!(" | {on}") }), must: true, always: strong, whole: true, ..q }; // letters press things there
                } else if more && t.contains('\n') && real::on(key) {
                    q = Ask { words: "several lines: a new line may send".into(), must: true, ..q };
                }
            }
            "key" => {
                let c = keys_of(a);
                let k = c.rsplit('+').next().unwrap_or("").to_string();
                let mods = c.contains("ctrl+") || c.contains("alt+");
                let typed = typed(key);
                // moving the cursor and editing in a field; a key like F5 is a command
                let calm = moving_keys(&c) && !(term && c.starts_with("ctrl+") && k.chars().count() == 1) || field && !mods && !f_key(&k) && k != "return" || field && !strong && ["ctrl+b", "ctrl+i", "ctrl+u"].contains(&c.as_str());
                if field && e.is_some_and(address) && !moving_keys(&c) {
                    return no(ADDRESS);
                }
                if let Some(x) = self.cell(key, w, app, url, e).filter(|_| k != "escape") {
                    return Ok(always(format!("finish this cell: {x}")));
                }
                if let Some(d) = dialog.filter(|_| !calm) {
                    let does = self.dialog_words(d)?;
                    return Ok(always(if k == "return" { does } else { format!("press {c}: {does}") }));
                }
                if k == "return" {
                    if term {
                        let line = clip(e.map(|e| self.now_value(e)).unwrap_or_default().lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(""), 3000);
                        return Ok(always(format!("run: {}", if line.is_empty() { "a command that cannot be read here: look at the window first" } else { &line })));
                    }
                    let name = e.map(|e| self.name(e)).unwrap_or_default();
                    let search = e.is_some_and(|e| unsafe { e.CurrentAutomationId() }.is_ok_and(|b| b.to_string().to_lowercase().contains("search"))) || name.to_lowercase().starts_with("search");
                    // quiet only where Return cannot send: a search field, the address bar (its address is checked), a new line in a document
                    let new_line = c == "return" && field && !strong && !files && (search || e.is_some_and(|e| browser(app) && !self.in_page(e) || self.kind(e) == UIA_DocumentControlTypeId && !web && !chat(app)));
                    if !field || class_of(w) == "#32770" {
                        q.words = self.meaning(e, w);
                    }
                    if !new_line {
                        q.must = true;
                        q.always = strong || files || macros(&q.words) || !field && self.starts(e, &q.words, w, app);
                        if files && field {
                            q.words = "Return in the search box of File Explorer".into();
                        } else if files {
                            q.words = self.with_selected(if q.words.is_empty() { "Return".into() } else { format!("Return on {}", q.words) }, w)?;
                        }
                        if q.words.is_empty() {
                            q.words = format!("Return in {}: it may send or confirm", if name.is_empty() { "that window".into() } else { clip(&name, 120) });
                        }
                        if let Some(t) = typed.filter(|_| strong) {
                            q.words = run_words(&t, &q.words);
                            q.whole = true;
                        }
                    }
                } else if calm {
                    q.calm = true;
                } else {
                    let on = if field { String::new() } else { clip(&self.meaning(e, w), 200) };
                    q.words = format!("the {c} key{}", if on.is_empty() { String::new() } else { format!(" on {on}") });
                    q.must = true;
                    q.always = term || strong && !everyday_keys(&c) || files && !browsing_keys(&c) || macros(&on) || ["alt+f8", "alt+f11"].contains(&c.as_str()) || k == "space" && !field && self.starts(e, &on, w, app);
                    if files && q.always {
                        q.words = self.with_selected(q.words, w)?;
                    }
                }
            }
            _ => {}
        }
        Ok(q)
    }
    /// Remember what the agent typed into an editor or a cell since the last Return.
    fn wrote(&mut self, key: isize, w: HWND, app: &str, url: &str, text: &str) {
        if self.strong(app) && !terminal(app) && !console(w) || sheety(app, url) {
            set_typed(key, Some(typed(key).unwrap_or_default() + text));
        }
    }
    /// The same after a key or a click.
    fn moved(&mut self, key: isize, w: HWND, app: &str, url: &str, c: &str) {
        let old = typed(key).unwrap_or_default();
        set_typed(key, None);
        let k = c.rsplit('+').next().unwrap_or("");
        let new = if terminal(app) || console(w) {
            String::new()
        } else if self.strong(app) {
            if k == "return" { String::new() } else if k == "click" { old } else { after_key(&old, c) }
        } else if sheety(app, url) && !old.is_empty() && k != "escape" {
            // in or out of the cell? Excel says it; elsewhere only Return and Tab after a whole formula surely end it
            let done = if base(app) == "excel" { !excel_edits(w) } else { ["return", "tab"].contains(&k) && !unfinished(&old) };
            if done { String::new() } else { old + "\n" }
        } else {
            String::new()
        };
        if !new.is_empty() {
            set_typed(key, Some(new));
        }
    }
    /// The words to ask about, or None when nobody is asked.
    fn decide(&self, a: &Value, q: &Ask) -> Option<String> {
        let risk = || a["risk"].as_str().is_some_and(|src| hit(src, &q.words)); // cannot judge: ask
        (a["ask"] == json!(true) || q.always || !self.quiet && (q.must || !q.calm && risk())).then(|| if q.words.is_empty() { a["kind"].as_str().unwrap_or("").to_string() } else { q.words.clone() })
    }
    /// The step waits for the person (Some), or goes on: nobody is asked, or they said yes to exactly these words.
    fn gate(&mut self, a: &Value, key: isize, app: &str, e: Option<&El>, q: Ask) -> R<Option<Value>> {
        stage("asking");
        let must = self.decide(a, &q);
        self.in_time()?;
        let w = HWND(key as *mut _);
        if settings(app) && !unsafe { IsIconic(w) }.as_bool() {
            // the page once more, right before anything is done
            let now = self.page(app, &self.read(w)?)?;
            if self.seen.get(&key).is_some_and(|s| s.url != now) {
                return no("the page changed since the last look: look again");
            }
        }
        if must.as_ref().is_some_and(|m| (q.whole || q.always || m.starts_with("run: ")) && long(&clean(m)) > 280) {
            return no("that is too long to show to the person in full: split it");
        }
        match (must.map(|m| clip(&m, 290)), a["yes"].as_str()) {
            (None, None) => Ok(None),
            (m, Some(y)) => {
                // the yes is for the one step that was asked about last in this window, and only once
                let s = self.seen.get_mut(&key).ok_or("look at that window first")?;
                let x = s.asked.as_ref().ok_or("nobody is being asked about that step: do it again")?;
                if x.step != step_of(a) {
                    return no(OTHER);
                }
                if m.as_deref() != Some(y) || x.label != y {
                    return no("that item changed since the person was asked: look again");
                }
                if x.mark != q.mark {
                    return no("that file was changed or replaced since the person was asked: do the step again");
                }
                s.asked = None;
                Ok(None)
            }
            (Some(m), None) => {
                let by_real = real::on(key);
                if let Some(s) = self.seen.get_mut(&key) {
                    s.asked = Some(Asked { el: e.cloned(), label: m.clone(), step: step_of(a), mark: q.mark });
                    s.asked_real = by_real;
                }
                Ok(Some(json!({"ok": false, "held": true, "label": m, "app": called(app)})))
            }
        }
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
        if !desktop_free() {
            return no(LOCKED);
        }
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
    // ------------------------------------------------------------ the real mouse and keyboard
    /// The spot of the picture that x and y mean, on the screen.
    fn spot(&self, a: &Value, key: isize, w: HWND) -> R<Option<POINT>> {
        let (Some(x), Some(y)) = (a["x"].as_f64(), a["y"].as_f64()) else { return Ok(None) };
        let (s, r) = (&self.seen[&key], rect(w));
        if s.items.is_empty() && s.k <= 0.0 {
            return no("look at that window first");
        }
        if (r.left, r.top) != s.at {
            return no("the window was moved: look again");
        }
        Ok(Some(POINT { x: r.left + (x / s.k) as i32, y: r.top + (y / s.k) as i32 }))
    }
    fn middle(&self, e: &El) -> Option<POINT> {
        let r = unsafe { e.CurrentBoundingRectangle() }.ok()?;
        (size(&r).0 > 1 && size(&r).1 > 1 && !unsafe { e.CurrentIsOffscreen() }.is_ok_and(|b| b.as_bool())).then_some(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
    }
    fn same(&self, a: &El, b: &El) -> bool {
        unsafe { self.ui.CompareElements(a, b) }.is_ok_and(|b| b.as_bool())
    }
    fn of_window(&self, e: &El, w: HWND) -> bool {
        unsafe { e.CurrentProcessId() }.is_ok_and(|p| p as u32 == pid_of(w) || p as u32 == owner(w))
    }
    /// What really lies at that spot now. Never a password field.
    fn under(&self, p: POINT, w: HWND) -> R<El> {
        let e = unsafe { self.ui.ElementFromPoint(p) }.map_err(|_| "it cannot be seen what is at that spot".to_string())?;
        if !self.of_window(&e, w) {
            return no("another window is over that spot");
        }
        if self.hidden(w, &e) {
            return no("that is a password field: only the person fills it in");
        }
        Ok(e)
    }
    /// Is that item what lies at the spot, or around it, or in it?
    fn over(&self, e: &El, p: POINT, w: HWND) -> R<()> {
        self.in_time()?;
        let live = self.under(p, w)?;
        // a button that only shows up under the mouse is another one than the one that was asked about
        let one = match (self.pressable(&live), self.pressable(e)) { (Some(a), Some(b)) => self.same(&a, &b), (None, None) => true, _ => false };
        if !one {
            return no("another button lies over that item: look again");
        }
        for (from, to) in [(&live, e), (e, &live)] {
            let mut up = Some(from.clone());
            for _ in 0..14 {
                let Some(u) = up else { break };
                if self.same(&u, to) {
                    return Ok(());
                }
                up = self.parent(&u);
            }
        }
        no("something else lies over that item now: look again")
    }
    /// The item that has the cursor in that window. Never a password field; when Windows does not say, nothing is typed.
    fn focused(&self, w: HWND) -> R<El> {
        let e = unsafe { self.ui.GetFocusedElement() }.map_err(|_| "it cannot be seen where the cursor is".to_string())?;
        if !self.of_window(&e, w) {
            return no("the cursor is not in that window");
        }
        if self.hidden(w, &e) {
            return no("that is a password field: only the person fills it in");
        }
        Ok(e)
    }
    /// Put the cursor in an item of the window in front.
    fn aim(&self, e: &El, w: HWND) -> R<()> {
        let here = || unsafe { e.CurrentHasKeyboardFocus() }.is_ok_and(|b| b.as_bool());
        if !here() {
            let _ = unsafe { e.SetFocus() };
            nap(90);
        }
        if !here() && (self.kind(e) == UIA_EditControlTypeId || self.kind(e) == UIA_DocumentControlTypeId) {
            let p = self.middle(e).ok_or("that item is not in sight")?;
            self.over(e, p, w)?;
            real::click(w, p, false, false, || self.over(e, p, w))?;
            nap(90);
        }
        let f = self.focused(w)?;
        let mut up = Some(f);
        for _ in 0..14 {
            let Some(u) = up else { break };
            if self.same(&u, e) {
                return Ok(());
            }
            up = self.parent(&u);
        }
        no("the cursor did not go into that item")
    }
    fn take(&mut self, a: &Value, key: isize, w: HWND, app: &str) -> R<Value> {
        let n = a["seconds"].as_f64().unwrap_or(0.0).round();
        if !(1.0..=120.0).contains(&n) {
            return no("seconds is 1 to 120, or 0 to give it back");
        }
        let q = Ask { words: format!("use your mouse and keyboard in {} for up to {n} seconds", called(app)), always: true, ..Default::default() };
        if let Some(h) = self.gate(a, key, app, None, q)? {
            return Ok(h);
        }
        real::begin(w, n as u64)?;
        Ok(json!({"real": n as u64}))
    }

    // ------------------------------------------------------------ a web address in that window
    fn go(&mut self, a: &Value, key: isize, w: HWND, app: &str) -> R<Value> {
        if !browser(app) {
            return no("that is not a browser window");
        }
        let url = web_address(a["url"].as_str().unwrap_or("")).ok_or("url is a whole web address, starting with http:// or https://")?;
        if bad_page(&url) {
            return no("that page is off limits (Crew's own pages, browser settings, password sites)");
        }
        if front() == w && !real::on(key) {
            return no("the person is using that window right now: wait");
        }
        if let Some(h) = self.gate(a, key, app, None, Ask { words: format!("open {url}"), ..Default::default() })? {
            return Ok(h);
        }
        let l = self.read(w)?;
        let old = self.page(app, &l)?;
        if same_address(&old, &url) && old.split('#').nth(1) == url.split('#').nth(1) {
            return Ok(json!({"note": "that page is open in it already"}));
        }
        self.seen.remove(&key);
        let covered = self.covered(w);
        let last = self.stop - Duration::from_millis(2500); // the whole step stays under 14 seconds
        let arrived = |ms: u64| {
            let end = (Instant::now() + Duration::from_millis(ms)).min(last);
            loop {
                let now = self.read(w).and_then(|l| self.page(app, &l));
                match now {
                    Ok(u) if u != old => return true,
                    Err(e) if e.starts_with("that page is off limits") => return true, // the next look refuses it
                    _ if Instant::now() > end => return false,
                    _ => nap(150),
                }
            }
        };
        let value = |e: &El| unsafe { e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }.ok().filter(|p| !unsafe { p.CurrentIsReadOnly() }.is_ok_and(|b| b.as_bool()));
        let wide_of = |e: &El| size(&unsafe { e.CachedBoundingRectangle() }.unwrap_or_default()).0;
        let bar = l.iter().filter(|e| { let k = unsafe { e.CachedControlType() }.unwrap_or_default(); (k == UIA_EditControlTypeId || k == UIA_ComboBoxControlTypeId) && !self.in_page(e) && value(e).is_some() }).max_by_key(|e| wide_of(e)).cloned();
        let before = front();
        if let Some((bar, v)) = bar.as_ref().and_then(|b| value(b).map(|v| (b, v))) {
            let was = unsafe { v.CurrentValue() }.unwrap_or_default();
            let _ = unsafe { v.SetValue(&BSTR::from(url.as_str())) };
            if self.eventually(bar, &url, 700) {
                // first: the suggestion under the address bar that is exactly this address
                if let Some(x) = self.suggestion(w, &url) {
                    unsafe {
                        if let Ok(p) = x.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                            let _ = p.Invoke();
                        } else if let Ok(p) = x.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
                            let _ = p.DoDefaultAction();
                        }
                    }
                    if arrived(2500) {
                        return Ok(json!({"by": "suggestion"}));
                    }
                }
                self.in_time()?;
                if Instant::now() > last {
                    let _ = unsafe { v.SetValue(&was) };
                    return no(SLOW);
                }
            }
            let _ = unsafe { v.SetValue(&was) };
        }
        self.in_time()?;
        if Instant::now() > last {
            return no(SLOW);
        }
        // last: the browser's own program is given the address; it opens it in the window of its own that was used last
        let exe = image_of(pid_of(w)).filter(|e| browser(e)).ok_or("that browser does not take an address in the background: take_over can do it")?;
        // a window with a profile of its own: the program is told the same profile, and nothing else of how it was started
        let profile = command_line(pid_of(w)).and_then(|c| profile_of(&c)).ok_or("that browser window was started in a special way (private, as an app, or cut off from others) and does not take an address in the background: press a link in it, or use take_over")?;
        if top_windows().into_iter().find(|x| pid_of(*x) == pid_of(w)) != Some(w) {
            return no("another window of that browser was used last, and the address would open there: use that window, or take_over");
        }
        let it = w.0 as isize;
        guard_front(move |f| f.0 as isize == it || image_of(pid_of(f)).is_some_and(|e| browser(&e)), before, 8);
        unsafe {
            let (f, mut line) = (wide(&exe), wide(&format!("\"{exe}\" {}\"{url}\"", profile.iter().map(|p| format!("\"{p}\" ")).collect::<String>())));
            let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESHOWWINDOW, wShowWindow: SW_SHOWNOACTIVATE.0 as u16, ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            CreateProcessW(PCWSTR(f.as_ptr()), Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_DEFAULT_ERROR_MODE, None, PCWSTR::null(), &si, &mut pi).map_err(|_| "that browser did not take the address".to_string())?;
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }
        if arrived(4500) {
            return Ok(json!({"by": "program", "note": "it opened in a new tab of that window"}));
        }
        Ok(json!({"by": "none", "note": if covered { "the page is not there yet: that window is completely covered, and a browser loads nothing then. Ask the person to leave a strip of it in sight" } else { "the page is not in that window yet: look again in a moment, and call windows, it may be in another one" }}))
    }
    /// The entry of the list under the address bar that is this address and nothing else.
    fn suggestion(&self, w: HWND, url: &str) -> Option<El> {
        let end = Instant::now() + Duration::from_millis(900);
        loop {
            for p in menu::popups(w).into_iter().chain([w]) {
                for e in self.read(p).unwrap_or_default() {
                    if unsafe { e.CachedControlType() } != Ok(UIA_ListItemControlTypeId) {
                        continue;
                    }
                    let n = unsafe { e.CachedName() }.map(|b| b.to_string()).unwrap_or_default();
                    if n.split([' ', ',']).next().is_some_and(|t| same_address(t, url)) && !old_control(&e) && !self.in_page(&e) {
                        return Some(e);
                    }
                }
            }
            if Instant::now() > end {
                return None;
            }
            nap(120);
        }
    }
    fn restore(&mut self, a: &Value, key: isize, w: HWND, app: &str) -> R<Value> {
        if !unsafe { IsIconic(w) }.as_bool() {
            return Ok(json!({"note": "it was not minimized"}));
        }
        if let Some(h) = self.gate(a, key, app, None, Ask { words: format!("bring back the window \"{}\"", clip(&title(w), 120)), calm: true, ..Default::default() })? {
            return Ok(h);
        }
        let (f, began) = (front(), ms());
        let it = w.0 as isize;
        unsafe {
            let _ = ShowWindowAsync(w, SW_SHOWNOACTIVATE);
            // some apps take the front when they come back: the person has it back at once
            let (end, mut open) = (Instant::now() + Duration::from_secs(3), None::<Instant>);
            while Instant::now() < end && open.is_none_or(|o| o.elapsed() < Duration::from_millis(500)) {
                if open.is_none() && !IsIconic(w).as_bool() {
                    open = Some(Instant::now());
                }
                if front() == w && f != w && !f.is_invalid() && LAST.load(Ordering::Relaxed) < began {
                    give_back(f);
                }
                nap(4);
            }
            guard_front(move |x| x.0 as isize == it, f, 2);
            if IsIconic(w).as_bool() {
                return no("that window did not come back: ask the person to open it");
            }
            // behind the person's window; under one that always stays on top it is simply the first of the others
            let top = GetWindowLongPtrW(f, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            if !f.is_invalid() && f != w {
                let _ = SetWindowPos(w, Some(if top { HWND_TOP } else { f }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
        self.seen.remove(&key);
        nap(250);
        Ok(json!({}))
    }

    fn act(&mut self, a: &Value) -> R<Value> {
        let kind = a["kind"].as_str().unwrap_or("");
        stage("finding the window");
        if kind == "take" && a["seconds"].as_f64().unwrap_or(0.0) < 1.0 {
            real::end();
            return Ok(json!({"real": 0}));
        }
        let key = win_key(a)?;
        let (w, app) = if kind == "restore" { self.usable(key)? } else { self.window(key)? };
        if settings(&app) && (["menu", "cells", "file", "go", "drag", "take"].contains(&kind) || a["button"] == "right" || a["double"] == json!(true)) {
            return no("that does not work in the settings: use press and fill there, and every change is asked about");
        }
        let wr = size(&rect(w));
        if ["menu", "cells", "file", "go", "restore", "take"].contains(&kind) {
            // these need no numbers, so no look before; old numbers of another page or size do not stay
            let url = if unsafe { IsIconic(w) }.as_bool() { String::new() } else { let l = self.read(w)?; self.page(&app, &l)? };
            let old = self.seen.remove(&key);
            let s = match old {
                Some(s) if s.url == url && (s.w, s.h) == wr => s,
                o => Seen { items: vec![], w: wr.0, h: wr.1, k: 0.0, at: (0, 0), url, asked_real: o.as_ref().is_some_and(|s| s.asked_real), asked: o.and_then(|s| s.asked) },
            };
            self.seen.insert(key, s);
        }
        let Some(s) = self.seen.get(&key) else { return no("look at that window first") };
        let (url, asked_real) = (s.url.clone(), s.asked_real);
        if wr != (s.w, s.h) {
            self.seen.remove(&key);
            return no("the window changed size: look again");
        }
        if url == SETTINGS_CLOSED && !["press", "key", "fill", "type", "restore"].contains(&kind) {
            return no(CLOSED);
        }
        if (browser(&app) || settings(&app)) && !["menu", "cells", "file", "go", "restore", "take"].contains(&kind) || real::on(key) {
            let l = self.read(w)?;
            if self.page(&app, &l)? != url {
                self.seen.remove(&key);
                return no("the page changed since the last look: look again");
            }
        }
        // a yes to a step that was held in a take-over: the click on it ended that, so this one step gets the mouse once more
        let once = asked_real && a["yes"].is_string() && ["press", "drag", "type", "key", "scroll"].contains(&kind) && !real::on(key);
        if once {
            self.seen.get_mut(&key).unwrap().asked_real = false;
            real::begin(w, 12)?;
        }
        if ["press", "key", "drag"].contains(&kind) && !menu::settled(w, 2500) {
            return no("that app may still open the menu it was asked for before: try again in a moment");
        }
        let by_real = real::on(key);
        let (before, began) = (front(), ms());
        let watch = (!by_real && kind != "restore").then(|| Watch::new(w, before, began)); // restore looks after the front itself
        let r = self.step(a, kind, key, w, &app, &url);
        if once {
            real::end();
        }
        if by_real || real::on(key) {
            return r;
        }
        let mut r = r?;
        nap(180);
        // a window that came forward by itself: the person gets theirs back, and the agent is told
        let now = front();
        self.in_time()?;
        let late = now != before && !before.is_invalid() && !now.is_invalid() && !person(ms() - began + 500);
        if late {
            give_back(before);
        }
        if late || watch.is_some_and(|x| x.came()) {
            r["note"] = json!("that step brought an app to the front; the person has their window back. Do not repeat it in the background: ask them");
            r["front"] = json!(true);
        }
        Ok(r)
    }
    fn step(&mut self, a: &Value, kind: &str, key: isize, w: HWND, app: &str, url: &str) -> R<Value> {
        stage("finding the item");
        let by_real = real::on(key);
        let off = |e: &El| unsafe { e.CurrentIsEnabled() }.is_ok_and(|b| !b.as_bool());
        let secret = || no("that is a password field: only the person fills it in");
        let placed = a.get("ref").is_some() || a.get("x").is_some();
        let mut note = String::new();
        match kind {
            "menu" => return self.menu(a, key, w, app),
            "file" => return self.file(a, key, w, app),
            "go" => return self.go(a, key, w, app),
            "restore" => return self.restore(a, key, w, app),
            "take" => return self.take(a, key, w, app),
            "cells" => {
                if !["excel", "soffice", "soffice.bin", "scalc"].contains(&base(app).as_str()) {
                    return no("cells works in Excel and LibreOffice Calc: in this app use press, fill or take_over");
                }
                let n = |k: &str| a[k].as_u64().unwrap_or(1).clamp(1, 1_048_576) as u32;
                let at = (n("col").min(16_384), n("row"), n("cols"), n("rows"));
                if at.2 > 30 || at.3 > 100 {
                    return no("at most 100 rows and 30 columns at a time");
                }
                let values: Option<Vec<Vec<String>>> = a["values"].as_array().map(|r| r.iter().map(|l| l.as_array().into_iter().flatten().map(|v| v.as_str().unwrap_or("").to_string()).collect()).collect());
                let range = cell_name(at.0, at.1) + &if (at.2, at.3) == (1, 1) { String::new() } else { format!(":{}", cell_name(at.0 + at.2 - 1, at.1 + at.3 - 1)) };
                if let Some(v) = &values {
                    if v.len() != at.3 as usize || v.iter().any(|l| l.len() != at.2 as usize) {
                        return no(&format!("values does not have the shape of {range}"));
                    }
                    let out: Vec<&String> = v.iter().flatten().filter(|t| reaches(t)).collect();
                    let q = if out.is_empty() { Ask { words: format!("write in the cells {range}"), ..Default::default() } } else { Ask { words: format!("put this in {range}: {}", out.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ; ")), always: true, whole: true, ..Default::default() } };
                    if let Some(h) = self.gate(a, key, app, None, q)? {
                        return Ok(h);
                    }
                } else if let Some(h) = self.gate(a, key, app, None, Ask { words: format!("read the cells {range}"), calm: true, ..Default::default() })? {
                    return Ok(h);
                }
                let got = sheet::cells(w, app, at, values, self.stop.saturating_duration_since(Instant::now()).min(Duration::from_secs(11)))?;
                return Ok(json!({"cells": got}));
            }
            "press" => {
                let (right, twice) = (a["button"] == "right", a["double"] == json!(true));
                // with the real mouse a spot without an item can be pressed too: what lies there is asked from Windows
                let p = if by_real { self.spot(a, key, w)? } else { None };
                let e = match (self.target(a, key, w), p) {
                    (Ok(e), _) => e,
                    (Err(_), Some(p)) if a.get("ref").is_none() => self.under(p, w)?,
                    (Err(x), _) => return Err(x),
                };
                if self.secure(w, &e) {
                    return secret();
                }
                if (right || twice) && (terminal(app) || console(w)) {
                    return no("in a terminal the right button pastes the clipboard, and a double click copies: both are the person's");
                }
                if right {
                    return self.own_menu(a, &e, key, w, app);
                }
                if a["pick"].is_string() {
                    return self.choose(a, &e, key, w, app, url);
                }
                let pressable = self.pressable(&e);
                let Some(t) = pressable.clone().or_else(|| by_real.then(|| e.clone())) else { return no("that item cannot be pressed in the background") };
                if off(&e) || off(&t) {
                    return no("that item is switched off right now");
                }
                let id = unsafe { t.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
                if self.parent(&t).is_some_and(|b| self.kind(&b) == UIA_TitleBarControlTypeId) || ["Minimize", "Maximize", "Restore", "Close"].contains(&id.as_str()) || self.corner(&t, w) || self.kind(&e) == UIA_TitleBarControlTypeId {
                    return no("that closes, hides or moves the person's window");
                }
                let words = self.words(&t);
                let command = [UIA_MenuItemControlTypeId, UIA_ButtonControlTypeId, UIA_SplitButtonControlTypeId].contains(&self.kind(&t));
                if command && !self.in_page(&t) {
                    self.refused(&words)?;
                } else if !browser(app) && devtools(&words) {
                    return no("developer tools run scripts in any page: they stay closed"); // an app that is one page has its menus in the page
                }
                if !by_real && self.kind(&t) == UIA_MenuItemControlTypeId && old_control(&t) {
                    return no("use the menu step for that: pressing it here would need the real mouse");
                }
                let file = self.is_file(&t) && self.in_files(&t, w);
                if twice && file {
                    // the file step looks at what kind of file it is
                    return no(if base(app) == "explorer" { "to open a file or folder use file with act=open" } else { "select it, then press the button of that window" });
                }
                let q = self.ask_for(a, Some(&e), key, w, app, url)?;
                if let Some(h) = self.gate(a, key, app, Some(&e), q)? {
                    return Ok(h);
                }
                // a file is only ever selected: the real mouse could open it
                if by_real && !file {
                    let p = match p { Some(p) => p, None => self.middle(&e).ok_or("that item is not in sight: scroll to it")? };
                    self.over(&e, p, w)?;
                    real::click(w, p, false, twice, || self.over(&e, p, w))?;
                    nap(250);
                    self.moved(key, w, app, url, "click");
                    return Ok(json!({}));
                }
                if twice {
                    return self.open_row(&t, w);
                }
                self.in_time()?;
                let row = self.strong(app) && [UIA_ListItemControlTypeId, UIA_DataItemControlTypeId, UIA_TreeItemControlTypeId].contains(&self.kind(&t));
                let done = unsafe {
                    if let (true, Ok(x)) = (file || row, t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)) {
                        note = "selected, not opened".into();
                        x.Select()
                    } else if file {
                        return no("that file cannot be selected in the background: use the file step");
                    } else if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                        x.Invoke()
                    } else if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                        x.Toggle()
                    } else if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                        x.Select()
                    } else if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                        if x.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded) { x.Collapse() } else { x.Expand() }
                    } else {
                        return no("that item cannot be pressed in the background");
                    }
                };
                if done.is_err() {
                    note = "the app did not confirm it: check the picture".into();
                }
                self.moved(key, w, app, url, "click");
            }
            "drag" => {
                if !by_real {
                    return no("dragging needs the real mouse: take_over asks the person for it");
                }
                if terminal(app) || console(w) {
                    return no("dragging in a terminal copies to the clipboard, which is the person's");
                }
                let mut to = a["to"].clone();
                if !to.is_object() {
                    return no("say where to: an item, or x and y in the picture");
                }
                to["window"] = a["window"].clone();
                let (from, goal) = (self.spot(a, key, w)?, self.spot(&to, key, w)?);
                let place = |me: &Self, a: &Value, p: Option<POINT>| -> R<(El, POINT)> {
                    let e = match me.target(a, key, w) { Ok(e) => e, Err(x) => me.under(p.ok_or(x)?, w)? };
                    let p = p.or_else(|| me.middle(&e)).ok_or("that place is not in sight")?;
                    Ok((e, p))
                };
                let ((e, p), (f, q)) = (place(self, a, from)?, place(self, &to, goal)?);
                if self.secure(w, &e) || self.secure(w, &f) {
                    return secret();
                }
                let named = |me: &Self, e: &El| { let n = me.words(e); if n.is_empty() { "an item without a name".into() } else { clip(&n, 100) } };
                if base(app) == "explorer" || self.file_dialog(Some(&e), w).is_some() || self.file_dialog(Some(&f), w).is_some() {
                    return no("files are not dragged: a file dropped on a program starts it. Use file with act=move or act=copy");
                }
                let strong = self.strong(app);
                let mut ask = Ask { words: format!("drag {} to {}", named(self, &e), named(self, &f)), must: strong, always: strong, ..Default::default() };
                if let Some(x) = self.cell(key, w, app, url, None) {
                    ask = Ask { words: format!("finish this cell: {x} | {}", ask.words), always: true, ..Default::default() };
                }
                if let Some(h) = self.gate(a, key, app, Some(&e), ask)? {
                    return Ok(h);
                }
                self.over(&e, p, w)?;
                self.over(&f, q, w)?;
                real::drag(w, p, q, || self.over(&e, p, w))?;
                nap(250);
                return Ok(json!({}));
            }
            "type" if by_real => {
                let text = a["text"].as_str().unwrap_or("").replace("\r\n", "\n");
                let term = terminal(app) || console(w);
                if text.chars().any(|c| c.is_control() && (term || c != '\n')) {
                    return no("one line at a time, without control characters: use key for those"); // in a terminal a line break would run it
                }
                let e = if placed { self.target(a, key, w)? } else { self.focused(w)? };
                if self.secure(w, &e) {
                    return secret();
                }
                if !placed && a["yes"].is_string() && !self.seen[&key].asked.as_ref().and_then(|x| x.el.as_ref()).is_some_and(|x| self.same(x, &e)) {
                    return no("the cursor is somewhere else now: look again");
                }
                if [UIA_ButtonControlTypeId, UIA_HyperlinkControlTypeId, UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_MenuItemControlTypeId].contains(&self.kind(&e)) {
                    return no("the cursor is not in a text field");
                }
                let all = format!("{}{text}", self.now_value(&e));
                if (browser(app) || !url.is_empty()) && !self.in_page(&e) && (bad_address(&all) || bad_address(&text)) {
                    return no("only web addresses and searches go in the address bar");
                }
                let q = self.ask_for(a, Some(&e), key, w, app, url)?;
                if let Some(h) = self.gate(a, key, app, Some(&e), q)? {
                    return Ok(h);
                }
                if placed {
                    self.aim(&e, w)?;
                }
                let at = self.focused(w)?;
                self.wrote(key, w, app, url, &text);
                real::write(w, &text, || { self.in_time()?; let f = self.focused(w)?; if self.same(&f, &at) { Ok(()) } else { no("the cursor moved to something else: stopped") } })?;
            }
            "fill" | "type" => {
                let text = a["text"].as_str().unwrap_or("").replace("\r\n", "\n");
                if (terminal(app) || console(w)) && text.chars().any(char::is_control) {
                    return no("one line at a time in a terminal: type it, then key=return"); // a line break would run it
                }
                if !placed {
                    return no("give the field's number: in the background Windows apps have no cursor");
                }
                let e = self.target(a, key, w)?;
                if self.secure(w, &e) {
                    return secret();
                }
                let web = browser(app);
                if !self.is_field(&e, web) {
                    return no("that is not a text field");
                }
                if off(&e) {
                    return no("that field is switched off");
                }
                if self.in_files(&e, w) {
                    return no("that is a column of a file in the list, not the field for the file name: writing there would rename the file. Use the file step for that");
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
                let q = self.ask_for(a, Some(&e), key, w, app, url)?;
                if let Some(h) = self.gate(a, key, app, Some(&e), q)? {
                    return Ok(h);
                }
                if kind == "fill" && !self.strong(app) {
                    set_typed(key, None);
                }
                self.in_time()?;
                self.wrote(key, w, app, url, &text);
                let h = self.handle(&e, w);
                if console(w) {
                    if front() == w {
                        return no("the person is using that window right now: wait");
                    }
                    for c in text.encode_utf16() {
                        if !desktop_free() {
                            return no(LOCKED);
                        }
                        unsafe { PostMessageW(Some(h), WM_CHAR, WPARAM(c as usize), LPARAM(1)) }.map_err(|_| "that window does not take keys in the background".to_string())?;
                    }
                    let end = Instant::now() + Duration::from_millis(1200);
                    while self.now_value(&e) == old && Instant::now() < end {
                        nap(60);
                    }
                    return Ok(if self.now_value(&e) == old { json!({"note": "the window shows no change: look again"}) } else { json!({}) });
                }
                // the name in an open or save window: straight to its text control, by messages that end by themselves
                if self.file_dialog(Some(&e), w).is_some() {
                    // nothing else is tried there: writing in another way can wait for ever
                    let Some(t) = [h].into_iter().chain(children(h)).filter(|_| h != w).find(|x| class_of(*x) == "Edit") else { return no("that field takes no text in the background: write the whole path in the field for the file name") };
                    stage("writing in a file window");
                    self.in_time()?;
                    let before = control_text(t);
                    let want = if kind == "fill" { text.clone() } else { format!("{before}{text}") };
                    self.put(t, &text, kind == "fill");
                    let end = Instant::now() + Duration::from_millis(900);
                    while control_text(t) != want && Instant::now() < end {
                        nap(60);
                    }
                    return if control_text(t) == want { Ok(json!({})) } else { no("that field did not take the text: look again") };
                }
                stage("writing");
                let set = unsafe { e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }.ok().filter(|p| unsafe { p.CurrentIsReadOnly() }.is_ok_and(|b| !b.as_bool()));
                let mut ok = false;
                if let Some(p) = &set {
                    let _ = unsafe { p.SetValue(&BSTR::from(want.as_str())) };
                    ok = self.eventually(&e, &want, 900);
                }
                if !ok && self.now_value(&e) == old {
                    self.in_time()?;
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
            "key" => return self.key(a, key, w, app, url, placed, by_real),
            "scroll" if by_real => {
                let dy = a["dy"].as_f64().unwrap_or(0.0) as i32;
                let p = match self.spot(a, key, w)? {
                    Some(p) => p,
                    None if placed => self.middle(&self.target(a, key, w)?).ok_or("that item is not in sight")?,
                    None => { let r = rect(w); POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 } }
                };
                self.under(p, w)?;
                real::wheel(w, p, dy)?;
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
                    // "ok" is no proof there: an item that is around the whole page, or a piece of text, says yes and stays. So the items out of sight first, and each must move
                    let out = |e: &El| { let b = unsafe { e.CachedBoundingRectangle() }.unwrap_or_default(); if dy > 0.0 { b.top >= r.bottom } else { b.bottom <= r.top } };
                    near.sort_by_key(|x| !out(x.1));
                    let top = |e: &El| unsafe { e.CurrentBoundingRectangle() }.map(|b| b.top).unwrap_or_default();
                    let (mut tried, mut moved) = (0, false);
                    for (_, e) in near.iter().take(60).filter(|x| self.in_page(x.1)) {
                        let Ok(to) = (unsafe { e.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) }) else { continue };
                        self.in_time()?;
                        tried += 1;
                        let was = top(e);
                        if unsafe { to.ScrollIntoView() }.is_ok() {
                            let end = Instant::now() + Duration::from_millis(400);
                            while !moved && Instant::now() < end {
                                nap(40);
                                moved = top(e) != was;
                            }
                        }
                        if moved || tried == 6 {
                            break;
                        }
                    }
                    if !moved {
                        return no(if tried == 0 { "nothing in that window scrolls in the background, or that is the end" } else { "that page does not scroll in the background" });
                    }
                    nap(120);
                    note = "look again: here it scrolls from item to item".into();
                }
            }
            _ => return no("unknown step"),
        }
        Ok(if note.is_empty() { json!({}) } else { json!({"note": note}) })
    }
    /// The combo box an item is, or is in.
    fn combo_of(&self, e: &El) -> Option<El> {
        let mut up = Some(e.clone());
        for _ in 0..5 {
            let u = up?;
            if self.kind(&u) == UIA_ComboBoxControlTypeId {
                return Some(u);
            }
            up = self.parent(&u);
        }
        None
    }
    /// The setting a combo box is for, and what is chosen in it now.
    fn combo_says(&self, c: &El) -> (String, String) {
        unsafe {
            let name = Some(self.name(c)).filter(|n| !n.is_empty()).or_else(|| c.CurrentLabeledBy().ok().map(|l| self.name(&l)).filter(|n| !n.is_empty())).unwrap_or_else(|| "a list without a name".into());
            let chosen = || {
                let l = c.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId).ok()?.GetCurrentSelection().ok()?;
                (l.Length().ok()? > 0).then(|| l.GetElement(0).ok().map(|x| self.words(&x)).unwrap_or_default())
            };
            let now = c.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|p| p.CurrentValue()).map(|b| clean(&b.to_string())).unwrap_or_default();
            (clip(&name, 100), clip(&Some(now).filter(|n| !n.is_empty()).or_else(chosen).unwrap_or_default(), 60))
        }
    }
    fn entries(&self, c: &El) -> Vec<El> {
        unsafe {
            self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ListItemControlTypeId.0)).and_then(|k| c.FindAll(TreeScope_Descendants, &k))
                .map(|l| (0..l.Length().unwrap_or(0).min(500)).filter_map(|i| l.GetElement(i).ok()).collect()).unwrap_or_default()
        }
    }
    /// The entries of a closed list in a page: a browser shows them only to those who ask for everything.
    fn entries_raw(&self, c: &El) -> Vec<El> {
        unsafe {
            let r = (|| {
                let cache = self.ui.CreateCacheRequest()?;
                cache.SetTreeFilter(&self.ui.RawViewCondition()?)?;
                let k = self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ListItemControlTypeId.0))?;
                c.FindAllBuildCache(TreeScope_Descendants, &k, &cache)
            })();
            r.map(|l| (0..l.Length().unwrap_or(0).min(500)).filter_map(|i| l.GetElement(i).ok()).collect()).unwrap_or_default()
        }
    }
    /// One entry of a combo box in one step: asked about, opened, chosen, closed.
    fn choose(&mut self, a: &Value, e: &El, key: isize, w: HWND, app: &str, url: &str) -> R<Value> {
        let pick = clean(a["pick"].as_str().unwrap_or(""));
        let c = self.combo_of(e).filter(|_| !pick.is_empty()).ok_or("that is no list that opens: press the item itself, or use button=right for its menu")?;
        if !unsafe { c.CurrentIsEnabled() }.is_ok_and(|b| b.as_bool()) {
            return no("that item is switched off right now");
        }
        self.refused(&pick)?;
        if base(app) == "explorer" || self.file_dialog(Some(&c), w).is_some() && self.in_address(&c) {
            return no(ADDRESS);
        }
        if (browser(app) || !url.is_empty() && !settings(app)) && !self.in_page(&c) {
            return no("only lists in the page: the address bar and the browser's own lists are not chosen from");
        }
        let (name, now) = self.combo_says(&c);
        let what = format!("{name}: choose \"{pick}\"{}", if now.is_empty() { String::new() } else { format!(" (now {now})") });
        let q = if settings(app) {
            if url == SETTINGS_CLOSED {
                return no(CLOSED);
            }
            Ask { words: format!("Settings, {}: {what}", url.trim_start_matches("settings:")), always: true, whole: true, ..Default::default() }
        } else if let Some(x) = self.cell(key, w, app, url, None) {
            Ask { words: format!("finish this cell: {x} | {what}"), always: true, whole: true, ..Default::default() }
        } else {
            let context = self.meaning(Some(&c), w);
            let risky = self.starts(Some(&c), &format!("{what} | {context}"), w, app) || (self.strong(app) || console(w)) && (runs(&pick) || macros(&what));
            Ask { words: what, must: a["risk"].as_str().is_some_and(|r| hit(r, &context)), always: risky, whole: true, ..Default::default() }
        };
        if let Some(h) = self.gate(a, key, app, Some(&c), q)? {
            return Ok(h);
        }
        stage("choosing in a list");
        self.in_time()?;
        let h = self.handle(&c, w);
        if h != w && class_of(h).to_lowercase().contains("combobox") {
            // a list of Windows itself: chosen by messages, without opening it
            let t = wide(&pick);
            let send = |h: HWND, m: u32, wp: usize, lp: isize| { let mut r = usize::MAX; unsafe { SendMessageTimeoutW(h, m, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, 1500, Some(&mut r)) }; r as i32 };
            let i = send(h, CB_FINDSTRINGEXACT, usize::MAX, t.as_ptr() as isize);
            if i < 0 {
                return no(&format!("{} is not in that list", clip(&pick, 60)));
            }
            self.in_time()?;
            if send(h, CB_SETCURSEL, i as usize, 0) != i {
                return no("that list does not take a choice in the background: take_over can do it");
            }
            let (owner, id) = unsafe { (GetParent(h).unwrap_or(w), GetDlgCtrlID(h) as usize & 0xFFFF) };
            for code in [CBN_SELENDOK, CBN_SELCHANGE] {
                send(owner, WM_COMMAND, id | (code as usize) << 16, h.0 as isize);
            }
        } else {
            let (way, known) = (unsafe { c.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) }.ok(), menu::popups(w).iter().map(|p| p.0 as isize).collect::<Vec<_>>());
            let r = self.choose_in(&c, &pick, way.as_ref(), &known, w);
            if let Some(x) = way.filter(|x| unsafe { x.CurrentExpandCollapseState() } == Ok(ExpandCollapseState_Expanded)) {
                let _ = unsafe { x.Collapse() }; // it never stays open
            }
            r?;
        }
        nap(200);
        self.moved(key, w, app, url, "click");
        let (_, now) = self.combo_says(&c);
        Ok(if plain(&now) == plain(&pick) { json!({}) } else { json!({"note": format!("the list does not show that choice{}: look again", if now.is_empty() { String::new() } else { format!(", it shows {now}") })}) })
    }
    fn choose_in(&self, c: &El, pick: &str, way: Option<&IUIAutomationExpandCollapsePattern>, known: &[isize], w: HWND) -> R<()> {
        // an entry in a small window of its own, or in a layer over the page, belongs to this list when the list says so
        let ours = |x: &El| unsafe { x.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).and_then(|p| p.CurrentSelectionContainer()) }.is_ok_and(|l| self.same(&l, c)) || self.around(x, 6).contains("popup");
        let all = || -> Vec<El> {
            let l = self.entries(c);
            if !l.is_empty() {
                return l;
            }
            let l: Vec<El> = menu::popups(w).into_iter().filter(|p| !known.contains(&(p.0 as isize))).filter_map(|p| unsafe { self.ui.ElementFromHandle(p) }.ok()).flat_map(|p| self.entries(&p)).collect();
            if !l.is_empty() {
                return l;
            }
            self.read(w).unwrap_or_default().into_iter().filter(|e| unsafe { e.CachedControlType() } == Ok(UIA_ListItemControlTypeId) && ours(e)).collect()
        };
        let fits = |l: &[El]| l.iter().filter(|x| plain(&self.words(x)) == plain(pick)).cloned().collect::<Vec<_>>();
        let mut l = self.entries(c);
        if l.is_empty() {
            l = self.entries_raw(c);
        }
        let mut hit = fits(&l);
        if hit.is_empty() {
            unsafe { way.ok_or("that list does not open in the background: take_over can do it")?.Expand() }.map_err(|_| "that list does not open in the background: take_over can do it".to_string())?;
            let end = Instant::now() + Duration::from_millis(2000);
            while hit.is_empty() && Instant::now() < end {
                self.in_time()?;
                nap(80);
                l = all();
                if l.is_empty() {
                    l = self.entries_raw(c);
                }
                hit = fits(&l);
            }
            if l.is_empty() {
                return no("that list does not open in the background: take_over can do it");
            }
        }
        let [x] = hit.as_slice() else {
            return no(&if hit.is_empty() { format!("{} is not in that list: {}", clip(pick, 60), clip(&l.iter().map(|x| self.words(x)).collect::<Vec<_>>().join(", "), 300)) } else { format!("{} is there more than once: the person picks it", clip(pick, 60)) });
        };
        self.in_time()?;
        unsafe {
            if let Ok(p) = x.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                p.Select()
            } else if let Ok(p) = x.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                p.Invoke()
            } else {
                return no("that list does not take a choice in the background: take_over can do it");
            }
        }.map_err(|_| "that list did not take the choice: look again".to_string())
    }
    /// A double click in the background: the app's own "open", or the click messages to a plain Windows list.
    fn open_row(&self, t: &El, w: HWND) -> R<Value> {
        unsafe {
            if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                let _ = x.Invoke();
                nap(250);
                return Ok(json!({}));
            }
            if old_control(t) {
                let (h, p) = (self.handle(t, w), self.middle(t).ok_or("that item is not in sight: scroll to it")?);
                let c = class_of(h).to_lowercase();
                if front() != w && ["syslistview32", "systreeview32", "listbox"].iter().any(|x| c.contains(x)) {
                    let mut q = p;
                    let _ = ScreenToClient(h, &mut q);
                    let at = LPARAM(((q.y as isize) & 0xFFFF) << 16 | (q.x as isize) & 0xFFFF);
                    for (m, down) in [(WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0), (WM_LBUTTONDBLCLK, 1), (WM_LBUTTONUP, 0)] {
                        PostMessageW(Some(h), m, WPARAM(down), at).map_err(|_| "Windows does not let that through to the app".to_string())?;
                    }
                    nap(250);
                    return Ok(json!({"note": "a double click in the background does not work in every app: check the picture"}));
                }
            } else if let Ok(x) = t.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
                if x.CurrentDefaultAction().is_ok_and(|b| !b.is_empty()) {
                    let _ = x.DoDefaultAction();
                    nap(250);
                    return Ok(json!({"note": "check the picture: the app did its own default action for that item"}));
                }
            }
        }
        no("that item cannot be opened by a double click in the background: take_over can do it")
    }
    fn key(&mut self, a: &Value, key: isize, w: HWND, app: &str, url: &str, placed: bool, by_real: bool) -> R<Value> {
        let c = keys_of(a);
        let (plain_key, k) = (!c.contains('+') || c == "+", c.rsplit('+').next().unwrap_or("").to_string());
        if clipboard_keys(&c) {
            return no("the clipboard is the person's: use fill or type instead");
        }
        if system_keys(&c) {
            return no("those keys belong to Windows and the person, not to one app");
        }
        if devtools_keys(&c, browser(app) || !url.is_empty()) {
            return no("developer tools run scripts in any page: they stay closed");
        }
        let closing = ["alt+f4", "ctrl+w", "ctrl+f4", "ctrl+q", "ctrl+shift+w"].contains(&c.as_str());
        let always = self.strong(app) || console(w);
        let close = || Ask { words: format!("close the window \"{}\" ({c})", clip(&title(w), 120)), must: true, always, ..Default::default() };
        if !by_real && !plain_key {
            if closing {
                let l = self.read(w)?;
                let tabs = l.iter().any(|e| unsafe { e.CachedControlType() } == Ok(UIA_TabItemControlTypeId));
                // the window is closed only where the keys surely mean the window
                if c == "alt+f4" || c == "ctrl+w" && !browser(app) && !always && !tabs {
                    if let Some(h) = self.gate(a, key, app, None, close())? {
                        return Ok(h);
                    }
                    unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|_| "Windows does not let that through to the app".to_string())?;
                    let end = Instant::now() + Duration::from_millis(1500);
                    while unsafe { IsWindow(Some(w)) }.as_bool() && Instant::now() < end {
                        nap(60);
                    }
                    self.seen.remove(&key);
                    return Ok(if unsafe { IsWindow(Some(w)) }.as_bool() { json!({"note": "the window is still there: it may ask something first, so call windows"}) } else { json!({"note": "the window is closed"}) });
                }
                if browser(app) {
                    return no("that closes one tab: press the tab's own close button instead");
                }
            }
            if !moving_keys(&c) && k != "return" {
                return self.by_shortcut(a, &c, key, w, app);
            }
            return no("keys with ctrl, alt or shift do not reach an app in the background on Windows: use a menu command, or take_over");
        }
        const NAMED: [(&str, VIRTUAL_KEY); 15] = [("return", VK_RETURN), ("tab", VK_TAB), ("space", VK_SPACE), ("backspace", VK_BACK), ("del", VK_DELETE), ("escape", VK_ESCAPE), ("left", VK_LEFT), ("right", VK_RIGHT), ("up", VK_UP), ("down", VK_DOWN), ("home", VK_HOME), ("end", VK_END), ("pageup", VK_PRIOR), ("pagedown", VK_NEXT), ("ins", VK_INSERT)];
        let named = NAMED.iter().find(|x| x.0 == k).map(|x| x.1).or_else(|| k.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)).map(|n| VIRTUAL_KEY(VK_F1.0 + n - 1)));
        if by_real {
            let one = k.chars().next().filter(|_| k.chars().count() == 1);
            let e = if placed { self.target(a, key, w)? } else { self.focused(w)? };
            if self.secure(w, &e) {
                return no("that is a password field: only the person fills it in");
            }
            if !placed && a["yes"].is_string() && !closing && !self.seen[&key].asked.as_ref().and_then(|x| x.el.as_ref()).is_some_and(|x| self.same(x, &e)) {
                return no("the cursor is somewhere else now: look again");
            }
            if k == "return" && (browser(app) || !url.is_empty()) && !self.in_page(&e) && bad_address(&self.now_value(&e)) {
                return no("only web addresses and searches go in the address bar");
            }
            let q = if closing { close() } else { self.ask_for(a, Some(&e), key, w, app, url)? };
            if let Some(h) = self.gate(a, key, app, Some(&e), q)? {
                return Ok(h);
            }
            if placed {
                self.aim(&e, w)?;
            }
            self.focused(w)?;
            self.in_time()?;
            let m: Vec<VIRTUAL_KEY> = [("ctrl+", VK_CONTROL), ("alt+", VK_MENU), ("shift+", VK_SHIFT)].into_iter().filter(|x| c.contains(x.0)).map(|x| x.1).collect();
            match (named, one) {
                (Some(vk), _) => real::press(w, &m, vk)?,
                (None, Some(x)) if !c.contains("ctrl+") && !c.contains("alt+") => {
                    let t = if c.contains("shift+") { x.to_uppercase().to_string() } else { x.to_string() };
                    self.wrote(key, w, app, url, &t);
                    real::write(w, &t, || self.focused(w).map(|_| ()))?;
                    nap(150);
                    return Ok(json!({}));
                }
                (None, Some(x)) => {
                    let vk = if x.is_ascii_alphanumeric() { x.to_ascii_uppercase() as u16 } else { let v = unsafe { VkKeyScanW(x as u16) }; if v as u16 > 0xFF { return no("that key has no place of its own on the person's keyboard: use a menu command") } v as u16 };
                    real::press(w, &m, VIRTUAL_KEY(vk))?
                }
                _ => return no("that key is not known"),
            }
            nap(150);
            self.moved(key, w, app, url, &c);
            return Ok(json!({}));
        }
        let Some(vk) = named.filter(|v| v.0 < VK_F1.0) else { return no("that key is not available in the background: use fill, type or press") };
        let e = if placed || a["yes"].is_string() { self.target(a, key, w)? } else { return no("give the number of the item the key is for: in the background Windows apps have no cursor") };
        if self.secure(w, &e) {
            return no("that is a password field: only the person fills it in");
        }
        if vk == VK_RETURN && (browser(app) || !url.is_empty()) && !self.in_page(&e) && bad_address(&self.now_value(&e)) {
            return no("only web addresses and searches go in the address bar");
        }
        let q = self.ask_for(a, Some(&e), key, w, app, url)?;
        if let Some(h) = self.gate(a, key, app, Some(&e), q)? {
            return Ok(h);
        }
        if front() == w {
            return no("the person is using that window right now: wait");
        }
        // a key goes to a window, and there to whatever has the cursor: only when that is surely this item
        let own = unsafe { e.CurrentNativeWindowHandle() }.ok().filter(|h| !h.is_invalid() && *h != w);
        let here = unsafe { e.CurrentHasKeyboardFocus() }.is_ok_and(|b| b.as_bool());
        let Some(to) = own.or_else(|| here.then(|| self.handle(&e, w))) else { return no(if browser(app) && !self.in_page(&e) { "the address bar does not take Return in the background on Windows: use go" } else { "keys do not reach that item in the background: press its button instead, or use take_over" }) };
        self.key_to(to, vk.0)?;
        nap(150);
        self.moved(key, w, app, url, &c);
        Ok(json!({"note": "a key in the background does not work in every app: check the picture"}))
    }

    /// What the person chose.
    fn allow(&mut self, m: &Value) {
        let on = |k: &str| m[k] == json!(true);
        (self.plus, self.every, self.quiet) = (on("strong"), on("all"), on("quiet"));
        self.allowed = m["apps"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|x| !never(x) && (self.plus || !strong(x))).map(str::to_string).collect();
    }
    fn answer(&mut self, m: &Value) -> R<Value> {
        self.stop = Instant::now() + Duration::from_secs(14); // the app ends this program after 18 s
        let a = &m["act"];
        match m["op"].as_str().unwrap_or("") {
            "status" => Ok(json!({"accessibility": true, "pictures": true})), // Windows asks for neither
            "apps" => Ok(json!({"apps": self.apps()})),
            "allow" => {
                real::end(); // a new choice of the person: nothing of the old one goes on
                self.allow(m);
                self.seen.clear();
                *TYPED.lock().unwrap() = None;
                Ok(json!({"allowed": self.allowed.len().max(self.every as usize)}))
            }
            "act" => {
                if !desktop_free() {
                    return no(LOCKED);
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
                    "open" => self.open(a["app"].as_str().unwrap_or(""), a["url"].as_str())?,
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
/// A key with its modifiers in one spelling. On the agent's side "delete" is the key that deletes backwards.
fn keys_of(a: &Value) -> String {
    let k = match a["key"].as_str().unwrap_or("").to_lowercase().as_str() { "delete" | "backspace" => "back".to_string(), k => k.to_string() };
    let m: String = a["mods"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).map(|m| format!("{m}+")).collect();
    chord(&(m + &k)).unwrap_or(k)
}
/// Windows' own stand-in for old controls would move the real mouse for some actions.
fn old_control(e: &El) -> bool {
    unsafe { e.CurrentFrameworkId() }.is_ok_and(|f| ["Win32", "WinForm"].contains(&f.to_string().as_str()))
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

/// A thread that does the steps, one after the other. `choice`: what the person allowed, when it takes over from another one.
fn worker(choice: Option<Value>) -> (mpsc::Sender<Value>, mpsc::Receiver<Value>, u32) {
    let ((tx, jobs), (done, rx), (told, id)) = (mpsc::channel::<Value>(), mpsc::channel::<Value>(), mpsc::channel());
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = CoEnableCallCancellation(None);
            let _ = told.send(GetCurrentThreadId());
        }
        let Ok(mut h) = Hands::new() else { std::process::exit(1) };
        if let Some(c) = choice {
            h.allow(&c);
        }
        for m in jobs {
            let r = h.answer(&m).unwrap_or_else(|why| json!({"ok": false, "why": why}));
            if done.send(r).is_err() {
                return; // it was given up
            }
        }
    });
    (tx, rx, id.recv().unwrap_or(0))
}
pub fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    ms();
    watch_person();
    let (tx, rx) = mpsc::channel::<Value>();
    // no step waits for ever: a worker stuck in an app that does not answer is given up, and a new one goes on
    std::thread::spawn(move || {
        let (mut w, mut choice) = (worker(None), None::<Value>);
        for m in rx {
            if m["op"] == "allow" {
                choice = Some(m.clone());
            }
            stage("starting");
            let _ = w.0.send(m.clone());
            let mut r = match w.1.recv_timeout(Duration::from_secs(15)) {
                Ok(r) => r,
                Err(_) => {
                    let why = format!("that app does not answer (while {}): the step was given up, and may still happen late. Look at that window again before any other step there", *STAGE.lock().unwrap_or_else(|e| e.into_inner()));
                    let _ = unsafe { CoCancelCall(w.2, 0) };
                    w = worker(choice.clone());
                    json!({"ok": false, "why": why})
                }
            };
            r["id"] = m["id"].clone();
            say(&r);
            if r["why"].as_str().is_some_and(|w| w.starts_with("that app does not answer (")) {
                real::end();
                menu::close_open();
            }
        }
    });
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Ok(m) = serde_json::from_str(&line) {
            let _ = tx.send(m);
        }
    }
    real::end(); // let go of the mouse and the keys, and close a menu that is open
    menu::close_open();
    std::process::exit(0); // the app closed its end or ended: so does this, also in the middle of a step
}
