//! Writing a new file: it is made in a hidden folder beside its place, and is moved there when it is complete. Nothing half
//! finished is left behind, and nothing is written over.
use crate::archive::Temp;
use crate::bin;
use crate::win::{exists, move_file, why, why_io};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};

/// What a file was like when the user said that another may take its place.
pub type Stamp = (u64, Option<SystemTime>);

pub fn stamp(p: &Path) -> Option<Stamp> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| (m.len(), m.modified().ok()))
}

#[derive(Debug, PartialEq)]
pub enum Not<E> {
    /// The place is not there.
    NoFolder,
    /// What was to be replaced is not what it was.
    Changed,
    /// It could not be made.
    Made(E),
    Failed(String),
}

/// `a.png`, or `a_1.png` where that is taken.
pub fn numbered(p: &Path) -> PathBuf {
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy(), p.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
    std::iter::once(p.to_path_buf()).chain((1u32..).map(|i| p.with_file_name(format!("{stem}_{i}{ext}")))).find(|p| !exists(p)).unwrap()
}

/// Lets `make` write a file and puts it to `to`, or beside it with a number. With `replace`, what is at `to` goes to the
/// recycle bin if it is still that. Tells where the new file is.
pub fn put<T, E>(to: &Path, replace: Option<Stamp>, make: impl FnOnce(&Path) -> Result<T, E>) -> Result<(PathBuf, T), Not<E>> {
    let dir = to.parent().filter(|d| d.is_dir()).ok_or(Not::NoFolder)?;
    let temp = Temp::new(dir).map_err(|e| Not::Failed(why_io(&e)))?;
    let new = temp.path().join("x").join(to.file_name().ok_or(Not::NoFolder)?);
    let made = make(&new).map_err(Not::Made)?;
    let mut binned = None;
    if let Some(was) = replace.filter(|_| exists(to)) {
        if stamp(to) != Some(was) {
            return Err(Not::Changed);
        }
        bin::check(to, was.0).map_err(Not::Failed)?;
        let gone = bin::put(&[to.to_path_buf()], std::rc::Rc::new(|_| true)).pop();
        binned = Some(gone.map_or_else(|| Err(String::new()), |g| g.1).map_err(Not::Failed)?);
    }
    // Something may have come there in the meantime, each time.
    for _ in 0..1000 {
        let at = if binned.is_some() { to.to_path_buf() } else { numbered(to) };
        match move_file(&new, &at) {
            Ok(()) => return Ok((at, made)),
            Err(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) if binned.is_none() => {}
            Err(e) => {
                // What was there comes back.
                if let Some(b) = &binned {
                    let _ = bin::take(b, to);
                }
                return Err(Not::Failed(why(e)));
            }
        }
    }
    Err(Not::Failed(why(ERROR_ALREADY_EXISTS)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn say(t: &'static str) -> impl FnOnce(&Path) -> Result<(), String> {
        move |p| fs::write(p, t).map_err(|e| e.to_string())
    }

    #[test]
    fn new_names_and_failures() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let to = d.join("T_岩_ORM.png");
        assert_eq!(put(&to, None, say("1")).unwrap().0, to);
        assert_eq!(put(&to, None, say("2")).unwrap().0, d.join("T_岩_ORM_1.png"));
        // One that comes while it is made is left alone.
        let r = put(&to, None, |p| { fs::write(d.join("T_岩_ORM_2.png"), "other").unwrap(); fs::write(p, "3").map_err(|e| e.to_string()) });
        assert_eq!(r.unwrap().0, d.join("T_岩_ORM_3.png"));
        assert_eq!(["T_岩_ORM.png", "T_岩_ORM_1.png", "T_岩_ORM_2.png", "T_岩_ORM_3.png"].map(|n| fs::read_to_string(d.join(n)).unwrap()), ["1", "2", "other", "3"]);
        // Half a file, and then no more.
        let r = put(&to, None, |p| { fs::write(p, "ha").unwrap(); Err::<(), _>("no") });
        assert_eq!(r, Err(Not::Made("no")));
        assert_eq!(names(d).len(), 4);
        assert_eq!(put(&d.join("none/a.png"), None, say("x")), Err(Not::NoFolder));
        assert!(!d.join("none").exists());
    }

    #[test]
    fn in_place_of_another() {
        let t = tempfile::tempdir().unwrap();
        let (d, to) = (t.path(), t.path().join("a.png"));
        fs::write(&to, "old").unwrap();
        let was = stamp(&to);
        // It cannot be made: the old one stays.
        assert_eq!(put(&to, was, |_| Err::<(), _>("no")), Err(Not::Made("no")));
        assert_eq!(fs::read_to_string(&to).unwrap(), "old");
        // It is another file by now.
        fs::write(&to, "another").unwrap();
        assert_eq!(put(&to, was, say("new")), Err(Not::Changed));
        assert_eq!((fs::read_to_string(&to).unwrap(), names(d)), ("another".into(), vec!["a.png".into()]));
        assert_eq!(put(&to, stamp(&to), say("new")).unwrap().0, to);
        assert_eq!((fs::read_to_string(&to).unwrap(), names(d)), ("new".into(), vec!["a.png".into()]));
        // Gone by itself: nothing to replace.
        let was = stamp(&to);
        fs::remove_file(&to).unwrap();
        assert_eq!(put(&to, was, say("newer")).unwrap().0, to);
    }
}
