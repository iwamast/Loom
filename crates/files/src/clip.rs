//! Files on the clipboard, in the form Explorer uses.
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const COPY: u32 = 1;
const MOVE: u32 = 2;

struct Held;

impl Held {
    /// Another program may have it open for a moment.
    fn open(hwnd: isize) -> Result<Self, String> {
        for _ in 0..20 {
            if unsafe { OpenClipboard((hwnd != 0).then_some(HWND(hwnd as *mut _))) }.is_ok() {
                return Ok(Held);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("クリップボードを、ほかのソフトが使用中です".into())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn give(format: u32, bytes: &[u8]) -> Result<(), String> {
    unsafe {
        let e = |e: windows::core::Error| e.message();
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(e)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h) as *mut u8, bytes.len());
        let _ = GlobalUnlock(h);
        // On success the memory belongs to the clipboard.
        SetClipboardData(format, Some(HANDLE(h.0))).map(drop).map_err(|x| {
            let _ = GlobalFree(Some(h));
            e(x)
        })
    }
}

fn effect() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// Puts files there, and their paths for programs that take text. Returns the number to compare with [`number`].
pub fn put(hwnd: isize, paths: &[PathBuf], cut: bool) -> Result<u32, String> {
    // DROPFILES: where the list starts, a point, and that it is UTF-16.
    let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
    for p in paths {
        drop.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    drop.extend([0, 0]);
    let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\r\n");
    let text: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    {
        let _held = Held::open(hwnd)?;
        unsafe { EmptyClipboard() }.map_err(|e| e.message())?;
        give(CF_HDROP, &drop)?;
        give(effect(), &(if cut { MOVE } else { COPY }).to_le_bytes())?;
        give(CF_UNICODETEXT, &text)?;
    }
    Ok(number())
}

pub fn has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP) }.is_ok()
}

/// The files there, and whether they are to be moved.
pub fn get(hwnd: isize) -> Result<Option<(Vec<PathBuf>, bool)>, String> {
    if !has_files() {
        return Ok(None);
    }
    let _held = Held::open(hwnd)?;
    unsafe {
        let Ok(h) = GetClipboardData(CF_HDROP) else { return Ok(None) };
        let d = HDROP(h.0);
        let v = (0..DragQueryFileW(d, u32::MAX, None))
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
                PathBuf::from(std::ffi::OsString::from_wide(&b[..n]))
            })
            .collect();
        let cut = GetClipboardData(effect()).is_ok_and(|h| {
            let h = HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u32;
            let e = if p.is_null() || GlobalSize(h) < 4 { COPY } else { p.read_unaligned() };
            let _ = GlobalUnlock(h);
            e & MOVE != 0 && e & COPY == 0
        });
        Ok(Some((v, cut)))
    }
}

/// Changes whenever anything is put on the clipboard.
pub fn number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// After cut files were moved they must not be pasted a second time.
pub fn clear(hwnd: isize, number: u32) {
    if self::number() == number {
        if let Ok(_held) = Held::open(hwnd) {
            let _ = unsafe { EmptyClipboard() };
        }
    }
}
