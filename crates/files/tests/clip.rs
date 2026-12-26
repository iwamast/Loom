//! Runs on a window station of its own, which has its own clipboard: the user's is not touched.
use clio_files::clip::*;
use std::path::PathBuf;
use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, SetProcessWindowStation, SetThreadDesktop};
use windows::core::w;

#[test]
fn files_go_there_and_back() {
    let user = number();
    unsafe {
        let s = CreateWindowStationW(None, 0, 0x37f, None).unwrap();
        SetProcessWindowStation(s).unwrap();
        let d = CreateDesktopW(w!("clio-test"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
        SetThreadDesktop(d).unwrap();
    }
    assert_eq!(get(0).unwrap(), None);
    let v = vec![PathBuf::from(r"C:\a b\石.png"), PathBuf::from(format!(r"C:\{}", "長".repeat(300)))];
    put(0, &v, false).unwrap();
    assert_eq!(get(0).unwrap(), Some((v.clone(), false)));
    let n = put(0, &v[..1], true).unwrap();
    assert_eq!(get(0).unwrap(), Some((v[..1].to_vec(), true)));
    clear(0, n.wrapping_sub(1));
    assert!(has_files());
    clear(0, n);
    assert!(!has_files());
    let _ = user;
}
