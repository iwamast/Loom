//! Folders as Windows knows them: by a number that stays when they are renamed or moved on their drive.
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    ExtendedFileIdType, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_128, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_ID_INFO, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo, FileIdInfo,
    GetDriveTypeW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLogicalDrives, GetVolumeInformationByHandleW, OpenFileById,
};
use windows::core::PCWSTR;

/// The number of a folder, and when it was made: numbers alone may come again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Id {
    /// Of its drive.
    pub drive: String,
    pub folder: String,
    pub made: i64,
}

/// To ask about a folder, without being in anybody's way.
fn open(p: &Path) -> Option<std::fs::File> {
    const READ_ATTRIBUTES: u32 = 0x80;
    std::fs::OpenOptions::new().access_mode(READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(p).ok()
}

fn ask<T: Default>(f: &std::fs::File, what: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS) -> Option<T> {
    let mut v = T::default();
    unsafe { GetFileInformationByHandleEx(HANDLE(f.as_raw_handle()), what, &mut v as *mut T as *mut _, size_of::<T>() as u32) }.ok()?;
    Some(v)
}

/// On others the numbers are made up, or change with the place.
fn steady(f: &std::fs::File) -> bool {
    let mut name = [0u16; 32];
    let ok = unsafe { GetVolumeInformationByHandleW(HANDLE(f.as_raw_handle()), None, None, None, None, Some(&mut name)) };
    let name = String::from_utf16_lossy(&name);
    ok.is_ok() && matches!(name.trim_end_matches('\0'), "NTFS" | "ReFS")
}

fn is_local(p: &Path) -> bool {
    // DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_RAMDISK
    let Some(std::path::Component::Prefix(d)) = p.components().next() else { return false };
    let std::path::Prefix::Disk(d) = d.kind() else { return false };
    let root: Vec<u16> = format!("{}:\\\0", d as char).encode_utf16().collect();
    matches!(unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }, 2 | 3 | 6)
}

fn id(f: &std::fs::File) -> Option<Id> {
    let (i, b): (FILE_ID_INFO, FILE_BASIC_INFO) = (ask(f, FileIdInfo)?, ask(f, FileBasicInfo)?);
    Some(Id { drive: format!("{:016x}", i.VolumeSerialNumber), folder: format!("{:032x}", u128::from_le_bytes(i.FileId.Identifier)), made: b.CreationTime })
}

/// Nothing where such numbers cannot be relied on, as on network drives.
pub fn id_of(p: &Path) -> Option<Id> {
    is_local(p).then(|| open(p)).flatten().filter(steady).as_ref().and_then(id)
}

/// Where the folder of this number lies now. `hint`: where it was, to look at that drive first.
pub fn find(want: &Id, hint: &Path) -> Option<PathBuf> {
    let first = hint.to_string_lossy().chars().next().unwrap_or('C').to_ascii_uppercase();
    let all = unsafe { GetLogicalDrives() };
    // The drive may have another letter by now.
    let letters = [first].into_iter().chain(('A'..='Z').enumerate().filter(|(i, c)| all >> i & 1 == 1 && *c != first).map(|x| x.1));
    for l in letters {
        let root = PathBuf::from(format!("{l}:\\"));
        if !is_local(&root) {
            continue;
        }
        let Some(d) = open(&root).filter(steady) else { continue };
        if id(&d).is_none_or(|i| i.drive != want.drive) {
            continue;
        }
        let n = u128::from_str_radix(&want.folder, 16).ok()?;
        let what = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: ExtendedFileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { ExtendedFileId: FILE_ID_128 { Identifier: n.to_le_bytes() } } };
        let h = unsafe { OpenFileById(HANDLE(d.as_raw_handle()), &what, 0x80, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FILE_FLAG_BACKUP_SEMANTICS) }.ok()?;
        let f = unsafe { std::fs::File::from_raw_handle(h.0) };
        if id(&f).as_ref() != Some(want) || !f.metadata().ok()?.is_dir() {
            return None;
        }
        let mut name = vec![0u16; 32768];
        let len = unsafe { GetFinalPathNameByHandleW(h, &mut name, FILE_NAME_NORMALIZED) } as usize;
        let p = std::ffi::OsString::from_wide(name.get(..len)?);
        let p = PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
        let binned = p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("$recycle.bin"));
        return (!p.as_os_str().is_empty() && !binned).then_some(p);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn folders_are_found_again() {
        let d = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(d.path()).unwrap();
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        let a = root.join("A/Proj");
        fs::create_dir_all(a.join("x")).unwrap();
        let i = id_of(&a).expect("no number on this drive");
        assert_eq!(find(&i, &a), Some(a.clone()));
        fs::create_dir(root.join("B")).unwrap();
        fs::rename(&a, root.join("B/新しい名前")).unwrap();
        fs::rename(root.join("B"), root.join("C")).unwrap();
        let now = root.join("C/新しい名前");
        assert_eq!((find(&i, &a), id_of(&now)), (Some(now.clone()), Some(i.clone())));
        // Another one of that name is not it, and nothing is found of what is gone.
        fs::create_dir(&a).unwrap();
        assert_ne!(id_of(&a), Some(i.clone()));
        assert_eq!(find(&Id { made: i.made + 1, ..i.clone() }, &a), None);
        fs::remove_dir_all(&now).unwrap();
        assert_eq!(find(&i, &a), None);
    }
}
