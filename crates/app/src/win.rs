//! Small questions to Windows.
use std::path::{Component, Path};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};

/// Ctrl and Shift right now: a drag from another program does not tell.
pub fn drag_keys() -> (bool, bool) {
    let down = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
    (down(VK_CONTROL), down(VK_SHIFT))
}

pub fn to_screen(hwnd: isize, x: f32, y: f32) -> (i32, i32) {
    let mut p = POINT { x: x as i32, y: y as i32 };
    let _ = unsafe { ClientToScreen(HWND(hwnd as *mut _), &mut p) };
    (p.x, p.y)
}

/// Whether another program's window is on top at this place in our window.
pub fn covered(hwnd: isize, x: f32, y: f32) -> bool {
    let (x, y) = to_screen(hwnd, x, y);
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != HWND(hwnd as *mut _) }
}

pub fn same_drive(a: &Path, b: &Path) -> bool {
    let d = |p: &Path| match p.components().next() {
        Some(Component::Prefix(p)) => p.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_lowercase(),
        _ => String::new(),
    };
    d(a) == d(b)
}
