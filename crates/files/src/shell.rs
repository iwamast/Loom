//! Explorer's own context menu. It loads extensions of other programs, so it runs in this process.
use clio_files::MenuAsk;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFObject, BHID_SFUIObject, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, IContextMenu, IContextMenu2, IContextMenu3,
    IShellFolder, IShellItem, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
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
        let mut ids: Vec<*const ITEMIDLIST> = vec![];
        for p in &ask.paths {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(p.as_path()), None, &mut id, 0, None)?;
            ids.push(id);
        }
        let m = SHCreateShellItemArrayFromIDLists(&ids).and_then(|a| a.BindToHandler(None, &BHID_SFUIObject));
        ids.iter().for_each(|i| CoTaskMemFree(Some(*i as *const _)));
        m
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

unsafe fn show(ask: &MenuAsk, names: bool) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let app = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(window), hInstance: app.into(), lpszClassName: w!("ClioShellMenu"), ..Default::default() };
        RegisterClassW(&class);
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("ClioShellMenu"), w!("Cliotheca"), WS_POPUP, ask.x, ask.y, 0, 0, None, None, Some(app.into()), None)?;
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
            say("chosen");
            menu.InvokeCommand(&i as *const _ as *const CMINVOKECOMMANDINFO)?;
            // Windows such as "properties" live in this process: stay until they are closed.
            let mut quiet = Instant::now();
            while quiet.elapsed() < Duration::from_secs(5) {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                let mut others = Others(h, false);
                let _ = EnumWindows(Some(find_others), LPARAM(&mut others as *mut _ as isize));
                if others.1 {
                    quiet = Instant::now();
                }
                MsgWaitForMultipleObjects(None, false, 200, QS_ALLINPUT);
            }
        }
        MENU.set(None);
        let _ = DestroyMenu(popup);
        let _ = DestroyWindow(h);
    }
    Ok(())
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
