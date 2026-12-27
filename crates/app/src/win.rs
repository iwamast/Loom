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

/// Whether things may move: "アニメーション効果" in the settings of Windows.
#[cfg(not(test))]
pub fn effects() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows::core::BOOL(1);
    let r = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    r.is_err() || on.as_bool()
}

#[cfg(test)]
thread_local! {
    pub static EFFECTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub fn effects() -> bool {
    EFFECTS.get()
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

/// Asks for files. Short cuts are taken themselves, not what they lead to.
/// Name and patterns.
pub const PROGRAMS: (&str, &str) = ("アプリとショートカット", "*.exe;*.lnk");

pub fn pick_files(hwnd: isize, title: &str, types: Option<(&str, &str)>) -> Vec<std::path::PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NODEREFERENCELINKS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::{HSTRING, PCWSTR};
    let ask = || -> windows::core::Result<Vec<std::path::PathBuf>> {
        let mut out = vec![];
        unsafe {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NODEREFERENCELINKS)?;
            d.SetTitle(&HSTRING::from(title))?;
            if let Some((name, spec)) = types {
                let (name, spec) = (HSTRING::from(name), HSTRING::from(spec));
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }])?;
            }
            d.Show(Some(HWND(hwnd as *mut _)))?;
            let all = d.GetResults()?;
            for i in 0..all.GetCount()? {
                let p = all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                out.extend(p.to_string().ok().map(Into::into));
                CoTaskMemFree(Some(p.0 as *const _));
            }
        }
        Ok(out)
    };
    // A thread of its own, since it runs a message loop and wants COM set up its way.
    std::thread::scope(|t| t.spawn(|| {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ask().unwrap_or_default()
    }).join().unwrap_or_default())
}

/// Asks for a folder, beginning at this one.
pub fn pick_folder(hwnd: isize, title: &str, at: &Path) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
    use windows::core::HSTRING;
    let ask = || -> windows::core::Result<std::path::PathBuf> {
        unsafe {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            d.SetTitle(&HSTRING::from(title))?;
            if let Ok(i) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(at.to_string_lossy().replace('/', "\\")), None) {
                d.SetFolder(&i)?;
            }
            d.Show(Some(HWND(hwnd as *mut _)))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let r = p.to_string().unwrap_or_default().into();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(r)
        }
    };
    std::thread::scope(|t| t.spawn(|| {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ask().ok()
    }).join().unwrap_or_default())
}

pub fn same_drive(a: &Path, b: &Path) -> bool {
    let d = |p: &Path| match p.components().next() {
        Some(Component::Prefix(p)) => p.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_lowercase(),
        _ => String::new(),
    };
    d(a) == d(b)
}
