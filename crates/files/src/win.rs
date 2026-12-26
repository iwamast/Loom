//! Thin wrappers over Windows file calls, and errors in words people understand.
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_REQUEST_ABORTED, GetLastError, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{COPY_FILE_FAIL_IF_EXISTS, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::{BOOL, PCWSTR};

/// Null-terminated, and in the form that has no length limit.
pub fn wide(p: &Path) -> Vec<u16> {
    let s = p.as_os_str();
    let t = s.to_string_lossy();
    let mut v: Vec<u16> = vec![];
    if !t.starts_with(r"\\?\") && p.is_absolute() {
        if t.starts_with(r"\\") {
            v.extend(r"\\?\UNC".encode_utf16());
            v.extend(s.encode_wide().skip(1));
        } else {
            v.extend(r"\\?\".encode_utf16());
            v.extend(s.encode_wide());
        }
        // This form knows no forward slashes.
        v.iter_mut().filter(|c| **c == b'/' as u16).for_each(|c| *c = b'\\' as u16);
    } else {
        v.extend(s.encode_wide());
    }
    v.push(0);
    v
}

/// Windows refuses for a moment while a thumbnail or a virus check has the file open.
fn patiently(mut f: impl FnMut() -> Result<(), WIN32_ERROR>) -> Result<(), WIN32_ERROR> {
    for _ in 0..12 {
        match f() {
            Err(e) if [5, 32, 33].contains(&e.0) => std::thread::sleep(std::time::Duration::from_millis(50)),
            r => return r,
        }
    }
    f()
}

/// Within one drive. Fails when `to` exists.
pub fn move_file(from: &Path, to: &Path) -> Result<(), WIN32_ERROR> {
    let (a, b) = (wide(from), wide(to));
    patiently(|| unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)).map_err(|_| GetLastError()) })
}

/// Fails when `to` exists. `f` gets the bytes copied so far and returns false to stop, which removes the half-made copy.
pub fn copy_file(from: &Path, to: &Path, f: &mut dyn FnMut(u64) -> bool) -> Result<(), WIN32_ERROR> {
    unsafe extern "system" fn step(
        _: i64, done: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: windows::Win32::Foundation::HANDLE, _: windows::Win32::Foundation::HANDLE,
        data: *const core::ffi::c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        let f = unsafe { &mut *(data as *mut &mut dyn FnMut(u64) -> bool) };
        COPYPROGRESSROUTINE_PROGRESS(if f(done as u64) { 0 } else { 1 })
    }
    let (a, b) = (wide(from), wide(to));
    let mut f = f;
    let data = &mut f as *mut &mut dyn FnMut(u64) -> bool as *const core::ffi::c_void;
    let mut stop = BOOL(0);
    patiently(|| unsafe {
        CopyFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), Some(step), Some(data), Some(&mut stop), COPY_FILE_FAIL_IF_EXISTS).map_err(|_| GetLastError())
    })
}

pub fn stopped(e: WIN32_ERROR) -> bool {
    e == ERROR_REQUEST_ABORTED
}

pub fn why(e: WIN32_ERROR) -> String {
    why_code(e.0)
}

pub fn why_io(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(c) => why_code(c as u32),
        None => e.to_string(),
    }
}

fn why_code(c: u32) -> String {
    match c {
        2 | 3 => "見つかりません".into(),
        5 => "権限がないか、ほかのソフトが使用中です".into(),
        19 => "書き込みが禁止されています".into(),
        32 | 33 => "ほかのソフトが使用中です".into(),
        39 | 112 => "ディスクの空きが足りません".into(),
        80 | 183 => "同じ名前のものがあります".into(),
        123 => "使えない名前です".into(),
        206 => "名前またはパスが長すぎます".into(),
        _ => std::io::Error::from_raw_os_error(c as i32).to_string(),
    }
}

pub fn exists(p: &Path) -> bool {
    // Also true for a link whose target is gone.
    std::fs::symlink_metadata(p).is_ok()
}

/// Same path, ignoring upper and lower case as Windows does.
pub fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// `p` is `dir` or somewhere inside it.
pub fn inside(p: &Path, dir: &Path) -> bool {
    key(p).starts_with(key(dir))
}

fn key(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}
