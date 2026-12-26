//! The recycle bin.
use crate::win::{move_file, same, wide, why};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

/// Set by the shell only when the item will really go to the bin.
const TO_BIN: u32 = 0x80;
const FIXED_DRIVE: u32 = 3;

struct Com;
impl Com {
    fn new() -> Self {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Com
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn path_of(i: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let s = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let p = s.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(s.0 as *const _));
        p
    }
}

type Log = Rc<RefCell<Vec<(PathBuf, std::result::Result<PathBuf, String>)>>>;

#[implement(IFileOperationProgressSink)]
struct Sink {
    log: Log,
    go: Rc<dyn Fn(&Path) -> bool>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> Result<()> {
        let p = item.as_ref().and_then(path_of).unwrap_or_default();
        // Without this the shell would delete for good whatever does not fit into the bin.
        if flags & TO_BIN == 0 {
            self.log.borrow_mut().push((p, Err("ごみ箱に入れられないため、削除しませんでした".into())));
            return Err(E_ABORT.into());
        }
        if (self.go)(&p) { Ok(()) } else { Err(E_ABORT.into()) }
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        let Some(p) = item.as_ref().and_then(path_of) else { return Ok(()) };
        let r = match new.as_ref().and_then(path_of) {
            Some(b) if hr.is_ok() => Ok(b),
            _ => {
                let c = hr.0 as u32;
                Err(match c {
                    0x80270027 | 0x80070020 | 0x8027000F => "ほかのソフトが使用中です".to_string(),
                    0x80270000 | 0x80004004 => return Ok(()), // stopped by the user
                    _ if c >> 16 == 0x8007 => why(windows::Win32::Foundation::WIN32_ERROR(c & 0xffff)),
                    _ if c == 0x80270021 || c == 0x80270022 => "権限がありません".into(),
                    _ => format!("ごみ箱に入れられません（{c:08X}）"),
                })
            }
        };
        self.log.borrow_mut().push((p, r));
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) };
    r.is_ok().then_some(v)
}

/// Looks at the drive and the user's recycle bin settings before anything is touched.
pub fn check(p: &Path, size: u64) -> std::result::Result<(), String> {
    let mut root = [0u16; 300];
    let mut id = [0u16; 60];
    let w = wide(p);
    unsafe {
        if GetVolumePathNameW(PCWSTR(w.as_ptr()), &mut root).is_err() {
            return Err("ドライブを確認できないため、削除しませんでした".into());
        }
        if GetDriveTypeW(PCWSTR(root.as_ptr())) != FIXED_DRIVE {
            return Err("このドライブ（ネットワークや USB メモリなど）にはごみ箱がないため、削除しませんでした".into());
        }
        const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
        let never = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|h| dword(*h, POLICY, "NoRecycleFiles") == Some(1));
        let mut set = (None, None);
        if GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut id).is_ok() {
            let s = String::from_utf16_lossy(&id);
            if let (Some(a), Some(b)) = (s.find('{'), s.find('}')) {
                let k = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{}", &s[a..=b]);
                set = (dword(HKEY_CURRENT_USER, &k, "NukeOnDelete"), dword(HKEY_CURRENT_USER, &k, "MaxCapacity"));
            }
        }
        if never || set.0 == Some(1) {
            return Err("ごみ箱を使わない設定のドライブのため、削除しませんでした".into());
        }
        if set.1.is_some_and(|mb| size > mb as u64 * 1024 * 1024) {
            return Err("ごみ箱の容量より大きいため、削除しませんでした".into());
        }
    }
    Ok(())
}

/// Sends items to the bin. For each one: where it is now, or why it was left alone.
/// Items missing from the result were not reached because `go` returned false.
pub fn put(paths: &[PathBuf], go: Rc<dyn Fn(&Path) -> bool>) -> Vec<(PathBuf, std::result::Result<PathBuf, String>)> {
    let _com = Com::new();
    let log: Log = Default::default();
    let ok = go.clone();
    let run = || -> Result<()> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // The warning is the last resort: were all checks wrong, Windows would ask before deleting for good.
            op.SetOperationFlags(FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE)?;
            let sink: IFileOperationProgressSink = Sink { log: log.clone(), go }.into();
            let mut any = false;
            for p in paths {
                match SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(p.to_string_lossy().replace('/', "\\")), None) {
                    Ok(i) => {
                        op.DeleteItem(&i, &sink)?;
                        any = true;
                    }
                    Err(_) => log.borrow_mut().push((p.clone(), Err("見つからないか、パスが長すぎます".into()))),
                }
            }
            if any {
                op.PerformOperations()?;
            }
        }
        Ok(())
    };
    let r = run();
    let mut v = log.take();
    // The shell may spell a path differently; the caller knows it by its own.
    let key = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let known: HashMap<String, &PathBuf> = paths.iter().map(|p| (key(p), p)).collect();
    for x in &mut v {
        if let Some(p) = known.get(&key(&x.0)).copied().or_else(|| paths.iter().find(|p| same(p, &x.0))) {
            x.0 = p.clone();
        }
    }
    let left: Vec<_> = {
        let done: HashSet<&PathBuf> = v.iter().map(|x| &x.0).collect();
        paths.iter().filter(|p| !done.contains(p)).cloned().collect()
    };
    let stopped = left.first().is_some_and(|p| !ok(p));
    if !stopped {
        let e = r.err().filter(|e| e.code() != E_ABORT).map_or("ごみ箱に入れられませんでした".into(), |e| e.message());
        v.extend(left.into_iter().map(|p| (p, Err(e.clone()))));
    }
    v
}

/// Takes an item out of the bin again. Fails when `to` exists.
pub fn take(bin: &Path, to: &Path) -> std::result::Result<(), String> {
    move_file(bin, to).map_err(why)?;
    // The bin keeps a note of where each item came from.
    if let Some(n) = bin.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("$R")) {
        let _ = std::fs::remove_file(bin.with_file_name(format!("$I{n}")));
    }
    Ok(())
}
