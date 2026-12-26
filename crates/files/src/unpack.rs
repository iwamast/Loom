//! 7z and rar through archiveint.dll, the libarchive that ships with Windows.
use clio_files::archive::{LINK, LOCKED, OUTSIDE, Sink, Word, decode, safe};
use clio_files::win::wide;
use std::ffi::{CStr, OsString, c_char, c_int, c_void};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, w};

const EOF: c_int = 1;
const OK: c_int = 0;
const WARN: c_int = -20;

macro_rules! lib {
    ($($f:ident($($t:ty),*) -> $r:ty;)*) => {
        #[allow(non_snake_case)]
        struct Lib { $($f: unsafe extern "C" fn($($t),*) -> $r,)* }
        impl Lib {
            fn load() -> Option<Self> {
                unsafe {
                    let h = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                    Some(Self { $($f: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($t),*) -> $r>(
                        GetProcAddress(h, PCSTR(concat!(stringify!($f), "\0").as_ptr()))?),)* })
                }
            }
        }
    };
}

type P = *mut c_void;
lib! {
    archive_read_new() -> P;
    archive_read_support_filter_all(P) -> c_int;
    archive_read_support_format_7zip(P) -> c_int;
    archive_read_support_format_rar(P) -> c_int;
    archive_read_support_format_rar5(P) -> c_int;
    archive_read_support_format_zip(P) -> c_int;
    archive_read_set_options(P, *const c_char) -> c_int;
    archive_read_open_filenames_w(P, *const *const u16, usize) -> c_int;
    archive_read_next_header(P, *mut P) -> c_int;
    archive_read_data(P, *mut u8, usize) -> isize;
    archive_read_has_encrypted_entries(P) -> c_int;
    archive_filter_bytes(P, c_int) -> i64;
    archive_error_string(P) -> *const c_char;
    archive_entry_pathname_w(P) -> *const u16;
    archive_entry_pathname(P) -> *const c_char;
    archive_entry_filetype(P) -> u32;
    archive_entry_mtime(P) -> i64;
    archive_entry_mtime_is_set(P) -> c_int;
    archive_entry_is_encrypted(P) -> c_int;
    archive_entry_hardlink_w(P) -> *const u16;
    archive_entry_symlink_w(P) -> *const u16;
}

fn say(w: &Word) {
    let mut s = serde_json::to_string(w).unwrap();
    s.push('\n');
    let mut o = std::io::stdout().lock();
    if o.write_all(s.as_bytes()).and_then(|()| o.flush()).is_err() {
        std::process::exit(1); // the app is gone
    }
}

pub fn run(sjis: bool, dir: &Path, files: &[OsString]) {
    match go(sjis, dir, files) {
        Ok(()) => say(&Word::Done),
        Err(e) => say(&Word::Failed(e)),
    }
}

fn go(sjis: bool, dir: &Path, files: &[OsString]) -> Result<(), String> {
    let l = Lib::load().ok_or("この Windows には 7z・rar を展開する機能（archiveint.dll）がありません")?;
    unsafe {
        let a = (l.archive_read_new)();
        (l.archive_read_support_filter_all)(a);
        (l.archive_read_support_format_7zip)(a);
        (l.archive_read_support_format_rar)(a);
        (l.archive_read_support_format_rar5)(a);
        (l.archive_read_support_format_zip)(a);
        if sjis {
            (l.archive_read_set_options)(a, c"zip:hdrcharset=CP932".as_ptr());
        }
        // Asking an archive that did not open whether it is encrypted crashes the library.
        let open = std::cell::Cell::new(false);
        let why = || {
            let p = (l.archive_error_string)(a);
            let s = if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
            let low = s.to_lowercase();
            if open.get() && (l.archive_read_has_encrypted_entries)(a) > 0 || low.contains("encrypt") || low.contains("passphrase") || low.contains("password") {
                LOCKED.to_string()
            } else if low.contains("unsupported") || low.contains("not supported") {
                format!("対応していない方式で圧縮されています（{s}）")
            } else {
                format!("書庫が壊れているか、途中で切れています（{s}）")
            }
        };
        let names: Vec<Vec<u16>> = files.iter().map(|f| wide(Path::new(f))).collect();
        let mut ptrs: Vec<*const u16> = names.iter().map(|n| n.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        if (l.archive_read_open_filenames_w)(a, ptrs.as_ptr(), 1 << 18) != OK {
            return Err(why());
        }
        open.set(true);
        let sink = Sink::new(dir, Path::new(&files[0]));
        // libarchive says nothing when a file stored in a RAR 5 without packing is damaged.
        let sums = crate::rar::sums(files);
        let mut nth = 0;
        let mut buf = vec![0u8; 1 << 18];
        let mut last = Instant::now();
        loop {
            let mut e: P = std::ptr::null_mut();
            match (l.archive_read_next_header)(a, &mut e) {
                EOF => return Ok(()),
                OK | WARN => {}
                _ => return Err(why()),
            }
            let sum = sums.get(nth).copied().flatten();
            nth += 1;
            if (l.archive_entry_is_encrypted)(e) != 0 {
                return Err(LOCKED.into());
            }
            let p = (l.archive_entry_pathname_w)(e);
            let name = if !p.is_null() {
                String::from_utf16_lossy(windows::core::PCWSTR(p).as_wide())
            } else {
                let p = (l.archive_entry_pathname)(e);
                if p.is_null() {
                    return Err("読めない名前の項目があります".into());
                }
                decode(&[CStr::from_ptr(p).to_bytes().to_vec()]).remove(0)
            };
            let rel = safe(&name).ok_or(OUTSIDE)?;
            let kind = (l.archive_entry_filetype)(e);
            if !(l.archive_entry_hardlink_w)(e).is_null() || !(l.archive_entry_symlink_w)(e).is_null() || !matches!(kind, 0o040000 | 0o100000) {
                say(&Word::Skipped { name, why: LINK.into() });
                continue;
            }
            let at = |s: String| format!("{s}（{name}）");
            if kind == 0o040000 {
                sink.folder(&rel).map_err(at)?;
                continue;
            }
            let t = (l.archive_entry_mtime)(e);
            let time = ((l.archive_entry_mtime_is_set)(e) != 0 && t >= 0).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(t as u64));
            let mut lib_error = false;
            let mut crc = crc32fast::Hasher::new();
            let r = sink.file(&rel, time, |w| loop {
                let n = (l.archive_read_data)(a, buf.as_mut_ptr(), buf.len());
                if n < 0 {
                    lib_error = true;
                    return Err(why());
                }
                if n == 0 {
                    return if sum.is_some_and(|s| s != crc.clone().finalize()) { Err("書庫が壊れています（チェックサムが合いません）".into()) } else { Ok(()) };
                }
                crc.update(&buf[..n as usize]);
                w.write_all(&buf[..n as usize]).map_err(|e| clio_files::win::why_io(&e))?;
                if last.elapsed() > Duration::from_millis(100) {
                    last = Instant::now();
                    say(&Word::At { read: (l.archive_filter_bytes)(a, -1).max(0) as u64, name: name.clone() });
                }
            });
            r.map_err(|e| if lib_error && e == LOCKED { e } else { at(e) })?;
        }
    }
}
