//! Opens files with other programs, the way Windows is set up. What is set up there is never changed.
//!
//! Windows may take seconds, or load whatever is registered for a type, so each call has a thread of its own.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{E_FAIL, ERROR_CANCELLED, ERROR_NO_ASSOCIATION, HWND};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, SW_SHOWNORMAL, TranslateMessage};
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR};

/// A program that Windows offers for a type.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// How Windows calls it, mostly the path of the program. Nothing for the one that opens these files anyway.
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// As by a double click in the Explorer.
    Default,
    With(App),
    /// Windows asks which program.
    Ask,
}

/// Slashes as Windows writes them: not all programs understand the others.
fn native(p: &Path) -> HSTRING {
    HSTRING::from(p.to_string_lossy().replace('/', "\\"))
}

fn com<R>(f: impl FnOnce() -> R) -> R {
    unsafe {
        let ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = f();
        if ok {
            CoUninitialize();
        }
        r
    }
}

fn take(s: PWSTR) -> String {
    unsafe {
        let t = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0 as *const _));
        t
    }
}

/// Some programs are started by messages to this thread, after the call has returned.
fn linger() {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
        unsafe {
            MsgWaitForMultipleObjects(None, false, left.as_millis() as u32, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

fn start(path: &Path, how: &How, hwnd: isize) -> windows::core::Result<()> {
    let (hwnd, file) = (HWND(hwnd as *mut _), native(path));
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let ask = |flags| unsafe { SHOpenWithDialog(Some(hwnd), &OPENASINFO { pcszFile: PCWSTR(file.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: flags }) };
    match how {
        How::Default => {
            let folder = path.parent().map(native).unwrap_or_default();
            let mut i = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                // Without a verb it is the default one. Errors come back to be shown here.
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                hwnd,
                lpFile: PCWSTR(file.as_ptr()),
                lpDirectory: PCWSTR(folder.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            match unsafe { ShellExecuteExW(&mut i) } {
                Err(e) if e.code() == HRESULT::from_win32(ERROR_NO_ASSOCIATION.0) => ask(OAIF_EXEC | OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT),
                r => r,
            }
        }
        // For this one time only.
        How::Ask => ask(OAIF_EXEC | OAIF_HIDE_REGISTRATION),
        How::With(app) => {
            let h = handlers(path).into_iter().find(|h| Some(id_of(h)) == app.id).ok_or_else(|| windows::core::Error::new(E_FAIL, "プログラムが見つかりません"))?;
            unsafe {
                let item: IShellItem = SHCreateItemFromParsingName(&file, None)?;
                let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
                h.Invoke(&data)
            }
        }
    }
}

/// A window for commands in this folder: Windows Terminal, or else PowerShell.
pub fn terminal(at: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if !at.is_dir() {
        return Err(format!("フォルダが見つかりません: {}", at.display()));
    }
    // The folder is handed over as the one to start in, not in the command line, where parts of its name could be read as commands.
    let start = |c: &mut std::process::Command| c.current_dir(native(at).to_string()).spawn().map(drop);
    let wt = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\WindowsApps\wt.exe"));
    let first = wt.map_or(Err(std::io::ErrorKind::NotFound.into()), |w| start(std::process::Command::new(w).args(["-d", "."])));
    first.or_else(|_| start(std::process::Command::new("powershell.exe").arg("-NoLogo").creation_flags(0x10 /* a console of its own */)))
        .map_err(|e| format!("ターミナルを起動できません: {e}"))
}

/// Shows these in the Explorer, selected. They lie in one folder.
#[cfg_attr(test, allow(dead_code))]
pub fn reveal(paths: Vec<PathBuf>, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    std::thread::spawn(move || com(|| unsafe {
        let id = |p: &Path| {
            let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(&native(p), None, &mut id, 0, None).map(|()| id as *const ITEMIDLIST)
        };
        let all: Vec<_> = paths.iter().filter_map(|p| id(p).ok()).collect();
        let r = paths[0].parent().map_or(Err(windows::core::Error::from(E_FAIL)), id).and_then(|dir| {
            let r = SHOpenFolderAndSelectItems(dir, Some(&all), 0);
            CoTaskMemFree(Some(dir as *const _));
            r
        });
        all.iter().for_each(|i| CoTaskMemFree(Some(*i as *const _)));
        done(r.map_err(|e| e.message()));
    }));
}

/// Opens the file; `done` gets what went wrong, if it did.
pub fn launch(path: PathBuf, how: How, hwnd: isize, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    std::thread::spawn(move || {
        com(|| {
            let r = if path.exists() { start(&path, &how, hwnd).map_err(|e| (e.code(), e.message())) } else { Err((HRESULT(0), "ファイルが見つかりません".into())) };
            let ok = r.is_ok();
            done(match r {
                // The user said no to Windows, and knows it.
                Err((c, _)) if c == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(()),
                // Some texts have a place for the name.
                r => r.map_err(|e| e.1.trim().replace("%1", &path.file_name().unwrap_or_default().to_string_lossy())),
            });
            if ok {
                linger();
            }
        })
    });
}

fn ext(path: &Path) -> Option<HSTRING> {
    path.extension().map(|e| HSTRING::from(format!(".{}", e.to_string_lossy())))
}

fn handlers(path: &Path) -> Vec<IAssocHandler> {
    let mut out = vec![];
    let Some(all) = ext(path).and_then(|e| unsafe { SHAssocEnumHandlers(&e, ASSOC_FILTER_RECOMMENDED) }.ok()) else { return out };
    loop {
        let mut one = [None];
        if unsafe { all.Next(&mut one, None) }.is_err() {
            return out;
        }
        let [Some(h)] = one else { return out };
        out.push(h);
    }
}

fn id_of(h: &IAssocHandler) -> String {
    unsafe { h.GetName() }.map(take).unwrap_or_default()
}

/// What Windows knows about the program for a type; nothing if there is none.
fn known(e: &HSTRING, what: ASSOCSTR) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE, what, e, None, Some(PWSTR(b.as_mut_ptr())), &mut n) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])).filter(|s| !s.is_empty())
}

/// Programs for this file; the one that opens it anyway comes first. Reads what is registered, not the file.
pub fn apps(path: &Path) -> Vec<App> {
    com(|| {
        let first = ext(path).and_then(|e| Some((known(&e, ASSOCSTR_FRIENDLYAPPNAME)?, known(&e, ASSOCSTR_EXECUTABLE))));
        let mut out: Vec<App> = first.iter().map(|f| App { name: format!("{}（既定）", f.0), id: None }).collect();
        for h in handlers(path) {
            let (name, id) = (unsafe { h.GetUIName() }.map(take).unwrap_or_default(), id_of(&h));
            let same = first.as_ref().is_some_and(|(n, exe)| *n == name || exe.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(&id)));
            if !same && !name.is_empty() && !out.iter().any(|a| a.name == name) {
                out.push(App { name, id: Some(id) });
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_for_a_type() {
        let v = apps(Path::new(r"C:\no such folder\x.txt"));
        assert!(!v.is_empty() && v[0].id.is_none() && v[1..].iter().all(|a| a.id.is_some()), "{v:?}");
        assert!(apps(Path::new(r"C:\x.cliotheca-nothing")).iter().all(|a| a.id.is_some()));
        assert!(apps(Path::new(r"C:\x")).is_empty());
        for e in ["png", "fbx", "hip", "blend", "pur", "exe", "glb"] {
            println!("{e}: {:?}", apps(&PathBuf::from(format!("C:\\x.{e}"))).iter().map(|a| a.name.clone()).collect::<Vec<_>>());
        }
    }

    /// Starts a harmless program of its own that writes down where it was started.
    /// `cargo test starts_a_program -- --ignored`
    #[test]
    #[ignore]
    fn starts_a_program() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("場 所");
        std::fs::create_dir(&dir).unwrap();
        let src = d.path().join("a.rs");
        std::fs::write(&src, r#"fn main() { std::fs::write(std::env::current_exe().unwrap().with_extension("txt"), std::env::current_dir().unwrap().to_string_lossy().as_bytes()).unwrap() }"#).unwrap();
        let exe = dir.join("無害 one.exe");
        assert!(std::process::Command::new("rustc").args(["-C", "panic=abort", "-C", "link-args=/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup", "-o"]).arg(&exe).arg(&src).status().unwrap().success());
        let run = |p: PathBuf| {
            let (tx, rx) = std::sync::mpsc::channel();
            launch(p, How::Default, 0, move |r| drop(tx.send(r)));
            rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap()
        };
        assert_eq!(run(PathBuf::from(exe.to_string_lossy().replace('\\', "/"))), Ok(()));
        let wrote = exe.with_extension("txt");
        let t = std::time::Instant::now();
        while std::fs::read(&wrote).map_or(true, |b| b.is_empty()) {
            assert!(t.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&wrote).unwrap().to_lowercase(), dir.to_string_lossy().to_lowercase());
        assert_eq!(run(dir.join("none.exe")), Err("ファイルが見つかりません".into()));
        std::fs::write(dir.join("broken.exe"), "x").unwrap();
        println!("{:?}", run(dir.join("broken.exe")));
    }
}
