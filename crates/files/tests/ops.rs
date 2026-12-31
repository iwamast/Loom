//! Everything here happens in a folder of its own under the temp directory.
use clio_files::*;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

struct Say {
    choice: Choice,
    all: bool,
    asked: Cell<usize>,
    stop_after: Cell<u64>,
    moved: RefCell<Vec<(PathBuf, PathBuf)>>,
}

fn say(choice: Choice) -> Say {
    Say { choice, all: false, asked: Cell::new(0), stop_after: Cell::new(u64::MAX), moved: RefCell::default() }
}

impl Host for Say {
    fn ask(&self, _: &Clash) -> Answer {
        self.asked.set(self.asked.get() + 1);
        Answer { choice: self.choice, all: self.all }
    }
    fn progress(&self, done: u64, _: u64, _: &str) {
        if done >= self.stop_after.get() {
            self.stop_after.set(0);
        }
    }
    fn cancelled(&self) -> bool {
        self.stop_after.get() == 0
    }
    fn moved(&self, a: &Path, b: &Path) {
        self.moved.borrow_mut().push((a.into(), b.into()));
    }
}

fn put(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}
fn get(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}
fn dir() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("clio-test-").tempdir().unwrap()
}

/// Only what a test itself threw away leaves the bin.
struct Sweep(RefCell<Vec<PathBuf>>);
impl Sweep {
    fn add(&self, o: &Outcome) {
        for s in &o.steps {
            if let Step::Binned { path, bin } = s {
                assert!(path.to_string_lossy().contains("clio-test-"));
                self.0.borrow_mut().push(bin.clone());
            }
        }
    }
}
impl Drop for Sweep {
    fn drop(&mut self) {
        for b in self.0.borrow().iter() {
            let n = b.file_name().unwrap().to_str().unwrap();
            assert!(n.starts_with("$R") && b.to_string_lossy().contains("$Recycle.Bin"));
            let _ = if b.is_dir() { fs::remove_dir_all(b) } else { fs::remove_file(b) };
            let _ = fs::remove_file(b.with_file_name(n.replacen("$R", "$I", 1)));
        }
    }
}
fn sweep() -> Sweep {
    Sweep(RefCell::default())
}

#[test]
fn renames_and_takes_it_back() {
    let d = dir();
    let a = d.path().join("岩 A.png");
    put(&a, "1");
    let h = say(Choice::Cancel);
    let o = rename(&a, "岩 a.png", None, &h); // only the case changes
    assert!(o.failed.is_empty() && h.asked.get() == 0, "{o:?}");
    assert_eq!(fs::read_dir(d.path()).unwrap().next().unwrap().unwrap().file_name(), "岩 a.png");
    let o = rename(&d.path().join("岩 a.png"), "b.png", None, &h);
    assert_eq!(o.made, [d.path().join("b.png")]);
    let u = undo(&o.steps, &h);
    assert!(u.failed.is_empty() && d.path().join("岩 a.png").exists());
    let r = undo(&u.steps, &h);
    assert!(r.failed.is_empty() && d.path().join("b.png").exists());
    assert_eq!(h.moved.borrow().len(), 4);
}

#[test]
fn refuses_bad_names() {
    for n in ["", "  ", "a/b", "a:b", "x?", "con", "NUL.txt", "lpt1.png", "a.", "a ", "a\nb"] {
        assert!(check_name(n).is_err(), "{n:?}");
    }
    for n in ["a", ".gitignore", "console", "com0.txt", "com10", "あ い.png"] {
        assert!(check_name(n).is_ok(), "{n:?}");
    }
}

#[test]
fn rename_over_another_asks_and_the_other_goes_to_the_bin() {
    let (d, s) = (dir(), sweep());
    let (a, b) = (d.path().join("a.txt"), d.path().join("b.txt"));
    put(&a, "a");
    put(&b, "b");
    let o = rename(&a, "b.txt", None, &say(Choice::Skip));
    assert!(o.steps.is_empty() && get(&a) == "a" && get(&b) == "b");
    let o = rename(&a, "b.txt", None, &say(Choice::KeepBoth));
    assert_eq!(get(&d.path().join("b (2).txt")), "a");
    undo(&o.steps, &say(Choice::Cancel));
    let o = rename(&a, "b.txt", None, &say(Choice::Replace));
    s.add(&o);
    assert!(!a.exists() && get(&b) == "a", "{o:?}");
    let u = undo(&o.steps, &say(Choice::Cancel));
    assert!(u.failed.is_empty(), "{u:?}");
    assert!(get(&a) == "a" && get(&b) == "b");
}

#[test]
fn copies_folders_and_keeps_changed_copies_on_undo() {
    let (d, s) = (dir(), sweep());
    let src = d.path().join("src");
    put(&src.join("x/1.txt"), "1");
    put(&src.join("2.txt"), "2");
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let h = say(Choice::Cancel);
    let o = transfer(&[src.clone()], &to, true, None, &h);
    assert_eq!(get(&to.join("src/x/1.txt")), "1");
    assert!(h.moved.borrow().is_empty());
    let u = undo(&o.steps, &h);
    s.add(&u);
    assert!(!to.join("src").exists() && src.join("2.txt").exists(), "{u:?}");
    let r = undo(&u.steps, &h);
    assert_eq!(get(&to.join("src/x/1.txt")), "1");
    put(&to.join("src/new.txt"), "mine");
    let u = undo(&r.steps, &h);
    assert_eq!(u.failed.len(), 1);
    assert_eq!(get(&to.join("src/new.txt")), "mine");
    // A copy beside the original gets a name of its own without a question.
    let o = transfer(&[src.join("2.txt")], &src, true, None, &h);
    assert_eq!(o.made, [src.join("2 (2).txt")]);
    assert_eq!(h.asked.get(), 0);
}

#[test]
fn moving_back_never_overwrites() {
    let d = dir();
    let (a, to) = (d.path().join("a.txt"), d.path().join("to"));
    put(&a, "a");
    fs::create_dir(&to).unwrap();
    let h = say(Choice::Cancel);
    let o = transfer(&[a.clone()], &to, false, None, &h);
    put(&a, "newer");
    let u = undo(&o.steps, &h);
    assert!(u.steps.is_empty() && u.failed.len() == 1);
    assert!(get(&a) == "newer" && get(&to.join("a.txt")) == "a");
    // Once the way is clear, what was left can still be taken back.
    fs::remove_file(&a).unwrap();
    let u = undo(&u.left, &h);
    assert!(u.left.is_empty() && get(&a) == "a");
}

#[test]
fn guards_the_project_and_nesting() {
    let d = dir();
    let root = d.path().join("proj");
    put(&root.join("in/a.txt"), "a");
    let h = say(Choice::Replace);
    let other = d.path().join("other");
    fs::create_dir(&other).unwrap();
    for p in [root.clone(), d.path().to_path_buf()] {
        assert_eq!(rename(&p, "z", Some(&root), &h).failed.len(), 1);
        assert_eq!(recycle(&[p.clone()], Some(&root), &h).failed.len(), 1);
        assert_eq!(transfer(&[p], &other, false, Some(&root), &h).failed.len(), 1);
    }
    let up = PathBuf::from(root.to_string_lossy().to_uppercase());
    assert_eq!(recycle(&[up], Some(&root), &h).failed.len(), 1);
    let inn = root.join("in");
    for copy in [true, false] {
        fs::create_dir_all(inn.join("deep")).unwrap();
        assert_eq!(transfer(&[inn.clone()], &inn.join("deep"), copy, Some(&root), &h).failed.len(), 1);
        assert_eq!(transfer(&[inn.clone()], &inn, copy, Some(&root), &h).failed.len(), 1);
    }
    // `proj/in/in` onto `proj/in`: replacing would throw away what is being moved.
    put(&inn.join("in/b.txt"), "b");
    let o = transfer(&[inn.join("in")], &root, false, Some(&root), &h);
    assert!(o.failed.len() == 1 && inn.join("in/b.txt").exists() && inn.join("a.txt").exists());
}

#[test]
fn merges_folders_and_applies_a_choice_to_the_rest() {
    let (d, s) = (dir(), sweep());
    let (a, b) = (d.path().join("a/tex"), d.path().join("b"));
    for i in 0..3 {
        put(&a.join(format!("{i}.txt")), "new");
        put(&b.join(format!("tex/{i}.txt")), "old");
    }
    put(&a.join("only.txt"), "new");
    struct M(Cell<usize>);
    impl Host for M {
        fn ask(&self, c: &Clash) -> Answer {
            self.0.set(self.0.get() + 1);
            if c.from_dir { Answer { choice: Choice::Merge, all: false } } else { Answer { choice: Choice::Replace, all: true } }
        }
    }
    let h = M(Cell::new(0));
    let o = transfer(&[a.clone()], &b, false, None, &h);
    s.add(&o);
    assert_eq!(h.0.get(), 2);
    assert!(o.failed.is_empty() && !a.exists(), "{o:?}");
    assert_eq!(get(&b.join("tex/2.txt")), "new");
    let u = undo(&o.steps, &h);
    s.add(&u);
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!((get(&a.join("2.txt")), get(&b.join("tex/2.txt"))), ("new".into(), "old".into()));
    assert!(a.join("only.txt").exists() && !b.join("tex/only.txt").exists());
}

#[test]
fn bin_and_back() {
    let (d, s) = (dir(), sweep());
    let (f, g) = (d.path().join("石.txt"), d.path().join("dir"));
    put(&f, "f");
    put(&g.join("in/x.txt"), "x");
    let h = say(Choice::Cancel);
    let o = recycle(&[f.clone(), g.clone(), d.path().join("none")], None, &h);
    s.add(&o);
    assert_eq!((o.steps.len(), o.failed.len()), (2, 1), "{o:?}");
    assert!(!f.exists() && !g.exists());
    put(&f, "newer");
    let u = undo(&o.steps, &h);
    assert_eq!(u.failed.len(), 1); // the new file of that name stays
    assert!(get(&f) == "newer" && get(&g.join("in/x.txt")) == "x");
    let r = undo(&u.steps, &h);
    s.add(&r);
    assert!(!g.exists() && r.failed.is_empty(), "{r:?}");
}

#[test]
fn cancel_leaves_no_half_file() {
    let (d, s) = (dir(), sweep());
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let big = d.path().join("big.bin");
    fs::write(&big, vec![7u8; 40 << 20]).unwrap();
    let h = say(Choice::Cancel);
    h.stop_after.set(4 << 20);
    let o = transfer(&[big.clone()], &to, true, None, &h);
    assert!(o.cancelled && o.failed.is_empty(), "{o:?}");
    assert!(big.exists() && !to.join("big.bin").exists());
    s.add(&o);
}

#[test]
fn busy_file_is_named_with_a_reason() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = dir();
    let (a, b) = (d.path().join("a.txt"), d.path().join("b.txt"));
    put(&a, "a");
    put(&b, "b");
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let _open = fs::OpenOptions::new().read(true).share_mode(1).open(&a).unwrap();
    let o = transfer(&[a.clone(), b], &to, false, None, &say(Choice::Cancel));
    assert_eq!(o.failed, [Failure { path: a.clone(), why: "ほかのソフトが使用中です".into() }]);
    assert!(to.join("b.txt").exists());
    let o = recycle(&[a.clone()], None, &say(Choice::Cancel));
    assert!(o.steps.is_empty() && o.failed.len() == 1 && a.exists(), "{o:?}");
}

#[test]
fn long_paths() {
    let d = dir();
    let mut p = d.path().to_path_buf();
    for _ in 0..8 {
        p.push("とても長い名前のフォルダとても長い名前のフォルダとても長い名前");
        fs::create_dir(&p).unwrap();
    }
    let f = p.join("a.txt");
    fs::write(&f, "a").unwrap();
    let h = say(Choice::Cancel);
    assert!(rename(&f, "b.txt", None, &h).failed.is_empty());
    let o = transfer(&[p.join("b.txt")], &p, true, None, &h);
    assert!(o.failed.is_empty() && p.join("b (2).txt").exists(), "{o:?}");
}

#[test]
fn a_set_gets_its_name_whole_or_not_at_all() {
    let d = dir();
    let of = |n: &str| d.path().join(n);
    let names = || {
        let mut v: Vec<_> = fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    ["a_D.png", "a_N.png", "a_ORM.png"].iter().for_each(|n| put(&of(n), n));
    let to = |b: &str| ["_D.png", "_N.png", "_ORM.png"].map(|e| (of(&format!("a{e}")), format!("{b}{e}"))).to_vec();
    let h = say(Choice::Replace);
    let o = rename_all(&to("b"), None, &h);
    assert_eq!((o.steps.len(), o.made.len(), names()), (3, 3, vec!["b_D.png".to_string(), "b_N.png".into(), "b_ORM.png".into()]));
    // One step for the user, there and back.
    let u = undo(&o.steps, &h);
    assert_eq!((u.failed.len(), names()[0].as_str(), get(&of("a_N.png")).as_str()), (0, "a_D.png", "a_N.png"));
    // Something is in the way: nothing is touched and nobody is asked.
    put(&of("C_orm.png"), "mine");
    let o = rename_all(&to("c"), None, &h);
    assert_eq!((o.failed.len(), o.steps.len(), h.asked.get(), get(&of("C_orm.png")).as_str()), (1, 0, 0, "mine"));
    assert_eq!(names().len(), 4);
    // The last one is held by another program: the others get their names back, and whoever follows them hears of it.
    h.moved.borrow_mut().clear();
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(1).open(of("a_ORM.png")).unwrap()
    };
    let o = rename_all(&to("d"), None, &h);
    drop(held);
    assert_eq!((o.failed.len(), o.steps.len(), o.made.len()), (1, 0, 0), "{:?}", o.failed);
    assert!(o.failed[0].path.ends_with("a_ORM.png") && o.failed[0].why.contains("元の名前に戻しました"));
    assert_eq!(names(), ["C_orm.png", "a_D.png", "a_N.png", "a_ORM.png"]);
    let m = h.moved.borrow();
    assert_eq!((m.len(), &m[0].0, &m[3].1), (4, &of("a_D.png"), &of("a_D.png")));
    // Only capitals change.
    let o = rename_all(&to("A"), None, &say(Choice::Skip));
    assert_eq!((o.failed.len(), names()[0].as_str()), (0, "A_D.png"));
    assert_eq!(rename_all(&to("x?"), None, &say(Choice::Skip)).steps.len(), 0);
}
