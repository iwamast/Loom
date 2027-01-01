//! Tells when something in a folder changes, and lets others rename the folders above it.
use anyhow::Result;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED};
use windows::Win32::System::IO::{DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Ioctl::{
    FSCTL_REQUEST_OPLOCK, OPLOCK_LEVEL_CACHE_HANDLE, OPLOCK_LEVEL_CACHE_READ, REQUEST_OPLOCK_INPUT_BUFFER, REQUEST_OPLOCK_INPUT_FLAG_REQUEST, REQUEST_OPLOCK_OUTPUT_BUFFER,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects};

/// Called with changed paths, or `None` when events were lost and a full sync is due.
type Tell = Arc<Mutex<dyn FnMut(Option<Vec<PathBuf>>) + Send>>;
type Watch = Box<dyn Send>;

/// The watch closes its folder on a thread of its own.
const CLOSING: Duration = Duration::from_millis(100);
/// The one who renames needs this long once we are out of the way.
const RENAMING: Duration = Duration::from_millis(400);

/// Watches `root`, with everything below it if `deep`.
pub fn watch(root: &Path, deep: bool, f: impl FnMut(Option<Vec<PathBuf>>) + Send + 'static) -> Result<Watch> {
    let tell: Tell = Arc::new(Mutex::new(f));
    let w = plain(root, deep, tell.clone())?;
    if !deep {
        return Ok(w);
    }
    let own = Arc::new(Mutex::new(Some(w)));
    let Some(stop) = event().map(Arc::new) else { return Ok(Box::new(own)) };
    let (o, s, root) = (own.clone(), stop.clone(), root.to_path_buf());
    // Without it there is only less comfort.
    let _ = std::thread::Builder::new().name("way".into()).spawn(move || make_way(&root, &o, &s, &tell));
    Ok(Box::new(Watched { own, stop }))
}

fn plain(root: &Path, deep: bool, tell: Tell) -> Result<Watch> {
    use notify::{RecursiveMode, Watcher};
    let mut w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        let what = match r {
            Ok(e) if e.need_rescan() => None,
            Ok(e) if e.kind.is_access() => return,
            Ok(e) => Some(e.paths),
            Err(_) => None,
        };
        (tell.lock().unwrap())(what)
    })?;
    w.watch(root, if deep { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive })?;
    Ok(Box::new(w))
}

struct Watched {
    own: Arc<Mutex<Option<Watch>>>,
    stop: Arc<OwnedHandle>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
        self.own.lock().unwrap().take();
    }
}

fn event() -> Option<OwnedHandle> {
    unsafe { CreateEventW(None, true, false, None).ok().map(|h| OwnedHandle::from_raw_handle(h.0)) }
}

#[derive(Debug, PartialEq)]
enum Broken {
    /// Somebody wants to rename a folder above, and waits for us.
    Above,
    /// Something in the folder changed.
    Inside,
    Stopped,
    /// This drive does not know such things.
    Never,
}

/// Windows lets nobody rename a folder while one below it is open, as a watched one is. But it asks those who say
/// that they can let go of it, with what it calls an oplock, and waits for their answer.
fn wait(root: &Path, stop: &OwnedHandle, before_answer: impl FnOnce()) -> Broken {
    const READ_ATTRIBUTES: u32 = 0x80;
    let open = std::fs::OpenOptions::new().access_mode(READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OVERLAPPED.0).open(root);
    let (Ok(dir), Some(ev)) = (open, event()) else { return Broken::Never };
    let (dir_h, ev_h) = (HANDLE(dir.as_raw_handle()), HANDLE(ev.as_raw_handle()));
    let ask = REQUEST_OPLOCK_INPUT_BUFFER { StructureVersion: 1, StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16, RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE, Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST };
    // Windows writes to both until the request is over.
    let mut out = Box::new(REQUEST_OPLOCK_OUTPUT_BUFFER::default());
    let mut over = Box::new(OVERLAPPED { hEvent: ev_h, ..Default::default() });
    let _ = unsafe { ResetEvent(ev_h) };
    let r = unsafe { DeviceIoControl(dir_h, FSCTL_REQUEST_OPLOCK, Some(&ask as *const _ as *const _), size_of_val(&ask) as u32, Some(&mut *out as *mut _ as *mut _), size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u32, None, Some(&mut *over)) };
    const PENDING: windows::core::HRESULT = windows::core::HRESULT(0x8007_03E5_u32 as i32);
    if !r.is_err_and(|e| e.code() == PENDING) {
        return Broken::Never;
    }
    let first = unsafe { WaitForMultipleObjects(&[ev_h, HANDLE(stop.as_raw_handle())], false, INFINITE) };
    if first != WAIT_OBJECT_0 {
        // Closing it ends the request.
        drop(dir);
        unsafe { WaitForMultipleObjects(&[ev_h], false, 5000) };
        return Broken::Stopped;
    }
    let mut n = 0;
    let fine = unsafe { GetOverlappedResult(dir_h, &*over, &mut n, false) }.is_ok();
    if fine && out.NewOplockLevel & OPLOCK_LEVEL_CACHE_READ != 0 {
        before_answer();
        return Broken::Above;
    }
    Broken::Inside
}

fn make_way(root: &Path, own: &Mutex<Option<Watch>>, stop: &OwnedHandle, tell: &Tell) {
    loop {
        let r = wait(root, stop, || {
            own.lock().unwrap().take();
            std::thread::sleep(CLOSING);
        });
        let stopped = |ms| unsafe { WaitForMultipleObjects(&[HANDLE(stop.as_raw_handle())], false, ms) } == WAIT_OBJECT_0;
        match r {
            // Files may come by the thousand: no hurry.
            Broken::Inside => if stopped(200) { return },
            Broken::Stopped | Broken::Never => return,
            Broken::Above => {
                if stopped(RENAMING.as_millis() as u32) {
                    return;
                }
                let back = root.is_dir().then(|| plain(root, true, tell.clone()).ok()).flatten();
                let here = back.is_some();
                {
                    let mut own = own.lock().unwrap();
                    if stopped(0) {
                        return;
                    }
                    *own = back;
                }
                // What happened in between, or that the folder is not there any more.
                (tell.lock().unwrap())(None);
                if !here {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc::channel;

    #[test]
    fn folders_above_can_be_renamed() {
        let d = tempfile::tempdir().unwrap();
        let (up, p) = (d.path().join("Up"), d.path().join("Up/Proj"));
        fs::create_dir_all(p.join("sub")).unwrap();
        let (tx, rx) = channel();
        let _w = watch(&p, true, move |e| drop(tx.send(e))).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // Files still come and go, and are told.
        for i in 0..20 {
            fs::write(p.join(format!("sub/{i}")), "x").unwrap();
        }
        let soon = Duration::from_secs(5);
        let told = |want: &dyn Fn(&Option<Vec<PathBuf>>) -> bool| while !want(&rx.recv_timeout(soon).expect("nothing told")) {};
        told(&|e| e.as_ref().is_some_and(|v| v.iter().any(|p| p.ends_with("19"))));
        std::thread::sleep(Duration::from_millis(400));
        let t = std::time::Instant::now();
        fs::rename(&up, d.path().join("Up2")).unwrap();
        println!("renamed after {} ms", t.elapsed().as_millis());
        told(&|e| e.is_none());
        fs::rename(d.path().join("Up2"), &up).unwrap();

        // One that comes back at once is watched as before.
        let (tx, rx) = channel();
        let _w = watch(&p, true, move |e| drop(tx.send(e))).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fs::rename(&up, d.path().join("Up2")).unwrap();
        fs::rename(d.path().join("Up2"), &up).unwrap();
        while rx.recv_timeout(soon).expect("nothing told").is_some() {}
        fs::write(p.join("sub/new"), "x").unwrap();
        while !rx.recv_timeout(soon).expect("not watched").is_some_and(|v| v.iter().any(|p| p.ends_with("new"))) {}
    }
}
