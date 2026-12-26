//! The whole window with keys and mouse, on projects made for the test. No real window, mouse or clipboard is involved.
use super::dialog::Dialog;
use super::*;
use clio_files::Choice;
use core::prelude::v1::test;
use std::fs;
use std::path::Path;
use std::time::Instant;

const PREFIX: &str = "clio-ui-test-";

struct Ui<'a> {
    dir: tempfile::TempDir,
    root: PathBuf,
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
}

/// Only what the tests themselves threw away leaves the bin.
impl Drop for Ui<'_> {
    fn drop(&mut self) {
        let mine: Vec<u8> = self.dir.path().file_name().unwrap().to_str().unwrap().encode_utf16().flat_map(u16::to_le_bytes).collect();
        let drive = self.dir.path().ancestors().last().unwrap().join("$Recycle.Bin");
        for bin in fs::read_dir(drive).into_iter().flatten().flatten() {
            for e in fs::read_dir(bin.path()).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("$I") && fs::read(e.path()).is_ok_and(|b| b.windows(mine.len()).any(|w| w == mine)) {
                    let r = e.path().with_file_name(n.replacen("$I", "$R", 1));
                    let _ = if r.is_dir() { fs::remove_dir_all(&r) } else { fs::remove_file(&r) };
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
}

fn put(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}

fn ui<'a>(cx: &'a mut TestAppContext, files: &[&str]) -> Ui<'a> {
    static DATA: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let d = tempfile::Builder::new().prefix("clio-ui-data-").tempdir().unwrap();
        unsafe { std::env::set_var("CLIOTHECA_DATA_DIR", d.path()) };
        d
    });
    cx.executor().allow_parking();
    let dir = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    let root = PathBuf::from(dir.path().canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\")).join("Proj");
    for (i, f) in files.iter().enumerate() {
        put(&root.join(f), &format!("{i}"));
    }
    let at = root.clone();
    let (main, cx) = cx.add_window_view(move |w, cx| Main::new(Some(at), Layout::default(), w, cx));
    let mut u = Ui { dir, root, main, cx };
    u.until("loaded", |m| m.loaded && m.indexed);
    u.main.update(u.cx, |m, cx| {
        m.tabs.cur_mut().p.view = ViewMode::List;
        cx.notify();
    });
    u.settle();
    u
}

impl Ui<'_> {
    fn settle(&mut self) {
        self.cx.executor().advance_clock(Duration::from_millis(60));
        self.cx.run_until_parked();
    }
    /// Waits for real threads: the engine and the file operations.
    fn until(&mut self, what: &str, f: impl Fn(&Main) -> bool) {
        let t = Instant::now();
        while !self.main.read_with(self.cx, |m, _| f(m)) {
            assert!(t.elapsed() < Duration::from_secs(15), "waiting for {what}: {:?} {:?}", self.main.read_with(self.cx, |m, _| m.items()), self.main.read_with(self.cx, |m, _| m.error.clone()));
            std::thread::sleep(Duration::from_millis(10));
            self.settle();
        }
        self.settle();
        eprintln!("{what}: {} ms", t.elapsed().as_millis());
    }
    fn listed(&mut self, want: &[&str]) {
        let w: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        self.until(&format!("{want:?}"), |m| !m.busy() && m.items() == w);
    }
    fn keys(&mut self, k: &str) {
        self.cx.simulate_keystrokes(k);
        self.settle();
    }
    fn select(&mut self, rels: &[&str]) {
        self.main.update(self.cx, |m, cx| {
            let v = m.tabs.cur_mut();
            v.selected = rels.iter().map(|r| r.to_string()).collect();
            v.anchor = rels.first().map(|r| r.to_string());
            cx.notify();
        });
        self.settle();
    }
    fn go(&mut self, rel: &str) {
        self.main.update(self.cx, |m, cx| m.go(rel.into(), cx));
        self.settle();
    }
    /// Middle of a row of pane `p`, in list view.
    fn row(&mut self, p: usize, rel: &str) -> Point<Pixels> {
        self.main.read_with(self.cx, |m, _| {
            let i = m.tabs.pane(p).items.iter().position(|r| r == rel).unwrap();
            m.pane_at[p].get().origin + point(px(60.0), px(32.0 + 13.0 + i as f32 * 26.0))
        })
    }
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, mods: Modifiers) {
        self.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for p in [from + point(px(3.0), px(6.0)), to - point(px(1.0), px(0.0)), to] {
            self.cx.simulate_mouse_move(p, MouseButton::Left, mods);
            self.settle();
        }
    }
    fn drop(&mut self, at: Point<Pixels>) {
        self.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        self.settle();
    }
    fn right_click(&mut self, at: Point<Pixels>) -> Vec<String> {
        self.cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        self.cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        self.settle();
        self.main.read_with(self.cx, |m, _| m.context_ids().into_iter().map(|r| r.0).collect())
    }
    fn answer(&mut self, c: Choice) {
        self.until("question", |m| matches!(m.dialogs.front(), Some(Dialog::Clash { .. })));
        self.main.update_in(self.cx, |m, w, cx| m.answer(c, w, cx));
        self.settle();
    }
    fn tags(&mut self, rel: &str) -> Vec<String> {
        self.main.read_with(self.cx, |m, _| m.marks.tags(rel).map(str::to_string).collect())
    }
    fn tag(&mut self, rel: &str, tag: &str) {
        self.main.update(self.cx, |m, _| {
            let e = m.entries[rel].clone();
            m.marks.add_tag(&[e], tag).unwrap();
        });
    }
}

impl Main {
    fn items(&self) -> Vec<String> {
        self.tabs.cur().items.clone()
    }
}

#[gpui::test]
fn renaming_in_place(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.b.png", "c.txt"]);
    u.tag("a.b.png", "x");
    u.select(&["a.b.png"]);
    u.keys("f2");
    // Only the part before the extension is selected.
    u.cx.simulate_input("岩");
    u.keys("enter");
    u.listed(&["c.txt", "岩.png"]);
    assert_eq!(u.tags("岩.png"), ["x"]);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.selection()), ["岩.png"]);
    // A name that cannot be used keeps the box open; Escape leaves all as it was.
    u.keys("f2");
    u.cx.simulate_input("a?");
    u.keys("enter");
    assert!(u.main.read_with(u.cx, |m, _| m.files.renaming.is_some() && m.error.is_some()));
    u.keys("escape");
    assert!(u.main.read_with(u.cx, |m, _| m.files.renaming.is_none() && !m.busy()));
    u.keys("ctrl-z");
    u.listed(&["a.b.png", "c.txt"]);
    assert_eq!(u.tags("a.b.png"), ["x"]);
    u.keys("ctrl-y");
    u.listed(&["c.txt", "岩.png"]);
}

#[gpui::test]
fn copy_cut_paste_and_questions(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.txt", "b.txt", "D/a.txt"]);
    u.tag("a.txt", "x");
    u.select(&["a.txt"]);
    u.keys("ctrl-c");
    u.go("D");
    u.keys("ctrl-v");
    u.answer(Choice::KeepBoth);
    u.listed(&["D/a (2).txt", "D/a.txt"]);
    assert!(u.tags("D/a (2).txt").is_empty()); // copies start without tags
    u.keys("ctrl-z");
    u.listed(&["D/a.txt"]);
    // Cut, and replace what is there; everything comes back with its tags.
    u.go("");
    u.tag("D/a.txt", "old");
    u.select(&["a.txt", "b.txt"]);
    u.keys("ctrl-x");
    assert!(u.main.read_with(u.cx, |m, _| m.is_cut("a.txt")));
    u.go("D");
    u.keys("ctrl-v");
    u.answer(Choice::Replace);
    u.listed(&["D/a.txt", "D/b.txt"]);
    assert_eq!(fs::read_to_string(u.root.join("D/a.txt")).unwrap(), "0");
    assert!(!files::can_paste() && !u.root.join("a.txt").exists());
    u.keys("ctrl-z");
    u.listed(&["D/a.txt"]);
    assert_eq!(fs::read_to_string(u.root.join("D/a.txt")).unwrap(), "2");
    assert_eq!((u.tags("a.txt"), u.tags("D/a.txt")), (vec!["x".into()], vec!["old".into()]));
    // Cancelling the question leaves everything alone.
    u.go("");
    u.select(&["a.txt"]);
    u.keys("ctrl-c");
    u.go("D");
    u.keys("ctrl-v");
    u.until("question", |m| !m.dialogs.is_empty());
    u.keys("escape");
    u.listed(&["D/a.txt"]);
}

#[gpui::test]
fn new_folder_delete_and_undo(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.txt", "b.txt"]);
    u.tag("a.txt", "x");
    u.keys("ctrl-shift-n");
    u.until("box", |m| m.files.renaming.is_some());
    u.cx.simulate_input("素材");
    u.keys("enter");
    u.listed(&["素材", "a.txt", "b.txt"]);
    u.select(&["a.txt", "b.txt"]);
    u.keys("delete");
    u.listed(&["素材"]);
    u.keys("ctrl-z");
    u.listed(&["素材", "a.txt", "b.txt"]);
    assert_eq!(u.tags("a.txt"), ["x"]);
    // The folder gets its first name back, then goes away.
    u.keys("ctrl-z");
    u.listed(&["新しいフォルダー", "a.txt", "b.txt"]);
    u.keys("ctrl-z");
    u.listed(&["a.txt", "b.txt"]);
    u.keys("ctrl-z");
    assert!(u.main.read_with(u.cx, |m, _| m.note.as_ref().unwrap().contains("ありません")));
}

#[gpui::test]
fn dragging(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.txt", "E/y.txt", "a.txt", "b.txt"]);
    let (a, d) = (u.row(0, "a.txt"), u.row(0, "D"));
    u.drag(a, d, Modifiers::default());
    let aim = |m: &Main| m.aim().map(|a| (a.to, a.copy, a.no.is_some()));
    assert_eq!(u.main.read_with(u.cx, |m, _| aim(m)), Some(("D".into(), false, false)));
    u.drop(d);
    u.listed(&["D", "E", "b.txt"]);
    assert!(u.root.join("D/a.txt").exists());
    // Ctrl copies.
    let (b, e) = (u.row(0, "b.txt"), u.row(0, "E"));
    u.drag(b, e, Modifiers::control());
    assert_eq!(u.main.read_with(u.cx, |m, _| aim(m)), Some(("E".into(), true, false)));
    u.drop(e);
    u.until("copied", |m| !m.busy());
    assert!(u.root.join("E/b.txt").exists() && u.root.join("b.txt").exists());
    // A folder does not go into itself, and Escape lets go of everything.
    let blank = u.main.read_with(u.cx, |m, _| m.pane_at[0].get().center() + point(px(0.0), px(120.0)));
    let from = u.row(0, "D");
    u.drag(from, blank, Modifiers::default());
    assert_eq!(u.main.read_with(u.cx, |m, _| aim(m)), Some(("".into(), false, true)));
    u.keys("escape");
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_none()));
    u.drop(blank);
    // Outside the window nothing happens here.
    let from = u.row(0, "b.txt");
    u.drag(from, point(px(-50.0), px(200.0)), Modifiers::default());
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_none() && !m.busy()));
    u.drop(point(px(-50.0), px(200.0)));
    // From one pane to the other.
    u.main.update(u.cx, |m, cx| {
        m.split(false, cx);
        m.go("D".into(), cx);
    });
    u.settle();
    let (from, to) = (u.row(0, "b.txt"), u.main.read_with(u.cx, |m, _| m.pane_at[1].get().center()));
    u.drag(from, to, Modifiers::default());
    assert_eq!(u.main.read_with(u.cx, |m, _| aim(m)), Some(("D".into(), false, false)));
    u.drop(to);
    u.until("moved", |m| !m.busy() && m.tabs.pane(1).items.iter().any(|i| i == "D/b.txt") && m.tabs.pane(0).items.len() == 2);
}

#[gpui::test]
fn files_from_other_programs(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.txt"]);
    let away = u.dir.path().join("away/石.txt");
    put(&away, "s");
    let at = u.row(0, "D");
    let paths = ExternalPaths([away.clone()].into_iter().collect());
    u.cx.simulate_event(FileDropEvent::Entered { position: at, paths: paths.clone() });
    u.settle();
    u.cx.simulate_event(FileDropEvent::Pending { position: at });
    u.settle();
    assert_eq!(u.main.read_with(u.cx, |m, _| m.aim().map(|a| a.to)), Some("D".into()));
    u.cx.simulate_event(FileDropEvent::Exited);
    u.settle();
    assert!(u.main.read_with(u.cx, |m, _| m.carry.is_none()));
    u.cx.simulate_event(FileDropEvent::Entered { position: at, paths });
    u.settle();
    u.cx.simulate_event(FileDropEvent::Pending { position: at });
    u.settle();
    u.cx.simulate_event(FileDropEvent::Submit { position: at });
    u.until("moved in", |m| !m.busy() && m.entries.contains_key("D/石.txt"));
    assert!(!away.exists());
    u.keys("ctrl-z");
    u.until("moved back", |m| !m.busy() && !m.entries.contains_key("D/石.txt"));
    assert!(away.exists());
}

#[gpui::test]
fn context_menus(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["D/x.txt", "a.txt", "b.zip"]);
    let has = |v: &[String], i: &str| v.iter().any(|x| x == i);
    let at = u.row(0, "a.txt");
    let v = u.right_click(at);
    assert_eq!(u.main.read_with(u.cx, |m, _| m.selection()), ["a.txt"]);
    assert!(has(&v, "rename") && has(&v, "tool:bru") && !has(&v, "unpack") && !has(&v, "open-tab") && v.last().unwrap() == "edit", "{v:?}");
    u.keys("escape");
    let at = u.row(0, "b.zip");
    assert!(has(&u.right_click(at), "unpack-here"));
    let at = u.row(0, "D");
    let v = u.right_click(at);
    assert!(has(&v, "open-tab") && has(&v, "paste") && !has(&v, "unpack"));
    // The empty area, with the keyboard.
    u.keys("escape escape shift-f10");
    let v: Vec<String> = u.main.read_with(u.cx, |m, _| m.context_ids().into_iter().map(|r| r.0).collect());
    assert_eq!(v.first().unwrap(), "new-folder");
    u.keys("enter");
    u.until("box", |m| m.files.renaming.is_some());
    u.keys("escape");
    u.listed(&["D", "新しいフォルダー", "a.txt", "b.zip"]);
    // Zip and unpack from the menu.
    u.select(&["D"]);
    u.keys("menu");
    let n = u.main.read_with(u.cx, |m, _| m.context_ids().iter().filter(|r| r.0 != "-" && r.1).position(|r| r.0 == "zip").unwrap());
    u.keys(&"down ".repeat(n).trim_end().to_string());
    u.keys("enter");
    u.listed(&["D", "新しいフォルダー", "a.txt", "b.zip", "D.zip"]);
    // The project's own folder cannot be renamed or deleted, and an emptied menu can still be edited.
    u.main.update_in(u.cx, |m, w, cx| m.open_context(context::On::Tree, vec![String::new()], Point::default(), w, cx));
    let v = u.main.read_with(u.cx, |m, _| m.context_ids());
    assert!(!v.iter().any(|r| r.0 == "delete" || r.0 == "rename" || r.0 == "cut") && v.iter().any(|r| r.0 == "new-folder" || r.0 == "open"));
    u.keys("escape");
    u.main.update_in(u.cx, |m, w, cx| {
        m.menu_set.items.clear();
        m.open_context(context::On::Items, vec!["a.txt".into()], Point::default(), w, cx);
    });
    assert_eq!(u.main.read_with(u.cx, |m, _| m.context_ids()), [("edit".to_string(), true)]);
    u.keys("down enter");
    assert!(u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Menu { blank: false }))));
}

#[gpui::test]
fn closing_while_busy_asks(cx: &mut TestAppContext) {
    let mut u = ui(cx, &["a.txt", "D/a.txt"]);
    u.select(&["a.txt"]);
    u.keys("ctrl-c");
    u.main.update(u.cx, |m, cx| m.paste("D", cx));
    u.until("question", |m| !m.dialogs.is_empty());
    let ok = u.main.update_in(u.cx, |m, w, cx| m.may_close(w, cx));
    assert!(!ok && u.main.read_with(u.cx, |m, _| matches!(m.dialogs.front(), Some(Dialog::Quit))));
    u.keys("escape");
    u.answer(Choice::Skip);
    u.until("done", |m| !m.busy());
    assert!(u.main.update_in(u.cx, |m, w, cx| m.may_close(w, cx)));
    assert_eq!(fs::read_to_string(u.root.join("D/a.txt")).unwrap(), "1");
}
