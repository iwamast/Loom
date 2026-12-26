//! Explorer's own context menu. It loads extensions of other programs, so it runs in this process.
use clio_files::{MenuAsk, REPLY, WinAsk, WinRow, WinSay};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFObject, BHID_SFUIObject, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, IContextMenu, IContextMenu2, IContextMenu3,
    GCS_VERBW, IShellFolder, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHMultiFileProperties, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCSTR, PCWSTR, Result, w};

thread_local!(static MENU: RefCell<Option<IContextMenu>> = const { RefCell::new(None) });

/// Sub-menus such as "send to" are filled in and drawn by the menu itself, through these messages.
unsafe extern "system" fn window(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        if let Some(m) = MENU.with_borrow(|m| m.clone()) {
            unsafe {
                if let Ok(m) = m.cast::<IContextMenu3>() {
                    let mut r = LRESULT(0);
                    if m.HandleMenuMsg2(msg, wp, lp, Some(&mut r)).is_ok() {
                        return r;
                    }
                } else if let Ok(m) = m.cast::<IContextMenu2>() {
                    if m.HandleMenuMsg(msg, wp, lp).is_ok() {
                        return LRESULT(if msg == WM_INITMENUPOPUP { 0 } else { 1 });
                    }
                }
            }
        }
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

fn say(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes()).and_then(|()| o.write_all(b"\n")).and_then(|()| o.flush());
}

pub fn run(names: bool) {
    let mut s = String::new();
    let ask = std::io::stdin().read_to_string(&mut s).ok().and_then(|_| serde_json::from_str::<MenuAsk>(&s).ok());
    let Some(ask) = ask else { std::process::exit(2) };
    if let Err(e) = unsafe { show(&ask, names) } {
        say(&format!("error {}", e.message()));
        std::process::exit(1);
    }
}

unsafe fn menu_for(ask: &MenuAsk, owner: HWND) -> Result<IContextMenu> {
    unsafe {
        if ask.paths.is_empty() {
            // The empty area of a folder.
            let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(ask.folder.as_path()), None::<&IBindCtx>)?;
            let f: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
            return f.CreateViewObject(owner);
        }
        with_items(&ask.paths, |a| a.BindToHandler(None, &BHID_SFUIObject))
    }
}

unsafe fn with_items<T>(paths: &[std::path::PathBuf], f: impl FnOnce(IShellItemArray) -> Result<T>) -> Result<T> {
    unsafe {
        let mut ids: Vec<*const ITEMIDLIST> = vec![];
        for p in paths {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(p.as_path()), None, &mut id, 0, None)?;
            ids.push(id);
        }
        let r = SHCreateShellItemArrayFromIDLists(&ids).and_then(f);
        ids.iter().for_each(|i| CoTaskMemFree(Some(*i as *const _)));
        r
    }
}

unsafe fn names_in(m: HMENU, deep: usize) {
    unsafe {
        for i in 0..GetMenuItemCount(Some(m)) {
            let mut b = [0u16; 200];
            let n = GetMenuStringW(m, i as u32, Some(&mut b), MF_BYPOSITION);
            say(&format!("{}{}", "  ".repeat(deep), String::from_utf16_lossy(&b[..n as usize])));
        }
    }
}

/// The window that the extensions belong to. It has no size and is not seen.
unsafe fn owner(ask: &MenuAsk) -> Result<HWND> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let app = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(window), hInstance: app.into(), lpszClassName: w!("ClioShellMenu"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOOLWINDOW, w!("ClioShellMenu"), w!("Cliotheca"), WS_POPUP, ask.x, ask.y, 0, 0, None, None, Some(app.into()), None)
    }
}

unsafe fn show(ask: &MenuAsk, names: bool) -> Result<()> {
    unsafe {
        let h = owner(ask)?;
        let menu = menu_for(ask, h)?;
        let popup = CreatePopupMenu()?;
        let how = CMF_NORMAL | if ask.more { CMF_EXTENDEDVERBS } else { 0 };
        menu.QueryContextMenu(popup, 0, 1, 0x7fff, how).ok()?;
        if names {
            names_in(popup, 0);
            return Ok(());
        }
        MENU.set(Some(menu.clone()));
        // A window without size, in front: or the menu would not close when the user clicks elsewhere.
        let _ = ShowWindow(h, SW_SHOWNA);
        let _ = SetForegroundWindow(h);
        say("shown");
        let id = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, ask.x, ask.y, h, None).0;
        let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        if id > 0 {
            say("chosen");
            invoke(&menu, h, id as u32, ask)?;
            stay(h);
        }
        MENU.set(None);
        let _ = DestroyMenu(popup);
        let _ = DestroyWindow(h);
    }
    Ok(())
}

/// `id` as in the menu, which counts from 1.
unsafe fn invoke(menu: &IContextMenu, h: HWND, id: u32, ask: &MenuAsk) -> Result<()> {
    unsafe {
        let verb = (id - 1) as usize;
        let folder = HSTRING::from(ask.folder.as_path());
        let i = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: 0x4000 /* unicode */ | CMIC_MASK_PTINVOKE,
            hwnd: h,
            lpVerb: PCSTR(verb as *const u8),
            lpVerbW: PCWSTR(verb as *const u16),
            lpDirectoryW: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: POINT { x: ask.x, y: ask.y },
            ..Default::default()
        };
        menu.InvokeCommand(&i as *const _ as *const CMINVOKECOMMANDINFO)
    }
}

unsafe fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// Windows such as "properties" live in this process: stay until they are closed.
unsafe fn stay(h: HWND) {
    unsafe {
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_secs(5) {
            pump();
            let mut others = Others(h, false);
            let _ = EnumWindows(Some(find_others), LPARAM(&mut others as *mut _ as isize));
            if others.1 {
                quiet = Instant::now();
            }
            MsgWaitForMultipleObjects(None, false, 200, QS_ALLINPUT);
        }
    }
}

// ---- the same menu, as a list for our own ----

fn reply(r: &WinSay) {
    say(&format!("{REPLY}{}", serde_json::to_string(r).unwrap()));
}

/// Without the letters to press, `(&O)` or `&`, and what comes after a tab.
fn clean(s: &str) -> String {
    let s: Vec<char> = s.split('\t').next().unwrap_or("").chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{feff}')).collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < s.len() {
        match s[i..] {
            ['(', '&', _, ')', ..] => i += 4,
            ['&', '&', ..] => {
                out.push('&');
                i += 2;
            }
            ['&', ..] => i += 1,
            _ => {
                out.push(s[i]);
                i += 1;
            }
        }
    }
    out.trim().into()
}

struct Listed {
    menu: IContextMenu,
    popup: HMENU,
    filled: HashSet<isize>,
}

impl Listed {
    /// The menu these places lead to, filled in on the way as if it was opened.
    unsafe fn at(&mut self, at: &[usize]) -> Option<HMENU> {
        unsafe {
            let mut m = self.popup;
            for i in at {
                let s = GetSubMenu(m, *i as i32);
                if s.is_invalid() {
                    return None;
                }
                if self.filled.insert(s.0 as isize) {
                    window(HWND::default(), WM_INITMENUPOPUP, WPARAM(s.0 as usize), LPARAM(*i as isize));
                }
                m = s;
            }
            Some(m)
        }
    }

    unsafe fn rows(&self, m: HMENU) -> Vec<WinRow> {
        unsafe {
            (0..GetMenuItemCount(Some(m)).max(0)).map(|i| {
                let mut b = [0u16; 260];
                let n = GetMenuStringW(m, i as u32, Some(&mut b), MF_BYPOSITION).max(0);
                let sub = !GetSubMenu(m, i).is_invalid();
                let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_STATE, ..Default::default() };
                let _ = GetMenuItemInfoW(m, i as u32, true, &mut info);
                let line = info.fType.contains(MFT_SEPARATOR);
                let id = GetMenuItemID(m, i);
                let mut verb = String::new();
                if !sub && !line && (1..0x8000).contains(&id) {
                    let mut v = [0u16; 260];
                    if self.menu.GetCommandString((id - 1) as usize, GCS_VERBW, None, windows::core::PSTR(v.as_mut_ptr() as *mut u8), 259).is_ok() {
                        verb = String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(0)]);
                    }
                }
                WinRow { name: clean(&String::from_utf16_lossy(&b[..n as usize])), verb, off: info.fState.contains(MFS_DISABLED), tick: info.fState.contains(MFS_CHECKED), sub, line }
            }).collect()
        }
    }

    /// Where an entry is now that was seen before.
    unsafe fn find(&mut self, verb: &str, names: &[String]) -> Option<Vec<usize>> {
        unsafe {
            let mut at = vec![];
            let (last, above) = names.split_last()?;
            for n in above {
                let m = self.at(&at)?;
                at.push(self.rows(m).iter().position(|r| r.sub && r.name == *n)?);
            }
            let m = self.at(&at)?;
            at.push(which(&self.rows(m), verb, last)?);
            Some(at)
        }
    }
}

/// By word and name. If one of them has changed, by the other, unless several have it: some programs use one word for all they bring.
fn which(rows: &[WinRow], verb: &str, name: &str) -> Option<usize> {
    let only = |f: &dyn Fn(&WinRow) -> bool| {
        let mut v = rows.iter().enumerate().filter(|(_, r)| !r.sub && !r.line && f(r));
        v.next().filter(|_| v.next().is_none()).map(|x| x.0)
    };
    rows.iter().position(|r| !r.sub && r.verb == verb && r.name == name).or_else(|| only(&|r| !verb.is_empty() && r.verb == verb)).or_else(|| only(&|r| r.name == name))
}

pub fn list() {
    let (tx, rx) = mpsc::channel();
    let me = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(std::io::Result::ok) {
            let _ = tx.send(l);
            let _ = unsafe { PostThreadMessageW(me, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    });
    let Some(ask) = rx.recv().ok().and_then(|l| serde_json::from_str::<MenuAsk>(&l).ok()) else { std::process::exit(2) };
    if let Err(e) = unsafe { answer(&ask, &rx) } {
        reply(&WinSay::Error(e.message()));
        std::process::exit(1);
    }
    // Without waiting for what the extensions have started.
    std::process::exit(0);
}

unsafe fn answer(ask: &MenuAsk, rx: &mpsc::Receiver<String>) -> Result<()> {
    unsafe {
        let h = owner(ask)?;
        let menu = menu_for(ask, h)?;
        let popup = CreatePopupMenu()?;
        menu.QueryContextMenu(popup, 0, 1, 0x7fff, CMF_NORMAL | if ask.more { CMF_EXTENDEDVERBS } else { 0 }).ok()?;
        MENU.set(Some(menu.clone()));
        let mut l = Listed { menu, popup, filled: HashSet::new() };
        loop {
            pump();
            let run = match rx.try_recv().map(|l| serde_json::from_str::<WinAsk>(&l)) {
                Ok(Ok(WinAsk::Open(at))) => {
                    let rows = l.at(&at).map_or(vec![], |m| l.rows(m));
                    reply(&WinSay::Rows(at, rows));
                    continue;
                }
                Ok(Ok(WinAsk::Run(at))) => Some(at),
                Ok(Ok(WinAsk::Find(verb, names))) => l.find(&verb, &names),
                Ok(Err(_)) => continue,
                Err(mpsc::TryRecvError::Empty) => {
                    MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            };
            let id = run.as_deref().and_then(|at| at.split_last()).and_then(|(i, above)| Some(GetMenuItemID(l.at(above)?, *i as i32))).filter(|id| (1..0x8000).contains(id));
            let Some(id) = id else {
                reply(&WinSay::Error("この対象では使えない項目です".into()));
                return Ok(());
            };
            let _ = ShowWindow(h, SW_SHOWNA);
            let _ = SetForegroundWindow(h);
            reply(&WinSay::Chosen);
            invoke(&l.menu, h, id, ask)?;
            stay(h);
            return Ok(());
        }
    }
}

/// The window of Explorer about these files and folders.
pub fn properties() {
    let mut s = String::new();
    let ask = std::io::stdin().read_to_string(&mut s).ok().and_then(|_| serde_json::from_str::<MenuAsk>(&s).ok());
    let Some(ask) = ask else { std::process::exit(2) };
    let r = unsafe {
        owner(&ask).and_then(|h| {
            let v: Vec<_> = if ask.paths.is_empty() { vec![ask.folder.clone()] } else { ask.paths.clone() };
            let d: IDataObject = with_items(&v, |a| a.BindToHandler(None, &BHID_DataObject))?;
            let _ = SetForegroundWindow(h);
            SHMultiFileProperties(&d, 0)?;
            Ok((h, d))
        })
    };
    match r {
        Ok((h, _keep)) => {
            say("shown");
            unsafe { stay(h) };
        }
        Err(e) => {
            say(&format!("error {}", e.message()));
            std::process::exit(1);
        }
    }
}

struct Others(HWND, bool);

unsafe extern "system" fn find_others(h: HWND, p: LPARAM) -> BOOL {
    unsafe {
        let o = &mut *(p.0 as *mut Others);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        o.1 |= pid == GetCurrentProcessId() && h != o.0 && IsWindowVisible(h).as_bool();
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_without_letters_to_press() {
        assert_eq!(clean("開く(&O)\tEnter"), "開く");
        assert_eq!(clean("Open Git Ba&sh here"), "Open Git Bash here");
        assert_eq!(clean("A && B(&X)..."), "A & B...");
        assert_eq!(clean("右に回転\u{200b}\u{200b}(&T)"), "右に回転");
    }

    #[test]
    fn entries_are_found_again() {
        let r = |name: &str, verb: &str| WinRow { name: name.into(), verb: verb.into(), ..Default::default() };
        let v = [r("GIF", "x"), r("BMP", "x"), r("Git", "git_shell"), WinRow { sub: true, ..r("More", "") }, r("P", ""), r("P", "")];
        assert_eq!(which(&v, "x", "BMP"), Some(1));
        // In another language, or with a new word.
        assert_eq!((which(&v, "git_shell", "Bash"), which(&v, "new", "Git")), (Some(2), Some(2)));
        assert_eq!((which(&v, "x", "PNG"), which(&v, "", "More"), which(&v, "", "P")), (None, None, Some(4)));
    }
}
