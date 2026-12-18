//! The commands of a window's menu bar and of an item's own menu. An open menu blocks its app: none stays open, whatever happens.
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use super::*;

const MN_SELECTITEM: u32 = 0x1E5;
const HIDDEN: &str = "Windows opens no menu there in the background: take_over can do it, or a button in the window";
/// The window whose menu is open right now, and the small windows it had before: closed also when the program is told to end.
static OPEN: Mutex<Option<(isize, Vec<isize>)>> = Mutex::new(None);
/// Windows that were asked for a menu and may still open it: somebody waits there to close it.
static LATE: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Wait until no menu can come late any more in that window.
pub fn settled(w: HWND, ms: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while LATE.lock().unwrap().contains(&(w.0 as isize)) {
        if Instant::now() > end {
            return false;
        }
        nap(50);
    }
    true
}

/// Small windows without a title that belong to this window: menus, lists.
pub fn popups(w: HWND) -> Vec<HWND> {
    let pids = [pid_of(w), owner(w)];
    every_window().into_iter().filter(|p| {
        let c = class_of(*p);
        *p != w && unsafe { IsWindowVisible(*p) }.as_bool() && pids.contains(&pid_of(*p)) && size(&rect(*p)).0 > 8 && size(&rect(*p)).1 > 8
            && (c == "#32768" && thread_of(*p) == thread_of(w) || c != "tooltips_class32" && title(*p).is_empty() && unsafe { GetAncestor(*p, GA_ROOTOWNER) } == w)
    }).collect()
}
/// The window that has a classic menu open on that thread.
fn menu_mode(w: HWND) -> Option<HWND> {
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    (unsafe { GetGUIThreadInfo(thread_of(w), &mut g) }.is_ok() && g.flags.0 & GUI_INMENUMODE.0 != 0).then_some(g.hwndMenuOwner)
}
fn tell(h: HWND, m: u32, wp: usize, lp: isize) -> usize {
    let mut r = 0usize;
    unsafe { SendMessageTimeoutW(h, m, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, 700, Some(&mut r)) };
    r
}
fn tap(h: HWND, vk: VIRTUAL_KEY) {
    unsafe {
        let scan = MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as isize;
        let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(vk.0 as usize), LPARAM(1 | scan << 16));
        let _ = PostMessageW(Some(h), WM_KEYUP, WPARAM(vk.0 as usize), LPARAM(1 | scan << 16 | 0xC000_0000));
    }
}
/// Close what is open: the classic way for classic menus, Escape to the menu's own window for the others.
fn shut(w: HWND, left: &dyn Fn() -> Vec<HWND>, ms: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        let (mode, l) = (menu_mode(w), left());
        if mode.is_none() && l.is_empty() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        if let Some(o) = mode {
            tell(if o.is_invalid() { w } else { o }, WM_CANCELMODE, 0, 0);
        }
        for p in l {
            tap(p, VK_ESCAPE);
        }
        nap(90);
    }
}
/// When the program ends in the middle of it.
pub fn close_open() {
    let o = OPEN.lock().ok().and_then(|mut o| o.take());
    if let Some((w, known)) = o {
        let w = HWND(w as *mut _);
        let left = || popups(w).into_iter().filter(|p| !known.contains(&(p.0 as isize))).collect();
        shut(w, &left, 700);
        // one that was asked for and is not there yet
        if LATE.lock().map_or(false, |l| l.contains(&(w.0 as isize))) {
            let end = Instant::now() + Duration::from_millis(300);
            while Instant::now() < end {
                nap(50);
                shut(w, &left, 300);
            }
        }
    }
}
/// Closes every menu that was opened after it was made, on every way out.
struct Guard {
    w: HWND,
    known: Vec<isize>,
    ui: IUIAutomation,
    up: std::cell::RefCell<Vec<El>>, // entries of a menu bar that were expanded
    asked: std::cell::RefCell<Option<std::sync::Arc<AtomicBool>>>, // a menu was asked for; true = that call is over
    came: std::cell::Cell<bool>,
}
impl Guard {
    fn new(h: &Hands, w: HWND) -> R<Guard> {
        if !settled(w, 2500) {
            return no("that app may still open the menu it was asked for before: try again in a moment");
        }
        if menu_mode(w).is_some() {
            if front() == w && !real::on(w.0 as isize) {
                return no("the person has a menu open in that window: wait");
            }
            shut(w, &Vec::new, 900);
        }
        let g = Guard { w, known: popups(w).iter().map(|p| p.0 as isize).collect(), ui: h.ui.clone(), up: Default::default(), asked: Default::default(), came: Default::default() };
        *OPEN.lock().unwrap() = Some((w.0 as isize, g.known.clone()));
        Ok(g)
    }
    /// New small windows that really are menus: a dialog that a command opened stays.
    fn menus(&self) -> Vec<HWND> {
        popups(self.w).into_iter().filter(|p| !self.known.contains(&(p.0 as isize)) && (class_of(*p) == "#32768" || !items(&self.ui, *p, true).is_empty())).collect()
    }
    fn close(&self) -> bool {
        for e in self.up.borrow_mut().drain(..).rev() {
            unsafe {
                if let Ok(x) = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                    if x.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded) {
                        let _ = x.Collapse();
                    }
                }
            }
        }
        let ok = shut(self.w, &|| self.menus(), 1500);
        if ok {
            *OPEN.lock().unwrap() = None;
        }
        ok
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.close();
        let Some(over) = self.asked.take() else { return };
        // the app may be slow: a menu that opens after this is closed too, unless the person is the one who opened it
        let (w, known, ui, quiet) = (self.w.0 as isize, self.known.clone(), Shared(self.ui.clone()), if self.came.get() { 1200 } else { 5000 });
        LATE.lock().unwrap().push(w);
        *OPEN.lock().unwrap() = Some((w, known.clone()));
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let (win, began) = (HWND(w as *mut _), Instant::now());
            let ui = ui.get();
            let (mut since, mut theirs) = (Instant::now(), false);
            while unsafe { IsWindow(Some(win)) }.as_bool() && began.elapsed() < Duration::from_secs(60) && since.elapsed() < Duration::from_millis(quiet) {
                if !over.load(Ordering::SeqCst) || unsafe { IsHungAppWindow(win) }.as_bool() {
                    since = Instant::now();
                }
                let left = || popups(win).into_iter().filter(|p| !known.contains(&(p.0 as isize)) && (class_of(*p) == "#32768" || !items(&ui, *p, true).is_empty())).collect::<Vec<_>>();
                let mine = |yes: bool| { let mut o = OPEN.lock().unwrap(); if yes && o.is_none() { *o = Some((w, known.clone())) } else if !yes && o.as_ref().is_some_and(|o| o.0 == w) { *o = None } };
                if menu_mode(win).is_none() && left().is_empty() {
                    if theirs {
                        mine(true);
                    }
                    theirs = false;
                } else if theirs || front() == win && person(1500) {
                    theirs = true; // the person opened it: it stays until they close it, however long they read, also when this program ends
                    mine(false);
                } else {
                    shut(win, &left, 900);
                }
                nap(80);
            }
            LATE.lock().unwrap().retain(|x| *x != w);
            let mut o = OPEN.lock().unwrap();
            if o.as_ref().is_some_and(|o| o.0 == w) {
                *o = None;
            }
        });
    }
}
/// Apps that come to the front as soon as one of their menus opens (by process): that is not done twice behind the person.
static FRONT: Mutex<Vec<u32>> = Mutex::new(Vec::new());
const COMES: &str = "that app comes to the front when a menu of it opens, so its menus are not used in the background: use its buttons, its cells, or take_over";
const STAYED: &str = "a menu stayed open in that app: tell the person to press Escape there";

#[derive(Clone)]
enum How {
    Classic(HWND, HMENU, i32),
    Ui(El),
}
#[derive(Clone)]
struct Entry {
    text: String, // as the app writes it, with "\tCtrl+S" when it says so
    off: bool,
    more: bool,
    how: How,
}
impl Entry {
    fn line(&self, way: &str) -> String {
        let key = self.text.split('\t').nth(1).and_then(chord);
        let name = clip(&self.text.split('\t').next().unwrap_or("").replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&"), 60);
        format!("{way}{name}{}{}{}", if self.more { " > ..." } else { "" }, key.map(|k| format!(" ({k})")).unwrap_or_default(), if self.off { " (off)" } else { "" })
    }
}
fn ui_entry(e: El) -> Option<Entry> {
    unsafe {
        let name = e.CurrentName().map(|b| b.to_string()).unwrap_or_default();
        let key = e.CurrentAcceleratorKey().map(|b| b.to_string()).unwrap_or_default();
        // some apps only say that it has a menu behind it (STATE_SYSTEM_HASPOPUP)
        let more = e.GetCurrentPropertyValue(UIA_IsExpandCollapsePatternAvailablePropertyId).ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false)
            || e.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId).and_then(|p| p.CurrentState()).is_ok_and(|s| s & 0x4000_0000 != 0);
        (!name.trim().is_empty()).then(|| Entry { text: if key.is_empty() || name.contains('\t') { name } else { format!("{name}\t{key}") }, off: e.CurrentIsEnabled().is_ok_and(|b| !b.as_bool()), more, how: How::Ui(e) })
    }
}
/// The menu entries in a small window, through UI Automation.
fn items(ui: &IUIAutomation, p: HWND, one: bool) -> Vec<El> {
    unsafe { ui.ElementFromHandle(p) }.ok().map(|e| below(ui, &e, one)).unwrap_or_default()
}
fn below(ui: &IUIAutomation, e: &El, one: bool) -> Vec<El> {
    unsafe {
        let Ok(c) = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_MenuItemControlTypeId.0)) else { return vec![] };
        if one {
            return e.FindFirst(TreeScope_Descendants, &c).into_iter().collect();
        }
        e.FindAll(TreeScope_Descendants, &c).map(|l| (0..l.Length().unwrap_or(0).min(200)).filter_map(|i| l.GetElement(i).ok()).collect()).unwrap_or_default()
    }
}
fn classic(p: HWND, m: HMENU) -> Vec<Entry> {
    unsafe {
        (0..GetMenuItemCount(Some(m)).clamp(0, 200)).filter_map(|i| {
            let mut b = [0u16; 300];
            let n = GetMenuStringW(m, i as u32, Some(&mut b), MF_BYPOSITION);
            let text = String::from_utf16_lossy(&b[..n.max(0) as usize]);
            let st = GetMenuState(m, i as u32, MF_BYPOSITION);
            let sub = GetSubMenu(m, i);
            let line = sub.is_invalid() && st & MF_SEPARATOR.0 != 0;
            (st != u32::MAX && !line).then(|| Entry { text, off: sub.is_invalid() && st & (MF_GRAYED.0 | MF_DISABLED.0) != 0, more: !sub.is_invalid(), how: How::Classic(p, m, i) })
        }).collect()
    }
}
/// What an open menu window offers.
fn offered(ui: &IUIAutomation, p: HWND) -> Vec<Entry> {
    if class_of(p) == "#32768" {
        let m = HMENU(tell(p, MN_GETHMENU, 0, 0) as *mut _);
        if !m.is_invalid() {
            let mut l = classic(p, m);
            if l.iter().all(|e| e.text.is_empty()) {
                // the app paints its entries itself: their names come from UI Automation, in the same order
                let names: Vec<String> = items(ui, p, false).into_iter().filter_map(ui_entry).map(|e| e.text).collect();
                if names.len() == l.len() {
                    l.iter_mut().zip(names).for_each(|(e, n)| e.text = n);
                }
            }
            l.retain(|e| !e.text.trim().is_empty());
            return l;
        }
        return vec![];
    }
    items(ui, p, false).into_iter().filter_map(ui_entry).collect()
}
fn pick<'a>(l: &'a [Entry], name: &str) -> R<&'a Entry> {
    let mut f = l.iter().filter(|e| plain(&e.text) == plain(name));
    let e = f.next().ok_or(format!("{} is not in that menu: {}", clip(name, 60), clip(&l.iter().map(|e| e.line("")).collect::<Vec<_>>().join(", "), 400)))?;
    if f.next().is_some() { no(&format!("{} is there more than once: the person picks it, or take_over", clip(name, 60))) } else { Ok(e) }
}
/// Does it: classic entries by the menu's own highlight and Return, so that it can be checked first which one is meant.
fn choose(e: &Entry) -> R<()> {
    match &e.how {
        How::Classic(p, m, i) => {
            tell(*p, MN_SELECTITEM, *i as usize, 0);
            let lit = || unsafe { GetMenuState(*m, *i as u32, MF_BYPOSITION) };
            if lit() == u32::MAX || lit() & MF_HILITE.0 == 0 {
                return no("that menu does not take a choice in the background: take_over can do it");
            }
            tap(*p, if e.more { VK_RIGHT } else { VK_RETURN });
            Ok(())
        }
        How::Ui(x) => if e.more { expand(x) } else { invoke(x) },
    }
}
fn invoke(e: &El) -> R<()> {
    unsafe {
        if old_control(e) {
            return no("that menu does not take a choice in the background: take_over can do it");
        }
        if let Ok(x) = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            let _ = x.Invoke();
        } else if let Ok(x) = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            let _ = x.Toggle();
        } else if let Ok(x) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            let _ = x.Select();
        } else if let Ok(x) = e.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
            let _ = x.DoDefaultAction();
        } else {
            return no("that command cannot be chosen in the background: take_over can do it");
        }
    }
    Ok(())
}
fn expand(e: &El) -> R<()> {
    match unsafe { e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) } {
        Ok(x) if !old_control(e) => unsafe { x.Expand() }.map_err(|_| HIDDEN.to_string()),
        _ => invoke(e),
    }
}

struct Shared(IUIAutomation);
unsafe impl Send for Shared {}
impl Shared {
    fn get(&self) -> IUIAutomation {
        self.0.clone()
    }
}
struct Carry(IUIAutomationElement3);
unsafe impl Send for Carry {} // both threads are in the same apartment of COM
impl Carry {
    fn show(&self) {
        unsafe {
            let _ = self.0.ShowContextMenu();
        }
    }
}
impl Hands {
    /// What is asked about a command, whichever way it is reached.
    fn command(&self, words: String, name: &str, last: &str, app: &str, files: bool) -> Ask {
        Ask { must: files || closes(name), always: macros(name) || self.strong(app) && (runs(name) || !everyday(last)) || files && !browsing(last), words, ..Default::default() }
    }
    pub(super) fn refused(&self, name: &str) -> R<()> {
        if clipboard(name) {
            return no("the clipboard is the person's: use fill or type instead");
        }
        if devtools(name) || shows_keys(name).is_some_and(|c| devtools_keys(&c, false)) {
            return no("developer tools run scripts in any page: they stay closed");
        }
        Ok(())
    }

    /// The item's own menu: open, read or choose, close.
    pub(super) fn own_menu(&mut self, a: &Value, e: &El, key: isize, w: HWND, app: &str) -> R<Value> {
        let way: Vec<String> = a["pick"].as_str().unwrap_or("").split(" > ").map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
        if front() == w && !real::on(key) {
            return no("the person is using that window right now: wait");
        }
        let files = base(app) == "explorer";
        for p in &way {
            self.refused(p)?;
        }
        if files && !real::on(key) {
            return no("File Explorer opens no menu in the background: use the file step (open, rename, move, copy, bin, folder), a button of the window, or take_over");
        }
        if !way.is_empty() {
            let (name, last) = (way.join(" > "), way.last().unwrap().clone());
            if self.file_dialog(Some(e), w).is_some() && !browsing(&last) {
                return no("in a window that opens or saves a file only the name, the folder and the buttons are used: do this in a File Explorer window");
            }
            // of a file the real name, with the ending the window may hide
            let on = match self.pressable(e).filter(|p| files && self.is_file(p) && self.in_files(p, w)) { Some(p) => self.only(&p, w)?, None => self.meaning(Some(e), w) };
            let mut q = self.command(if on.is_empty() { name.clone() } else { format!("{name} | {on}") }, &name, &last, app, files);
            if let Some(x) = self.cell(key, w, app, &self.seen[&key].url, None) {
                q = Ask { words: format!("finish this cell: {x} | {name}"), always: true, whole: true, ..Default::default() };
            }
            if let Some(h) = self.gate(a, key, app, Some(e), q)? {
                return Ok(h);
            }
        } else if let Some(h) = self.gate(a, key, app, Some(e), Ask { words: format!("read the menu of {}", self.meaning(Some(e), w)), calm: true, ..Default::default() })? {
            return Ok(h);
        }
        let g = Guard::new(self, w)?;
        let mut l = self.raise(e, key, w, &g)?;
        let r = (|| {
            if way.is_empty() {
                let mut out = vec![];
                for x in &l {
                    let name = x.line("");
                    out.push(name.clone());
                    if let (true, How::Classic(p, m, i)) = (x.more, &x.how) {
                        // what the app has put in already; some menus are only filled when they open
                        let sub = classic(*p, unsafe { GetSubMenu(*m, *i) });
                        let full: Vec<String> = sub.iter().filter(|s| !s.text.is_empty()).map(|s| s.line(&format!("{} > ", name.trim_end_matches(" > ...")))).collect();
                        if !full.is_empty() {
                            out.pop();
                            out.extend(full);
                        }
                    }
                }
                return Ok(json!({"list": out}));
            }
            for (i, p) in way.iter().enumerate() {
                self.in_time()?;
                let x = pick(&l, p)?.clone();
                self.refused(&x.text)?;
                if x.off {
                    return no(&format!("{} is switched off right now", clip(p, 60)));
                }
                let last = i + 1 == way.len();
                if last && x.more {
                    return no(&format!("{} has more in it: pick \"{} > ...\"", clip(p, 60), clip(p, 60)));
                }
                if !last && !x.more {
                    return no(&format!("{} has no menu of its own", clip(p, 60)));
                }
                let had = g.menus();
                if !desktop_free() {
                    return no(LOCKED);
                }
                choose(&x)?;
                if !last {
                    l = wait(1500, || match &x.how {
                        How::Ui(e) => { let k: Vec<Entry> = below(&self.ui, e, false).into_iter().filter_map(ui_entry).collect(); if k.is_empty() { self.fresh(&g, &had) } else { k } }
                        _ => self.fresh(&g, &had),
                    });
                }
            }
            nap(250);
            Ok(json!({}))
        })();
        let ok = g.close();
        match r {
            Ok(mut v) if !ok => { v["note"] = json!(STAYED); Ok(v) }
            Err(e) if !ok => Err(format!("{e}. And {STAYED}")),
            r => r,
        }
    }
    fn fresh(&self, g: &Guard, had: &[HWND]) -> Vec<Entry> {
        g.menus().into_iter().filter(|p| !had.contains(p)).map(|p| offered(&self.ui, p)).find(|l| !l.is_empty()).unwrap_or_default()
    }
    /// Make the item show its menu. The call waits in some apps until the menu is closed again: it gets its own thread.
    fn raise(&self, e: &El, key: isize, w: HWND, g: &Guard) -> R<Vec<Entry>> {
        let file = self.pressable(e).filter(|p| self.is_file(p));
        let over = std::sync::Arc::new(AtomicBool::new(false));
        *g.asked.borrow_mut() = Some(over.clone());
        if let Some(x) = file.as_ref().and_then(|p| unsafe { p.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) }.ok()) {
            let _ = unsafe { x.Select() }; // a menu of files is about what is selected
        }
        if let Ok(c) = file.as_ref().unwrap_or(e).cast::<IUIAutomationElement3>() {
            let c = Carry(c);
            std::thread::spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                c.show();
                over.store(true, Ordering::SeqCst);
            });
        } else {
            over.store(true, Ordering::SeqCst);
        }
        let mut l = wait(2200, || self.fresh(g, &[]));
        if l.is_empty() {
            self.in_time()?;
            let (h, c) = (self.handle(e, w), self.middle(e));
            let at = if file.is_some() { -1 } else { c.map_or(-1, |c| (c.y as isize & 0xFFFF) << 16 | c.x as isize & 0xFFFF) };
            unsafe {
                let _ = PostMessageW(Some(h), WM_CONTEXTMENU, WPARAM(h.0 as usize), LPARAM(at));
            }
            l = wait(1500, || self.fresh(g, &[]));
        }
        if l.is_empty() && real::on(key) && !file.as_ref().is_some_and(|p| self.in_files(p, w)) {
            let p = self.middle(e).ok_or("that item is not in sight")?;
            self.over(e, p, w)?;
            real::click(w, p, true, false, || self.over(e, p, w))?;
            l = wait(1500, || self.fresh(g, &[]));
        }
        g.came.set(!l.is_empty());
        if l.is_empty() { no(HIDDEN) } else { Ok(l) }
    }

    // ------------------------------------------------------------ the menu bar
    pub(super) fn menu(&mut self, a: &Value, key: isize, w: HWND, app: &str) -> R<Value> {
        let path: Vec<String> = a["path"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).collect();
        self.way(a, &path, key, w, app)
    }
    fn way(&mut self, a: &Value, path: &[String], key: isize, w: HWND, app: &str) -> R<Value> {
        for p in path {
            self.refused(p)?;
        }
        if let Some(m) = bar(w) {
            return self.classic_way(a, path, m, key, w, app);
        }
        if front() == w && !real::on(key) {
            return no("the person is using that window right now: wait");
        }
        let tops = self.tops(w);
        if tops.is_empty() {
            return no("that window has no menu bar: press its buttons, or press an item with button=right");
        }
        let g = Guard::new(self, w)?;
        let r = self.ui_way(a, path, &tops, &g, key, w, app);
        let ok = g.close();
        match r {
            Ok(mut v) if !ok => { v["note"] = json!(STAYED); Ok(v) }
            Err(e) if !ok => Err(format!("{e}. And {STAYED}")),
            r => r,
        }
    }
    fn question(&self, path: &[String], x: &Entry, key: isize, w: HWND, app: &str) -> R<Ask> {
        let files = base(app) == "explorer";
        let (last, name) = (x.line(""), path.join(" > "));
        let words = if plain(&last) == plain(path.last().map(String::as_str).unwrap_or("")) { name.clone() } else { format!("{name} | {last}") };
        let mut q = self.command(words, &format!("{name} {last}"), &x.text, app, files);
        if files && q.always {
            q.words = self.with_selected(q.words, w)?;
        }
        if let Some(c) = self.cell(key, w, app, &self.seen[&key].url, None) {
            q = Ask { words: format!("finish this cell: {c} | {name}"), always: true, whole: true, ..Default::default() };
        }
        Ok(q)
    }
    /// A menu bar of Windows itself: read and used without opening anything.
    fn classic_way(&mut self, a: &Value, path: &[String], m: HMENU, key: isize, w: HWND, app: &str) -> R<Value> {
        fn fill(w: HWND, m: HMENU, way: &str, deep: u32, out: &mut Vec<String>) {
            for x in classic(w, m) {
                if x.text.is_empty() || out.len() >= 200 {
                    continue;
                }
                if let (true, How::Classic(_, m, i)) = (x.more && deep < 3, &x.how) {
                    let sub = unsafe { GetSubMenu(*m, *i) };
                    tell(w, WM_INITMENUPOPUP, sub.0 as usize, *i as isize); // the app then says what is switched off
                    let n = out.len();
                    fill(w, sub, &format!("{} > ", x.line(way).trim_end_matches(" > ...")), deep + 1, out);
                    if out.len() > n {
                        continue;
                    }
                }
                out.push(x.line(way));
            }
        }
        let find = |path: &[String]| -> R<(Entry, Option<HMENU>)> {
            let (mut at, mut found) = (m, None);
            for p in path {
                let x = pick(&classic(w, at), p)?.clone();
                let How::Classic(_, m, i) = x.how.clone() else { return no(HIDDEN) };
                let sub = Some(unsafe { GetSubMenu(m, i) }).filter(|s| !s.is_invalid());
                if let Some(s) = sub {
                    tell(w, WM_INITMENUPOPUP, s.0 as usize, i as isize);
                    at = s;
                } else if Some(p) != path.last() {
                    return no(&format!("{} has no menu of its own", clip(p, 60)));
                }
                found = Some((x, sub));
            }
            found.ok_or("say which command".into())
        };
        let list = |m: HMENU, way: &str| { let mut out = vec![]; fill(w, m, way, 0, &mut out); json!({"list": out}) };
        if path.is_empty() {
            return Ok(list(m, ""));
        }
        let (x, sub) = find(path)?;
        if let Some(s) = sub {
            return Ok(list(s, &format!("{} > ", path.join(" > "))));
        }
        self.refused(&x.text)?;
        if x.off {
            return no(&format!("{} is switched off right now", clip(path.last().unwrap(), 60)));
        }
        if let Some(h) = self.gate(a, key, app, None, self.question(path, &x, key, w, app)?)? {
            return Ok(h);
        }
        let How::Classic(_, parent, i) = x.how else { return no(HIDDEN) };
        unsafe {
            let id = GetMenuItemID(parent, i);
            let mut info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
            let by_place = GetMenuInfo(m, &mut info).is_ok() && info.dwStyle.0 & MNS_NOTIFYBYPOS.0 != 0;
            if !by_place && (id == 0 || id >= 0xF000) {
                return no("that command cannot be given in the background: take_over can do it");
            }
            let sent = if by_place { PostMessageW(Some(w), WM_MENUCOMMAND, WPARAM(i as usize), LPARAM(parent.0 as isize)) } else { PostMessageW(Some(w), WM_COMMAND, WPARAM(id as usize), LPARAM(0)) };
            sent.map_err(|_| "Windows does not let that command through to the app".to_string())?;
        }
        nap(250);
        Ok(json!({}))
    }
    /// The entries of a menu bar that the app draws itself.
    fn tops(&self, w: HWND) -> Vec<Entry> {
        unsafe {
            let v = windows::Win32::System::Variant::VARIANT::from(UIA_MenuBarControlTypeId.0);
            let Ok(l) = self.ui.ElementFromHandle(w).and_then(|r| r.FindAll(TreeScope_Descendants, &self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &v)?)) else { return vec![] };
            (0..l.Length().unwrap_or(0).min(12)).filter_map(|i| l.GetElement(i).ok())
                .filter(|b| !old_control(b) && !self.in_page(b) && !self.parent(b).is_some_and(|p| self.kind(&p) == UIA_TitleBarControlTypeId))
                .map(|b| below(&self.ui, &b, false).into_iter().filter_map(ui_entry).collect::<Vec<_>>()).max_by_key(Vec::len).unwrap_or_default()
        }
    }
    fn inner(&self, x: &Entry, g: &Guard) -> R<Vec<Entry>> {
        let How::Ui(e) = &x.how else { return no(HIDDEN) };
        self.in_time()?;
        let (pid, real) = (pid_of(g.w), real::on(g.w.0 as isize));
        if !real && FRONT.lock().unwrap().contains(&pid) {
            return no(COMES);
        }
        let (had, came) = (g.menus(), CAME.load(Ordering::SeqCst));
        g.up.borrow_mut().push(e.clone());
        *OPEN.lock().unwrap() = Some((g.w.0 as isize, g.known.clone()));
        expand(e)?;
        let came = || !real && CAME.load(Ordering::SeqCst) != came;
        let (mut l, end) = (vec![], Instant::now() + Duration::from_millis(1300));
        while l.is_empty() && !came() && Instant::now() < end {
            nap(60);
            l = below(&self.ui, e, false).into_iter().filter_map(ui_entry).collect();
            if l.is_empty() {
                l = self.fresh(g, &had);
            }
        }
        if !real {
            nap(30); // some come to the front a moment later
        }
        if came() {
            FRONT.lock().unwrap().push(pid);
            return no(COMES);
        }
        Ok(l)
    }
    fn ui_way(&mut self, a: &Value, path: &[String], tops: &[Entry], g: &Guard, key: isize, w: HWND, app: &str) -> R<Value> {
        let lines = |l: &[Entry], way: &str| l.iter().map(|x| x.line(way)).collect::<Vec<_>>();
        if path.is_empty() {
            let (mut out, mut note) = (vec![], None);
            for t in tops {
                if self.stop.saturating_duration_since(Instant::now()) < Duration::from_secs(5) || out.len() >= 200 {
                    note = Some("not all menus fit in one go: give the name of one in path to read it");
                    break;
                }
                let l = if t.off || !t.more { vec![] } else { self.inner(t, g)? };
                let name = t.line("");
                if l.is_empty() { out.push(name) } else { out.extend(lines(&l, &format!("{} > ", name.trim_end_matches(" > ...")))) }
                g.close();
            }
            return Ok(match note { Some(n) => json!({"list": out, "note": n}), None => json!({"list": out}) });
        }
        let mut l = tops.to_vec();
        for (i, p) in path.iter().enumerate() {
            let x = pick(&l, p)?.clone();
            if x.off {
                return no(&format!("{} is switched off right now", clip(p, 60)));
            }
            if !x.more {
                if i + 1 < path.len() {
                    return no(&format!("{} has no menu of its own", clip(p, 60)));
                }
                self.refused(&x.text)?;
                // the question is asked while nothing is open; after the yes the same way is gone again
                if a.get("yes").is_none() {
                    g.close();
                }
                let q = self.question(path, &x, key, w, app)?;
                if let Some(h) = self.gate(a, key, app, None, q)? {
                    return Ok(h);
                }
                if a.get("yes").is_none() {
                    l = tops.to_vec();
                    for p in &path[..i] {
                        l = self.inner(&pick(&l, p)?.clone(), g)?;
                    }
                }
                self.in_time()?;
                choose(&pick(&l, p)?.clone())?;
                nap(250);
                return Ok(json!({}));
            }
            l = self.inner(&x, g)?;
            if l.is_empty() {
                return no(&format!("{} showed nothing in the background: take_over can do it", clip(p, 60)));
            }
        }
        Ok(json!({"list": lines(&l, &format!("{} > ", path.join(" > ")))}))
    }
    /// A shortcut in the background is the menu command that shows it.
    pub(super) fn by_shortcut(&mut self, a: &Value, keys: &str, key: isize, w: HWND, app: &str) -> R<Value> {
        fn find(w: HWND, m: HMENU, keys: &str, way: &[String], deep: u32) -> Option<Vec<String>> {
            for x in classic(w, m) {
                let mut at = way.to_vec();
                at.push(plain(&x.text));
                if let (true, How::Classic(_, m, i)) = (x.more && deep < 3, &x.how) {
                    if let Some(f) = find(w, unsafe { GetSubMenu(*m, *i) }, keys, &at, deep + 1) {
                        return Some(f);
                    }
                } else if x.text.split('\t').nth(1).and_then(chord).as_deref() == Some(keys) {
                    return Some(at);
                }
            }
            None
        }
        let none = format!("{keys} does not work in the background here, and no menu shows it: press the button or menu item, or use take_over");
        let path = if let Some(m) = bar(w) { find(w, m, keys, &[], 0) } else {
            if front() == w {
                return no("the person is using that window right now: wait");
            }
            let tops = self.tops(w);
            if tops.is_empty() {
                return no(&none);
            }
            let g = Guard::new(self, w)?;
            let mut f = None;
            for t in tops.iter().filter(|t| !t.off && t.more) {
                let l = self.inner(t, &g)?;
                f = l.iter().find(|x| x.text.split('\t').nth(1).and_then(chord).as_deref() == Some(keys)).map(|x| vec![plain(&t.text), plain(&x.text)]);
                g.close();
                if f.is_some() {
                    break;
                }
            }
            f
        };
        let path = path.ok_or(none)?;
        self.way(a, &path, key, w, app)
    }
}
/// The classic menu bar of a window, when it has one with words in it.
fn bar(w: HWND) -> Option<HMENU> {
    Some(unsafe { GetMenu(w) }).filter(|m| !m.is_invalid() && classic(w, *m).iter().any(|e| !e.text.is_empty()))
}
fn wait(ms: u64, f: impl Fn() -> Vec<Entry>) -> Vec<Entry> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        let l = f();
        if !l.is_empty() || Instant::now() > end {
            return l;
        }
        nap(70);
    }
}
/// The open and save windows of any app. Folded up, the save window has no list of files, only its frame.
pub fn dialog(w: HWND) -> bool {
    !["CabinetWClass", "Progman", "WorkerW"].contains(&class_of(w).as_str()) && has_files(w)
}
fn has_files(w: HWND) -> bool {
    unsafe extern "system" fn each(c: HWND, l: LPARAM) -> BOOL {
        if ["SHELLDLL_DefView", "DUIViewWndClassName"].contains(&class_of(c).as_str()) {
            unsafe { *(l.0 as *mut bool) = true };
            return false.into();
        }
        true.into()
    }
    let mut f = false;
    unsafe {
        let _ = EnumChildWindows(Some(w), Some(each), LPARAM(&mut f as *mut _ as isize));
    }
    f
}
