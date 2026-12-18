//! File Explorer: which folder a window shows, and one action on one entry of it. Never overwrites, always with undo.
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Variant::VARIANT;

use super::*;

fn took(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}
/// The shell's own object for that window; with tabs, the one in front.
fn browser_of(w: HWND) -> Option<IShellBrowser> {
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let mut l: Vec<IShellBrowser> = vec![];
        for i in 0..all.Count().ok()?.min(200) {
            let Ok(d) = all.Item(&VARIANT::from(i)) else { continue };
            if !d.cast::<IWebBrowserApp>().and_then(|b| b.HWND()).is_ok_and(|h| h.0 as isize == w.0 as isize) {
                continue;
            }
            if let Ok(b) = d.cast::<IServiceProvider>().and_then(|s| s.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)) {
                l.push(b);
            }
        }
        if l.len() < 2 {
            return l.pop();
        }
        let tab = FindWindowExW(Some(w), None, windows::core::w!("ShellTabWindowClass"), PCWSTR::null()).ok()?;
        l.into_iter().find(|b| b.GetWindow() == Ok(tab))
    }
}
/// What the window shows: "C:\x", or a name like "::{...}" for places without a path. None = the shell does not say.
pub fn place(w: HWND) -> Option<String> {
    unsafe {
        let f: IPersistFolder2 = browser_of(w)?.QueryActiveShellView().ok()?.cast::<IFolderView>().ok()?.GetFolder().ok()?;
        let id = f.GetCurFolder().ok()?;
        let s = SHGetNameFromIDList(id, SIGDN_DESKTOPABSOLUTEPARSING).ok().map(took);
        CoTaskMemFree(Some(id as *const _));
        s
    }
}
/// The real names of what is selected there, with the endings the window may hide. None = the shell does not say.
pub fn selected(w: HWND) -> Option<Vec<String>> {
    unsafe {
        let v = browser_of(w)?.QueryActiveShellView().ok()?.cast::<IFolderView>().ok()?;
        if v.ItemCount(SVGIO_SELECTION).ok()? == 0 {
            return Some(vec![]);
        }
        let l = v.Items::<IShellItemArray>(SVGIO_SELECTION).ok()?;
        let n = l.GetCount().ok()?;
        (0..n.min(200)).map(|i| {
            let x = l.GetItemAt(i).ok()?;
            let path = x.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).map(took).ok()?;
            let name = path.trim_end_matches('\\').rsplit('\\').next().unwrap_or("").to_string();
            // places without a path have no hidden ending
            if on_disk(&path) && !name.is_empty() { Some(name) } else { x.GetDisplayName(SIGDN_NORMALDISPLAY).map(took).ok() }
        }).collect()
    }
}
/// Windows opens it, on a thread of its own: it may wait for something the person is asked.
pub fn launch(file: String, dir: Option<String>, flags: u32) -> R<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let (f, d) = (wide(&file), dir.map(|d| wide(&d)));
        let mut x = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | flags, lpFile: PCWSTR(f.as_ptr()), lpDirectory: d.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())), nShow: SW_SHOWNOACTIVATE.0, ..Default::default() };
        let _ = tx.send(ShellExecuteExW(&mut x).map_err(|e| format!("Windows did not open it: {}", clip(&e.message(), 100))));
        CoUninitialize();
    });
    rx.recv_timeout(Duration::from_secs(7)).unwrap_or_else(|_| no("Windows is still opening it, or asks the person about it: call windows in a moment, and do not open it again"))
}
/// Without the mark for long paths: the shell does not read it.
fn short(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(x) = s.strip_prefix(r"\\?\UNC\") { format!(r"\\{x}") } else { s.strip_prefix(r"\\?\").unwrap_or(&s).to_string() }
}
/// The real folder behind a window, without links.
fn folder(w: HWND) -> R<PathBuf> {
    const WHY: &str = "that window shows no folder with files on the disk";
    if class_of(w) != "CabinetWClass" {
        return no("file works in a File Explorer window");
    }
    let p = place(w).filter(|p| on_disk(p)).ok_or(WHY)?;
    std::fs::canonicalize(p).ok().filter(|p| p.is_dir()).ok_or(WHY.into())
}
/// One entry right in that folder. The window may hide the ending: the real name comes back.
fn entry(dir: &Path, name: &str) -> R<(String, PathBuf, bool, bool)> {
    let low = name.to_lowercase();
    let names: Vec<String> = std::fs::read_dir(dir).map_err(|_| "that folder cannot be read".to_string())?.take(50_000).flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    let pick = |f: &dyn Fn(&str) -> bool| names.iter().filter(|n| f(n)).cloned().collect::<Vec<_>>();
    let mut l = pick(&|n| n == name);
    if l.is_empty() {
        l = pick(&|n| n.to_lowercase() == low);
    }
    if l.is_empty() {
        l = pick(&|n| n.rsplit_once('.').is_some_and(|(s, _)| s.to_lowercase() == low));
    }
    match l.len() {
        0 => return no(&format!("{} is not in that window", clip(name, 80))),
        1 => {}
        _ => return no(&format!("several items there are called {}: give the full name with its ending", clip(name, 80))),
    }
    let (n, p) = (l.remove(0), dir.to_path_buf());
    if !file_name(&n) {
        return no("that item has a name Windows reads in another way: the person does this one");
    }
    let p = p.join(&n);
    let m = std::fs::symlink_metadata(&p).map_err(|_| "that item is gone".to_string())?;
    let link = m.file_type().is_symlink();
    if !link && std::fs::canonicalize(&p).ok().and_then(|r| r.parent().map(|q| q == dir)) != Some(true) {
        return no("that item is not really in that folder");
    }
    Ok((n, p, !link && m.is_dir(), link))
}
/// Which file this really is: its disk, its number there, its size and when it was written. Another file with the same name has another one.
fn mark(p: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let f = wide(&p.to_string_lossy());
        let h = CreateFileW(PCWSTR(f.as_ptr()), FILE_READ_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, None).ok()?;
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        let r = GetFileInformationByHandle(h, &mut i);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(format!("{}:{}:{}:{}:{}:{}:{}", i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow, i.nFileSizeHigh, i.nFileSizeLow, i.ftLastWriteTime.dwHighDateTime, i.ftLastWriteTime.dwLowDateTime))
    }
}
enum Do {
    Rename(String),
    Move(PathBuf),
    Copy(PathBuf),
    Bin,
    Folder(String),
}
/// The shell's own file work, with undo. It needs a thread of its own kind.
fn work(path: &Path, what: Do) -> R<()> {
    let (path, (tx, rx)) = (short(path), mpsc::channel());
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = (|| -> windows::core::Result<bool> {
            let item = |p: &str| { let p = wide(p); SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(p.as_ptr()), None) };
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // without NOCONFIRMATION nothing is ever overwritten: if a file with that name appears in this very moment, Windows asks the person
            let quiet = FOF_ALLOWUNDO | FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD | FOFX_EARLYFAILURE;
            op.SetOperationFlags(if matches!(what, Do::Bin) { quiet | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE } else { quiet })?;
            let it = item(&path)?;
            match &what {
                Do::Rename(n) => op.RenameItem(&it, PCWSTR(wide(n).as_ptr()), None)?,
                Do::Move(to) => op.MoveItem(&it, &item(&short(to))?, PCWSTR::null(), None)?,
                Do::Copy(to) => op.CopyItem(&it, &item(&short(to))?, PCWSTR::null(), None)?,
                Do::Bin => op.DeleteItem(&it, None)?,
                Do::Folder(n) => op.NewItem(&it, 0x10, PCWSTR(wide(n).as_ptr()), PCWSTR::null(), None)?,
            }
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        })();
        CoUninitialize();
        let _ = tx.send(r);
    });
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => no("Windows stopped it: nothing was done"),
        Ok(Err(e)) => no(&format!("Windows did not do it: {}", clip(&e.message(), 120))),
        Err(_) => no("Windows is still working on it, or asks the person about it: look at the folder in a moment"),
    }
}
/// The programs Windows would open such a file with.
fn openers(ext: &str) -> Vec<String> {
    let e = wide(&format!(".{ext}"));
    [ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE].into_iter().filter_map(|k| unsafe {
        let (mut b, mut n) = ([0u16; 600], 600u32);
        AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, k, PCWSTR(e.as_ptr()), PCWSTR::null(), Some(PWSTR(b.as_mut_ptr())), &mut n).is_ok().then(|| String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])).filter(|s| !s.is_empty())
    }).collect()
}

impl Hands {
    pub(super) fn file(&mut self, a: &Value, key: isize, w: HWND, app: &str) -> R<Value> {
        if base(app) != "explorer" {
            return no("file works in a File Explorer window");
        }
        let (act, name, to) = (a["act"].as_str().unwrap_or(""), a["name"].as_str().unwrap_or(""), a["to"].as_str().unwrap_or(""));
        let dir = folder(w)?;
        if !file_name(name) || ["rename", "move", "copy"].contains(&act) && !file_name(to) {
            return no("give the name of one file or folder, not a path");
        }
        let ask = |words: String, must: bool, always: bool| Ask { words, must, always, whole: true, ..Default::default() };
        let here = dir.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| short(&dir));
        let safe = |p: &Path| protected(&p.to_string_lossy());
        let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
        if act == "folder" {
            let p = dir.join(name);
            if there(&p) {
                return no(&format!("there is already something called {}", clip(name, 80)));
            }
            if let Some(h) = self.gate(a, key, app, None, ask(format!("make the folder {name} in {}", short(&dir)), false, safe(&p)))? {
                return Ok(h);
            }
            work(&dir, Do::Folder(name.into()))?;
            return if p.is_dir() { Ok(json!({"note": format!("made the folder {}", clip(name, 80))})) } else { no("the folder is not there: look again") };
        }
        let (n, p, is_dir, link) = entry(&dir, name)?;
        let mark = mark(&p).ok_or("that item cannot be read: look again")?;
        let ask = |words: String, must: bool, always: bool| Ask { mark: mark.clone(), ..ask(words, must, always) };
        let ext = n.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
        match act {
            "open" if is_dir => {
                if let Some(h) = self.gate(a, key, app, None, ask(format!("open the folder {n} in the folder \"{here}\""), false, false))? {
                    return Ok(h);
                }
                unsafe {
                    let s = wide(&short(&p));
                    let mut id = std::ptr::null_mut();
                    SHParseDisplayName(PCWSTR(s.as_ptr()), None, &mut id, 0, None).map_err(|_| "that folder cannot be opened".to_string())?;
                    let r = browser_of(w).map(|b| b.BrowseObject(id, SBSP_SAMEBROWSER | SBSP_ABSOLUTE));
                    CoTaskMemFree(Some(id as *const _));
                    if !matches!(r, Some(Ok(()))) {
                        return no("that window does not go to another folder in the background: select it and use take_over, or ask the person");
                    }
                }
                self.seen.remove(&key);
                let end = Instant::now() + Duration::from_secs(3);
                while folder(w).ok().as_deref() != Some(p.as_path()) {
                    if Instant::now() > end {
                        return no("the window did not go to that folder: look again");
                    }
                    nap(80);
                }
                Ok(json!({"note": "that window shows the folder now"}))
            }
            "open" => {
                if link || ["lnk", "url", "website", "appref-ms", "library-ms", "search-ms", "searchconnector-ms"].contains(&ext.as_str()) {
                    return no("that is a link to something else: open the file itself");
                }
                if changes_computer(&n) {
                    return no("that changes the settings of the computer: only the person opens it");
                }
                let program = ["exe", "com", "scr", "pif"].contains(&ext.as_str());
                let by = if program { vec![short(&p)] } else if ["bat", "cmd"].contains(&ext.as_str()) { vec![r"C:\Windows\System32\cmd.exe".to_string()] } else { openers(&ext) };
                let fits = |id: &String| self.may(id) || self.allowed.iter().any(|x| !never(id) && called(x).ends_with(&called(id)) && x.contains('!') && !self.strong(id));
                let Some(with) = by.iter().find(|id| fits(id)).filter(|_| !by.iter().any(|id| never(id) || settings(id))).cloned() else {
                    return no(&format!("it opens in {}, which the person did not choose", by.last().map(|x| called(x)).unwrap_or("a program that is not known".into())));
                };
                let words = if program { format!("start the program {n} from the folder \"{here}\"") } else { format!("open {n} from the folder \"{here}\" in {}", called(&with)) };
                if let Some(h) = self.gate(a, key, app, None, ask(words, false, program || !document(&n)))? {
                    return Ok(h);
                }
                let known: HashSet<isize> = every_window().into_iter().map(|x| x.0 as isize).collect();
                guard_front(move |f| !known.contains(&(f.0 as isize)), front(), 10);
                launch(short(&p), Some(short(&dir)), 0)?;
                nap(700);
                Ok(json!({"note": "it was opened: call windows in a moment"}))
            }
            "rename" => {
                // the window hid the ending, and the new name has none: the ending stays
                let to = if !is_dir && !ext.is_empty() && !name.to_lowercase().ends_with(&format!(".{ext}")) && !to.to_lowercase().ends_with(&format!(".{ext}")) { format!("{to}.{ext}") } else { to.to_string() };
                let q = dir.join(&to);
                if !file_name(&to) || there(&q) && to.to_lowercase() != n.to_lowercase() {
                    return no(&format!("there is already something called {}", clip(&to, 80)));
                }
                let kind = |x: &str| x.rsplit_once('.').map(|y| y.1.to_lowercase()).unwrap_or_default();
                if let Some(h) = self.gate(a, key, app, None, ask(format!("rename {n} to {to} in the folder \"{here}\""), false, safe(&p) || safe(&q) || !is_dir && kind(&to) != ext && !document(&to)))? {
                    return Ok(h);
                }
                work(&p, Do::Rename(to.clone()))?;
                if there(&q) && (!there(&p) || to.to_lowercase() == n.to_lowercase()) { Ok(json!({"note": "renamed"})) } else { no("the new name is not there: look again") }
            }
            "bin" => {
                let root = wide(&short(&p.ancestors().last().unwrap_or(&p).to_path_buf()));
                let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
                if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) != 3 || SHQueryRecycleBinW(PCWSTR(root.as_ptr()), &mut q).is_err() } {
                    return no("that disk has no Recycle Bin: it would be gone for good, so only the person does it");
                }
                if let Some(h) = self.gate(a, key, app, None, ask(format!("move {n} to the bin, from the folder \"{here}\""), true, safe(&p)))? {
                    return Ok(h);
                }
                work(&p, Do::Bin)?;
                if there(&p) { no("it is still there: look again") } else { Ok(json!({"note": "it is in the bin"})) }
            }
            "move" | "copy" => {
                let other = to.strip_prefix('w').and_then(|x| x.parse::<isize>().ok()).map(|k| self.window(k)).transpose()?;
                let goal = match other {
                    Some((v, _)) => folder(v)?,
                    None => {
                        let (_, g, d, l) = entry(&dir, to)?;
                        if l || !d {
                            return no(&format!("{} is not a folder in that window (a link to one does not count)", clip(to, 80)));
                        }
                        std::fs::canonicalize(g).map_err(|_| "that folder is gone".to_string())?
                    }
                };
                if link {
                    return no("that is a link to something else: the person moves or copies it");
                }
                if goal == dir {
                    return no("it is in that folder already");
                }
                if goal.starts_with(&p) {
                    return no("a folder cannot go into itself");
                }
                let q = goal.join(&n);
                if there(&q) {
                    return no(&format!("there is already something called {} there: nothing is overwritten", clip(&n, 80)));
                }
                if let Some(h) = self.gate(a, key, app, None, ask(format!("{act} {n} from the folder \"{here}\" to {}", short(&goal)), false, safe(&q) || act == "move" && safe(&p)))? {
                    return Ok(h);
                }
                work(&p, if act == "move" { Do::Move(goal) } else { Do::Copy(goal) })?;
                if there(&q) && (act == "copy" || !there(&p)) { Ok(json!({"note": if act == "move" { "moved" } else { "copied" }})) } else { no("it is not there: look at both folders") }
            }
            _ => no("act is open, rename, move, copy, bin or folder"),
        }
    }
}
