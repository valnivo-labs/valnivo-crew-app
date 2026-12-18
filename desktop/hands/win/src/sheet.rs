//! Cells of a spreadsheet window, through the programs' own automation. Only the program that shows that window, only the sheet in front.
use windows::core::{w, GUID};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::VARIANT;

use super::*;

type Out = windows::core::Result<VARIANT>;
/// First in the person's own language, then in English: an Excel without that language pack knows only the second.
fn call(d: &IDispatch, name: &str, how: DISPATCH_FLAGS, mut args: Vec<VARIANT>) -> Out {
    args.reverse();
    call_in(0x400, d, name, how, &mut args).or_else(|e| if e.code().0 as u32 >> 16 == 0x8001 { Err(e) } else { call_in(0x409, d, name, how, &mut args) }) // 0x8001: busy, or given up: not a second time
}
fn call_in(lang: u32, d: &IDispatch, name: &str, how: DISPATCH_FLAGS, args: &mut [VARIANT]) -> Out {
    unsafe {
        let n = wide(name);
        let (p, mut id, mut put) = (PCWSTR(n.as_ptr()), 0, DISPID_PROPERTYPUT);
        d.GetIDsOfNames(&GUID::zeroed(), &p, 1, lang, &mut id)?;
        let set = how == DISPATCH_PROPERTYPUT;
        let a = DISPPARAMS { rgvarg: args.as_mut_ptr(), rgdispidNamedArgs: if set { &mut put } else { std::ptr::null_mut() }, cArgs: args.len() as u32, cNamedArgs: set as u32 };
        let mut out = VARIANT::default();
        d.Invoke(id, &GUID::zeroed(), lang, how, &a, Some(&mut out), None, None)?;
        Ok(out)
    }
}
fn get(d: &IDispatch, name: &str, args: Vec<VARIANT>) -> Out {
    call(d, name, DISPATCH_PROPERTYGET | DISPATCH_METHOD, args)
}
fn part(d: &IDispatch, name: &str, args: Vec<VARIANT>) -> windows::core::Result<IDispatch> {
    IDispatch::try_from(&get(d, name, args)?)
}
fn text(v: &VARIANT) -> String {
    BSTR::try_from(v).map(|b| b.to_string()).unwrap_or_default()
}

type Cells = Vec<Vec<String>>;
/// The program answers on a thread of its own: while it shows a question, a call into it would wait for ever.
pub fn cells(w: HWND, app: &str, at: (u32, u32, u32, u32), values: Option<Cells>, most: Duration) -> R<Cells> {
    let (w, app, writes) = (w.0 as isize, app.to_string(), values.is_some());
    let (over, (tx, rx), (told, id)) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), mpsc::channel(), mpsc::channel());
    let late = over.clone();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = CoEnableCallCancellation(None);
        let _ = told.send(GetCurrentThreadId());
        let in_time = || if late.load(Ordering::Relaxed) { no(SLOW) } else if !desktop_free() { no(LOCKED) } else { Ok(()) };
        let _ = tx.send(work(HWND(w as *mut _), &app, at, values.as_deref(), &in_time));
    });
    rx.recv_timeout(most).unwrap_or_else(|_| {
        over.store(true, Ordering::Relaxed); // nothing more is written, whenever it wakes up
        if let Ok(id) = id.try_recv() {
            let _ = unsafe { CoCancelCall(id, 0) };
        }
        no(if writes { "that program does not answer: it may show a question. Look at its windows, and read the cells before you write again" } else { "that program does not answer: it may show a question. Look at its windows" })
    })
}
/// Column, row, then how many: 1-based. Writes `values` when there are some, and answers with what the cells show.
fn work(w: HWND, app: &str, at: (u32, u32, u32, u32), values: Option<&[Vec<String>]>, in_time: &dyn Fn() -> R<()>) -> R<Cells> {
    let (col, row, cols, rows) = at;
    let excel = base(app) == "excel";
    let sheet = if excel { excel_sheet(w)? } else { calc_sheet(w)? };
    let cell = |c: u32, r: u32| if excel { part(&sheet, "Range", vec![VARIANT::from(cell_name(c, r).as_str())]) } else { part(&sheet, "getCellByPosition", vec![VARIANT::from(c as i32 - 1), VARIANT::from(r as i32 - 1)]) };
    let mut done = 0;
    for (r, l) in values.into_iter().flatten().enumerate() {
        for (c, t) in l.iter().enumerate() {
            in_time()?;
            let v = VARIANT::from(t.as_str());
            let name = cell_name(col + c as u32, row + r as u32);
            cell(col + c as u32, row + r as u32)
                .and_then(|x| if excel { call(&x, "Formula", DISPATCH_PROPERTYPUT, vec![v]) } else { get(&x, "setFormula", vec![v]) })
                .map_err(|_| format!("{name} did not take the text (a protected sheet, or the person is editing a cell right now); {done} cells before it are written"))?;
            done += 1;
        }
    }
    (0..rows).map(|r| (0..cols).map(|c| {
        in_time()?;
        let x = cell(col + c, row + r).and_then(|x| get(&x, if excel { "Text" } else { "getString" }, vec![])).map_err(|_| format!("{} cannot be read right now", cell_name(col + c, row + r)))?;
        Ok(text(&x))
    }).collect()).collect()
}

/// The window of a workbook answers for itself: no new Excel is ever started.
fn excel_sheet(w: HWND) -> R<IDispatch> {
    unsafe extern "system" fn each(c: HWND, l: LPARAM) -> BOOL {
        if class_of(c) == "EXCEL7" && unsafe { IsWindowVisible(c) }.as_bool() {
            unsafe { *(l.0 as *mut isize) = c.0 as isize };
            return false.into();
        }
        true.into()
    }
    const WHY: &str = "that window shows no sheet that can be used (the person may be editing a cell, or it is in protected view)";
    unsafe {
        let mut h = 0isize;
        let _ = EnumChildWindows(Some(w), Some(each), LPARAM(&mut h as *mut _ as isize));
        if h == 0 {
            return no(WHY);
        }
        let mut p = std::ptr::null_mut();
        AccessibleObjectFromWindow(HWND(h as *mut _), OBJID_NATIVEOM.0 as u32, &IDispatch::IID, &mut p).map_err(|_| WHY.to_string())?;
        let win = IDispatch::from_raw(p);
        let s = part(&win, "ActiveSheet", vec![]).map_err(|_| WHY.to_string())?;
        // -4167 is a plain sheet: not a chart, and not an old macro sheet, whose cells are commands
        if !get(&s, "Type", vec![]).ok().and_then(|v| i32::try_from(&v).ok()).is_some_and(|t| t == -4167) {
            return no("the sheet in front is not a plain sheet with cells");
        }
        Ok(s)
    }
}
/// LibreOffice: the open document whose window has exactly this title.
fn calc_sheet(w: HWND) -> R<IDispatch> {
    const WHY: &str = "LibreOffice does not let its cells be reached here: use press, type or take_over";
    let t = title(w);
    let r = (|| -> windows::core::Result<(u32, Vec<IDispatch>)> {
        unsafe {
            // the LibreOffice that runs answers; it was just seen running, because the window is one of its windows
            let id = CLSIDFromProgID(w!("com.sun.star.ServiceManager"))?;
            let sm: IDispatch = CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER)?;
            let desk = part(&sm, "createInstance", vec![VARIANT::from("com.sun.star.frame.Desktop")])?;
            let all = part(&part(&desk, "getComponents", vec![])?, "createEnumeration", vec![])?;
            let (mut n, mut hit) = (0, vec![]);
            while n < 60 && get(&all, "hasMoreElements", vec![]).and_then(|v| bool::try_from(&v))? {
                n += 1;
                let Ok(d) = part(&all, "nextElement", vec![]) else { continue };
                let Ok(c) = part(&d, "getCurrentController", vec![]) else { continue };
                let name = part(&c, "getFrame", vec![]).and_then(|f| get(&f, "getTitle", vec![])).map(|v| text(&v)).unwrap_or_default();
                if !name.is_empty() && name.trim() == t.trim() {
                    hit.push(c);
                }
            }
            Ok((n, hit))
        }
    })();
    match r {
        Ok((_, l)) if l.len() == 1 => part(&l[0], "getActiveSheet", vec![]).map_err(|_| "that LibreOffice window shows no spreadsheet".to_string()),
        Ok((_, l)) if l.len() > 1 => no("two LibreOffice windows have the same title: it is not clear which one is meant"),
        _ => no(WHY),
    }
}
