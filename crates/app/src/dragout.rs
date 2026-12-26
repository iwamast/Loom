//! Dragging files to Explorer and other applications.
//! GPUI 0.3 has no outgoing drag on Windows, so this uses the shell directly.
use anyhow::{Result, bail};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName};
use windows::core::HSTRING;

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
    }
}

fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let mut ids = vec![];
    for p in paths {
        let mut id = std::ptr::null_mut();
        // A file deleted a moment ago is left out instead of failing the whole drag.
        if unsafe { SHParseDisplayName(&HSTRING::from(p.as_path()), None, &mut id, 0, None) }.is_ok() {
            ids.push(Pidl(id));
        }
    }
    if ids.is_empty() {
        bail!("nothing to drag");
    }
    let raw: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.0 as *const _).collect();
    unsafe { Ok(SHCreateShellItemArrayFromIDLists(&raw)?.BindToHandler(None, &BHID_DataObject)?) }
}

/// Blocks (while pumping messages) until the drop finishes or is cancelled.
/// Only copy and link are offered: a drop must never move assets out of the project.
pub fn drag_files(hwnd: isize, paths: &[PathBuf]) -> Result<()> {
    let data = data_object(paths)?;
    unsafe { SHDoDragDrop(Some(HWND(hwnd as *mut _)), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, OleInitialize, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    /// The receiving side of a drop, as Explorer, Unreal or Photoshop would read it.
    #[test]
    fn receivers_get_real_paths() {
        unsafe { OleInitialize(None).unwrap() };
        let d = tempfile::tempdir().unwrap();
        let d = PathBuf::from(d.path().canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
        std::fs::create_dir_all(d.join("別")).unwrap();
        let files = vec![d.join("a b.png"), d.join("別").join("石.fbx")];
        files.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        let mut ask = files.clone();
        ask.push(d.join("gone.png"));
        let data = data_object(&ask).unwrap();
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let got: Vec<PathBuf> = unsafe {
            let mut m = data.GetData(&fmt).unwrap();
            let h = HDROP(m.u.hGlobal.0);
            let n = DragQueryFileW(h, u32::MAX, None);
            let v = (0..n)
                .map(|i| {
                    let mut b = [0u16; 1024];
                    let l = DragQueryFileW(h, i, Some(&mut b)) as usize;
                    PathBuf::from(String::from_utf16_lossy(&b[..l]))
                })
                .collect();
            ReleaseStgMedium(&mut m);
            v
        };
        assert_eq!(got, files);
    }
}
