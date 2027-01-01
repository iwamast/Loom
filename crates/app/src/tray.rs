//! The icon beside the clock, and how another start of Loom finds the one that waits without a window.
use crate::log;
use futures::channel::mpsc::UnboundedSender;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// What the user wants of it.
#[derive(Debug, PartialEq)]
pub enum Wish {
    /// The window, and the project in this folder.
    Show(Option<PathBuf>),
    Quit,
    /// No wish: the icon is gone for good.
    Lost,
}

const CLASS: PCWSTR = w!("LoomWaits");
const ICON: u32 = WM_APP + 1;
const NAME: u32 = WM_APP + 2;
const ID: u32 = 1;
/// Goes with each path that is handed over.
const PATH: usize = 0x4c6f6f6d;
const OPEN: usize = 1;
const QUIT: usize = 2;
const AGAIN: usize = 1;
/// The taskbar may be slow to take an icon after it has started.
const TRIES: u32 = 20;

#[cfg(test)]
thread_local! {
    /// Set: there is no real icon. `Some(None)`: it can be made, and what it would say goes in here. Or else it cannot.
    pub static TESTED: std::cell::Cell<Option<Option<UnboundedSender<Wish>>>> = const { std::cell::Cell::new(None) };
}

/// Exists as long as the icon does.
pub struct Tray {
    hwnd: isize,
    tip: Arc<Mutex<String>>,
}

struct State {
    wishes: UnboundedSender<Wish>,
    tip: Arc<Mutex<String>>,
    icon: HICON,
    /// Sent by a new taskbar, which knows nothing of the old icons.
    fresh: u32,
    tries: u32,
}

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// The same only for the same program with the same data.
pub fn mark() -> String {
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).unwrap_or_default();
    let data = loom_catalog::config_dir().unwrap_or_default();
    format!("{}|{}", exe.display(), data.display()).to_lowercase()
}

impl Tray {
    /// Nothing if there is no icon: without one, a window that is hidden would be lost.
    pub fn new(tip: &str, wishes: UnboundedSender<Wish>) -> Option<Self> {
        let tip = Arc::new(Mutex::new(tip.to_string()));
        #[cfg(test)]
        {
            let r = TESTED.take()?;
            TESTED.set(Some(Some(wishes)));
            r.is_none().then_some(Self { hwnd: 0, tip })
        }
        #[cfg(not(test))]
        Self::start(tip, wishes)
    }

    #[cfg_attr(test, allow(dead_code))]
    fn start(tip: Arc<Mutex<String>>, wishes: UnboundedSender<Wish>) -> Option<Self> {
        let (tx, rx) = channel();
        let its = tip.clone();
        std::thread::Builder::new().name("tray".into()).spawn(move || run(its, wishes, tx)).ok()?;
        rx.recv_timeout(Duration::from_secs(5)).ok().flatten().map(|hwnd| Self { hwnd, tip })
    }

    /// Shown under the mouse.
    pub fn name(&self, tip: &str) {
        if std::mem::replace(&mut *self.tip.lock().unwrap(), tip.to_string()) != tip {
            let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as *mut _)), NAME, WPARAM(0), LPARAM(0)) };
        }
    }

    #[cfg(test)]
    pub fn named(&self) -> String {
        self.tip.lock().unwrap().clone()
    }

    /// With its mark it can be found by another start of Loom; without, that one opens a window of its own.
    pub fn answer_to(&self, mark: Option<&str>) {
        let title = wide(mark.unwrap_or_default());
        unsafe { SendMessageTimeoutW(HWND(self.hwnd as *mut _), WM_SETTEXT, WPARAM(0), LPARAM(title.as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Waits for it: the program may be about to end, and would leave the icon behind.
        unsafe { SendMessageTimeoutW(HWND(self.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None) };
    }
}

fn run(tip: Arc<Mutex<String>>, wishes: UnboundedSender<Wish>, made: Sender<Option<isize>>) {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class); // fails from the second time on
        let icon = draw(GetSystemMetrics(SM_CXSMICON).clamp(16, 64));
        let state = Box::into_raw(Box::new(State { wishes, tip, icon, fresh: RegisterWindowMessageW(w!("TaskbarCreated")), tries: 0 }));
        // No message-only window: those are not told about a new taskbar.
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None);
        if let Ok(hwnd) = hwnd {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let ok = add(hwnd, &*state);
            // Nobody waits for it any more if that took too long.
            if made.send(ok.then_some(hwnd.0 as isize)).is_ok() && ok {
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            } else {
                let _ = DestroyWindow(hwnd);
            }
        } else {
            let _ = made.send(None);
        }
        drop(Box::from_raw(state));
        let _ = DestroyIcon(icon);
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ID, ..Default::default() }
}

fn full(hwnd: HWND, s: &State) -> NOTIFYICONDATAW {
    let mut d = data(hwnd);
    (d.uFlags, d.uCallbackMessage, d.hIcon) = (NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP, ICON, s.icon);
    let tip: Vec<u16> = s.tip.lock().unwrap().encode_utf16().take(d.szTip.len() - 1).collect();
    d.szTip[..tip.len()].copy_from_slice(&tip);
    d
}

fn add(hwnd: HWND, s: &State) -> bool {
    let mut d = full(hwnd, s);
    unsafe {
        let ok = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        ok && Shell_NotifyIconW(NIM_SETVERSION, &d).as_bool()
    }
}

fn menu(hwnd: HWND, at: POINT) -> usize {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return 0 };
        let _ = AppendMenuW(m, MF_STRING, OPEN, w!("Loom を開く"));
        let _ = AppendMenuW(m, MF_STRING, QUIT, w!("Loom を終了"));
        let _ = SetMenuDefaultItem(m, OPEN as u32, 0);
        // Or else it stays when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        n.0 as usize
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
        if p.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        // Messages come in between while the menu is open, so nothing is borrowed for long.
        let wishes = (*p).wishes.clone();
        let wish = |w: Wish| wishes.unbounded_send(w).is_ok();
        match msg {
            ICON => match (lp.0 & 0xffff) as u32 {
                // The program in front may bring its window there; this thread is it for a moment.
                NIN_SELECT | NIN_KEYSELECT => drop(wish(Wish::Show(None))),
                WM_CONTEXTMENU => match menu(hwnd, POINT { x: (wp.0 & 0xffff) as i16 as i32, y: (wp.0 >> 16 & 0xffff) as i16 as i32 }) {
                    OPEN => drop(wish(Wish::Show(None))),
                    QUIT => drop(wish(Wish::Quit)),
                    _ => {}
                },
                _ => {}
            },
            WM_COPYDATA => {
                let d = &*(lp.0 as *const COPYDATASTRUCT);
                if d.dwData != PATH || d.cbData > 1 << 16 {
                    return LRESULT(0);
                }
                let path = match d.cbData / 2 {
                    0 => None,
                    n => Some(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(d.lpData as *const u16, n as usize)))),
                };
                return LRESULT(wish(Wish::Show(path)) as isize);
            }
            m if m == (*p).fresh || m == WM_TIMER => {
                let _ = KillTimer(Some(hwnd), AGAIN);
                (*p).tries = if m == WM_TIMER { (*p).tries + 1 } else { 0 };
                // Also said when only the size of the screen's text has changed, with the icon still there.
                let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
                if !add(hwnd, &*p) {
                    if (*p).tries < TRIES {
                        SetTimer(Some(hwnd), AGAIN, 500, None);
                    } else {
                        log(|| "no icon any more".into());
                        wish(Wish::Lost);
                    }
                }
            }
            NAME => drop(Shell_NotifyIconW(NIM_MODIFY, &full(hwnd, &*p))),
            WM_CLOSE => drop(DestroyWindow(hwnd)),
            WM_DESTROY => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// Asks the Loom that waits to take over. False if there is none, or it does not answer.
pub fn hand_over(mark: &str, folder: Option<&Path>) -> bool {
    let title = wide(mark);
    let Ok(hwnd) = (unsafe { FindWindowW(CLASS, PCWSTR(title.as_ptr())) }) else { return false };
    let path: Vec<u16> = folder.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.into()).as_os_str().encode_wide().collect()).unwrap_or_default();
    let d = COPYDATASTRUCT { dwData: PATH, cbData: (path.len() * 2) as u32, lpData: path.as_ptr() as *mut _ };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Only the program that the user has just started can let another one come to the front.
        let _ = AllowSetForegroundWindow(pid);
        let mut answer = 0;
        SendMessageTimeoutW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut answer)).0 != 0 && answer == 1
    }
}

/// Threads across each other, as on a loom. The lines of the logo in the title bar are too thin for this size.
fn pixels(n: i32) -> Vec<u32> {
    let (ground, warp, weft) = (0xff2b_3440_u32, 0xffd8_dee6, 0xff7f_a6d6);
    let at = |v: i32| v * 16 / n;
    (0..n * n).map(|i| {
        let (x, y) = (at(i % n), at(i / n));
        let corner = (x == 0 || x == 15) && (y == 0 || y == 15);
        // Three threads each way, two wide, over and under in turns.
        let band = |v: i32| ((2..14).contains(&v) && (v - 2) % 4 < 3).then_some((v - 2) / 4);
        match (band(x), band(y)) {
            _ if corner => 0,
            (Some(a), Some(b)) => if (a + b) % 2 == 0 { warp } else { weft },
            (Some(_), None) if (1..15).contains(&y) => warp,
            (None, Some(_)) if (1..15).contains(&x) => weft,
            _ => ground,
        }
    }).collect()
}

fn draw(n: i32) -> HICON {
    let px = pixels(n);
    unsafe {
        let color = CreateBitmap(n, n, 1, 32, Some(px.as_ptr() as *const _));
        let none = vec![0u8; (n as usize).div_ceil(16) * 2 * n as usize];
        let mask = CreateBitmap(n, n, 1, 1, Some(none.as_ptr() as *const _));
        let icon = CreateIconIndirect(&ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color }).unwrap_or_default();
        let _ = (DeleteObject(color.into()), DeleteObject(mask.into()));
        icon
    }
}
